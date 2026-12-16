use crate::{
    launcher::watch::{refresh_catalog, CatalogRefresh},
    platform, input::wake, app::session::Session,
};
use std::sync::{Arc, Mutex};
use tauri::{AppHandle, Emitter, Manager};

#[derive(Default)]
pub(crate) struct WindowState {
    foreground: Option<Arc<platform::WindowInfo>>,
    foreground_request: u64,
    paste_target: Option<platform::ForegroundWindow>,
    pub(super) low_memory: bool,
    pub(crate) positions: wake::Positions,
}

impl WindowState {
    pub(crate) fn foreground(&self) -> Option<&platform::WindowInfo> {
        self.foreground.as_deref()
    }

    pub(super) fn foreground_snapshot(&self) -> Option<Arc<platform::WindowInfo>> {
        self.foreground.clone()
    }

    pub(crate) fn paste_target(&self) -> Option<platform::ForegroundWindow> {
        self.paste_target
    }
}

pub(crate) fn toggle(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        if window.is_visible().unwrap_or(false) {
            let _ = window.hide();
        } else {
            show(app);
        }
    }
}

pub(crate) fn show(app: &AppHandle) {
    show_launcher(app, false);
}

pub(crate) fn show_from_shortcut(app: &AppHandle) {
    show_launcher(app, true);
}

pub(crate) fn set_memory_target(window: &tauri::WebviewWindow, low: bool) {
    use webview2_com::Microsoft::Web::WebView2::Win32::{
        ICoreWebView2_19, COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW,
        COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL,
    };
    use windows::core::Interface;

    let handle = window.clone();
    let _ = window.with_webview(move |view| {
        // A queued sleep may run after a hotkey has already shown the window.
        if low && handle.is_visible().unwrap_or(true) && !handle.is_minimized().unwrap_or(false) { return; }
        // Access the COM objects only on WebView2's UI thread. Older runtimes
        // still get the ordinary cache cleanup without this optional interface.
        unsafe {
            let Ok(core) = view.controller().CoreWebView2() else { return };
            let Ok(core) = core.cast::<ICoreWebView2_19>() else { return };
            let target = if low {
                COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW
            } else {
                COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL
            };
            let _ = core.SetMemoryUsageTargetLevel(target);
        }
    });
}

fn show_launcher(app: &AppHandle, from_shortcut: bool) {
    if let Some(window) = app.get_webview_window("main") {
        let must_place = !window.is_visible().unwrap_or(false);
        let recapture = must_place || !window.is_focused().unwrap_or(false);
        let (directory_request, placement, resume) = if recapture {
            let target = platform::ForegroundWindow::capture();
            let foreground = target.and_then(platform::ForegroundWindow::info);
            let state = app.state::<Mutex<Session>>();
            let mut session = state.lock().unwrap();
            if from_shortcut
                && (wake::game_mode_enabled()
                    || (session.prefs.wake.ignore_fullscreen_hotkeys
                        && platform::is_foreground_fullscreen())
                    || foreground
                        .as_ref()
                        .is_some_and(|info| session.prefs.wake.blocks(info)))
            {
                return;
            }
            let placement = must_place.then(|| {
                (
                    session.prefs.wake.clone(),
                    foreground.as_ref().and_then(platform::WindowInfo::center),
                )
            });
            session.window.paste_target = target.filter(|_| {
                !foreground
                    .as_ref()
                    .is_some_and(platform::WindowInfo::is_desktop)
            });
            session.window.foreground_request = session.window.foreground_request.wrapping_add(1);
            let directory_request = target
                .zip(
                    foreground
                        .as_ref()
                        .filter(|info| info.supports_directory())
                        .cloned(),
                )
                .map(|(target, info)| (session.window.foreground_request, target, info));
            session.window.foreground = foreground.map(Arc::new);
            session.search.clear_rows();
            (directory_request, placement, std::mem::take(&mut session.window.low_memory))
        } else {
            (None, None, false)
        };
        if resume {
            set_memory_target(&window, false);
        }
        if let Some((config, foreground)) = placement {
            wake::place(&window, &config, foreground);
        }
        let _ = window.show();
        let _ = window.set_focus();
        let _ = window.emit(
            "launcher-focus",
            serde_json::json!({ "recaptured": recapture, "wasHidden": must_place }),
        );
        if let Some((request, target, mut info)) = directory_request {
            let app = app.clone();
            tauri::async_runtime::spawn_blocking(move || {
                target.read_directory(&mut info);
                if info.directory.is_none() {
                    return;
                }
                let state = app.state::<Mutex<Session>>();
                let mut session = state.lock().unwrap();
                if session.window.foreground_request != request {
                    return;
                }
                session.window.foreground = Some(Arc::new(info));
                drop(session);
                let _ = window.emit("launcher-window-context", ());
            });
        }
        refresh_catalog(app, CatalogRefresh::Periodic);
    }
}

