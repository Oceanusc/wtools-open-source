use serde::Serialize;
use std::{
    sync::{
        atomic::{AtomicBool, Ordering},
        Mutex,
    },
    time::{SystemTime, UNIX_EPOCH},
};

static DEBUG_ENABLED: AtomicBool = AtomicBool::new(false);
static DEBUG_LOGS: Mutex<Vec<String>> = Mutex::new(Vec::new());

pub fn push_debug_log(message: &str) {
    if !DEBUG_ENABLED.load(Ordering::Acquire) {
        return;
    }
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() % 86400)
        .unwrap_or(0);
    let h = secs / 3600;
    let m = (secs % 3600) / 60;
    let s = secs % 60;
    let line = format!("[{h:02}:{m:02}:{s:02}] {message}");
    let mut logs = DEBUG_LOGS.lock().unwrap();
    logs.push(line);
    if logs.len() > 200 {
        let overflow = logs.len() - 200;
        logs.drain(..overflow);
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DebugLogsResponse {
    pub enabled: bool,
    pub logs: Vec<String>,
}

#[tauri::command]
pub fn settings_debug_logs(enabled: Option<bool>, clear: Option<bool>) -> DebugLogsResponse {
    if let Some(next) = enabled {
        let prev = DEBUG_ENABLED.swap(next, Ordering::AcqRel);
        if next && !prev {
            push_debug_log("调试日志已启用，正在监听应用运行状态...");
        }
    }
    if clear == Some(true) {
        DEBUG_LOGS.lock().unwrap().clear();
    }
    DebugLogsResponse {
        enabled: DEBUG_ENABLED.load(Ordering::Acquire),
        logs: DEBUG_LOGS.lock().unwrap().clone(),
    }
}
