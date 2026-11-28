use super::{config::HttpServiceConfig, debug::push_debug_log};
use crate::app::session::Session;
use serde::Serialize;
use std::{
    io::{self, Read, Write},
    net::{TcpListener, TcpStream},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

const REQUEST_TIMEOUT: Duration = Duration::from_secs(2);
const MAX_HEADER_BYTES: usize = 8192;
static SERVICE: Mutex<Option<Server>> = Mutex::new(None);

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
    let task = thread::Builder::new()
        .name("wtools-http".into())
        .spawn(move || {
            while !worker_stop.load(Ordering::Acquire) {
                match listener.accept() {
                    Ok((mut stream, _)) => {
                        let _ = respond(&mut stream, &token);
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

fn read_headers(stream: &mut TcpStream) -> io::Result<String> {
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
            return String::from_utf8(bytes[..end].to_vec())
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

fn respond(stream: &mut TcpStream, token: &str) -> io::Result<()> {
    stream.set_nonblocking(false)?;
    stream.set_write_timeout(Some(REQUEST_TIMEOUT))?;
    let headers = read_headers(stream)?;
    let (status, body) = if authorized(&headers, token) {
        ("200 OK", r#"{"ok":true,"service":"wtools"}"#)
    } else {
        ("401 Unauthorized", r#"{"ok":false,"error":"unauthorized"}"#)
    };
    write!(stream, "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len())
}

pub fn init_http_service(config: &HttpServiceConfig) {
    if let Err(error) = configure(config) {
        push_debug_log(&error);
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HttpServiceStatus {
    pub enabled: bool,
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
