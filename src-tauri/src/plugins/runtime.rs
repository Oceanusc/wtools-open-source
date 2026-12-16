use crate::launcher::window::set_memory_target;
use super::{
    archive::Package,
    manifest::{Enter, Manifest, PluginSetting},
    Installed,
};
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    sync::{Arc, LazyLock, Mutex},
};
use tauri::{
    webview::NewWindowResponse,
    AppHandle, Manager, WebviewUrl, WebviewWindowBuilder, WindowEvent,
};

pub(crate) mod cache;
#[cfg(test)]
mod smoke;
mod protocol;
pub(super) mod windows;
pub(super) mod events;
pub(super) mod screenshot;

pub use protocol::dispatch;
pub(super) use protocol::mime;

#[derive(Default)]
pub struct Running(Mutex<HashMap<String, RunningPlugin>>);

struct RunningPlugin {
    data_id: String,
    parent: Option<String>,
    permission_name: String,
    package: Arc<Package>,
    process_access: bool,
    memo_access: bool,
    memo_paste_target: Option<crate::platform::ForegroundWindow>,
    hosts_access: bool,
    todo_access: bool,
    web_launcher_access: bool,
    screenshot_access: bool,
    sticky: bool,
    development: bool,
    background: bool,
    closing: bool,
}

impl Running {
    pub(crate) fn resources(&self) -> Vec<(String, String, String)> {
        self.0.lock().unwrap().iter().map(|(label, plugin)| {
            (plugin.data_id.clone(), plugin.permission_name.clone(), label.clone())
        }).collect()
    }

    pub fn labels(&self) -> Vec<String> {
        self.0.lock().unwrap().keys().cloned().collect()
    }
}

const SCHEME: &str = "zplug";
const HOST: &str = "zplug.localhost";
static BRIDGE: LazyLock<String> = LazyLock::new(|| include_str!("bridge.js")
    .replacen("__WTOOLS_AI_FACTORY__", include_str!("bridge-ai.js"), 1));

// Destroying a failed view also runs the normal per-window cleanup for child
// windows, outstanding requests, schedules and temporary file permissions.
fn observe_window(window: &tauri::WebviewWindow) {
    use webview2_com::{ProcessFailedEventHandler, Microsoft::Web::WebView2::Win32::{
        COREWEBVIEW2_PROCESS_FAILED_KIND_BROWSER_PROCESS_EXITED,
        COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_EXITED,
    }};
    use tauri::Emitter;
    let app = window.app_handle().clone();
    let label = window.label().to_owned();
    let Ok(hwnd) = window.hwnd() else { return };
    let native = hwnd.0 as usize;
    let _ = window.with_webview(move |view| unsafe {
        let Ok(core) = view.controller().CoreWebView2() else { return };
        let handler = ProcessFailedEventHandler::create(Box::new(move |_, args| {
            let Some(args) = args else { return Ok(()) };
            let mut kind = Default::default();
            args.ProcessFailedKind(&mut kind)?;
            if matches!(kind, COREWEBVIEW2_PROCESS_FAILED_KIND_BROWSER_PROCESS_EXITED
                | COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_EXITED) {
                let Some(window) = app.get_webview_window(&label) else { return Ok(()) };
                if window.hwnd().is_ok_and(|handle| handle.0 as usize == native) {
                    let name = permission_name(&app, &label).unwrap_or_else(|| "插件".into());
                    let _ = app.emit_to("main", "launcher-menu-error", format!("{name} 的网页进程已退出，请重新打开插件"));
                    let _ = window.destroy();
                }
            }
            Ok(())
        }));
        let mut token = 0;
        let _ = core.add_ProcessFailed(&handler, &mut token);
    });
    let handle = window.app_handle().clone();
    let target = window.label().to_owned();
    window.on_window_event(move |event| {
        if let WindowEvent::Focused(focused) = event {
            if let Some(view) = handle.get_webview_window(&target) {
                if *focused || view.is_minimized().unwrap_or(false) {
                    set_memory_target(&view, !*focused);
                }
            }
        }
    });
}

pub fn label(id: &str) -> String {
    format!("plugin-{id}")
}

fn external_link_access(app: &AppHandle, label: &str) -> bool {
    let known = app.state::<Running>().0.lock().unwrap().get(label)
        .is_some_and(|plugin| !plugin.closing && !plugin.background);
    known && app.get_webview_window(label).is_some_and(|window| {
        window.is_visible().unwrap_or(false) && window.is_focused().unwrap_or(false)
    })
}

