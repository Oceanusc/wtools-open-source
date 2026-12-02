use super::{config::HttpServiceConfig, debug::push_debug_log};
use crate::app::session::Session;
use serde::Serialize;
use tauri::AppHandle;
use std::{
    io::{self, Read, Write},
    net::{TcpListener, TcpStream},
    sync::{
        atomic::{AtomicBool, AtomicUsize, Ordering},
        Arc, Mutex, OnceLock,
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

const REQUEST_TIMEOUT: Duration = Duration::from_secs(2);
const MAX_HEADER_BYTES: usize = 8192;
static SERVICE: Mutex<Option<Server>> = Mutex::new(None);
static APP: OnceLock<AppHandle> = OnceLock::new();

struct Server {
    stop: Arc<AtomicBool>,
    task: JoinHandle<()>,
}

pub(super) fn configure(config: &HttpServiceConfig) -> Result<bool, String> {
    let mut service = SERVICE.lock().unwrap();
    restart(&mut service, config).map_err(|error| format!("无法启动 HTTP 服务：{error}"))?;
    Ok(service.is_some())
}

pub(super) fn running() -> bool {
    SERVICE
        .lock()
        .unwrap()
        .as_ref()
        .is_some_and(|server| !server.task.is_finished())
}

fn restart(service: &mut Option<Server>, config: &HttpServiceConfig) -> io::Result<()> {
    if config.mcp_enabled && config.token.trim().is_empty() {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "启用 MCP 工具服务必须设置 Bearer Token"));
    }
    if let Some(server) = service.take() {
        server.stop.store(true, Ordering::Release);
        let _ = server.task.join();
    }
    if !config.enabled {
        return Ok(());
    }
    let listener = TcpListener::bind(("127.0.0.1", config.port.max(1024)))?;
    listener.set_nonblocking(true)?;
    let stop = Arc::new(AtomicBool::new(false));
    let worker_stop = stop.clone();
    let token = config.token.clone();
    let mcp_enabled = config.mcp_enabled;
    let port = config.port.max(1024);
    let connections = Arc::new(AtomicUsize::new(0));
    let task = thread::Builder::new()
        .name("wtools-http".into())
        .spawn(move || {
            while !worker_stop.load(Ordering::Acquire) {
                match listener.accept() {
                    Ok((mut stream, _)) => {
                        if connections.fetch_add(1, Ordering::AcqRel) >= 8 {
                            connections.fetch_sub(1, Ordering::AcqRel);
                            let _ = stream.set_write_timeout(Some(REQUEST_TIMEOUT));
                            let _ = write_response(&mut stream, "503 Service Unavailable", b"{\"error\":\"busy\"}");
                            continue;
                        }
                        let connections = connections.clone();
                        let token = token.clone();
                        let active = worker_stop.clone();
                        thread::spawn(move || {
                            struct Connection(Arc<AtomicUsize>);
                            impl Drop for Connection { fn drop(&mut self) { self.0.fetch_sub(1, Ordering::AcqRel); } }
                            let _connection = Connection(connections);
                            let _ = respond(&mut stream, &token, mcp_enabled, port, &active);
                        });
                    }
                    Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(20));
                    }
                    Err(error) => {
                        push_debug_log(&format!("HTTP 服务监听失败：{error}"));
                        break;
                    }
                }
            }
        })?;
    *service = Some(Server { stop, task });
    push_debug_log(&format!(
        "HTTP 服务已监听 http://127.0.0.1:{}",
        config.port.max(1024)
    ));
    Ok(())
}

fn read_headers(stream: &mut TcpStream) -> io::Result<(String, Vec<u8>)> {
    let deadline = Instant::now() + REQUEST_TIMEOUT;
    let mut bytes = Vec::new();
    loop {
        let remaining = deadline
            .checked_duration_since(Instant::now())
            .ok_or_else(|| io::Error::new(io::ErrorKind::TimedOut, "请求头读取超时"))?;
        stream.set_read_timeout(Some(remaining))?;
        let mut buffer = [0; 1024];
        let count = stream.read(&mut buffer)?;
        if count == 0 {
            return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "请求头不完整"));
        }
        bytes.extend_from_slice(&buffer[..count]);
        if let Some(end) = bytes.windows(4).position(|value| value == b"\r\n\r\n") {
            if end + 4 > MAX_HEADER_BYTES {
                break;
            }
            return String::from_utf8(bytes[..end].to_vec()).map(|headers| (headers, bytes[end + 4..].to_vec()))
                .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "请求头编码无效"));
        }
        if bytes.len() >= MAX_HEADER_BYTES {
            break;
        }
    }
    Err(io::Error::new(io::ErrorKind::InvalidData, "请求头过长"))
}

