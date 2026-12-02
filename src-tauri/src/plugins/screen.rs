use super::{api_error::ApiError, permissions, runtime};
use crate::platform::{screen_picker::{self, Selection}, screenshot::{self, Bounds}};
use base64::{engine::general_purpose::STANDARD, Engine};
use serde::Serialize;
use serde_json::{json, Value};
use std::{sync::Mutex, time::Duration};
use tauri::{AppHandle, Manager};
use windows_sys::Win32::{Foundation::POINT, UI::WindowsAndMessaging::GetCursorPos};

pub(super) const ROUTE: &str = "/_wtools/screen";
static CAPTURE: Mutex<()> = Mutex::new(());

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Display {
    id: String,
    name: String,
    bounds: Bounds,
    work_area: Bounds,
    scale_factor: f64,
    is_primary: bool,
}

struct Restore<'a> { app: &'a AppHandle, label: &'a str, focus: bool }
impl Drop for Restore<'_> {
    fn drop(&mut self) {
        if runtime::is_running(self.app, self.label) {
            if let Some(window) = self.app.get_webview_window(self.label) {
                let _ = window.show();
                if self.focus { let _ = window.set_focus(); }
                runtime::events::lifecycle(self.app, self.label, "show");
            }
        }
    }
}

fn displays(app: &AppHandle, label: &str) -> Result<Vec<Display>, ApiError> {
    let window = app.get_webview_window(label).ok_or_else(ApiError::closed)?;
    let primary = window.primary_monitor().map_err(ApiError::operation)?;
    window.available_monitors().map_err(ApiError::operation)?.into_iter().enumerate().map(|(index, monitor)| {
        let position = monitor.position();
        let size = monitor.size();
        let area = monitor.work_area();
        Ok(Display { id: index.to_string(), name: monitor.name().cloned().unwrap_or_else(|| format!("显示器 {}", index + 1)),
            bounds: Bounds { x: position.x, y: position.y, width: size.width, height: size.height },
            work_area: Bounds { x: area.position.x, y: area.position.y, width: area.size.width, height: area.size.height },
            scale_factor: monitor.scale_factor(), is_primary: primary.as_ref().is_some_and(|primary| primary.position() == position) })
    }).collect()
}

fn encoded(image: &screenshot::DesktopImage, bounds: Bounds) -> Result<Value, ApiError> {
    let png = image.crop(bounds).map_err(ApiError::operation)?;
    if png.len() > 24 * 1024 * 1024 { return Err(ApiError::limit("截图 PNG 超过 24 MiB")); }
    Ok(json!({"bounds": bounds, "data": format!("data:image/png;base64,{}", STANDARD.encode(png))}))
}

pub(super) fn perform(app: &AppHandle, label: &str, body: &[u8]) -> Result<Value, ApiError> {
    if runtime::data_id(app, label).is_none() { return Err(ApiError::closed()); }
    if body.len() > 8192 { return Err(ApiError::limit("屏幕请求超过 8 KiB")); }
    let request: Value = serde_json::from_slice(body).map_err(|_| "无效的屏幕请求")?;
    let op = request["op"].as_str().ok_or("缺少屏幕操作")?;
    match op {
        "displays" => return Ok(json!(displays(app, label)?)),
        "cursor" => {
            let mut point = POINT { x: 0, y: 0 };
            if unsafe { GetCursorPos(&mut point) } == 0 { return Err(ApiError::operation("无法获取鼠标位置")); }
            return Ok(json!({"x": point.x, "y": point.y}));
        }
        "capture" | "region" | "color" => {}
        _ => return Err("不支持的屏幕操作".into()),
    }
    if !runtime::interactive(app, label) { return Err(ApiError::denied("请先激活插件窗口再截图或取色")); }
    if runtime::screenshot::is_capturing(label) { return Err(ApiError::operation("请先完成当前截图")); }
    let token = request["token"].as_str().ok_or("缺少页面标识")?;
    let permitted = || runtime::is_running(app, label) && runtime::events::page_current(label, token)
        && permissions::allows(app, label, "shell");
    if !permitted() { return Err(ApiError::denied("页面或屏幕权限已变化")); }
    let _capture = CAPTURE.try_lock().map_err(|_| ApiError::new("ERR_BUSY", "已有屏幕操作正在进行"))?;
    let delay = request.get("delay").map(|value| value.as_u64().ok_or("delay 须为整数毫秒")).transpose()?.unwrap_or(0);
    if delay > 5000 { return Err("截图延时最多 5000 毫秒".into()); }
    let all = displays(app, label)?;
    let requested = request.get("displayId").map(|value| {
        let id = value.as_str().ok_or("displayId 须为字符串")?;
        all.iter().find(|display| display.id == id).ok_or("显示器不存在")
    }).transpose()?;
    let window = app.get_webview_window(label).ok_or_else(ApiError::closed)?;
    let mut restore = Restore { app, label, focus: false };
    window.hide().map_err(ApiError::operation)?;
    std::thread::sleep(Duration::from_millis(delay.max(180)));
    if !permitted() { return Err(ApiError::denied("页面或屏幕权限已变化")); }
    let image = screenshot::capture_pixels().map_err(ApiError::operation)?;
    let value = if op == "capture" {
        let selected: Vec<_> = all.iter().filter(|display| requested.is_none_or(|requested| requested.id == display.id)).collect();
        let mut result = Vec::with_capacity(selected.len());
        for display in selected {
            let mut value = encoded(&image, display.bounds)?;
            value["id"] = json!(display.id);
            value["scaleFactor"] = json!(display.scale_factor);
            result.push(value);
        }
        json!(result)
    } else {
        let picked = screen_picker::pick(&image, op == "color", &permitted).map_err(ApiError::operation)?;
        restore.focus = picked.restore_focus;
        match picked.selection {
            Some(Selection::Region(bounds)) => encoded(&image, bounds)?,
            Some(Selection::Color { x, y, rgb }) => json!({"hex": format!("#{:02X}{:02X}{:02X}", rgb[0], rgb[1], rgb[2]),
                "rgb": {"r": rgb[0], "g": rgb[1], "b": rgb[2]}, "position": {"x": x, "y": y}}),
            None => Value::Null,
        }
    };
    if !permitted() { return Err(ApiError::denied("页面或屏幕权限已变化，已丢弃结果")); }
    Ok(value)
}