pub(super) fn interactive(app: &AppHandle, label: &str) -> bool {
    let ordinary = app.state::<Running>().0.lock().unwrap().get(label)
        .is_some_and(|plugin| !plugin.sticky);
    ordinary && external_link_access(app, label)
}

pub(super) fn data_id(app: &AppHandle, label: &str) -> Option<String> {
    app.state::<Running>().0.lock().unwrap().get(label)
        .filter(|plugin| !plugin.closing && !plugin.sticky).map(|plugin| plugin.data_id.clone())
}

pub(super) fn paste_target(app: &AppHandle, label: &str) -> Option<crate::platform::ForegroundWindow> {
    let state = app.state::<Running>();
    let running = state.0.lock().unwrap();
    let plugin = running.get(label).filter(|plugin| !plugin.closing && !plugin.sticky)?;
    plugin.memo_paste_target.or_else(|| plugin.parent.as_ref().and_then(|parent| running.get(parent)).and_then(|parent| parent.memo_paste_target))
}

pub(super) fn is_running(app: &AppHandle, label: &str) -> bool {
    app.state::<Running>().0.lock().unwrap().get(label).is_some_and(|plugin| !plugin.closing)
}

pub(super) fn permission_name(app: &AppHandle, label: &str) -> Option<String> {
    app.state::<Running>().0.lock().unwrap().get(label)
        .filter(|plugin| !plugin.closing).map(|plugin| plugin.permission_name.clone())
}

fn open_external_window(app: &AppHandle, label: &str, url: &str) {
    if !external_link_access(app, label) || !super::permissions::allows(app, label, "shell") {
        return;
    }
    let target = url.to_owned();
    let app = app.clone();
    let label = label.to_owned();
    tauri::async_runtime::spawn_blocking(move || {
        if let Err(error) = super::external_links::open(&target) {
            if let Some(window) = app.get_webview_window(&label) {
                let message = serde_json::to_string(&error).unwrap();
                let _ = window.eval(&format!("window.wtools.showNotification({message});"));
            }
        }
    });
}

pub fn open(
    app: &AppHandle,
    installed: Installed,
    package: Arc<Package>,
    enter: Enter,
) -> Result<(), String> {
    if !super::permissions::entry_allowed(app, &installed.manifest.name, enter.kind()) {
        return Err("插件未获输入内容所需的剪贴板或文件权限".into());
    }
    let packet = serde_json::to_value(enter.prepare()?).map_err(|error| error.to_string())?;
    ensure_window(app, installed, package, Some(packet)).map(|_| ())
}

pub(super) fn activate(window: &tauri::WebviewWindow, packet: &Value) -> Result<(), String> {
    if screenshot::is_capturing(window.label()) {
        return Err("请先完成或取消当前截图".into());
    }
    let name = permission_name(window.app_handle(), window.label()).ok_or("插件窗口已关闭")?;
    if !super::permissions::entry_allowed(window.app_handle(), &name, packet["type"].as_str().unwrap_or("")) {
        return Err("插件未获输入内容所需的剪贴板或文件权限".into());
    }
    let params = serde_json::to_string(packet).map_err(|error| error.to_string())?;
    if let Some(id) = data_id(window.app_handle(), window.label()) {
        super::batch_rename::authorize_enter(&id, packet);
    }
    let state = window.state::<Running>();
    {
        let mut running = state.0.lock().unwrap();
        let plugin = running.get_mut(window.label()).filter(|plugin| !plugin.closing)
            .ok_or("插件窗口正在关闭，请重试")?;
        plugin.background = false;
    }
    window.eval(format!("window.__wtoolsEnter?.({params});"))
        .map_err(|error| format!("无法进入插件：{error}"))?;
    set_memory_target(window, false);
    window.show().map_err(|error| error.to_string())?;
    window.set_focus().map_err(|error| error.to_string())?;
    events::lifecycle(window.app_handle(), window.label(), "show");
    Ok(())
}

pub(super) fn close_background(app: &AppHandle, id: &str) {
    let label = label(id);
    close_unused_background(app, |candidate| candidate == label.as_str());
}

