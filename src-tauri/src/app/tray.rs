use super::session::Session;
use crate::{
    input::wake,
    launcher::window::{quit_launcher, show, toggle},
    platform::menu_icons::MenuIcon,
};
use std::sync::Mutex;
use tauri::{
    menu::{IconMenuItem, Menu, PredefinedMenuItem},
    tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
    App, Emitter, Manager,
};

pub(crate) fn install(app: &App, hotkey: &str) -> tauri::Result<()> {
    let toggle_item = IconMenuItem::with_id(
        app,
        "toggle",
        "显示/隐藏",
        true,
        MenuIcon::Show.image(),
        None::<&str>,
    )?;
    let dnd_item = IconMenuItem::with_id(
        app,
        "dnd",
        "游戏模式",
        true,
        MenuIcon::GameMode.image(),
        None::<&str>,
    )?;
    let dnd_item_ref = dnd_item.clone();
    let sep1 = PredefinedMenuItem::separator(app)?;
    let settings_item = IconMenuItem::with_id(
        app,
        "settings",
        "设置",
        true,
        MenuIcon::Settings.image(),
        None::<&str>,
    )?;
    let sep2 = PredefinedMenuItem::separator(app)?;
    let restart_item = IconMenuItem::with_id(
        app,
        "restart",
        "重启",
        true,
        MenuIcon::Restart.image(),
        None::<&str>,
    )?;
    let quit_item = IconMenuItem::with_id(
        app,
        "quit",
        "退出",
        true,
        MenuIcon::Quit.image(),
        None::<&str>,
    )?;
    let menu = Menu::with_items(
        app,
        &[
            &toggle_item,
            &dnd_item,
            &sep1,
            &settings_item,
            &sep2,
            &restart_item,
            &quit_item,
        ],
    )?;
    let tray = TrayIconBuilder::with_id("main")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(move |app, e| match e.id.as_ref() {
            "toggle" => toggle(app),
            "dnd" => {
                let enabled = wake::toggle_game_mode();
                let _ = dnd_item_ref.set_text(if enabled { "游戏模式 ✓" } else { "游戏模式" });
            }
            "settings" => {
                show(app);
                let _ = app.emit_to("main", "launcher-open-settings", ());
            }
            "restart" => {
                if let Ok(exe) = std::env::current_exe() {
                    let _ = std::process::Command::new(exe).spawn();
                }
                quit_launcher(app.clone());
            }
            "quit" => quit_launcher(app.clone()),
            _ => {}
        })
        .on_tray_icon_event(|tray, e| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = e
            {
                toggle(tray.app_handle());
            }
        });
    let tray = tray.tooltip(format!("WTools · {hotkey}"));
    let tray_handle = if let Some(icon) = app.default_window_icon() {
        tray.icon(icon.clone()).build(app)?
    } else {
        tray.build(app)?
    };
    let show_tray_icon = app.state::<Mutex<Session>>().lock().unwrap().prefs.wake.show_tray_icon;
    if !show_tray_icon {
        let _ = tray_handle.set_visible(false);
    }
    Ok(())
}