fn authorized(headers: &str, token: &str) -> bool {
    if token.is_empty() {
        return true;
    }
    let mut values = headers.split("\r\n").skip(1).filter_map(|line| {
        let (name, value) = line.split_once(':')?;
        name.eq_ignore_ascii_case("authorization")
            .then_some(value.trim())
    });
    let Some(value) = values.next() else {
        return false;
    };
    if values.next().is_some() {
        return false;
    }
    let Some((scheme, credentials)) = value.split_once(' ') else {
        return false;
    };
    scheme.eq_ignore_ascii_case("Bearer") && credentials.trim_start() == token
}

fn write_response(stream: &mut TcpStream, status: &str, body: &[u8]) -> io::Result<()> {
    write!(stream, "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nCache-Control: no-store\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len())?;
    stream.write_all(body)
}

fn one_header<'a>(headers: &'a str, key: &str) -> Result<Option<&'a str>, ()> {
    let mut values = headers.split("\r\n").skip(1).filter_map(|line| {
        let (name, value) = line.split_once(':')?;
        name.eq_ignore_ascii_case(key).then_some(value.trim())
    });
    let value = values.next();
    if values.next().is_some() { return Err(()); }
    Ok(value)
}

fn respond(stream: &mut TcpStream, token: &str, mcp_enabled: bool, port: u16, stop: &AtomicBool) -> io::Result<()> {
    stream.set_nonblocking(false)?;
    stream.set_write_timeout(Some(REQUEST_TIMEOUT))?;
    let (headers, mut bytes) = read_headers(stream)?;
    if !authorized(&headers, token) { return write_response(stream, "401 Unauthorized", br#"{"error":"unauthorized"}"#); }
    let mut request_line = headers.split("\r\n").next().unwrap_or("").split_whitespace();
    let method = request_line.next().unwrap_or("");
    let path = request_line.next().unwrap_or("");
    if path != "/mcp" {
        return if method == "GET" && path == "/" {
            write_response(stream, "200 OK", br#"{"ok":true,"service":"wtools"}"#)
        } else { write_response(stream, "404 Not Found", br#"{"error":"not found"}"#) };
    }
    if !mcp_enabled || token.is_empty() { return write_response(stream, "404 Not Found", br#"{"error":"MCP disabled"}"#); }
    if method != "POST" { return write_response(stream, "405 Method Not Allowed", br#"{"error":"use POST"}"#); }
    let expected = [format!("127.0.0.1:{port}"), format!("localhost:{port}")];
    let host = one_header(&headers, "host");
    let origin = one_header(&headers, "origin");
    if !matches!(host, Ok(Some(host)) if expected.iter().any(|value| value == host))
        || !matches!(origin, Ok(None) | Ok(Some(_)))
        || matches!(origin, Ok(Some(origin)) if !expected.iter().any(|host| origin == format!("http://{host}"))) {
        return write_response(stream, "403 Forbidden", br#"{"error":"invalid host or origin"}"#);
    }
    if !matches!(one_header(&headers, "content-type"), Ok(Some(value)) if value.split(';').next().unwrap_or("").trim().eq_ignore_ascii_case("application/json")) {
        return write_response(stream, "415 Unsupported Media Type", br#"{"error":"application/json required"}"#);
    }
    if !matches!(one_header(&headers, "mcp-protocol-version"), Ok(None) | Ok(Some("2025-03-26" | "2025-06-18" | "2025-11-25"))) {
        return write_response(stream, "400 Bad Request", br#"{"error":"unsupported MCP protocol version"}"#);
    }
    let length = match one_header(&headers, "content-length") {
        Ok(Some(value)) => value.parse::<usize>().ok().filter(|length| *length <= 1024 * 1024),
        _ => None,
    };
    if !matches!(one_header(&headers, "transfer-encoding"), Ok(None)) || length.is_none() {
        return write_response(stream, "400 Bad Request", br#"{"error":"bounded Content-Length required"}"#);
    }
    let length = length.unwrap();
    let deadline = Instant::now() + REQUEST_TIMEOUT;
    while bytes.len() < length {
        let remaining = deadline.checked_duration_since(Instant::now()).ok_or_else(|| io::Error::new(io::ErrorKind::TimedOut, "请求正文超时"))?;
        stream.set_read_timeout(Some(remaining))?;
        let mut buffer = [0; 4096];
        let count = stream.read(&mut buffer)?;
        if count == 0 { return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "请求正文不完整")); }
        bytes.extend_from_slice(&buffer[..count]);
    }
    let request = match serde_json::from_slice::<serde_json::Value>(&bytes[..length]) {
        Ok(request) => request,
        Err(_) => return write_response(stream, "400 Bad Request", br#"{"jsonrpc":"2.0","id":null,"error":{"code":-32700,"message":"Parse error"}}"#),
    };
    let Some(app) = APP.get() else { return write_response(stream, "503 Service Unavailable", br#"{"error":"host unavailable"}"#); };
    let active = || !stop.load(Ordering::Acquire);
    if !active() { return write_response(stream, "503 Service Unavailable", br#"{"error":"service stopped"}"#); }
    match crate::plugins::tools::dispatch(app, &request, &active) {
        Some(value) => write_response(stream, "200 OK", value.to_string().as_bytes()),
        None => write_response(stream, "202 Accepted", b""),
    }
}

pub fn init_http_service(app: &AppHandle, config: &HttpServiceConfig) {
    let _ = APP.set(app.clone());
    if let Err(error) = configure(config) {
        push_debug_log(&error);
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HttpServiceStatus {
    pub enabled: bool,
    pub mcp_enabled: bool,
    pub port: u16,
    pub token: String,
    pub running: bool,
}

#[tauri::command]
pub async fn settings_http_service(
    app: tauri::AppHandle,
    config: Option<HttpServiceConfig>,
) -> Result<HttpServiceStatus, String> {
    tauri::async_runtime::spawn_blocking(move || {
        use tauri::Manager;
        static CONFIGURATION: Mutex<()> = Mutex::new(());
        let _configuration = CONFIGURATION.lock().unwrap();
        let state = app.state::<Mutex<Session>>();
        let mut session = state.lock().unwrap();
        let next = if let Some(mut cfg) = config {
            cfg.port = cfg.port.max(1024);
            cfg.token = cfg.token.trim().to_owned();
            if cfg.mcp_enabled && cfg.token.is_empty() { return Err("启用 MCP 工具服务必须设置 Bearer Token".into()); }
            session
                .prefs
                .update(|prefs| prefs.modules.http_service = cfg.clone())
                .map_err(|error| format!("无法保存 HTTP 服务配置：{error}"))?;
            drop(session);
            super::http_service::configure(&cfg)?;
            cfg
        } else {
            session.prefs.modules.http_service.clone()
        };
        Ok(HttpServiceStatus {
            enabled: next.enabled,
            mcp_enabled: next.mcp_enabled,
            port: next.port,
            token: next.token,
            running: running(),
        })
    })
    .await
    .map_err(|error| error.to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request(port: u16, fragments: &[&[u8]]) -> String {
        let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        for fragment in fragments {
            stream.write_all(fragment).unwrap();
            thread::sleep(Duration::from_millis(10));
        }
        let mut response = String::new();
        stream.read_to_string(&mut response).unwrap();
        response
    }

    #[test]
    fn authorization_requires_one_exact_header() {
        assert!(authorized(
            "GET / HTTP/1.1\r\nauthorization: bearer secret",
            "secret"
        ));
        for headers in [
            "GET /Bearer secret HTTP/1.1\r\nHost: localhost",
            "GET / HTTP/1.1\r\nX-Test: Bearer secret",
            "GET / HTTP/1.1\r\nAuthorization: Bearer secret-extra",
            "GET / HTTP/1.1\r\nAuthorization: Bearer secret\r\nAuthorization: Bearer secret",
        ] {
            assert!(!authorized(headers, "secret"), "{headers}");
        }
        assert!(authorized("GET / HTTP/1.1", ""));
    }

    #[test]
    fn listener_restarts_on_same_port_and_recovers_from_slow_requests() {
        let reservation = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = reservation.local_addr().unwrap().port();
        drop(reservation);
        let mut service = None;
        let mut config = HttpServiceConfig {
            enabled: true,
            mcp_enabled: false,
            port,
            token: "first".into(),
        };
        restart(&mut service, &config).unwrap();
        assert!(request(
            port,
            &[b"GET / HTTP/1.1\r\nAuthorization: Bearer first\r\n\r\n"]
        )
        .starts_with("HTTP/1.1 200"));
        config.token = "second".into();
        restart(&mut service, &config).unwrap();
        assert!(request(
            port,
            &[b"GET / HTTP/1.1\r\nAuthorization: Bearer first\r\n\r\n"]
        )
        .starts_with("HTTP/1.1 401"));
        assert!(request(
            port,
            &[
                b"GET / HTTP/1.1\r\nAuthor",
                b"ization: Bearer second\r\n\r\n"
            ]
        )
        .starts_with("HTTP/1.1 200"));
        let mut slow = TcpStream::connect(("127.0.0.1", port)).unwrap();
        slow.write_all(b"GET / HTTP/1.1\r\n").unwrap();
        thread::sleep(Duration::from_millis(100));
        assert!(request(
            port,
            &[b"GET / HTTP/1.1\r\nAuthorization: Bearer second\r\n\r\n"]
        )
        .starts_with("HTTP/1.1 200"));
        config.enabled = false;
        restart(&mut service, &config).unwrap();
        assert!(service.is_none());
        let occupied = TcpListener::bind(("127.0.0.1", port)).unwrap();
        config.enabled = true;
        assert!(restart(&mut service, &config).is_err());
        assert!(service.is_none());
        drop(occupied);
        restart(&mut service, &config).unwrap();
        config.enabled = false;
        restart(&mut service, &config).unwrap();
    }
}
