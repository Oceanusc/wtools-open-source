use crate::{platform::shell, search::everything, platform};
use base64::{engine::general_purpose::STANDARD, Engine};
use serde::{Deserialize, Serialize};
use std::{fs::File, io::Read, path::Path, sync::Mutex};
use tauri::{AppHandle, Manager, WebviewWindowBuilder};

const LABEL: &str = "local-search";
const MAX_TEXT_BYTES: u64 = 128 * 1024;
const MAX_IMAGE_BYTES: u64 = 8 * 1024 * 1024;
static OPEN_WINDOW: Mutex<()> = Mutex::new(());

#[tauri::command]
pub(crate) async fn open_local_search(app: AppHandle) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || {
        let _guard = OPEN_WINDOW.lock().unwrap();
        if let Some(window) = app.get_webview_window(LABEL) {
            return window
                .unminimize()
                .and_then(|_| window.show())
                .and_then(|_| window.set_focus())
                .map_err(|error| error.to_string());
        }
        let configuration = app
            .config()
            .app
            .windows
            .iter()
            .find(|window| window.label == LABEL)
            .ok_or("找不到本地搜索窗口配置")?;
        WebviewWindowBuilder::from_config(&app, configuration)
            .and_then(|builder| builder.build())
            .map(|_| ())
            .map_err(|error| error.to_string())
    })
    .await
    .map_err(|error| error.to_string())?
}

#[tauri::command]
pub(crate) fn local_search_drives() -> Vec<char> {
    everything::drives()
}

#[tauri::command]
pub(crate) async fn local_search_query(
    query: String,
    drive: Option<char>,
    category: everything::Category,
    order: everything::Order,
    page: u32,
) -> Result<everything::FilePage, String> {
    tauri::async_runtime::spawn_blocking(move || everything::search(&query, drive, category, order, page))
        .await
        .map_err(|error| error.to_string())?
}

#[tauri::command]
pub(crate) async fn local_search_index_settings() -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(everything::open_setup)
        .await
        .map_err(|error| error.to_string())?
}

#[tauri::command]
pub(crate) async fn local_search_index_drive(drive: char) -> Result<bool, String> {
    tauri::async_runtime::spawn_blocking(move || everything::index_drive(drive))
        .await
        .map_err(|error| error.to_string())?
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum FileAction {
    Open,
    Locate,
}

fn valid_path(path: &str) -> Result<&Path, String> {
    let target = Path::new(path);
    if !target.is_absolute() || path.contains('\0') {
        return Err("文件路径无效".into());
    }
    Ok(target)
}

#[tauri::command]
pub(crate) async fn local_search_action(path: String, action: FileAction) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || {
        valid_path(&path)?;
        match action {
            FileAction::Open => platform::open(&path),
            FileAction::Locate => shell::show_in_explorer(&path),
        }
    })
    .await
    .map_err(|error| error.to_string())?
}

#[derive(Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub(crate) enum Preview {
    Text { content: String, truncated: bool },
    Image { url: String },
    Unavailable,
}

fn read_preview(path: &str) -> Result<Preview, String> {
    let path = valid_path(path)?;
    let extension = path
        .extension()
        .and_then(|value| value.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    let media_type = match extension.as_str() {
        "png" => Some("image/png"),
        "jpg" | "jpeg" => Some("image/jpeg"),
        "gif" => Some("image/gif"),
        "webp" => Some("image/webp"),
        "bmp" => Some("image/bmp"),
        "txt" | "md" | "log" | "json" | "csv" | "tsv" | "xml" | "ini" | "yaml" | "yml" => None,
        _ => return Ok(Preview::Unavailable),
    };
    if !path.is_file() {
        return Ok(Preview::Unavailable);
    }
    let file = File::open(path).map_err(|error| format!("无法读取预览：{error}"))?;
    let limit = if media_type.is_some() {
        MAX_IMAGE_BYTES
    } else {
        MAX_TEXT_BYTES
    };
    let mut bytes = Vec::new();
    file.take(limit + 1)
        .read_to_end(&mut bytes)
        .map_err(|error| format!("无法读取预览：{error}"))?;
    let truncated = bytes.len() > limit as usize;
    if let Some(media_type) = media_type {
        return Ok(if truncated {
            Preview::Unavailable
        } else {
            Preview::Image {
                url: format!("data:{media_type};base64,{}", STANDARD.encode(bytes)),
            }
        });
    }
    bytes.truncate(limit as usize);
    Ok(Preview::Text {
        content: String::from_utf8_lossy(&bytes).into_owned(),
        truncated,
    })
}

#[tauri::command]
pub(crate) async fn local_search_preview(path: String) -> Result<Preview, String> {
    tauri::async_runtime::spawn_blocking(move || read_preview(&path))
        .await
        .map_err(|error| error.to_string())?
}
