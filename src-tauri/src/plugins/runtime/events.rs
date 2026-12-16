use super::{Running, data_id, is_running};
use crate::plugins::{api_error::ApiError, permissions};
use serde_json::{json, Value};
use std::{collections::{HashMap, VecDeque}, sync::{Condvar, LazyLock, Mutex}, time::{Duration, Instant}};
use tauri::{AppHandle, Manager};

pub(in crate::plugins) const ROUTE: &str = "/_wtools/runtime";
pub(super) const FEATURES: &[&str] = &["lifecycle.ready", "lifecycle.out", "files", "files.rename", "clipboard.image", "clipboard.files", "input.paste", "input.typeString", "screen.displays", "screen.capture", "screen.color", "plugins.redirect", "ai.chat", "ai.tools", "tools.mcp", "notifications.system", "features.dynamic", "schedules", "network.stream", "windows", "windows.ready", "windows.messaging", "windows.requests", "database.persistence", "database.conflicts", "database.changes", "database.bulk", "database.pagination", "database.sync", "errors.codes"];
const QUEUE_BYTES: usize = 1024 * 1024;

#[derive(Default)]
struct Page {
    started: bool,
    document_started: f64,
    token: Option<String>,
    ready: bool,
    failure: Option<String>,
    queue: VecDeque<Value>,
    bytes: usize,
    draining: bool,
}
static PAGES: LazyLock<(Mutex<HashMap<String, Page>>, Condvar)> = LazyLock::new(|| (Mutex::new(HashMap::new()), Condvar::new()));

pub(super) fn register(label: &str) {
    PAGES.0.lock().unwrap().insert(label.to_owned(), Page::default());
    PAGES.1.notify_all();
}

pub(super) fn loading(app: &AppHandle, label: &str) {
    let mut reloaded = false;
    if let Some(page) = PAGES.0.lock().unwrap().get_mut(label) {
        reloaded = page.started;
        page.started = true;
        page.ready = false;
        page.token = None;
        page.failure = None;
        page.draining = false;
        if reloaded { page.queue.clear(); page.bytes = 0; }
    }
    PAGES.1.notify_all();
    if reloaded {
        crate::plugins::network::cancel_all(app, label);
        crate::plugins::schedules::cancel(label);
        crate::plugins::tools::cancel(label);
        let parent = app.state::<Running>().0.lock().unwrap().get(label).and_then(|p| p.parent.clone());
        if let Some(parent) = parent { let _ = enqueue(app, &parent, json!({"type": "windowReloaded", "id": label})); }
    }
}

pub(super) fn remove(app: &AppHandle, label: &str) {
    if PAGES.0.lock().unwrap().remove(label).is_none() { return; }
    PAGES.1.notify_all();
    crate::plugins::schedules::cancel(label);
    crate::plugins::tools::cancel(label);
    let parent = app.state::<Running>().0.lock().unwrap().get(label).and_then(|p| p.parent.clone());
    if let Some(parent) = parent {
        let _ = enqueue(app, &parent, json!({"type": "windowClosed", "id": label}));
    }
}

pub(in crate::plugins) fn page_current(label: &str, token: &str) -> bool {
    PAGES.0.lock().unwrap().get(label).is_some_and(|page| page.token.as_deref() == Some(token))
}

pub(in crate::plugins) fn page_token(label: &str) -> Option<String> {
    PAGES.0.lock().unwrap().get(label).filter(|page| page.ready).and_then(|page| page.token.clone())
}

pub(in crate::plugins) fn lifecycle(app: &AppHandle, label: &str, kind: &str) {
    if let Some(window) = app.get_webview_window(label) {
        let kind = json!(kind);
        let _ = window.eval(format!("window.__wtoolsLifecycle?.({kind});"));
    }
}

pub(in crate::plugins) fn enqueue(app: &AppHandle, target: &str, event: Value) -> Result<(), ApiError> {
    let size = event.to_string().len();
    {
        let mut pages = PAGES.0.lock().unwrap();
        let page = pages.get_mut(target).ok_or_else(ApiError::closed)?;
        if let Some(failure) = &page.failure { return Err(ApiError::new("ERR_INITIALIZATION_FAILED", failure.clone())); }
        if page.queue.len() >= 64 || page.bytes + size > QUEUE_BYTES { return Err(ApiError::limit("窗口待处理消息超过上限")); }
        page.queue.push_back(event);
        page.bytes += size;
    }
    drain(app, target);
    Ok(())
}

fn drain(app: &AppHandle, label: &str) {
    let token = {
        let mut pages = PAGES.0.lock().unwrap();
        let Some(page) = pages.get_mut(label).filter(|p| p.ready && !p.draining) else { return; };
        page.draining = true;
        page.token.clone()
    };
    let handle = app.clone();
    let label = label.to_owned();
    tauri::async_runtime::spawn_blocking(move || loop {
        let event = {
            let mut pages = PAGES.0.lock().unwrap();
            let Some(page) = pages.get_mut(&label) else { return; };
            if page.token != token || !page.ready { return; }
            let Some(event) = page.queue.pop_front() else { page.draining = false; return; };
            page.bytes = page.bytes.saturating_sub(event.to_string().len());
            event
        };
        if event["type"] == "scheduleTrigger" && !permissions::allows(&handle,&label,"shell") {
            crate::plugins::schedules::cancel(&label);
            continue;
        }
        if event["type"] == "toolCall" && !permissions::allows(&handle, &label, "shell") {
            crate::plugins::tools::cancel(&label);
            continue;
        }
        let result = handle.get_webview_window(&label).ok_or_else(ApiError::closed).and_then(|window| {
            window.eval(format!("window.__wtoolsHostEvent?.({}, {event});", json!(token))).map_err(ApiError::operation)
        });
        if result.is_err() {
            if let Some(page) = PAGES.0.lock().unwrap().get_mut(&label).filter(|page| page.token == token) {
                page.ready = false;
                page.failure = Some("无法向窗口投递消息".into());
                page.draining = false;
            }
            PAGES.1.notify_all();
            return;
        }
    });
}

