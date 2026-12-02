use super::{api_error::ApiError, runtime};
use crate::launcher::catalog::Payload;
use serde_json::{json, Value};
use tauri::{AppHandle, Manager};

pub(super) const ROUTE: &str = "/_wtools/paste";

pub(super) fn perform(app: &AppHandle, label: &str, body: &[u8]) -> Result<Value, ApiError> {
    if !runtime::interactive(app, label) { return Err(ApiError::denied("请先激活插件窗口再向原窗口粘贴")); }
    if body.len() > 24 * 1024 * 1024 * 4 / 3 + 1024 { return Err(ApiError::limit("粘贴请求过大")); }
    let request: Value = serde_json::from_slice(body).map_err(|_| "无效的粘贴请求")?;
    if request["type"] == "typeString" {
        let token = request["token"].as_str().ok_or("缺少页面标识")?;
        let text = request["data"].as_str().filter(|text| !text.is_empty() && !text.contains('\0') && text.encode_utf16().count() <= 16_384)
            .ok_or("模拟输入须为 1–16384 个 UTF-16 代码单元且不能包含 NUL")?;
        let target = runtime::paste_target(app, label).ok_or("没有可输入的原窗口，请先从目标应用呼出 WTools")?;
        let window = app.get_webview_window(label).ok_or_else(ApiError::closed)?;
        let source = window.hwnd().map_err(ApiError::operation)?.0 as usize;
        target.type_from(source, text, || runtime::is_running(app, label) && runtime::events::page_current(label, token)
            && super::permissions::allows(app, label, "shell") && super::permissions::allows(app, label, "clipboard"))
            .map_err(ApiError::operation)?;
        window.hide().map_err(ApiError::operation)?;
        runtime::events::lifecycle(app, label, "hide");
        return Ok(json!(true));
    }
    let payload = match request["type"].as_str() {
        Some("text") => {
            let text = request["data"].as_str().ok_or("缺少粘贴文本")?;
            if text.is_empty() || text.len() > 2 * 1024 * 1024 { return Err(ApiError::limit("粘贴文本须为 1 字节至 2 MiB")); }
            Payload::Text(text.to_owned().into())
        }
        Some("image") => Payload::Image(std::sync::Arc::new(super::image_clipboard::decode(request["data"].as_str().ok_or("缺少 PNG 图片")?)?)),
        Some("files") => Payload::Files(super::file_clipboard::paths(app, label, &request["data"])?.into()),
        _ => return Err("不支持的粘贴类型".into()),
    };
    let target = runtime::paste_target(app,label).ok_or("没有可粘贴的原窗口，请先从目标应用呼出 WTools")?;
    let window = app.get_webview_window(label).ok_or_else(ApiError::closed)?;
    let source = window.hwnd().map_err(ApiError::operation)?.0 as usize;
    target.paste_from(source, || payload.write()).map_err(ApiError::operation)?;
    window.hide().map_err(ApiError::operation)?;
    runtime::events::lifecycle(app, label, "hide");
    Ok(json!(true))
}
