use base64::{engine::general_purpose::STANDARD, Engine};
use reqwest::{header::HeaderMap, Client, Method, redirect::Policy};
use serde::Deserialize;
use serde_json::json;
use std::{collections::HashMap, sync::{Arc, LazyLock, Mutex}, time::{Duration, Instant}};
use tauri::{http::{header, Request, Response, StatusCode}, AppHandle, Manager, UriSchemeResponder, Url};

pub(super) mod stream;

pub(super) const REQUEST_ROUTE: &str = "/_wtools/network-request";
pub(super) const CANCEL_ROUTE: &str = "/_wtools/network-cancel";
const BODY_LIMIT: usize = 16 * 1024 * 1024;
const RESPONSE_LIMIT: usize = 32 * 1024 * 1024;
const METADATA_LIMIT: usize = 32 * 1024;
type Key = (String, String);

#[derive(Default)]
pub(crate) struct Requests(Mutex<State>);

#[derive(Default)]
struct State {
    pending: HashMap<Key, Pending>,
    // Cancellation can reach the protocol handler before the original request.
    cancelled: HashMap<Key, Instant>,
}

struct Pending {
    token: Arc<()>,
    task: Option<tauri::async_runtime::JoinHandle<()>>,
    responder: UriSchemeResponder,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Options {
    id: String,
    url: String,
    method: String,
    headers: Vec<(String, String)>,
    timeout: u64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Cancel { id: String }

struct Prepared {
    options: Options,
    url: Url,
    method: Method,
    headers: HeaderMap,
    body: Vec<u8>,
}

struct Failure { status: StatusCode, name: &'static str, message: String }

impl Failure {
    fn invalid(message: &str) -> Self {
        Self { status: StatusCode::BAD_REQUEST, name: "TypeError", message: message.into() }
    }

    fn network(error: reqwest::Error) -> Self {
        if error.is_timeout() {
            Self { status: StatusCode::GATEWAY_TIMEOUT, name: "TimeoutError", message: "网络请求超时。".into() }
        } else {
            Self { status: StatusCode::BAD_GATEWAY, name: "TypeError", message: "网络请求失败，请检查地址、证书和网络连接。".into() }
        }
    }

    fn response(self) -> Response<Vec<u8>> {
        let code = match self.name { "AbortError" => "ERR_ABORTED", "TimeoutError" => "ERR_TIMEOUT", "RangeError" => "ERR_LIMIT_EXCEEDED", _ if self.status == StatusCode::FORBIDDEN => "ERR_PERMISSION_DENIED", _ if self.status == StatusCode::BAD_REQUEST => "ERR_INVALID_ARGUMENT", _ => "ERR_NETWORK" };
        reply(self.status, serde_json::to_vec(&json!({ "name": self.name, "error": self.message, "code":code })).unwrap())
    }
}

fn reply(status: StatusCode, body: Vec<u8>) -> Response<Vec<u8>> {
    Response::builder().status(status)
        .header(header::CONTENT_TYPE, "application/json; charset=utf-8")
        .header(header::CACHE_CONTROL, "no-store")
        .header(header::X_CONTENT_TYPE_OPTIONS, "nosniff")
        .body(body).unwrap()
}

fn aborted() -> Response<Vec<u8>> {
    Failure { status: StatusCode::REQUEST_TIMEOUT, name: "AbortError", message: "网络请求已取消。".into() }.response()
}

fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 64 && id.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-')
}

fn prepare(request: Request<Vec<u8>>) -> Result<Prepared, Failure> {
    if request.body().len() > BODY_LIMIT {
        return Err(Failure { status: StatusCode::PAYLOAD_TOO_LARGE, name: "RangeError", message: "请求正文最多 16 MiB。".into() });
    }
    let raw = request.headers().get("x-wtools-request").and_then(|value| value.to_str().ok())
        .filter(|value| value.len() <= METADATA_LIMIT * 4 / 3 + 4)
        .ok_or_else(|| Failure::invalid("缺少有效的网络请求参数。"))?;
    let data = STANDARD.decode(raw).map_err(|_| Failure::invalid("网络请求参数编码无效。"))?;
    if data.len() > METADATA_LIMIT { return Err(Failure::invalid("网络请求参数过大。")); }
    let options: Options = serde_json::from_slice(&data).map_err(|_| Failure::invalid("网络请求参数无效。"))?;
    if !valid_id(&options.id) || options.timeout == 0 || options.timeout > 120_000 || options.headers.len() > 64 {
        return Err(Failure::invalid("请求 ID、超时或请求头数量无效。"));
    }
    if options.url.len() > 16_384 || options.url.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err(Failure::invalid("请求地址过长或包含无效字符。"));
    }
    let mut url = Url::parse(&options.url).map_err(|_| Failure::invalid("请求地址必须是 HTTP / HTTPS 绝对地址。"))?;
    if !matches!(url.scheme(), "http" | "https") || url.host_str().is_none()
        || !url.username().is_empty() || url.password().is_some()
    {
        return Err(Failure::invalid("仅支持不含账号密码的 HTTP / HTTPS 地址。"));
    }
    url.set_fragment(None);
    let method = Method::from_bytes(options.method.as_bytes()).map_err(|_| Failure::invalid("请求方法无效。"))?;
    if !matches!(method.as_str(), "GET" | "HEAD" | "POST" | "PUT" | "PATCH" | "DELETE" | "OPTIONS")
        || (matches!(method.as_str(), "GET" | "HEAD") && !request.body().is_empty())
    {
        return Err(Failure::invalid("请求方法或正文不受支持。"));
    }
    let mut headers = HeaderMap::new();
    for (name, value) in &options.headers {
        let name = reqwest::header::HeaderName::from_bytes(name.as_bytes()).map_err(|_| Failure::invalid("请求头名称无效。"))?;
        if matches!(name.as_str(), "host" | "content-length" | "connection" | "keep-alive" | "transfer-encoding"
            | "upgrade" | "te" | "trailer" | "proxy-authorization" | "proxy-connection" | "accept-encoding")
        {
            return Err(Failure::invalid("该请求头由宿主管理，不能自行指定。"));
        }
        let bytes = value.chars().map(|character| u8::try_from(character as u32))
            .collect::<Result<Vec<_>, _>>().map_err(|_| Failure::invalid("请求头内容无效。"))?;
        let value = reqwest::header::HeaderValue::from_bytes(&bytes).map_err(|_| Failure::invalid("请求头内容无效。"))?;
        headers.append(name, value);
    }
    headers.insert(reqwest::header::ACCEPT_ENCODING, reqwest::header::HeaderValue::from_static("identity"));
    Ok(Prepared { options, url, method, headers, body: request.into_body() })
}

fn client() -> Result<&'static Client, Failure> {
    static CLIENT: LazyLock<Result<Client, String>> = LazyLock::new(|| Client::builder()
        .connect_timeout(Duration::from_secs(10))
        .redirect(Policy::limited(10)).referer(false)
        .user_agent(concat!("WTools/", env!("CARGO_PKG_VERSION")))
        .build().map_err(|_| "无法初始化网络客户端。".into()));
    CLIENT.as_ref().map_err(|message| Failure::invalid(message))
}

