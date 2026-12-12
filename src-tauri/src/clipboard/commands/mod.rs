use crate::{
    launcher::catalog::{Action, Payload},
    clipboard::history, platform, app::session::Session,
};
use base64::{engine::general_purpose::STANDARD, Engine};
use serde::{Deserialize, Serialize};
use std::sync::Mutex;
use tauri::{AppHandle, Emitter, Manager, State};

mod transfer;
pub(crate) use transfer::clean_drag_images;

const MAX_THUMBNAIL_SIDE: usize = 96;

#[derive(Clone, Serialize)]
pub(crate) struct ClipboardTag {
    kind: &'static str,
    label: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    files: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    preview: Option<String>,
}

impl ClipboardTag {
    pub(crate) fn from_payload(payload: &Payload) -> Self {
        let files = match payload {
            Payload::Files(paths) => Some(
                paths
                    .iter()
                    .map(|path| {
                        path.file_name()
                            .unwrap_or(path.as_os_str())
                            .to_string_lossy()
                            .into_owned()
                    })
                    .collect(),
            ),
            _ => None,
        };
        let preview = match payload {
            Payload::Image(image) => thumbnail(image, MAX_THUMBNAIL_SIDE),
            _ => None,
        };
        Self {
            kind: payload.kind(),
            label: payload.label(),
            files,
            preview,
        }
    }
}

#[derive(Default)]
pub(crate) struct ClipboardContext {
    input: Option<(Payload, ClipboardTag)>,
}

impl ClipboardContext {
    pub(crate) fn set(&mut self, payload: Payload) {
        let tag = ClipboardTag::from_payload(&payload);
        self.input = Some((payload, tag));
    }

    pub(crate) fn clear(&mut self) {
        self.input = None;
    }

    pub(crate) fn payload(&self) -> Option<&Payload> {
        self.input.as_ref().map(|(payload, _)| payload)
    }

    pub(crate) fn tag(&self) -> Option<&ClipboardTag> {
        self.input.as_ref().map(|(_, tag)| tag)
    }
}

pub(crate) fn thumbnail(image: &arboard::ImageData<'_>, max_side: usize) -> Option<String> {
    let scale = image
        .width
        .max(image.height)
        .div_ceil(max_side)
        .max(1);
    let width = image.width.div_ceil(scale);
    let height = image.height.div_ceil(scale);
    let mut pixels = Vec::with_capacity(width * height * 4);
    for y in 0..height {
        for x in 0..width {
            let offset = (y * scale * image.width + x * scale) * 4;
            pixels.extend_from_slice(image.bytes.get(offset..offset + 4)?);
        }
    }
    let bytes = encode_rgba_png(width as u32, height as u32, &pixels).ok()?;
    Some(format!("data:image/png;base64,{}", STANDARD.encode(bytes)))
}

