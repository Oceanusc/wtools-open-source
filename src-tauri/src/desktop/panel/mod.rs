pub(crate) mod config;
mod mouse;

use crate::{
    launcher::catalog::{self, Payload, ResultRow},
    platform::icons,
    clipboard::commands::ClipboardTag,
    launcher::execution::{execute_row, Outcome},
    launcher::window, platform, plugins,
    settings::preferences::Preferences,
    app::session::Session,
};
use config::Config;
use serde::Serialize;
use std::sync::{atomic::{AtomicU64, Ordering}, Condvar, Mutex};
use tauri::{AppHandle, Emitter, Manager, PhysicalPosition, WebviewWindow, WebviewWindowBuilder, WindowEvent};
use windows_sys::Win32::System::DataExchange::GetClipboardSequenceNumber;

const LABEL: &str = "super-panel";
#[derive(Default)]
struct Content {
    request: Option<u64>,
    revision: u32,
    rows: Vec<ResultRow>,
    context: Option<Payload>,
    foreground: Option<platform::WindowInfo>,
    clipboard_sequence: u32,
}

impl Content {
    fn release(&mut self) {
        *self = Self {
            clipboard_sequence: self.clipboard_sequence,
            revision: self.revision.wrapping_add(1),
            ..Self::default()
        };
    }

    fn check_revision(&self, revision: u32) -> Result<(), String> {
        if self.revision != revision {
            return Err("超级面板数据已刷新".into());
        }
        Ok(())
    }
}

pub struct Panel {
    config: Mutex<Config>,
    content: Mutex<Content>,
    open_request: AtomicU64,
    ready: (Mutex<bool>, Condvar),
}

impl Panel {
    pub fn load() -> Self {
        let config = Config::load();
        Self {
            config: Mutex::new(config), open_request: AtomicU64::new(0),
            ready: Default::default(),
            content: Mutex::new(Content {
                clipboard_sequence: unsafe { GetClipboardSequenceNumber() }, ..Content::default()
            }),
        }
    }

    fn next_open_request(&self) -> u64 {
        self.open_request.fetch_add(1, Ordering::Relaxed).wrapping_add(1)
    }
}

pub fn init(app: &AppHandle) {
    mouse::attach(app);
    if app.state::<Panel>().config.lock().unwrap().enabled {
        let _ = mouse::start();
        let app = app.clone();
        tauri::async_runtime::spawn_blocking(move || {
            if let Err(error) = panel_window(&app) { eprintln!("{error}"); }
        });
    }
}

// Called on a blocking worker only. A first click may race the mouse-trigger warmup.
fn panel_window(app: &AppHandle) -> Result<WebviewWindow, String> {
    static CREATE: Mutex<()> = Mutex::new(());
    let _guard = CREATE.lock().unwrap();
    if let Some(window) = app.get_webview_window(LABEL) { return Ok(window); }
    let config = app.config().app.windows.iter().find(|window| window.label == LABEL)
        .ok_or("找不到超级面板窗口配置")?;
    let window = WebviewWindowBuilder::from_config(app, config)
        .and_then(|builder| builder.build())
        .map_err(|error| format!("无法创建超级面板：{error}"))?;
    let handle = window.clone();
    window.on_window_event(move |event| {
        if matches!(event, WindowEvent::Focused(false)) {
            // During first activation WebView2 may transfer focus to a child.
            let _ = hide_panel(&handle, true);
        }
        if let WindowEvent::CloseRequested { api, .. } = event {
            api.prevent_close();
            let _ = hide_panel(&handle, false);
        }
    });
    Ok(window)
}

#[tauri::command]
pub fn super_panel_ready(panel: tauri::State<'_, Panel>) {
    *panel.ready.0.lock().unwrap() = true;
    panel.ready.1.notify_all();
}

