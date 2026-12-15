use super::{Running, RunningPlugin, BRIDGE, HOST};
use crate::platform::screenshot::Bounds;
use serde_json::{json, Value};
use std::sync::{atomic::{AtomicU64, Ordering}, Arc, Mutex};
use tauri::{AppHandle, Manager, PhysicalPosition, PhysicalSize, WebviewUrl, WebviewWindow, WebviewWindowBuilder, WindowEvent};

struct Capture {
    label: String,
    position: PhysicalPosition<i32>,
    size: PhysicalSize<u32>,
    maximized: bool,
    bounds: Option<Bounds>,
    overlay: bool,
    generation: u64,
}

static CAPTURE: Mutex<Option<Capture>> = Mutex::new(None);
static NEXT_ID: AtomicU64 = AtomicU64::new(1);

pub(in crate::plugins) fn is_capturing(label: &str) -> bool {
    CAPTURE.lock().unwrap().as_ref().is_some_and(|state| state.label == label)
}

pub(crate) fn access(app: &AppHandle, label: &str) -> Option<bool> {
    app.state::<Running>().0.lock().unwrap().get(label)
        .filter(|plugin| plugin.screenshot_access && !plugin.background && !plugin.closing)
        .map(|plugin| plugin.sticky)
}

pub(crate) fn begin(app: &AppHandle, label: &str) -> Result<(), String> {
    let window = app.get_webview_window(label).ok_or("截图窗口已关闭")?;
    // Window calls may dispatch to the event loop; never hold CAPTURE while waiting on it.
    let position = window.outer_position().map_err(|error| error.to_string())?;
    let size = window.inner_size().map_err(|error| error.to_string())?;
    let maximized = window.is_maximized().unwrap_or(false);
    let mut state = CAPTURE.lock().unwrap();
    if state.is_some() { return Err("已有截图正在进行，请完成或取消后重试".into()); }
    let generation = NEXT_ID.fetch_add(1, Ordering::Relaxed);
    *state = Some(Capture {
        label: label.into(),
        position,
        size,
        maximized,
        bounds: None,
        overlay: false,
        generation,
    });
    drop(state);
    if let Err(error) = window.hide() {
        let mut state = CAPTURE.lock().unwrap();
        if state.as_ref().is_some_and(|state| state.generation == generation) { state.take(); }
        return Err(error.to_string());
    }
    // If decoding or rendering fails, never leave the editor permanently hidden.
    let handle = app.clone();
    let owner = label.to_owned();
    tauri::async_runtime::spawn_blocking(move || {
        std::thread::sleep(std::time::Duration::from_secs(20));
        let recover = CAPTURE.lock().unwrap().as_ref()
            .is_some_and(|state| state.generation == generation && !state.overlay);
        if recover {
            let _ = restore(&handle, &owner);
            if let Some(window) = handle.get_webview_window(&owner) {
                let _ = window.eval("window.dispatchEvent(new Event('wtools-screenshot-recovered'));");
            }
        }
    });
    Ok(())
}

pub(crate) fn set_bounds(label: &str, bounds: Bounds) -> Result<(), String> {
    let mut state = CAPTURE.lock().unwrap();
    let capture = state.as_mut().filter(|state| state.label == label).ok_or("截图已取消")?;
    capture.bounds = Some(bounds);
    Ok(())
}

pub(crate) fn overlay(app: &AppHandle, label: &str) -> Result<(), String> {
    let bounds = CAPTURE.lock().unwrap().as_ref().filter(|state| state.label == label)
        .and_then(|state| state.bounds).ok_or("没有待框选的截图")?;
    let window = app.get_webview_window(label).ok_or("截图窗口已关闭")?;
    let result = (|| -> tauri::Result<()> {
        window.unmaximize()?;
        window.set_min_size(None::<tauri::PhysicalSize<u32>>)?;
        window.set_decorations(false)?;
        window.set_shadow(false)?;
        window.set_resizable(false)?;
        window.set_always_on_top(true)?;
        window.set_position(PhysicalPosition::new(bounds.x, bounds.y))?;
        window.set_size(PhysicalSize::new(bounds.width, bounds.height))?;
        window.set_position(PhysicalPosition::new(bounds.x, bounds.y))?;
        window.show()?;
        window.set_focus()
    })();
    if let Err(error) = result {
        let _ = restore(app, label);
        return Err(error.to_string());
    }
    if let Some(state) = CAPTURE.lock().unwrap().as_mut().filter(|state| state.label == label) {
        state.overlay = true;
    }
    Ok(())
}

pub(crate) fn restore(app: &AppHandle, label: &str) -> Result<(), String> {
    let state = {
        let mut state = CAPTURE.lock().unwrap();
        if !state.as_ref().is_some_and(|state| state.label == label) { return Ok(()); }
        state.take().unwrap()
    };
    let window = app.get_webview_window(label).ok_or("截图窗口已关闭")?;
    // Attempt every restoration step, even when an individual native call fails.
    let results = [
        window.hide(),
        window.set_always_on_top(false),
        window.set_resizable(true),
        window.set_decorations(true),
        window.set_shadow(true),
        window.set_size(state.size),
        window.set_position(state.position),
        window.set_min_size(Some(tauri::LogicalSize::new(410.0, 300.0))),
    ];
    if state.maximized { let _ = window.maximize(); }
    let shown = window.show().and_then(|_| window.set_focus());
    results.into_iter().chain([shown]).collect::<Result<Vec<_>, _>>()
        .map(|_| ()).map_err(|error| error.to_string())
}

