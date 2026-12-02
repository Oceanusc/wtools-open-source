use super::{api_error::ApiError, runtime, Invocation, Registry};
use serde_json::{json, Value};
use std::sync::Mutex;
use tauri::{AppHandle, Manager};

pub(super) const ROUTE: &str = "/_wtools/redirect";

pub(super) fn perform(app: &AppHandle, label: &str, body: &[u8]) -> Result<Value, ApiError> {
    if !runtime::interactive(app, label) { return Err(ApiError::denied("请先激活插件窗口再跳转")); }
    if body.len() > 2048 { return Err(ApiError::limit("跳转请求超过 2 KiB")); }
    let request: Value = serde_json::from_slice(body).map_err(|_| "无效的跳转请求")?;
    let name = request["plugin"].as_str().ok_or("缺少目标插件 name")?;
    let code = request["code"].as_str().ok_or("缺少目标功能 code")?;
    let invocation = {
        let state = app.state::<Mutex<Registry>>();
        let registry = state.lock().unwrap();
        let plugin = registry.installed.iter().find(|plugin| plugin.available() && plugin.manifest.name == name)
            .ok_or_else(|| ApiError::new("ERR_NOT_FOUND", "目标插件未安装或已停用"))?;
        let enter = plugin.manifest.feature_enter(code).ok_or_else(|| ApiError::new("ERR_NOT_FOUND", "目标功能不存在"))?;
        Invocation { id: plugin.id.clone(), enter, shortcut_key: None }
    };
    // The custom-protocol worker is separate from the async runtime; launch still owns its blocking I/O.
    tauri::async_runtime::block_on(super::commands::launch(app.clone(), invocation)).map_err(ApiError::operation)?;
    Ok(json!(true))
}