fn open(
    app: &AppHandle,
    point: PhysicalPosition<i32>,
    capture_clipboard: bool,
    foreground: Option<platform::ForegroundWindow>,
    request: u64,
) -> Result<(), String> {
    let panel = app.state::<Panel>();
    if panel.open_request.load(Ordering::Relaxed) != request { return Ok(()); }
    let sequence = capture_clipboard.then(|| unsafe { GetClipboardSequenceNumber() });
    let clipboard_changed = sequence.is_some_and(|sequence| sequence != panel.content.lock().unwrap().clipboard_sequence);
    let context = clipboard_changed.then(Payload::read).and_then(Result::ok);
    let foreground = foreground.and_then(|target| {
        let mut info = target.info()?;
        target.read_directory(&mut info);
        Some(info)
    });
    let window = panel_window(app)?;
    // Let the page subscribe before showing the window and sending its first open event.
    let (ready, signal) = &panel.ready;
    let (loaded, _) = signal.wait_timeout_while(
        ready.lock().unwrap(), std::time::Duration::from_secs(10), |loaded| !*loaded,
    ).unwrap();
    if !*loaded { return Err("超级面板加载超时，请重试".into()); }
    drop(loaded);
    let handle = app.clone();
    app.run_on_main_thread(move || {
        if handle.state::<Panel>().open_request.load(Ordering::Relaxed) != request { return; }
        let mut position = point;
        if let Ok(Some(monitor)) = window.monitor_from_point(f64::from(point.x), f64::from(point.y)) {
            let area = monitor.work_area();
            let scale = monitor.scale_factor();
            let width = (250.0 * scale) as i32;
            let height = (400.0 * scale) as i32;
            position.x = point.x.clamp(area.position.x, area.position.x + (area.size.width as i32 - width).max(0));
            position.y = point.y.clamp(area.position.y, area.position.y + (area.size.height as i32 - height).max(0));
        }
        let _ = window.set_position(position);
        window::set_memory_target(&window, false);
        if window.show().is_err() { return; }
        {
            let panel = handle.state::<Panel>();
            let mut content = panel.content.lock().unwrap();
            content.release();
            content.request = Some(request);
            if let Some(sequence) = sequence { content.clipboard_sequence = sequence; }
            content.context = context;
            content.foreground = foreground;
        }
        let _ = window.set_focus();
        let _ = window.emit("super-panel-open", ());
    }).map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn super_panel_open(app: AppHandle) -> Result<(), String> {
    let window = app.get_webview_window("main").ok_or("找不到启动器窗口")?;
    let point = window.cursor_position().map_err(|e| e.to_string())?;
    let request = app.state::<Panel>().next_open_request();
    tauri::async_runtime::spawn_blocking(move || {
        open(&app, PhysicalPosition::new(point.x as i32, point.y as i32), false, None, request)
    }).await.map_err(|error| error.to_string())?
}

#[derive(Serialize)]
struct DisplayRow {
    id: String,
    name: String,
    subtitle: String,
    icon: Option<String>,
    #[serde(rename = "iconSources")]
    icon_sources: Option<Vec<icons::IconSource>>,
}

#[derive(Serialize)]
pub struct Snapshot {
    revision: u32,
    input: Option<ClipboardTag>,
    #[serde(rename = "windowLabel")]
    window_label: Option<String>,
    rows: Vec<DisplayRow>,
}

#[tauri::command]
pub async fn super_panel_snapshot(app: AppHandle, pinned: bool) -> Result<Snapshot, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let panel = app.state::<Panel>();
        let (version, context, foreground) = {
            let mut view = panel.content.lock().unwrap();
            if view.request.is_none() { return Err("超级面板已隐藏".to_string()); }
            view.revision = view.revision.wrapping_add(1);
            if pinned { (view.revision, None, None) }
            else { (view.revision, view.context.clone(), view.foreground.clone()) }
        };
        let (rows, window_label) = {
            let state = app.state::<Mutex<Session>>();
            let session = state.lock().unwrap();
            let entries = session.catalog.snapshot();
            let prefs = session.prefs.ranking_snapshot();
            drop(session);
            let registry = app.state::<Mutex<plugins::Registry>>().lock().unwrap().search_snapshot();
            let mut window_rows = Vec::new();
            let mut window_label = None;
            if let Some(window) = &foreground {
                if context.is_none() {
                    window_rows = catalog::window_directory_rows("", window);
                    if !window_rows.is_empty() {
                        window_label = window.directory.as_ref().map(|path| path.to_string_lossy().into_owned());
                    }
                }
                window_rows.extend(registry.window_rows("", window, &prefs));
                if !window_rows.is_empty() && window_label.is_none() {
                    window_label = Some("窗口命令".into());
                }
            }
            if context.is_none() && window_label.is_some() {
                (window_rows, window_label)
            } else {
                let mut rows = registry.rows("", context.as_ref(), &prefs, &[]);
                rows.extend(catalog::search(&entries, &prefs, "", context.as_ref()));
                if context.is_some() {
                    rows.extend(window_rows);
                    (rows, window_label)
                } else {
                    let pinned = prefs.panel_pins.iter().filter_map(|key| rows.iter()
                        .find(|row| row.key.as_ref() == Some(key)).cloned()).collect();
                    (pinned, None)
                }
            }
        };
        let contextual = context.is_some() || window_label.is_some();
        let display = rows.iter().enumerate().map(|(index, row)| DisplayRow {
            id: if contextual { index.to_string() } else { row.key.clone().unwrap_or_else(|| index.to_string()) },
            name: catalog::shorten(&row.title, 120),
            subtitle: catalog::shorten(&row.detail, 140),
            icon: row.icon.clone(),
            icon_sources: row.icon.is_none().then(|| row.shell_icon_path().and_then(icons::sources)).flatten(),
        }).collect();
        let mut view = panel.content.lock().unwrap();
        view.check_revision(version)?;
        view.rows = rows;
        Ok(Snapshot { revision: version, input: context.as_ref().map(ClipboardTag::from_payload), window_label, rows: display })
    }).await.map_err(|_| "无法读取超级面板".to_string())?
}

