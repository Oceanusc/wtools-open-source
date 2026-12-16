use crate::plugins::api_error::ApiError;
use super::{Running, RunningPlugin, BRIDGE, HOST};
use crate::plugins::{archive::safe_path, permissions};
use serde::Deserialize;
use serde_json::{json, Value};
use std::sync::{atomic::{AtomicU64, Ordering}, Arc};
use tauri::{AppHandle, Manager, WebviewUrl, WebviewWindow, WebviewWindowBuilder, WindowEvent};

pub(in crate::plugins) const ROUTE: &str = "/_wtools/window";
static NEXT: AtomicU64 = AtomicU64::new(1);

#[derive(Deserialize)]
#[serde(default, deny_unknown_fields, rename_all = "camelCase")]
struct Options {
    title: String,
    width: u32,
    height: u32,
    min_width: u32,
    min_height: u32,
    resizable: bool,
    decorations: bool,
    transparent: bool,
    always_on_top: bool,
}

impl Default for Options {
    fn default() -> Self {
        Self { title: "WTools 插件".into(), width: 640, height: 480, min_width: 160, min_height: 120,
            resizable: true, decorations: true, transparent: false, always_on_top: false }
    }
}

fn create(app: &AppHandle, caller: &str, request: &Value) -> Result<Value, ApiError> {
    if !super::interactive(app, caller) { return Err(ApiError::denied("请先激活插件窗口再创建子窗口")); }
    let options: Options = serde_json::from_value(request["options"].clone()).map_err(|_| "无效的子窗口选项")?;
    if !(160..=4096).contains(&options.width) || !(120..=2160).contains(&options.height)
        || !(160..=options.width).contains(&options.min_width) || !(120..=options.height).contains(&options.min_height)
        || options.title.len() > 512 { return Err("子窗口尺寸或标题无效".into()); }
    let input = request["url"].as_str().ok_or("缺少包内页面地址")?;
    if input.len() > 4096 || input.contains(':') || input.starts_with('/') || input.contains('\\') { return Err("子窗口只能加载插件包内 HTML".into()); }
    let (page_query, fragment) = input.split_once('#').map_or((input, None), |(path, fragment)| (path, Some(fragment)));
    let (page, query) = page_query.split_once('?').map_or((page_query, None), |(path, query)| (path, Some(query)));
    let path = safe_path(page).ok_or("无效的包内页面路径")?;
    if !path.to_ascii_lowercase().ends_with(".html") { return Err("子窗口入口必须是 HTML".into()); }
    let label = format!("{caller}-child-{}", NEXT.fetch_add(1, Ordering::Relaxed));
    let state = app.state::<Running>();
    let (package, id, development) = {
        let mut running = state.0.lock().unwrap();
        if running.values().filter(|p| p.parent.as_deref() == Some(caller) && !p.sticky).count() >= 4
            || running.values().filter(|p| p.parent.is_some() && !p.sticky).count() >= 20 {
            return Err(ApiError::limit("每个插件最多创建 4 个子窗口，宿主合计最多 20 个"));
        }
        let source = running.get(caller).filter(|p| !p.closing && !p.background && !p.sticky && p.parent.is_none())
            .ok_or("只有插件主窗口可以创建子窗口")?;
        if source.package.get(&path).is_none() { return Err("找不到包内子窗口页面".into()); }
        let package = Arc::clone(&source.package);
        let id = source.data_id.clone();
        let development = source.development;
        let child = RunningPlugin {
            data_id: id.clone(), parent: Some(caller.to_owned()), permission_name: source.permission_name.clone(),
            package: Arc::clone(&package), process_access: false, memo_access: false, memo_paste_target: None,
            hosts_access: false, todo_access: false, web_launcher_access: false, screenshot_access: false,
            sticky: false, development, background: false, closing: false,
        };
        running.insert(label.clone(), child);
        (package, id, development)
    };
    super::events::register(&label);
    let result = (|| -> Result<WebviewWindow, ApiError> {
        let mut url = tauri::Url::parse("zplug://localhost/").unwrap();
        url.set_path(&path);
        url.set_query(query);
        url.set_fragment(fragment);
        let info = app.package_info();
        let bootstrap = BRIDGE.replacen("__WTOOLS_BOOTSTRAP_JSON__", &json!({
            "appName": info.name, "version": info.version.to_string(), "isDev": development,
            "windowType": "child", "firstEnter": null, "managedEvents": true,
            "features": super::events::FEATURES,
        }).to_string(), 1);
        let directory = crate::platform::config_dir().map_err(ApiError::operation)?.join("plugin-webviews").join(id);
        std::fs::create_dir_all(&directory).map_err(ApiError::operation)?;
        let handle = app.clone();
        let external_label = label.clone();
        let manifest = super::Manifest::parse(&package)?;
        let preload = package.get(&manifest.preload).and_then(|script| std::str::from_utf8(script).ok()).unwrap_or("");
        let mut builder = WebviewWindowBuilder::new(app, &label, WebviewUrl::CustomProtocol(url))
            .title(options.title).inner_size(options.width as f64, options.height as f64)
            .min_inner_size(options.min_width as f64, options.min_height as f64)
            .resizable(options.resizable).decorations(options.decorations).transparent(options.transparent)
            .always_on_top(options.always_on_top).center().visible(false).focused(false)
            .data_directory(directory).additional_browser_args(super::cache::BROWSER_ARGS)
            .initialization_script(bootstrap)
            .on_page_load(|webview, payload| {
                if matches!(payload.event(), tauri::webview::PageLoadEvent::Started) {
                    super::events::loading(webview.app_handle(), webview.label());
                }
            })
            .on_navigation(|url| {
                matches!((url.scheme(), url.host_str()), ("zplug", Some("localhost")) | ("http", Some(HOST))) && url.port().is_none()
            })
            .on_new_window(move |url, _| {
                super::open_external_window(&handle, &external_label, url.as_str());
                tauri::webview::NewWindowResponse::Deny
            });
        if !preload.is_empty() { builder = builder.initialization_script(preload); }
        builder.build().map_err(ApiError::operation)
    })();
    let window = match result {
        Ok(window) => window,
        Err(error) => { super::events::remove(app, &label); state.0.lock().unwrap().remove(&label); return Err(error); }
    };
    let handle = app.clone();
    super::observe_window(&window);
    let destroyed = label.clone();
    window.on_window_event(move |event| {
        if matches!(event, WindowEvent::CloseRequested { .. }) { super::events::lifecycle(&handle, &destroyed, "close"); }
        if matches!(event, WindowEvent::Destroyed) {
            super::events::remove(&handle, &destroyed);
            handle.state::<Running>().0.lock().unwrap().remove(&destroyed);
            crate::plugins::network::cancel_all(&handle, &destroyed);
        }
    });
    let prepared = (|| -> Result<(), ApiError> {
        if !super::is_running(app, caller) || !permissions::allows(app, caller, "shell") { return Err(ApiError::denied("插件已关闭或窗口权限已撤销")); }
        window.show().and_then(|_| window.set_focus()).map_err(ApiError::operation)
    })();
    if let Err(error) = prepared { let _ = window.destroy(); return Err(error); }
    Ok(json!({"id": label}))
}