#[tauri::command]
pub(crate) fn hide(window: tauri::WebviewWindow, only_if_unfocused: Option<bool>) -> Result<bool, String> {
    if only_if_unfocused == Some(true) {
        let focused = window.is_focused().map_err(|error| error.to_string())?;
        let hwnd = window.hwnd().map_err(|error| error.to_string())?;
        if focused || platform::has_foreground_or_modal(hwnd.0 as _) {
            return Ok(false);
        }
    }
    window.hide().map_err(|error| error.to_string())?;
    Ok(true)
}

#[tauri::command]
pub(crate) fn launcher_sleep(window: tauri::WebviewWindow, state: tauri::State<'_, Mutex<Session>>) -> Result<bool, String> {
    if window.is_visible().map_err(|error| error.to_string())? { return Ok(false); }
    let mut session = state.lock().unwrap();
    if !session.prefs.general.main_window_sleep { return Ok(false); }
    session.search.release_memory();
    session.window.low_memory = true;
    let shortcuts = session.catalog.take_shortcuts();
    drop(session);
    drop(shortcuts);
    set_memory_target(&window, true);
    platform::icons::release_cache();
    crate::plugins::database::release_cache();
    if let Some(store) = window.state::<crate::clipboard::history::History>().ready() {
        store.release_thumbnails();
    }
    crate::plugins::release_patterns();
    Ok(true)
}

#[tauri::command]
pub(crate) fn quit_launcher(app: AppHandle) {
    app.exit(0);
}

#[tauri::command]
pub(crate) fn resize_launcher(app: AppHandle, height: u32) -> Result<(), String> {
    let window = app.get_webview_window("main").ok_or("找不到启动器窗口")?;
    let size = window.inner_size().map_err(|e| e.to_string())?;
    let scale = window.scale_factor().map_err(|e| e.to_string())?;
    let monitor = window.current_monitor().ok().flatten();
    let display_height = monitor
        .as_ref()
        .map(|monitor| (f64::from(monitor.work_area().size.height) / monitor.scale_factor()) as u32)
        .unwrap_or(600);
    let height = height.clamp(44, display_height.clamp(44, 600));
    if (f64::from(size.height) - f64::from(height) * scale).abs() > 2.0 {
        window
            .set_size(tauri::LogicalSize::new(
                f64::from(size.width) / scale,
                f64::from(height),
            ))
            .map_err(|e| e.to_string())?;
        if let (Some(monitor), Ok(position)) = (monitor, window.outer_position()) {
            let area = monitor.work_area();
            let remaining_height = area
                .size
                .height
                .saturating_sub((f64::from(height) * scale).round() as u32)
                as i32;
            let y = position.y.clamp(
                area.position.y,
                area.position.y.saturating_add(remaining_height),
            );
            if y != position.y {
                window
                    .set_position(tauri::PhysicalPosition::new(position.x, y))
                    .map_err(|error| error.to_string())?;
            }
        }
    }
    Ok(())
}