#[tauri::command]
pub async fn super_panel_execute(app: AppHandle, revision: u32, index: usize) -> Result<Outcome, String> {
    let (row, request) = {
        let panel = app.state::<Panel>();
        let content = panel.content.lock().unwrap();
        content.check_revision(revision)?;
        (content.rows.get(index).cloned().ok_or("找不到该命令")?, content.request.ok_or("超级面板已隐藏")?)
    };
    if matches!(row.action, catalog::Action::SaveImage(_)) {
        hide_after_execution(&app, request);
    }
    let result = execute_row(row, app.clone()).await?;
    if result.hide {
        hide_after_execution(&app, request);
        let _ = app.emit("catalog-loaded", ());
    }
    Ok(result)
}

// Serialize cleanup and activation on the window thread. A delayed action
// must not hide a panel that has already reopened.
fn hide_after_execution(app: &AppHandle, request: u64) {
    let handle = app.clone();
    let _ = app.run_on_main_thread(move || {
        if handle.state::<Panel>().open_request.load(Ordering::Relaxed) == request {
            if let Some(window) = handle.get_webview_window(LABEL) {
                let _ = hide_panel(&window, false);
            }
        }
    });
}

fn hide_panel(window: &WebviewWindow, only_if_unfocused: bool) -> Result<(), String> {
    if !window::hide(window.clone(), Some(only_if_unfocused))? { return Ok(()); }
    let panel = window.state::<Panel>();
    let mut content = panel.content.lock().unwrap();
    if content.request.is_none() { return Ok(()); }
    content.release();
    drop(content);
    let _ = window.emit("super-panel-hidden", ());
    window::set_memory_target(window, true);
    Ok(())
}

#[tauri::command]
pub fn super_panel_close(window: tauri::WebviewWindow) -> Result<(), String> {
    hide_panel(&window, false)
}

#[tauri::command]
pub fn super_panel_show_main(app: AppHandle, window: tauri::WebviewWindow) {
    let _ = hide_panel(&window, false);
    window::show(&app);
}

pub(crate) fn toggle_pin(prefs: &mut Preferences, key: &str) -> Result<(), String> {
    let position = prefs.panel_pins.iter().position(|item| item == key);
    if position.is_none() && prefs.panel_pins.len() >= 80 {
        return Err("超级面板最多固定 80 项".into());
    }
    prefs.update(|prefs| {
        if let Some(position) = position {
            prefs.panel_pins.remove(position);
        } else {
            prefs.panel_pins.insert(0, key.to_owned());
        }
    })
}

#[tauri::command]
pub fn super_panel_unpin(app: AppHandle, revision: u32, index: usize) -> Result<(), String> {
    let key = {
        let panel = app.state::<Panel>();
        let view = panel.content.lock().unwrap();
        view.check_revision(revision)?;
        view.rows.get(index).and_then(|row| row.key.clone()).ok_or("找不到该固定项")?
    };
    let state = app.state::<Mutex<Session>>();
    let mut session = state.lock().unwrap();
    if session.prefs.panel_pins.contains(&key) { toggle_pin(&mut session.prefs, &key)?; }
    Ok(())
}

#[tauri::command]
pub fn super_panel_reorder(app: AppHandle, revision: u32, keys: Vec<String>) -> Result<(), String> {
    let panel = app.state::<Panel>();
    {
        let view = panel.content.lock().unwrap();
        view.check_revision(revision)?;
        let current: std::collections::HashSet<&str> = view.rows.iter().filter_map(|row| row.key.as_deref()).collect();
        if keys.len() != current.len() || keys.len() > 80
            || keys.iter().map(String::as_str).collect::<std::collections::HashSet<_>>() != current
        {
            return Err("超级面板数据已刷新".into());
        }
    }
    let state = app.state::<Mutex<Session>>();
    let mut session = state.lock().unwrap();
    if keys.iter().any(|key| !session.prefs.panel_pins.contains(key)) {
        return Err("固定项列表已更新".into());
    }
    session.prefs.update(|prefs| {
        let positions: Vec<_> = prefs.panel_pins.iter().enumerate()
            .filter_map(|(index, key)| keys.contains(key).then_some(index))
            .collect();
        for (index, key) in positions.into_iter().zip(keys) {
            prefs.panel_pins[index] = key;
        }
    })
}

#[test]
fn hidden_panel_releases_context_and_rejects_stale_results() {
    let mut content = Content {
        request: Some(3),
        revision: 12,
        context: Some(Payload::Text("example".into())),
        clipboard_sequence: 42,
        ..Content::default()
    };
    content.release();
    assert!(content.context.is_none() && content.request.is_none());
    assert!(content.check_revision(12).is_err());
    assert_eq!(content.clipboard_sequence, 42);
}
