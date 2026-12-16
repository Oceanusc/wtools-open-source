use serde::Serialize;
use std::{
    collections::VecDeque,
    sync::{
        atomic::{AtomicBool, Ordering},
        Mutex,
    },
    time::{SystemTime, UNIX_EPOCH},
};

static DEBUG_ENABLED: AtomicBool = AtomicBool::new(false);
static DEBUG_LOGS: Mutex<Vec<String>> = Mutex::new(Vec::new());

static SEARCH_TIMES: Mutex<VecDeque<(bool, u64, u64)>> = Mutex::new(VecDeque::new());

pub(crate) fn enabled() -> bool {
    DEBUG_ENABLED.load(Ordering::Relaxed)
}

pub(crate) fn record_search(history: bool, elapsed: u64, lock_wait: u64) {
    let mut samples = SEARCH_TIMES.lock().unwrap();
    if !enabled() { return; }
    if samples.len() >= 256 { samples.pop_front(); }
    samples.push_back((history, elapsed, lock_wait));
}

fn percentile(values: &mut [u64], percent: usize) -> u64 {
    values.sort_unstable();
    values[(values.len() * percent).div_ceil(100) - 1]
}

fn append_search_stats(logs: &mut Vec<String>) {
    let samples = SEARCH_TIMES.lock().unwrap().clone();
    for (history, label) in [(false, "启动器"), (true, "剪贴板")] {
        let (mut times, mut waits): (Vec<_>, Vec<_>) = samples.iter()
            .filter(|(kind, _, _)| *kind == history)
            .map(|(_, elapsed, wait)| (*elapsed, *wait)).unzip();
        if times.is_empty() { continue; }
        logs.push(format!("{label}搜索（{} 次） 中位数 {} μs，P95 {} μs，等锁 P95 {} μs",
            times.len(), percentile(&mut times, 50), percentile(&mut times, 95), percentile(&mut waits, 95)));
    }
}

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
        SEARCH_TIMES.lock().unwrap().clear();
    }
    let mut logs = DEBUG_LOGS.lock().unwrap().clone();
    append_search_stats(&mut logs);
    DebugLogsResponse { enabled: self::enabled(), logs }
}
