use crate::{desktop::floating_ball, platform, settings::preferences::Preferences, app::session::Session};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    sync::{
        atomic::{AtomicBool, Ordering},
        Mutex,
    },
};

static GAME_MODE: AtomicBool = AtomicBool::new(false);

pub fn game_mode_enabled() -> bool {
    GAME_MODE.load(Ordering::Acquire)
}

pub fn toggle_game_mode() -> bool {
    !GAME_MODE.fetch_xor(true, Ordering::AcqRel)
}
use tauri::{AppHandle, Manager, Monitor, PhysicalPosition, PhysicalSize, State, WebviewWindow};

#[derive(Clone, Copy, Default, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Position {
    #[default]
    Primary,
    Cursor,
    LastActive,
    Remember,
}

fn default_true() -> bool { true }
fn default_floating_ball_text() -> String { "W".into() }

#[derive(Clone, Deserialize, PartialEq, Serialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Config {
    position: Position,
    blocked_apps: Vec<String>,
    pub(crate) floating_ball: bool,
    #[serde(default = "default_floating_ball_text")]
    pub(crate) floating_ball_text: String,
    pub(crate) floating_ball_double_click_command: String,
    #[serde(default = "default_true")]
    pub(crate) show_tray_icon: bool,
    pub(crate) ignore_fullscreen_hotkeys: bool,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            position: Position::default(),
            blocked_apps: Vec::new(),
            floating_ball: true,
            floating_ball_text: default_floating_ball_text(),
            floating_ball_double_click_command: String::new(),
            show_tray_icon: true,
            ignore_fullscreen_hotkeys: false,
        }
    }
}

impl Config {
    pub fn blocks(&self, foreground: &platform::WindowInfo) -> bool {
        let app = foreground.app.to_lowercase();
        self.blocked_apps.iter().any(|entry| entry.to_lowercase() == app)
    }

    fn normalize(&mut self) -> Result<(), String> {
        let text = self.floating_ball_text.trim().to_owned();
        self.floating_ball_text = if text.is_empty() {
            default_floating_ball_text()
        } else {
            text.chars().take(4).collect()
        };
        self.floating_ball_double_click_command =
            self.floating_ball_double_click_command.trim().to_owned();
        if self.blocked_apps.len() > 100 {
            return Err("唤醒黑名单最多可添加 100 个应用".into());
        }
        let mut names = Vec::new();
        for name in &self.blocked_apps {
            let name = name.trim().to_lowercase();
            if name.is_empty() { continue; }
            if !platform::valid_executable_name(&name) {
                return Err("请在唤醒黑名单中填写 .exe 文件名".into());
            }
            if !names.contains(&name) {
                names.push(name);
            }
        }
        self.blocked_apps = names;
        Ok(())
    }

    pub(crate) fn save(mut self, prefs: &mut Preferences) -> Result<Self, String> {
        self.normalize()?;
        prefs.update(|prefs| prefs.wake = self.clone())
            .map_err(|error| format!("无法保存呼出设置：{error}"))?;
        Ok(self)
    }
}

pub fn block_current_window(session: &mut Session) -> Result<(), String> {
    let app = session.window.foreground().map(|window| window.app.as_str())
        .filter(|app| platform::valid_executable_name(app))
        .ok_or("未找到可加入唤醒黑名单的前台应用")?;
    let mut config = session.prefs.wake.clone();
    if !config.blocked_apps.iter().any(|entry| entry.eq_ignore_ascii_case(app)) {
        config.blocked_apps.push(app.to_owned());
        config.save(&mut session.prefs)?;
    }
    Ok(())
}

#[tauri::command]
pub fn launcher_wake_config(
    app: AppHandle,
    state: State<'_, Mutex<Session>>,
    config: Option<Config>,
) -> Result<Config, String> {
    let mut session = state.lock().unwrap();
    let Some(config) = config else { return Ok(session.prefs.wake.clone()) };
    let visibility_changed = config.floating_ball != session.prefs.wake.floating_ball;
    let tray_changed = config.show_tray_icon != session.prefs.wake.show_tray_icon;
    let saved = config.save(&mut session.prefs)?;
    drop(session);
    if visibility_changed {
        floating_ball::set_visible(&app, saved.floating_ball);
    }
    if tray_changed {
        if let Some(tray) = app.tray_by_id("main") {
            let _ = tray.set_visible(saved.show_tray_icon);
        }
    }
    Ok(saved)
}

#[tauri::command]
pub fn launcher_wake_block_last(state: State<'_, Mutex<Session>>) -> Result<Config, String> {
    let mut session = state.lock().unwrap();
    block_current_window(&mut session)?;
    Ok(session.prefs.wake.clone())
}

