use serde::Deserialize;
use serde_json::{json, Value};
use std::path::Path;
use tauri::http::{header, Response, StatusCode};

pub(super) const ICON_ROUTE: &str = "/_wtools/file-icon";
pub(super) const REVEAL_ROUTE: &str = "/_wtools/show-item-in-folder";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    path: String,
}

fn handle(route: &str, request: Request) -> Result<Value, String> {
    let path = Path::new(&request.path);
    if request.path.len() > 16_384
        || request.path.chars().any(char::is_control)
        || !path.is_absolute()
    {
        return Err("请提供有效的本地绝对路径。".into());
    }
    match route {
        ICON_ROUTE => Ok(json!({ "icon": crate::platform::icons::file_icon(&request.path) })),
        REVEAL_ROUTE => {
            if !path.exists() {
                return Err("文件或目录不存在，或当前用户无权访问。".into());
            }
            crate::platform::shell::show_in_explorer(&request.path)?;
            Ok(json!({ "shown": true }))
        }
        _ => Err("无效的文件操作。".into()),
    }
}

pub(super) fn serve(route: &str, access: bool, body: &[u8]) -> Response<Vec<u8>> {
    let (status, result) = if !access {
        (StatusCode::FORBIDDEN, json!({ "error": "当前插件窗口无权执行此文件操作。" }))
    } else if body.len() > 32 * 1024 {
        (StatusCode::PAYLOAD_TOO_LARGE, json!({ "error": "文件操作请求过大。" }))
    } else {
        match serde_json::from_slice::<Request>(body) {
            Err(_) => (StatusCode::BAD_REQUEST, json!({ "error": "无效的文件操作请求。" })),
            Ok(request) => match handle(route, request) {
                Ok(value) => (StatusCode::OK, value),
                Err(error) => (StatusCode::BAD_REQUEST, json!({ "error": error })),
            },
        }
    };
    Response::builder().status(status)
        .header(header::CONTENT_TYPE, "application/json; charset=utf-8")
        .header(header::CACHE_CONTROL, "no-store")
        .header(header::X_CONTENT_TYPE_OPTIONS, "nosniff")
        .body(serde_json::to_vec(&result).unwrap()).unwrap()
}
