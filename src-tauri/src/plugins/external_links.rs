use serde::Deserialize;
use serde_json::json;
use tauri::http::{header, Response, StatusCode};

pub(super) const ROUTE: &str = "/_wtools/open-external";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    url: String,
}

pub(super) fn open(target: &str) -> Result<(), String> {
    if target.len() > 16_384 || target.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err("外链地址过长或包含无效字符。".into());
    }
    let url = tauri::Url::parse(target).map_err(|_| "无效的外链地址。")?;
    if !matches!(url.scheme(), "http" | "https")
        || url.host_str().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
    {
        return Err("仅支持不含账号密码的 HTTP / HTTPS 网页。".into());
    }
    crate::platform::open(url.as_str())
}

pub(super) fn serve(access: bool, body: &[u8]) -> Response<Vec<u8>> {
    let (status, result) = if !access {
        (StatusCode::FORBIDDEN, json!({ "error": "请在前台插件窗口中打开链接。" }))
    } else if body.len() > 32 * 1024 {
        (StatusCode::PAYLOAD_TOO_LARGE, json!({ "error": "外链请求过大。" }))
    } else {
        match serde_json::from_slice::<Request>(body) {
            Err(_) => (StatusCode::BAD_REQUEST, json!({ "error": "无效的外链请求。" })),
            Ok(request) => match open(&request.url) {
                Ok(()) => (StatusCode::OK, json!({ "opened": true })),
                Err(error) => (StatusCode::BAD_REQUEST, json!({ "error": error })),
            },
        }
    };
    Response::builder().status(status)
        .header(header::CONTENT_TYPE, "application/json; charset=utf-8")
        .header(header::CACHE_CONTROL, "no-store")
        .body(serde_json::to_vec(&result).unwrap()).unwrap()
}
