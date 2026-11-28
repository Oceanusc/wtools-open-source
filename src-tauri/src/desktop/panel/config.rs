use super::{mouse, Panel};
use crate::platform;
use serde::{Deserialize, Serialize};
use std::fs;
use tauri::{AppHandle, Manager, State};

const CONFIG_FILE: &str = "super-panel.json";

#[derive(Clone, Copy, Deserialize, Serialize, PartialEq, Default)]
#[serde(rename_all = "camelCase")]
pub(super) enum Button {
    #[default]
    Middle,
    Right,
    Back,
    Forward,
}

#[derive(Clone, Copy, Deserialize, Serialize, PartialEq, Default)]
#[serde(rename_all = "camelCase")]
pub(super) enum Trigger {
    #[default]
    LongPress,
    Press,
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Config {
    pub(super) enabled: bool,
    pub(super) mouse_button: Button,
    pub(super) trigger: Trigger,
    pub(super) long_press_ms: u64,
    pub(super) translate_enabled: bool,
    blocked_apps: Vec<String>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            enabled: false,
            mouse_button: Button::Middle,
            trigger: Trigger::LongPress,
            long_press_ms: 500,
            translate_enabled: false,
            blocked_apps: Vec::new(),
        }
    }
}

impl Config {
    pub(super) fn load() -> Self {
        platform::config_dir()
            .ok()
            .and_then(|path| fs::read(path.join(CONFIG_FILE)).ok())
            .and_then(|bytes| serde_json::from_slice::<Config>(&bytes).ok())
            .filter(|config| config.validate().is_ok())
            .unwrap_or_default()
    }

    fn validate(&self) -> Result<(), &'static str> {
        if !(200..=2000).contains(&self.long_press_ms) {
            return Err("请将长按时间设为 200–2000 毫秒");
        }
        if self.trigger == Trigger::Press && self.mouse_button == Button::Right {
            return Err("鼠标右键只支持长按触发");
        }
        if self.blocked_apps.len() > 100
            || self
                .blocked_apps
                .iter()
                .any(|name| !platform::valid_executable_name(name))
        {
            return Err("最多可屏蔽 100 个应用，请填写 .exe 文件名");
        }
        Ok(())
    }

    pub(super) fn foreground_blocked(&self) -> bool {
        !self.blocked_apps.is_empty()
            && platform::ForegroundWindow::capture()
                .and_then(platform::ForegroundWindow::executable)
                .is_some_and(|app| self.blocks_app(&app))
    }

    fn blocks_app(&self, app: &str) -> bool {
        let app = app.to_lowercase();
        self.blocked_apps
            .iter()
            .any(|name| name.to_lowercase() == app)
    }
}

#[tauri::command]
pub fn super_panel_config(panel: State<'_, Panel>) -> Config {
    panel.config.lock().unwrap().clone()
}

#[tauri::command]
pub async fn super_panel_save(app: AppHandle, config: Config) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || {
        config.validate()?;
        if config.enabled {
            mouse::start()?;
        }
        let dir = platform::config_dir().map_err(|e| e.to_string())?;
        fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let bytes = serde_json::to_vec(&config).map_err(|e| e.to_string())?;
        let panel = app.state::<Panel>();
        let mut current = panel.config.lock().unwrap();
        platform::atomic_write(&dir.join(CONFIG_FILE), &bytes).map_err(|e| e.to_string())?;
        *current = config;
        mouse::configuration_changed();
        Ok(())
    })
    .await
    .map_err(|_| "无法保存超级面板设置".to_string())?
}