pub(in crate::plugins) fn wait_ready(label: &str, milliseconds: u64) -> Result<Value, ApiError> {
    if !(1..=30_000).contains(&milliseconds) { return Err("等待时间须为 1–30000 毫秒".into()); }
    let deadline = Instant::now() + Duration::from_millis(milliseconds);
    let mut pages = PAGES.0.lock().unwrap();
    loop {
        let page = pages.get(label).ok_or_else(ApiError::closed)?;
        if let Some(failure) = &page.failure { return Err(ApiError::new("ERR_INITIALIZATION_FAILED", failure.clone())); }
        if page.ready { return Ok(json!(true)); }
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() { return Err(ApiError::new("ERR_TIMEOUT", "等待窗口初始化超时")); }
        pages = PAGES.1.wait_timeout(pages, remaining).unwrap().0;
    }
}

pub(in crate::plugins) fn database_changed(app: &AppHandle, id: &str, event: Value) {
    let labels: Vec<_> = app.state::<Running>().0.lock().unwrap().iter()
        .filter(|(_, p)| p.data_id == id && !p.sticky && !p.closing).map(|(label, _)| label.clone()).collect();
    for label in labels { let _ = enqueue(app, &label, json!({"type": "databaseChanged", "change": event})); }
}

pub(in crate::plugins) fn perform(app: &AppHandle, label: &str, body: &[u8]) -> Result<Value, ApiError> {
    if !is_running(app, label) || data_id(app, label).is_none() { return Err(ApiError::closed()); }
    if body.len() > 16 * 1024 { return Err(ApiError::limit("运行状态请求过大")); }
    let request: Value = serde_json::from_slice(body).map_err(|_| "无效的运行状态请求")?;
    match request["op"].as_str() {
        Some("capabilities") => Ok(capabilities(app, label)),
        Some("loading") | Some("ready") | Some("failed") => {
            let token = request["token"].as_str().filter(|t| !t.is_empty() && t.len() <= 128).ok_or("无效的页面标识")?;
            {
                let mut pages = PAGES.0.lock().unwrap();
                let page = pages.get_mut(label).ok_or_else(ApiError::closed)?;
                match request["op"].as_str() {
                    Some("loading") => {
                        let started = request["started"].as_f64().filter(|time| time.is_finite() && *time > 0.0).ok_or("无效的页面启动时间")?;
                        if started < page.document_started || (started == page.document_started && page.token.as_deref().is_some_and(|value| value != token)) {
                            return Err(ApiError::new("ERR_PAGE_RELOADED", "页面已重新加载"));
                        }
                        // A delayed request from an old document must not replace a newer page token.
                        if started > page.document_started {
                            page.ready = false;
                            page.draining = false;
                            page.failure = None;
                        }
                        page.document_started = started;
                        page.token = Some(token.to_owned());
                    }
                    _ => {
                        if page.token.as_deref() != Some(token) { return Err(ApiError::new("ERR_PAGE_RELOADED", "页面已重新加载")); }
                        page.ready = request["op"] == "ready";
                        if !page.ready { page.failure = Some("插件初始化回调失败".into()); }
                    }
                }
            }
            PAGES.1.notify_all();
            drain(app, label);
            Ok(json!(true))
        }
        _ => Err("不支持的运行状态操作".into()),
    }
}

fn capabilities(app: &AppHandle, label: &str) -> Value {
    let permissions: serde_json::Map<_, _> = permissions::CAPABILITIES.iter().map(|name| {
        (name.to_string(), json!(permissions::allows(app, label, name)))
    }).collect();
    json!({
        "apiVersion": "1.3", "appVersion": app.package_info().version.to_string(),
        "features": FEATURES,
        "permissions": permissions,
        "limits": {"childWindows": 4, "fileBytes": 16 * 1024 * 1024, "databaseBytes": 16 * 1024 * 1024, "messageBytes": 128 * 1024, "queuedMessages": 64}
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn readiness_distinguishes_closed_timeout_and_initialization_failure() {
        let label = format!("test-ready-{:?}", std::thread::current().id());
        assert_eq!(wait_ready(&label, 1).unwrap_err().code, "ERR_WINDOW_CLOSED");
        register(&label);
        assert_eq!(wait_ready(&label, 1).unwrap_err().code, "ERR_TIMEOUT");
        {
            let mut pages = PAGES.0.lock().unwrap();
            pages.get_mut(&label).unwrap().failure = Some("failed".into());
        }
        assert_eq!(wait_ready(&label, 1).unwrap_err().code, "ERR_INITIALIZATION_FAILED");
        {
            let mut pages = PAGES.0.lock().unwrap();
            let page = pages.get_mut(&label).unwrap();
            page.failure = None;
            page.ready = true;
        }
        assert_eq!(wait_ready(&label, 1).unwrap(), true);
        PAGES.0.lock().unwrap().remove(&label);
    }
}