pub(crate) fn open_pin(app: &AppHandle, caller: &str, data: String, width: u32, height: u32) -> Result<Value, String> {
    let label = format!("{caller}-pin-{}", NEXT_ID.fetch_add(1, Ordering::Relaxed));
    let state = app.state::<Running>();
    let package = {
        let mut running = state.0.lock().unwrap();
        if running.keys().filter(|label| label.contains("-pin-")).count() >= 8 {
            return Err("最多同时保留 8 张贴图".into());
        }
        let source = running.get(caller).filter(|plugin| plugin.screenshot_access && !plugin.sticky && !plugin.closing)
            .ok_or("截图编辑器已关闭")?;
        let package = Arc::clone(&source.package);
        let pin = RunningPlugin {
            data_id: source.data_id.clone(), parent: Some(caller.to_owned()),
            permission_name: source.permission_name.clone(), package: Arc::clone(&package),
            process_access: false, memo_access: false, memo_paste_target: None,
            hosts_access: false, todo_access: false, web_launcher_access: false,
            screenshot_access: true, sticky: true, development: source.development,
            background: false, closing: false,
        };
        running.insert(label.clone(), pin);
        package
    };
    let result = (|| -> Result<WebviewWindow, String> {
        let manifest = super::Manifest::parse(&package)?;
        let mut url = tauri::Url::parse("zplug://localhost/").unwrap();
        url.set_path(&manifest.main);
        url.set_fragment(Some("pin"));
        let info = app.package_info();
        let bootstrap = BRIDGE.replacen("__WTOOLS_BOOTSTRAP_JSON__", &json!({
            "appName": info.name, "version": info.version.to_string(), "isDev": false,
            "firstEnter": {"code": "pin", "type": "img", "payload": data},
        }).to_string(), 1);
        let monitor = app.get_webview_window(caller).and_then(|window| window.current_monitor().ok().flatten());
        let max_width = monitor.as_ref().map_or(800.0, |m| m.work_area().size.width as f64 / m.scale_factor() * 0.7);
        let max_height = monitor.as_ref().map_or(600.0, |m| m.work_area().size.height as f64 / m.scale_factor() * 0.7);
        let scale = (max_width / width as f64).min(max_height / height as f64).min(1.0);
        let directory = crate::platform::config_dir().map_err(|error| error.to_string())?.join("plugin-webviews")
            .join(caller.strip_prefix("plugin-").ok_or("无效的窗口标识")?);
        WebviewWindowBuilder::new(app, &label, WebviewUrl::CustomProtocol(url))
            .title("截图贴图 · 双击关闭")
            .inner_size((width as f64 * scale).max(120.0), (height as f64 * scale).max(80.0))
            .min_inner_size(120.0, 80.0).decorations(false).shadow(true)
            .always_on_top(true).skip_taskbar(true).visible(false).focused(false)
            .data_directory(directory).additional_browser_args(super::cache::BROWSER_ARGS)
            .initialization_script(bootstrap)
            .on_navigation(|url| {
                matches!((url.scheme(), url.host_str()), ("zplug", Some("localhost")) | ("http", Some(HOST)))
                    && url.port().is_none()
            })
            .on_new_window(|_, _| tauri::webview::NewWindowResponse::Deny)
            .build().map_err(|error| error.to_string())
    })();
    match result {
        Ok(window) => {
            let handle = app.clone();
            let destroyed = label.clone();
            window.on_window_event(move |event| {
                if matches!(event, WindowEvent::Destroyed) {
                    handle.state::<Running>().0.lock().unwrap().remove(&destroyed);
                }
            });
            if access(app, caller) != Some(false) {
                let _ = window.destroy();
                return Err("截图插件已关闭".into());
            }
            Ok(json!({"ok": true}))
        }
        Err(error) => {
            state.0.lock().unwrap().remove(&label);
            Err(error)
        }
    }
}

pub(crate) fn cleanup(app: &AppHandle, label: &str) {
    {
        let mut capture = CAPTURE.lock().unwrap();
        if capture.as_ref().is_some_and(|state| state.label == label) { capture.take(); }
    }
    let prefix = format!("{label}-pin-");
    for candidate in app.state::<Running>().labels().into_iter().filter(|value| value.starts_with(&prefix)) {
        if let Some(window) = app.get_webview_window(&candidate) { let _ = window.destroy(); }
    }
}

pub(super) fn cancel_on_blur(app: &AppHandle, label: &str) {
    let active = CAPTURE.lock().unwrap().as_ref()
        .is_some_and(|state| state.label == label && state.overlay);
    if !active { return; }
    let app = app.clone();
    let label = label.to_owned();
    tauri::async_runtime::spawn_blocking(move || {
        let _ = restore(&app, &label);
        if let Some(window) = app.get_webview_window(&label) {
            let _ = window.eval("window.dispatchEvent(new Event('wtools-screenshot-cancelled'));");
        }
    });
}