async fn execute(request: Prepared) -> Result<Response<Vec<u8>>, Failure> {
    let client = client()?;
    let head = request.method == Method::HEAD;
    let mut response = client.request(request.method, request.url)
        .headers(request.headers).body(request.body)
        .timeout(Duration::from_millis(request.options.timeout))
        .send().await.map_err(Failure::network)?;
    if response.status().as_u16() < 200 {
        return Err(Failure::invalid("不支持协议升级响应。"));
    }
    let mut headers = Vec::new();
    let mut header_size = 0;
    for (name, value) in response.headers() {
        let value: String = value.as_bytes().iter().map(|byte| char::from(*byte)).collect();
        header_size += name.as_str().len() + value.len();
        if header_size > METADATA_LIMIT { return Err(Failure::invalid("响应头过大。")); }
        headers.push((name.as_str().to_owned(), value));
    }
    let metadata = serde_json::to_vec(&json!({
        "url": response.url().as_str(), "status": response.status().as_u16(),
        "statusText": response.status().canonical_reason().unwrap_or(""), "headers": headers,
    })).unwrap();
    if metadata.len() > METADATA_LIMIT { return Err(Failure::invalid("响应头过大。")); }
    let too_large = || Failure { status: StatusCode::BAD_GATEWAY, name: "RangeError", message: "响应正文最多 32 MiB。".into() };
    if !head && response.content_length().is_some_and(|length| length > RESPONSE_LIMIT as u64) {
        return Err(too_large());
    }
    let mut body = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(Failure::network)? {
        if chunk.len() > RESPONSE_LIMIT.saturating_sub(body.len()) { return Err(too_large()); }
        body.extend_from_slice(&chunk);
    }
    // Remote headers are metadata, never headers applied to the plugin origin.
    Ok(Response::builder().status(StatusCode::OK)
        .header(header::CONTENT_TYPE, "application/octet-stream")
        .header(header::CACHE_CONTROL, "no-store")
        .header(header::X_CONTENT_TYPE_OPTIONS, "nosniff")
        .header("x-wtools-response", STANDARD.encode(metadata))
        .body(body).unwrap())
}

struct TaskGuard { app: AppHandle, key: Key, token: Arc<()> }

