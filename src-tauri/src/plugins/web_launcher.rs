use crate::platform;
use serde::Deserialize;
use serde_json::{json, Value};
use std::{os::windows::process::CommandExt, path::PathBuf, process::Command};
use tauri::http::{header, Response, StatusCode};

pub(super) const OPERATION: &str = "web-launcher";

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "camelCase", deny_unknown_fields)]
enum Request {
    Browsers,
    Open { items: Vec<Item> },
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Item {
    url: String,
    browser: String,
}

// Only known browser executables are exposed; plugin input never supplies a command or path.
fn browser_path(id: &str) -> Option<PathBuf> {
    let relative = match id {
        "edge" => "Microsoft/Edge/Application/msedge.exe",
        "chrome" => "Google/Chrome/Application/chrome.exe",
        "firefox" => "Mozilla Firefox/firefox.exe",
        _ => return None,
    };
    ["LOCALAPPDATA", "ProgramFiles", "ProgramFiles(x86)"]
        .iter()
        .filter_map(std::env::var_os)
        .map(|base| PathBuf::from(base).join(relative))
        .find(|path| path.is_file())
}

fn valid_item(item: &Item) -> bool {
    if !matches!(item.browser.as_str(), "default" | "edge" | "chrome" | "firefox")
        || item.url.len() > 16_384
        || item.url.chars().any(|c| c.is_whitespace() || c.is_control())
    {
        return false;
    }
    tauri::Url::parse(&item.url).is_ok_and(|url| {
        matches!(url.scheme(), "http" | "https")
            && url.host_str().is_some()
            && url.username().is_empty()
            && url.password().is_none()
    })
}

fn handle(request: Request) -> Result<Value, String> {
    match request {
        Request::Browsers => {
            let mut browsers = vec![json!({ "id": "default", "name": "默认浏览器" })];
            for (id, name) in [("edge", "Edge"), ("chrome", "Chrome"), ("firefox", "Firefox")] {
                if browser_path(id).is_some() {
                    browsers.push(json!({ "id": id, "name": name }));
                }
            }
            Ok(json!({ "browsers": browsers }))
        }
        Request::Open { items } => {
            // Validate the entire batch before performing any side effects.
            if items.is_empty() || items.len() > 100 || items.iter().any(|item| !valid_item(item)) {
                return Err("一次支持 1–100 个 HTTP / HTTPS 网页，且必须选择受支持的浏览器。".into());
            }
            let mut opened = 0;
            let mut failed = Vec::new();
            let mut seen = std::collections::HashSet::new();
            for item in items {
                if !seen.insert((item.url.clone(), item.browser.clone())) {
                    continue;
                }
                let result = if item.browser == "default" {
                    platform::open(&item.url)
                } else if let Some(path) = browser_path(&item.browser) {
                    Command::new(path)
                        .arg(&item.url)
                        .creation_flags(0x0800_0000)
                        .spawn()
                        .map(|mut child| {
                            // Reap browsers which hand the URL to an existing instance.
                            std::thread::spawn(move || { let _ = child.wait(); });
                        })
                        .map_err(|error| format!("浏览器启动失败：{error}"))
                } else {
                    Err("未找到所选浏览器，请安装后重试或选择默认浏览器。".into())
                };
                match result {
                    Ok(()) => opened += 1,
                    Err(error) => failed.push(json!({ "url": item.url, "error": error })),
                }
            }
            Ok(json!({ "opened": opened, "failed": failed }))
        }
    }
}

pub(super) fn serve(access: bool, body: &[u8]) -> Response<Vec<u8>> {
    let (status, result) = if !access {
        (StatusCode::FORBIDDEN, json!({ "error": "网页启动接口仅对已验证的网页快开窗口开放。" }))
    } else if body.len() > 512 * 1024 {
        (StatusCode::PAYLOAD_TOO_LARGE, json!({ "error": "网页启动请求过大。" }))
    } else {
        match serde_json::from_slice::<Request>(body) {
            Err(_) => (StatusCode::BAD_REQUEST, json!({ "error": "无效的网页启动请求。" })),
            Ok(request) => match handle(request) {
                Ok(value) => (StatusCode::OK, value),
                Err(error) => (StatusCode::BAD_REQUEST, json!({ "error": error })),
            },
        }
    };
    Response::builder().status(status)
        .header(header::CONTENT_TYPE, "application/json; charset=utf-8")
        .header(header::CACHE_CONTROL, "no-store")
        .body(serde_json::to_vec(&result).unwrap()).unwrap()
}
