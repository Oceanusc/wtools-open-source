use super::{api_error::ApiError, files, permissions, runtime};
use crate::launcher::catalog::Payload;
use serde_json::{json, Value};
use std::path::PathBuf;
use tauri::AppHandle;

pub(super) const ROUTE: &str = "/_wtools/file-clipboard";

pub(super) fn paths(app: &AppHandle, label: &str, value: &Value) -> Result<Vec<PathBuf>, ApiError> {
    let id = runtime::data_id(app, label).ok_or_else(ApiError::closed)?;
    if !permissions::allows(app, label, "filesystem") { return Err(ApiError::denied("插件未获文件权限")); }
    let values = value.as_array().filter(|paths| !paths.is_empty() && paths.len() <= 256)
        .ok_or("请选择 1–256 个已授权的文件或目录")?;
    values.iter().map(|path| {
        let path = files::resolve(&id, path.as_str().ok_or("文件路径须为字符串")?, false)?;
        if !path.exists() { return Err(ApiError::new("ERR_NOT_FOUND", "文件或目录不存在")); }
        Ok(path)
    }).collect()
}

pub(super) fn perform(app: &AppHandle, label: &str, body: &[u8]) -> Result<Value, ApiError> {
    if !runtime::interactive(app, label) { return Err(ApiError::denied("请先激活插件窗口再操作文件剪贴板")); }
    if body.len() > 128 * 1024 { return Err(ApiError::limit("文件剪贴板请求超过 128 KiB")); }
    let request: Value = serde_json::from_slice(body).map_err(|_| "无效的文件剪贴板请求")?;
    match request["op"].as_str() {
        Some("write") => {
            let paths = paths(app, label, &request["paths"])?;
            Payload::Files(paths.into()).write().map_err(ApiError::operation)?;
            Ok(json!(true))
        }
        Some("read" | "readForRename") => {
            let mut clipboard = arboard::Clipboard::new().map_err(ApiError::operation)?;
            let paths = match clipboard.get().file_list() {
                Ok(paths) => paths,
                Err(arboard::Error::ContentNotAvailable) => return Ok(json!([])),
                Err(error) => return Err(ApiError::operation(error)),
            };
            if paths.len() > 256 { return Err(ApiError::limit("剪贴板文件超过 256 项")); }
            if request["op"] == "readForRename" {
                super::batch_rename::authorize(&runtime::data_id(app, label).ok_or_else(ApiError::closed)?,
                    paths.iter().map(PathBuf::as_path));
                return Ok(json!(paths));
            }
            paths.iter().map(|path| {
                files::checked_path(path)?;
                let metadata = std::fs::metadata(path).map_err(ApiError::io)?;
                Ok(json!({"path": path.to_string_lossy(), "name": path.file_name().unwrap_or_default().to_string_lossy(),
                    "isFile": metadata.is_file(), "isDirectory": metadata.is_dir()}))
            }).collect::<Result<Vec<_>, ApiError>>().map(|paths| json!(paths))
        }
        _ => Err("无效的文件剪贴板操作".into()),
    }
}