pub(crate) fn encode_rgba_png(
    width: u32,
    height: u32,
    pixels: &[u8],
) -> Result<Vec<u8>, png::EncodingError> {
    let mut bytes = Vec::new();
    let mut encoder = png::Encoder::new(&mut bytes, width, height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header()?;
    writer.write_image_data(pixels)?;
    writer.finish()?;
    Ok(bytes)
}

#[tauri::command]
pub(crate) async fn paste(app: AppHandle) -> Result<(), String> {
    let handle = app.clone();
    let payload = tauri::async_runtime::spawn_blocking(move || -> Result<Payload, String> {
        let excluded = history::excluded();
        let payload = Payload::read()?;
        if !excluded && !history::excluded() {
            let history = handle.state::<history::History>();
            history.capture(&handle, payload.clone());
        }
        Ok(payload)
    })
    .await
    .map_err(|e| e.to_string())??;
    let state = app.state::<Mutex<Session>>();
    let mut s = state.lock().unwrap();
    s.clipboard.set(payload);
    Ok(())
}

#[tauri::command]
pub(crate) fn clear_context(state: State<'_, Mutex<Session>>) {
    let mut s = state.lock().unwrap();
    s.clipboard.clear();
}

#[tauri::command]
pub(crate) async fn clear_history(
    app: AppHandle,
    window: tauri::WebviewWindow,
    filter: Option<history::Filter>,
) -> Result<bool, String> {
    let filter = filter.unwrap_or_default();
    let owner = window.hwnd().map_err(|error| error.to_string())?.0 as usize;
    let handle = app.clone();
    let cleared = tauri::async_runtime::spawn_blocking(move || {
        if !platform::confirm_system_action(owner, "清空剪贴板历史", filter.clear_prompt()) {
            return Ok::<_, String>(false);
        }
        handle.state::<history::History>().clear(filter)?;
        Ok(true)
    })
    .await
    .map_err(|error| error.to_string())??;
    if !cleared {
        return Ok(false);
    }
    let state = app.state::<Mutex<Session>>();
    let mut s = state.lock().unwrap();
    s.clipboard.clear();
    drop(s);
    let history = app.state::<history::History>();
    if let Err(error) = history.cleanup_status() {
        let _ = app.emit("clipboard-history-changed", ());
        return Err(error);
    }
    Ok(true)
}

#[tauri::command]
pub(crate) async fn clipboard_retention(app: AppHandle, days: Option<u32>) -> Result<u32, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let history = app.state::<history::History>();
        history.writable()?;
        if let Some(days) = days {
            history.set_retention_days(days)?;
            let _ = app.emit("clipboard-history-changed", ());
        }
        Ok(history.retention_days())
    })
    .await
    .map_err(|error| error.to_string())?
}

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum ClipboardOperation {
    Copy,
    Paste,
    Remove,
    Favorite,
    Unfavorite,
    Drag,
}

#[tauri::command]
pub(crate) async fn clipboard_item(
    app: AppHandle,
    window: tauri::WebviewWindow,
    revision: u32,
    indices: Vec<usize>,
    operation: ClipboardOperation,
) -> Result<(), String> {
    if indices.is_empty() || indices.len() > history::MAX_RECORDS {
        return Err("请选择有效的剪贴板记录".into());
    }
    let (records, paste_target) = {
        let state = app.state::<Mutex<Session>>();
        let state = state.lock().unwrap();
        let mut indices = indices;
        indices.sort_unstable();
        indices.dedup();
        let records = indices.into_iter().map(|index| {
            match &state.search.row(revision, index)?.action {
                Action::History(record) => Ok(record.clone()),
                _ => Err("找不到剪贴板记录".to_owned()),
            }
        }).collect::<Result<Vec<_>, String>>()?;
        (records, state.window.paste_target())
    };
    tauri::async_runtime::spawn_blocking(move || {
        let history = app.state::<history::History>();
        if records.iter().any(|record| !history.contains(&record.id)) {
            return Err("这条剪贴板记录已更新或清理，请重新选择".into());
        }
        match operation {
            ClipboardOperation::Remove | ClipboardOperation::Favorite | ClipboardOperation::Unfavorite => {
                let ids: Vec<_> = records.into_iter().map(|record| record.id).collect();
                match operation {
                    ClipboardOperation::Remove => history.remove(&ids)?,
                    _ => history.set_favorite(&ids, matches!(operation, ClipboardOperation::Favorite))?,
                }
                let _ = app.emit("clipboard-history-changed", ());
                history.cleanup_status()
            }
            ClipboardOperation::Copy => transfer::Transfer::from_records(records)?.write(),
            ClipboardOperation::Paste => {
                let target = paste_target.ok_or("没有可粘贴的原窗口，请使用「复制回剪贴板」")?;
                let launcher = window.hwnd().map_err(|error| error.to_string())?.0 as usize;
                let data = transfer::Transfer::from_records(records)?;
                target.paste_from(launcher, || data.write())?;
                let _ = window.hide();
                Ok(())
            }
            ClipboardOperation::Drag => {
                let data = transfer::Transfer::from_records(records)?.prepare_drag()?;
                let launcher = window.hwnd().map_err(|error| error.to_string())?.0 as usize;
                let (done, result) = std::sync::mpsc::sync_channel(1);
                window.run_on_main_thread(move || { let _ = done.send(data.start(launcher)); })
                    .map_err(|error| error.to_string())?;
                result.recv().map_err(|error| error.to_string())?
            }
        }
    })
    .await
    .map_err(|error| error.to_string())?
}