pub(super) fn close_unused_background(app: &AppHandle, matches: impl Fn(&str) -> bool) {
    let state = app.state::<Running>();
    let closing: Vec<_> = state.0.lock().unwrap().iter()
        .filter(|(label, plugin)| plugin.background && matches(label))
        .map(|(label, _)| label.clone()).collect();
    for label in closing {
        if super::tools::busy(&label) || super::schedules::busy(&label) { continue; }
        if let Some(window) = app.get_webview_window(&label) {
            {
                let mut running = state.0.lock().unwrap();
                let Some(plugin) = running.get_mut(&label).filter(|plugin| plugin.background && !plugin.closing) else {
                    continue;
                };
                plugin.closing = true;
            }
            events::lifecycle(app, &label, "close");
            if window.destroy().is_err() {
                if let Some(plugin) = state.0.lock().unwrap().get_mut(&label) {
                    plugin.closing = false;
                }
            }
        }
    }
}

fn fit_plugin_window(window: &tauri::WebviewWindow, settings: &PluginSetting) -> tauri::Result<()> {
    let Some(monitor) = window.current_monitor()? else { return Ok(()) };
    let area = monitor.work_area();
    let scale = monitor.scale_factor();
    let inner = window.inner_size()?;
    let outer = window.outer_size()?;
    // Leave room for native decorations and a 16-DIP margin on each edge.
    let margin = (32.0 * scale).ceil() as u32;
    let available_width = area.size.width
        .saturating_sub(outer.width.saturating_sub(inner.width))
        .saturating_sub(margin).max(1) as f64 / scale;
    let available_height = area.size.height
        .saturating_sub(outer.height.saturating_sub(inner.height))
        .saturating_sub(margin).max(1) as f64 / scale;
    let width = f64::from(settings.width).min(available_width);
    let height = f64::from(settings.height).min(available_height);
    window.set_min_size(Some(tauri::LogicalSize::new(
        f64::from(settings.min_width).min(width),
        f64::from(settings.min_height).min(height),
    )))?;
    window.set_size(tauri::LogicalSize::new(width, height))?;
    let outer = window.outer_size()?;
    window.set_position(tauri::PhysicalPosition::new(
        area.position.x + (area.size.width.saturating_sub(outer.width) / 2) as i32,
        area.position.y + (area.size.height.saturating_sub(outer.height) / 2) as i32,
    ))
}

