use super::{api_error::ApiError, permissions, runtime};
use serde::Deserialize;
use serde_json::{json, Value};
use tauri::{AppHandle, Manager};
use tauri_plugin_dialog::{DialogExt, MessageDialogButtons};

pub(super) const ROUTE: &str = "/_wtools/database-sync";

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct Resolution { revision: String, use_remote: bool }

pub(super) fn perform(app: &AppHandle, label: &str, body: &[u8]) -> Result<Value, ApiError> {
    if !runtime::interactive(app, label) { return Err(ApiError::denied("请先激活插件窗口再同步数据")); }
    if body.len() > 2048 { return Err(ApiError::limit("同步请求超过 2 KiB")); }
    let request: Value = serde_json::from_slice(body).map_err(|_| "无效的同步请求")?;
    let token = request["token"].as_str().ok_or("缺少页面标识")?;
    let resolution = request.get("resolution").filter(|value| !value.is_null()).map(|value| {
        serde_json::from_value::<Resolution>(value.clone()).map_err(|_| "无效的冲突处理参数")
    }).transpose()?;
    let id = runtime::data_id(app, label).ok_or_else(ApiError::closed)?;
    let window = app.get_webview_window(label).ok_or_else(ApiError::closed)?;
    let name = runtime::permission_name(app, label).ok_or_else(ApiError::closed)?;
    let question = format!("允许插件「{name}」将它的全部文档和设置与当前登录的私有同步服务器同步？\n附件和本地文件不包含在内。冲突选择会覆盖整份本地或云端数据库。");
    if !app.dialog().message(question).title("同步插件数据").parent(&window)
        .buttons(MessageDialogButtons::OkCancelCustom("允许同步".into(), "取消".into())).blocking_show() {
        return Ok(json!({"status":"cancelled"}));
    }
    let permitted = || runtime::is_running(app, label) && runtime::events::page_current(label, token)
        && permissions::allows(app, label, "network") && permissions::allows(app, label, "filesystem");
    crate::sync::plugin_database::run(app, &id, resolution.map(|choice| (choice.revision, choice.use_remote)), permitted)
        .map_err(ApiError::operation)
}