impl TaskGuard {
    fn finish(&self, response: Response<Vec<u8>>) {
        let state = self.app.state::<Requests>();
        let pending = {
            let mut state = state.0.lock().unwrap();
            if state.pending.get(&self.key).is_some_and(|pending| Arc::ptr_eq(&pending.token, &self.token)) {
                state.pending.remove(&self.key)
            } else { None }
        };
        if let Some(pending) = pending { pending.responder.respond(response); }
    }
}

impl Drop for TaskGuard {
    fn drop(&mut self) { self.finish(aborted()); }
}

pub(super) fn cancel_all(app: &AppHandle, label: &str) {
    stream::cancel_all(label);
    let pending = {
        let state = app.state::<Requests>();
        let mut state = state.0.lock().unwrap();
        let keys: Vec<_> = state.pending.keys().filter(|(owner, _)| owner == label).cloned().collect();
        state.cancelled.retain(|(owner, _), _| owner != label);
        keys.into_iter().filter_map(|key| state.pending.remove(&key)).collect::<Vec<_>>()
    };
    for pending in pending {
        if let Some(task) = pending.task { task.abort(); }
        pending.responder.respond(aborted());
    }
}

pub(super) fn dispatch(app: AppHandle, label: String, access: bool, request: Request<Vec<u8>>, responder: UriSchemeResponder) {
    if !access {
        responder.respond(Failure { status: StatusCode::FORBIDDEN, name: "TypeError", message: "插件窗口已关闭或未获授权。".into() }.response());
        return;
    }
    if request.uri().path() == CANCEL_ROUTE {
        let cancel = (request.body().len() <= 128).then(|| serde_json::from_slice::<Cancel>(request.body()).ok()).flatten();
        let Some(cancel) = cancel.filter(|cancel| valid_id(&cancel.id)) else {
            responder.respond(Failure::invalid("取消请求参数无效。").response());
            return;
        };
        let key = (label, cancel.id);
        let pending = {
            let state = app.state::<Requests>();
            let mut state = state.0.lock().unwrap();
            state.cancelled.retain(|_, time| time.elapsed() < Duration::from_secs(120));
            let pending = state.pending.remove(&key);
            if pending.is_none() {
                if state.cancelled.len() >= 256 {
                    if let Some(oldest) = state.cancelled.iter().min_by_key(|(_, time)| **time).map(|(key, _)| key.clone()) {
                        state.cancelled.remove(&oldest);
                    }
                }
                state.cancelled.insert(key, Instant::now());
            }
            pending
        };
        if let Some(pending) = pending {
            if let Some(task) = pending.task { task.abort(); }
            pending.responder.respond(aborted());
        }
        responder.respond(reply(StatusCode::OK, br#"{"cancelled":true}"#.to_vec()));
        return;
    }
    let page = request.headers().get("x-wtools-page").and_then(|v| v.to_str().ok()).unwrap_or_default().to_owned();
    let request = match prepare(request) {
        Ok(request) => request,
        Err(error) => { responder.respond(error.response()); return; }
    };
    let key = (label, request.options.id.clone());
    let token = Arc::new(());
    {
        let state = app.state::<Requests>();
        let mut state = state.0.lock().unwrap();
        state.cancelled.retain(|_, time| time.elapsed() < Duration::from_secs(120));
        if !super::runtime::is_running(&app, &key.0)
            || !super::runtime::events::page_current(&key.0, &page)
            || !super::permissions::allows(&app, &key.0, "network") {
            drop(state);
            responder.respond(aborted());
            return;
        }
        if state.cancelled.remove(&key).is_some() {
            drop(state);
            responder.respond(aborted());
            return;
        }
        if state.pending.contains_key(&key) || state.pending.len() >= 32
            || state.pending.keys().filter(|(owner, _)| owner == &key.0).count() >= 8
        {
            drop(state);
            responder.respond(Failure { status: StatusCode::TOO_MANY_REQUESTS, name: "TypeError", message: "网络请求过多，请等待已有请求完成。".into() }.response());
            return;
        }
        state.pending.insert(key.clone(), Pending { token: Arc::clone(&token), task: None, responder });
    }
    let guard = TaskGuard { app: app.clone(), key: key.clone(), token: Arc::clone(&token) };
    let task = tauri::async_runtime::spawn(async move {
        let response = execute(request).await.unwrap_or_else(Failure::response);
        guard.finish(response);
    });
    let state = app.state::<Requests>();
    let mut state = state.0.lock().unwrap();
    if let Some(pending) = state.pending.get_mut(&key).filter(|pending| Arc::ptr_eq(&pending.token, &token)) {
        pending.task = Some(task);
    } else { task.abort(); }
}
