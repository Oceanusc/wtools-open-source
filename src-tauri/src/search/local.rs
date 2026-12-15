use crate::{platform::shell, search::everything, platform};
use base64::{engine::general_purpose::STANDARD, Engine};
use serde::{Deserialize, Serialize};
use std::{
    fs::File, io::Read, os::windows::io::AsRawHandle, path::Path,
    sync::{atomic::{AtomicBool, AtomicUsize, Ordering}, Arc, mpsc, Mutex},
    time::Duration,
};
use tauri::{AppHandle, Manager, WebviewWindowBuilder};

pub(crate) const LABEL: &str = "local-search";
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
        let builder = WebviewWindowBuilder::from_config(&app, configuration).map_err(|error| error.to_string())?;
        everything::window_opening();
        builder.build()
            .inspect_err(|_| everything::window_closed())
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
    index_only: Option<bool>,
) -> Result<everything::FilePage, String> {
    tauri::async_runtime::spawn_blocking(move || {
        everything::search(&query, drive, category, order, page, index_only.unwrap_or(false))
    })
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

fn read_preview(path: &str, cancelled: &AtomicBool) -> Result<Preview, String> {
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
    check_preview_cancelled(cancelled)?;
    let file = File::open(path).map_err(|error| format!("无法读取预览：{error}"))?;
    let limit = if media_type.is_some() {
        MAX_IMAGE_BYTES
    } else {
        MAX_TEXT_BYTES
    };
    let mut bytes = Vec::new();
    let mut reader = file.take(limit + 1);
    let mut chunk = [0; 32 * 1024];
    loop {
        check_preview_cancelled(cancelled)?;
        match reader.read(&mut chunk) {
            Ok(0) => break,
            Ok(n) => bytes.extend_from_slice(&chunk[..n]),
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(format!("无法读取预览：{error}")),
        }
    }
    check_preview_cancelled(cancelled)?;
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

// Use dedicated threads so cancellation never targets a reused runtime worker.
// Keep a hard bound even for drivers that ignore cancellation.
struct PreviewSlot;
static READERS: AtomicUsize = AtomicUsize::new(0);

impl Drop for PreviewSlot {
    fn drop(&mut self) {
        READERS.fetch_sub(1, Ordering::Relaxed);
    }
}

fn check_preview_cancelled(cancelled: &AtomicBool) -> Result<(), String> {
    if cancelled.load(Ordering::Relaxed) { return Err("文件预览已取消".into()); }
    Ok(())
}

fn timed_preview(
    timeout: Duration,
    read: impl FnOnce(&AtomicBool) -> Result<Preview, String> + Send + 'static,
) -> Result<Preview, String> {
    READERS.fetch_update(Ordering::Relaxed, Ordering::Relaxed, |n| (n < 4).then_some(n + 1))
        .map_err(|_| "文件预览繁忙，请稍后重试。")?;
    let slot = PreviewSlot;
    let (tx, rx) = mpsc::sync_channel(1);
    let cancelled = Arc::new(AtomicBool::new(false));
    let signal = Arc::clone(&cancelled);
    let worker = std::thread::Builder::new().name("file-preview".into()).spawn(move || {
        let _slot = slot;
        let _ = tx.send(check_preview_cancelled(&signal).and_then(|_| read(&signal)));
    }).map_err(|error| error.to_string())?;
    match rx.recv_timeout(timeout) {
        Ok(result) => result,
        Err(mpsc::RecvTimeoutError::Disconnected) => Err("文件预览任务已中断".into()),
        Err(mpsc::RecvTimeoutError::Timeout) => {
            cancelled.store(true, Ordering::Relaxed);
            // The join handle owns a valid thread handle until dropped.
            if unsafe { windows_sys::Win32::System::IO::CancelSynchronousIo(worker.as_raw_handle()) } == 0 {
                let error = std::io::Error::last_os_error();
                // ERROR_NOT_FOUND means that no synchronous operation was pending.
                if error.raw_os_error() != Some(1168) { eprintln!("取消文件预览失败：{error}"); }
            }
            Err("文件预览超时，请稍后重试。".into())
        }
    }
}

#[test]
fn preview_timeout_allows_followup_reads() {
    let (release, wait) = mpsc::channel::<()>();
    let (observed, signal) = mpsc::channel();
    let result = timed_preview(Duration::from_millis(100), move |cancelled| {
        let _ = wait.recv();
        let _ = observed.send(check_preview_cancelled(cancelled).is_err());
        Ok(Preview::Unavailable)
    });
    assert!(matches!(result, Err(message) if message.contains("超时")));
    let result = timed_preview(Duration::from_secs(2), |_| Ok(Preview::Unavailable));
    drop(release);
    assert_eq!(signal.recv_timeout(Duration::from_secs(2)), Ok(true));
    assert!(matches!(result, Ok(Preview::Unavailable)));
}

#[tauri::command]
pub(crate) async fn local_search_preview(path: String) -> Result<Preview, String> {
    tauri::async_runtime::spawn_blocking(move || {
        timed_preview(Duration::from_secs(7), move |cancelled| read_preview(&path, cancelled))
    })
        .await
        .map_err(|error| error.to_string())?
}