pub(super) fn ensure_window(
    app: &AppHandle,
    installed: Installed,
    package: Arc<Package>,
    packet: Option<Value>,
) -> Result<tauri::WebviewWindow, String> {
    let window_label = label(&installed.id);
    let memo_paste_target = app.state::<Mutex<crate::app::session::Session>>().lock().unwrap().window.paste_target();
    if let Some(window) = app.get_webview_window(&window_label) {
        if let Some(packet) = packet {
            if let Some(plugin) = app.state::<Running>().0.lock().unwrap().get_mut(&window_label) {
                plugin.memo_paste_target = memo_paste_target;
            }
            activate(&window, &packet)?;
        }
        return Ok(window);
    }
    // Older registry entries may have omitted the package's platform declaration.
    let manifest = Manifest::parse(&package)?;
    let native_tool = if installed.source == "development" {
        super::official::Tool::named(&manifest.name)
    } else {
        super::official::Tool::verified(&manifest.name, &package)
    };
    let visible = packet.is_some();

    let mut url = tauri::Url::parse("zplug://localhost/").unwrap();
    url.path_segments_mut()
        .unwrap()
        .clear()
        .extend(manifest.main.split('/'));
    let data = crate::platform::config_dir()
        .map_err(|e| e.to_string())?
        .join("plugin-webviews")
        .join(&installed.id);
    std::fs::create_dir_all(&data).map_err(|e| e.to_string())?;
    let app_info = app.package_info();
    let bootstrap_data = json!({
        "appName": &app_info.name,
        "version": app_info.version.to_string(),
        "isDev": installed.source == "development",
        "firstEnter": packet,
        "managedEvents": true,
        "features": events::FEATURES,
    });
    let bootstrap = BRIDGE.replacen("__WTOOLS_BOOTSTRAP_JSON__", &bootstrap_data.to_string(), 1);
    let preload = package.get(&manifest.preload).and_then(|s| std::str::from_utf8(s).ok()).unwrap_or("");
    let state = app.state::<Running>();
    {
        let mut running = state.0.lock().unwrap();
        if running.values().filter(|plugin| !plugin.sticky && plugin.parent.is_none()).count() >= 5 || (!visible && running.values().filter(|plugin| plugin.background).count() >= 2) {
            return Err("最多同时打开 5 个插件窗口".into());
        }
        if running.contains_key(&window_label) {
            return Err("插件窗口正在打开，请稍等".into());
        }
        running.insert(window_label.clone(), RunningPlugin {
            data_id: installed.id.clone(),
            parent: None,
            permission_name: installed.manifest.name.clone(),
            package: Arc::clone(&package),
            process_access: native_tool == Some(super::official::Tool::Processes),
            memo_access: native_tool == Some(super::official::Tool::Memo),
            memo_paste_target,
            hosts_access: native_tool == Some(super::official::Tool::Hosts),
            todo_access: native_tool == Some(super::official::Tool::Todo),
            web_launcher_access: native_tool == Some(super::official::Tool::WebLauncher),
            screenshot_access: native_tool == Some(super::official::Tool::Screenshot),
            sticky: false,
            development: installed.source == "development",
            background: !visible,
            closing: false,
        });
    }
    events::register(&window_label);
    if let Some(packet) = bootstrap_data.get("firstEnter") {
        super::batch_rename::authorize_enter(&installed.id, packet);
    }
    let external_app = app.clone();
    let external_label = window_label.clone();
    let mut builder =
        WebviewWindowBuilder::new(app, &window_label, WebviewUrl::CustomProtocol(url))
            .title(crate::launcher::catalog::shorten(installed.manifest.title(), 100))
            .inner_size(f64::from(manifest.plugin_setting.width), f64::from(manifest.plugin_setting.height))
            .min_inner_size(f64::from(manifest.plugin_setting.min_width), f64::from(manifest.plugin_setting.min_height))
            .center()
            .visible(false)
            .focused(false)
            .data_directory(data)
            .additional_browser_args(cache::BROWSER_ARGS)
            .on_page_load(|webview, payload| {
                if matches!(payload.event(), tauri::webview::PageLoadEvent::Started) {
                    events::loading(webview.app_handle(), webview.label());
                }
            })
            .on_new_window(move |url, _| {
                open_external_window(&external_app, &external_label, url.as_str());
                NewWindowResponse::Deny
            })
            .on_navigation(|url| {
                (url.scheme() == SCHEME && url.host_str() == Some("localhost"))
                    || (url.scheme() == "http"
                        && url.host_str() == Some(HOST)
                        && url.port().is_none())
            })
            .initialization_script(bootstrap);
    if !preload.is_empty() {
        builder = builder.initialization_script(preload);
    }
    let window = match builder.build() {
        Ok(window) => window,
        Err(e) => {
            events::remove(app, &window_label);
            state.0.lock().unwrap().remove(&window_label);
            super::files::cleanup(&installed.id);
            return Err(format!("无法创建插件窗口：{e}"));
        }
    };
    let prepared = (|| {
        fit_plugin_window(&window, &manifest.plugin_setting).map_err(|error| error.to_string())?;
        if visible {
            window.show().map_err(|error| error.to_string())?;
            window.set_focus().map_err(|error| error.to_string())?;
        }
        Ok::<(), String>(())
    })();
    if let Err(error) = prepared {
        events::remove(app, &window_label);
        let _ = window.destroy();
        state.0.lock().unwrap().remove(&window_label);
        super::files::cleanup(&installed.id);
        super::network::cancel_all(app, &window_label);
        return Err(format!("无法设置插件窗口：{error}"));
    }
    let handle = app.clone();
    observe_window(&window);
    if !visible { set_memory_target(&window, true); }
    let rename_drop = manifest.plugin_setting.rename_drop;
    window.on_window_event(move |event| {
        if rename_drop {
            if let WindowEvent::DragDrop(tauri::DragDropEvent::Drop { paths, .. }) = event {
                let paths = paths.clone();
                let handle = handle.clone();
                let label = window_label.clone();
                tauri::async_runtime::spawn_blocking(move || super::batch_rename::drop_paths(&handle, &label, &paths));
            }
        }
        if matches!(event, WindowEvent::CloseRequested { .. }) { events::lifecycle(&handle, &window_label, "close"); }
        if matches!(event, WindowEvent::Focused(false)) {
            screenshot::cancel_on_blur(&handle, &window_label);
        }
        if matches!(event, WindowEvent::Destroyed) {
            events::remove(&handle, &window_label);
            windows::cleanup(&handle, &window_label);
            if let Some(id) = data_id(&handle, &window_label) { super::files::cleanup(&id); }
            handle
                .state::<Running>()
                .0
                .lock()
                .unwrap()
                .remove(&window_label);
            super::network::cancel_all(&handle, &window_label);
            screenshot::cleanup(&handle, &window_label);
        }
    });
    Ok(window)
}