pub(in crate::plugins) fn cleanup(app: &AppHandle, owner: &str) {
    let children: Vec<_> = app.state::<Running>().0.lock().unwrap().iter()
        .filter(|(_, plugin)| plugin.parent.as_deref() == Some(owner) && !plugin.sticky)
        .map(|(label, _)| label.clone()).collect();
    for label in children {
        if let Some(window) = app.get_webview_window(&label) {
            super::events::lifecycle(app, &label, "close");
            let _ = window.destroy();
        }
    }
}

pub(in crate::plugins) fn perform(app: &AppHandle, caller: &str, body: &[u8]) -> Result<Value, ApiError> {
    if body.len() > 128 * 1024 { return Err(ApiError::limit("窗口请求超过 128 KiB")); }
    if !permissions::allows(app, caller, "shell") || super::data_id(app, caller).is_none() { return Err(ApiError::denied("插件未获窗口控制权限")); }
    let request: Value = serde_json::from_slice(body).map_err(|_| "无效的窗口请求")?;
    let op = request["op"].as_str().ok_or("缺少窗口操作")?;
    if op == "create" { return create(app, caller, &request); }
    let target = {
        let state = app.state::<Running>();
        let running = state.0.lock().unwrap();
        let source = running.get(caller).filter(|p| !p.closing && !p.background && !p.sticky).ok_or_else(|| ApiError::denied("后台推送窗口不能控制窗口"))?;
        if request["target"].as_str() == Some("parent") && op == "message" {
            source.parent.clone().ok_or("当前窗口没有父窗口")?
        } else {
            let target = request["target"].as_str().unwrap_or(caller);
            let target_plugin = running.get(target).filter(|p| !p.closing && !p.sticky).ok_or_else(ApiError::closed)?;
            let reply_to_parent = op == "message" && source.parent.as_deref() == Some(target);
            if target != caller && target_plugin.parent.as_deref() != Some(caller) && !reply_to_parent { return Err(ApiError::denied("只能控制当前窗口及其子窗口")); }
            target.to_owned()
        }
    };
    if super::screenshot::is_capturing(&target) { return Err("请先完成或取消当前截图".into()); }
    if op == "waitReady" {
        let timeout = match request.get("timeout") {
            Some(value) => value.as_u64().ok_or("timeout 须为整数毫秒")?,
            None => 15_000,
        };
        return super::events::wait_ready(&target, timeout);
    }
    let window = app.get_webview_window(&target).ok_or_else(ApiError::closed)?;
    let native = |result: tauri::Result<()>| result.map(|_| json!(true)).map_err(ApiError::operation);
    match op {
        "show" => {
            super::set_memory_target(&window, false);
            let result = native(window.show().and_then(|_| window.set_focus()));
            if result.is_ok() { super::events::lifecycle(app, &target, "show"); }
            result
        }
        "hide" => {
            let result = native(window.hide());
            if result.is_ok() {
                super::set_memory_target(&window, true);
                super::events::lifecycle(app, &target, "hide");
            }
            result
        }
        "close" => native(window.close()),
        "focus" => native(window.set_focus()),
        "minimize" => native(window.minimize()),
        "maximize" => native(window.maximize()),
        "unmaximize" => native(window.unmaximize()),
        "center" => native(window.center()),
        "startDragging" => {
            if !super::interactive(app, caller) { return Err(ApiError::denied("请先激活插件窗口再拖动")); }
            native(window.start_dragging())
        }
        "setSize" => {
            let width = request["width"].as_u64().filter(|v| (160..=4096).contains(v)).ok_or("宽度须为 160–4096")?;
            let height = request["height"].as_u64().filter(|v| (120..=2160).contains(v)).ok_or("高度须为 120–2160")?;
            native(window.set_size(tauri::LogicalSize::new(width as f64, height as f64)))
        }
        "setPosition" => {
            let x = request["x"].as_i64().filter(|v| (-100_000..=100_000).contains(v)).ok_or("无效的横坐标")?;
            let y = request["y"].as_i64().filter(|v| (-100_000..=100_000).contains(v)).ok_or("无效的纵坐标")?;
            native(window.set_position(tauri::LogicalPosition::new(x as f64, y as f64)))
        }
        "setAlwaysOnTop" => native(window.set_always_on_top(request["value"].as_bool().ok_or("请提供布尔值")?)),
        "isVisible" => window.is_visible().map(|visible| json!(visible)).map_err(ApiError::operation),
        "getBounds" => {
            let scale = window.scale_factor().map_err(ApiError::operation)?;
            let position = window.outer_position().map_err(ApiError::operation)?.to_logical::<f64>(scale);
            let size = window.inner_size().map_err(ApiError::operation)?.to_logical::<f64>(scale);
            Ok(json!({"x": position.x, "y": position.y, "width": size.width, "height": size.height}))
        }
        "message" => {
            let kind = request["kind"].as_str().unwrap_or("event");
            if !matches!(kind, "event" | "request" | "response") { return Err("无效的消息类型".into()); }
            if kind != "event" && !request["requestId"].as_str().is_some_and(|id| !id.is_empty() && id.len() <= 128) {
                return Err("窗口请求标识无效".into());
            }
            let event = json!({"type": "windowMessage", "source": caller, "kind": kind, "requestId": request["requestId"], "data": request["data"], "failure": request["failure"]});
            super::events::enqueue(app, &target, event)?;
            Ok(json!(true))
        }
        _ => Err("不支持的窗口操作".into()),
    }
}