#[derive(Default)]
pub struct Positions(HashMap<(Option<String>, i32, i32), PhysicalPosition<i32>>);

fn display_key(monitor: &Monitor) -> (Option<String>, i32, i32) {
    (monitor.name().cloned(), monitor.position().x, monitor.position().y)
}

pub fn remember_position(window: &WebviewWindow, position: PhysicalPosition<i32>) {
    if !window.is_visible().unwrap_or(false) { return; }
    let Ok(Some(monitor)) = window.current_monitor() else { return };
    let state = window.state::<Mutex<Session>>();
    let mut session = state.lock().unwrap();
    if session.prefs.wake.position == Position::Remember {
        session.window.positions.0.insert(display_key(&monitor), position);
    }
}

pub fn place(window: &WebviewWindow, config: &Config, foreground: Option<(f64, f64)>) {
    let primary = || window.primary_monitor().ok().flatten();
    let cursor_monitor = || window.cursor_position().ok()
        .and_then(|point| window.monitor_from_point(point.x, point.y).ok().flatten());
    let monitor = match config.position {
        Position::Primary => primary(),
        Position::Cursor | Position::Remember => cursor_monitor().or_else(primary),
        Position::LastActive => foreground
            .and_then(|(x, y)| window.monitor_from_point(x, y).ok().flatten())
            .or_else(cursor_monitor).or_else(primary),
    };
    let Some(monitor) = monitor else { return };
    let area = monitor.work_area();
    let scale = monitor.scale_factor();
    let old_scale = window.scale_factor().unwrap_or(scale);
    let dip_height = window.inner_size().map_or(58.0, |size| f64::from(size.height) / old_scale);
    let width = ((800.0 * scale).round() as u32).min(area.size.width);
    let height = ((dip_height * scale).round() as u32).min(area.size.height);
    let remaining_width = area.size.width.saturating_sub(width) as i32;
    let origin = area.position;
    let layout_height = (600.0 * scale).round() as u32;
    let center_y = (area.size.height.saturating_sub(layout_height) / 2) as i32;
    let centered = PhysicalPosition::new(origin.x + remaining_width / 2, origin.y + center_y);
    let state = window.state::<Mutex<Session>>();
    let saved = if config.position == Position::Remember {
        state.lock().unwrap().window.positions.0.get(&display_key(&monitor)).copied()
    } else {
        None
    };
    let position = saved.unwrap_or(centered);
    let position = clamp_position(position, origin, area.size, PhysicalSize::new(width, height));
    let _ = window.set_position(position);
    let _ = window.set_size(PhysicalSize::new(width, height));
}

// Use the new monitor's physical work area, including negative desktop origins.
pub(crate) fn fit_work_area(window: &tauri::Window) {
    if window.is_maximized().unwrap_or(true) || window.is_minimized().unwrap_or(true) { return; }
    let Ok(Some(monitor)) = window.current_monitor() else { return };
    let area = monitor.work_area();
    let (Ok(position), Ok(outer), Ok(inner)) = (window.outer_position(), window.outer_size(), window.inner_size()) else { return };
    let width = outer.width.min(area.size.width);
    let height = outer.height.min(area.size.height);
    if width != outer.width || height != outer.height {
        let _ = window.set_size(PhysicalSize::new(
            inner.width.saturating_sub(outer.width - width).max(1),
            inner.height.saturating_sub(outer.height - height).max(1),
        ));
    }
    let next = clamp_position(position, area.position, area.size, PhysicalSize::new(width, height));
    if next != position { let _ = window.set_position(next); }
}

fn clamp_position(
    position: PhysicalPosition<i32>, origin: PhysicalPosition<i32>,
    available: PhysicalSize<u32>, size: PhysicalSize<u32>,
) -> PhysicalPosition<i32> {
    PhysicalPosition::new(
        position.x.clamp(origin.x, origin.x.saturating_add(available.width.saturating_sub(size.width) as i32)),
        position.y.clamp(origin.y, origin.y.saturating_add(available.height.saturating_sub(size.height) as i32)),
    )
}

#[test]
fn dpi_change_keeps_windows_inside_negative_monitor_work_areas() {
    let origin = PhysicalPosition::new(-1920, -120);
    let area = PhysicalSize::new(1920, 1040);
    for scale in [1.0, 1.25, 1.5, 2.0] {
        let size = PhysicalSize::new((800.0 * scale) as u32, (600.0 * scale) as u32);
        let next = clamp_position(PhysicalPosition::new(-30, 900), origin, area, size);
        assert_eq!(next.x, -(size.width as i32));
        assert_eq!(next.y, (920 - size.height as i32).max(-120));
        assert_eq!(clamp_position(next, origin, area, size), next);
    }
}
