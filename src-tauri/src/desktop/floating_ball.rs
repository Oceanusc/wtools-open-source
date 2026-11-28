use crate::{launcher::window, platform::menu_icons::MenuIcon, app::session::Session};
use std::sync::Mutex;
use tauri::{
    menu::{IconMenuItem, Menu, MenuEvent, PredefinedMenuItem},
    AppHandle, Emitter, LogicalSize, Manager, PhysicalPosition, WebviewWindow,
};

const LABEL: &str = "floating-ball";
const MENU_SETTINGS: &str = "floating-ball-settings";
const MENU_HIDE: &str = "floating-ball-hide";
const MENU_RESTART: &str = "floating-ball-restart";
const MENU_QUIT: &str = "floating-ball-quit";

pub(crate) fn init(app: &AppHandle) {
    let Some(window) = app.get_webview_window(LABEL) else { return };
    // Reapply the fixed client size after Windows creates the native window.
    let _ = window.set_size(LogicalSize::new(56, 56));
    place(&window);
    let menu_app = app.clone();
    window.on_menu_event(move |_window, event| handle_menu_event(&menu_app, event));
    let enabled = app.state::<Mutex<Session>>().lock().unwrap().prefs.wake.floating_ball;
    if enabled {
        let _ = window.show();
    }
}

fn handle_menu_event(app: &AppHandle, event: MenuEvent) {
    match event.id().as_ref() {
        MENU_SETTINGS => {
            window::show(app);
            let _ = app.emit_to("main", "launcher-open-settings", ());
        }
        MENU_HIDE => {
            let state = app.state::<Mutex<Session>>();
            let mut session = state.lock().unwrap();
            let mut config = session.prefs.wake.clone();
            config.floating_ball = false;
            let _ = config.save(&mut session.prefs);
            drop(session);
            set_visible(app, false);
        }
        MENU_RESTART => {
            if let Ok(exe) = std::env::current_exe() {
                let _ = std::process::Command::new(exe).spawn();
            }
            window::quit_launcher(app.clone());
        }
        MENU_QUIT => window::quit_launcher(app.clone()),
        _ => {}
    }
}

pub(crate) fn set_visible(app: &AppHandle, enabled: bool) {
    let Some(window) = app.get_webview_window(LABEL) else { return };
    if enabled {
        let _ = window.show();
    } else {
        let _ = window.hide();
    }
}

fn place(window: &WebviewWindow) {
    if let (Ok(Some(monitor)), Ok(size), Ok(window_scale)) = (
        window.primary_monitor(),
        window.outer_size(),
        window.scale_factor(),
    ) {
        let area = monitor.work_area();
        let scale = monitor.scale_factor();
        let size = size.to_logical::<f64>(window_scale).to_physical::<u32>(scale);
        let inset = (12.0 * scale).round() as u32;
        let horizontal_space = area.size.width.saturating_sub(size.width);
        let vertical_space = area.size.height.saturating_sub(size.height);
        let _ = window.set_position(PhysicalPosition::new(
            area.position.x.saturating_add(horizontal_space.saturating_sub(inset) as i32),
            area.position.y.saturating_add((vertical_space / 2) as i32),
        ));
    }
}

#[tauri::command]
pub(crate) fn show_from_floating_ball(app: AppHandle) {
    window::show(&app);
}

#[tauri::command]
pub(crate) fn show_floating_ball_menu(window: WebviewWindow) -> Result<(), String> {
    let settings = IconMenuItem::with_id(
        &window, MENU_SETTINGS, "设置", true, MenuIcon::Settings.image(), None::<&str>,
    )
    .map_err(|e| e.to_string())?;
    let hide = IconMenuItem::with_id(
        &window, MENU_HIDE, "隐藏悬浮球", true, MenuIcon::Hide.image(), None::<&str>,
    )
    .map_err(|e| e.to_string())?;
    let sep = PredefinedMenuItem::separator(&window).map_err(|e| e.to_string())?;
    let restart = IconMenuItem::with_id(
        &window, MENU_RESTART, "重启", true, MenuIcon::Restart.image(), None::<&str>,
    )
    .map_err(|e| e.to_string())?;
    let quit = IconMenuItem::with_id(
        &window, MENU_QUIT, "退出", true, MenuIcon::Quit.image(), None::<&str>,
    )
    .map_err(|e| e.to_string())?;
    let menu = Menu::with_items(&window, &[&settings, &hide, &sep, &restart, &quit])
        .map_err(|e| e.to_string())?;
    window.popup_menu(&menu).map_err(|e| e.to_string())
}
