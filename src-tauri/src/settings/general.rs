use crate::app::session::Session;
use serde::{Deserialize, Serialize};
use std::sync::Mutex;
use tauri::State;

fn default_true() -> bool {
    true
}

fn default_terminal_type() -> String {
    "default".into()
}

fn default_search_placeholder() -> String {
    "搜索应用或输入命令".into()
}

fn default_tab_key_function() -> String {
    "navigate".into()
}

fn default_auto_paste() -> String {
    "off".into()
}

fn default_auto_clear() -> String {
    "never".into()
}

fn default_auto_back_to_search() -> String {
    "never".into()
}

fn default_sleep_seconds() -> u32 {
    60
}

fn default_plugin_height() -> u32 {
    600
}

fn default_devtools_mode() -> String {
    "detach".into()
}

#[derive(Clone, Deserialize, PartialEq, Serialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Config {
    #[serde(default = "default_terminal_type")]
    pub terminal_type: String,
    pub terminal_custom_command: String,
    #[serde(default = "default_search_placeholder")]
    pub search_placeholder: String,
    #[serde(default = "default_true")]
    pub show_recent_in_search: bool,
    #[serde(default = "default_true")]
    pub show_match_recommendation: bool,
    #[serde(default = "default_true")]
    pub local_app_search: bool,
    pub space_open_command: bool,
    #[serde(default = "default_tab_key_function")]
    pub tab_key_function: String,
    pub tab_target_command: String,
    #[serde(default = "default_auto_paste")]
    pub auto_paste: String,
    pub main_window_sleep: bool,
    #[serde(default = "default_sleep_seconds")]
    pub main_window_sleep_seconds: u32,
    #[serde(default = "default_auto_clear")]
    pub auto_clear: String,
    pub hide_main_window_on_plugin_esc: bool,
    #[serde(default = "default_auto_back_to_search")]
    pub auto_back_to_search: String,
    #[serde(default = "default_plugin_height")]
    pub plugin_default_height: u32,
    pub proxy_enabled: bool,
    pub proxy_url: String,
    #[serde(default = "default_devtools_mode")]
    pub devtools_mode: String,
    pub disable_gpu: bool,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            terminal_type: default_terminal_type(),
            terminal_custom_command: String::new(),
            search_placeholder: default_search_placeholder(),
            show_recent_in_search: true,
            show_match_recommendation: true,
            local_app_search: true,
            space_open_command: false,
            tab_key_function: default_tab_key_function(),
            tab_target_command: String::new(),
            auto_paste: default_auto_paste(),
            main_window_sleep: false,
            main_window_sleep_seconds: default_sleep_seconds(),
            auto_clear: default_auto_clear(),
            hide_main_window_on_plugin_esc: false,
            auto_back_to_search: default_auto_back_to_search(),
            plugin_default_height: default_plugin_height(),
            proxy_enabled: false,
            proxy_url: String::new(),
            devtools_mode: default_devtools_mode(),
            disable_gpu: false,
        }
    }
}

impl Config {
    fn normalize(&mut self) {
        if !["default", "wt", "powershell", "cmd", "custom"].contains(&self.terminal_type.as_str()) {
            self.terminal_type = default_terminal_type();
        }
        self.terminal_custom_command = self.terminal_custom_command.trim().to_owned();
        self.search_placeholder = self.search_placeholder.trim().to_owned();
        if self.search_placeholder.is_empty() {
            self.search_placeholder = default_search_placeholder();
        }
        if !["navigate", "target-command"].contains(&self.tab_key_function.as_str()) {
            self.tab_key_function = default_tab_key_function();
        }
        self.tab_target_command = self.tab_target_command.trim().to_owned();
        if !["off", "1s", "3s", "5s", "10s"].contains(&self.auto_paste.as_str()) {
            self.auto_paste = default_auto_paste();
        }
        self.main_window_sleep_seconds = self.main_window_sleep_seconds.clamp(10, 3600);
        if !["immediately", "1m", "2m", "3m", "5m", "10m", "never"].contains(&self.auto_clear.as_str()) {
            self.auto_clear = default_auto_clear();
        }
        if !["immediately", "30s", "1m", "3m", "5m", "10m", "never"]
            .contains(&self.auto_back_to_search.as_str())
        {
            self.auto_back_to_search = default_auto_back_to_search();
        }
        self.plugin_default_height = self.plugin_default_height.clamp(300, 1000);
        self.proxy_url = self.proxy_url.trim().to_owned();
        if !["detach", "right", "bottom", "undocked"].contains(&self.devtools_mode.as_str()) {
            self.devtools_mode = default_devtools_mode();
        }
    }
}

#[tauri::command]
pub fn launcher_general_settings(
    state: State<'_, Mutex<Session>>,
    config: Option<Config>,
) -> Result<Config, String> {
    let mut session = state.lock().unwrap();
    let Some(mut next) = config else {
        return Ok(session.prefs.general.clone());
    };
    next.normalize();
    session
        .prefs
        .update(|prefs| prefs.general = next.clone())
        .map_err(|error| format!("无法保存通用设置：{error}"))?;
    Ok(next)
}