pub(super) fn todo_sticky_label(label: &str) -> String {
    format!("{label}-sticky")
}

pub(super) fn hide_todo_sticky(app: &AppHandle, label: &str) -> Result<(), String> {
    let window = app.get_webview_window(label).ok_or("桌面窗口已关闭")?;
    window.hide().map_err(|error| error.to_string())?;
    set_memory_target(&window, true);
    Ok(())
}

pub(super) fn open_todo_sticky(app: &AppHandle, caller: &str, config: Option<Value>) -> Result<(), String> {
    let config = config.unwrap_or_else(|| json!({"view": "list"}));
    let timer = config["view"] == "timer";
    let script = format!("window.wtoolsTodoConfig = {}; window.dispatchEvent(new CustomEvent('wtools-todo-config', {{detail: window.wtoolsTodoConfig}}));", config);
    let label = todo_sticky_label(caller);
    if let Some(window) = app.get_webview_window(&label) {
        window.eval(&script).map_err(|error| error.to_string())?;
        window.set_title(if timer { "ToDo 桌面番茄钟" } else { "ToDo 桌面便签" }).map_err(|error| error.to_string())?;
        window.set_size(tauri::LogicalSize::new(if timer { 400.0 } else { 480.0 }, 500.0)).map_err(|error| error.to_string())?;
        set_memory_target(&window, false);
        return window.show().map_err(|error| error.to_string());
    }
    let state = app.state::<Running>();
    {
        let mut running = state.0.lock().unwrap();
        if running.contains_key(&label) {
            return Err("桌面便签正在打开，请稍等".into());
        }
        let editor = running.get(caller)
            .filter(|plugin| plugin.todo_access && !plugin.closing && !plugin.sticky)
            .ok_or("待办窗口已关闭")?;
        let sticky = RunningPlugin {
            data_id: editor.data_id.clone(),
            parent: Some(caller.to_owned()),
            permission_name: editor.permission_name.clone(),
            package: Arc::clone(&editor.package),
            process_access: false,
            memo_access: false,
            memo_paste_target: None,
            hosts_access: false,
            todo_access: true,
            web_launcher_access: false,
            screenshot_access: false,
            development: editor.development,
            background: false,
            closing: false,
            sticky: true,
        };
        running.insert(label.clone(), sticky);
    }
    let url = tauri::Url::parse("zplug://localhost/index.html#sticky").unwrap();
    let result = (|| {
        let data = super::folder()?.join("todo-webviews").join(&label);
        std::fs::create_dir_all(&data).map_err(|error| error.to_string())?;
        let external_app = app.clone();
        let external_label = label.clone();
        WebviewWindowBuilder::new(app, &label, WebviewUrl::CustomProtocol(url))
            .title(if timer { "ToDo 桌面番茄钟" } else { "ToDo 桌面便签" })
            .inner_size(if timer { 400.0 } else { 480.0 }, 500.0)
            .min_inner_size(280.0, 250.0)
            .always_on_top(true)
            .skip_taskbar(true)
            .focused(false)
            .data_directory(data)
            .additional_browser_args(cache::BROWSER_ARGS)
            .initialization_script("window.wtoolsTodoSticky = true;")
            .initialization_script(&script)
            .on_new_window(move |url, _| {
                open_external_window(&external_app, &external_label, url.as_str());
                NewWindowResponse::Deny
            })
            .on_navigation(|url| {
                matches!((url.scheme(), url.host_str()), ("zplug", Some("localhost")) | ("http", Some(HOST)))
                    && url.port().is_none()
            })
            .build()
            .map_err(|error| format!("无法打开桌面便签：{error}"))
    })();
    match result {
        Ok(window) => {
            let handle = app.clone();
            observe_window(&window);
            let destroyed_label = label.clone();
            window.on_window_event(move |event| {
                if matches!(event, WindowEvent::Destroyed) {
                    handle.state::<Running>().0.lock().unwrap().remove(&destroyed_label);
                    super::network::cancel_all(&handle, &destroyed_label);
                }
            });
            let active = caller.strip_prefix("plugin-").is_some_and(|id| {
                app.state::<Mutex<super::Registry>>().lock().unwrap().installed
                    .iter().any(|plugin| plugin.id == id && plugin.available())
            });
            if !active {
                let _ = window.destroy();
                return Err("待办插件已停用".into());
            }
            Ok(())
        }
        Err(error) => {
            state.0.lock().unwrap().remove(&label);
            Err(error)
        }
    }
}
