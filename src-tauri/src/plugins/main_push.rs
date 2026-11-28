use super::{archive::Package, manifest::Enter, read_installed_archive, runtime, Installed, Registry};
use crate::{launcher::catalog, app::session::Session};
use serde::Serialize;
use serde_json::Value;
use std::{
    collections::{HashMap, HashSet},
    sync::{
        atomic::{AtomicU64, Ordering},
        mpsc::{self, RecvTimeoutError, SyncSender},
        Arc, Mutex,
    },
    time::{Duration, Instant},
};
use tauri::{http::StatusCode, AppHandle, Emitter, Manager, WebviewWindow};

const REPLY_ROUTE: &str = "/_wtools/main-push-reply/";
const REPLY_LIMIT: usize = 64 * 1024;
const WAIT: Duration = Duration::from_millis(1400);
const RETRY: Duration = Duration::from_millis(120);

type ReplyKey = (String, u64);

#[derive(Default)]
pub struct Replies {
    sequence: AtomicU64,
    pending: Mutex<HashMap<ReplyKey, SyncSender<Value>>>,
}

pub(super) fn receive_reply(app: &AppHandle, label: &str, path: &str, bytes: &[u8]) -> StatusCode {
    let Some(id) = path.strip_prefix(REPLY_ROUTE).and_then(|id| id.parse::<u64>().ok()) else {
        return StatusCode::METHOD_NOT_ALLOWED;
    };
    if bytes.len() > REPLY_LIMIT {
        return StatusCode::PAYLOAD_TOO_LARGE;
    }
    let Ok(reply) = serde_json::from_slice::<Value>(bytes) else {
        return StatusCode::BAD_REQUEST;
    };
    let state = app.state::<Replies>();
    let sender = state.pending.lock().unwrap().remove(&(label.to_owned(), id));
    if let Some(sender) = sender {
        let _ = sender.try_send(reply);
        StatusCode::NO_CONTENT
    } else {
        StatusCode::NOT_FOUND
    }
}

fn request(
    window: &WebviewWindow,
    selecting: bool,
    packet: &Value,
    current: impl Fn() -> bool,
) -> Option<Value> {
    let name = runtime::permission_name(window.app_handle(), window.label())?;
    if !super::permissions::entry_allowed(window.app_handle(), &name, packet["type"].as_str().unwrap_or("")) { return None; }
    let state = window.state::<Replies>();
    let id = state.sequence.fetch_add(1, Ordering::Relaxed);
    let key = (window.label().to_owned(), id);
    let (sender, receiver) = mpsc::sync_channel(1);
    state.pending.lock().unwrap().insert(key.clone(), sender);
    let script = format!("window.__wtoolsMainPush?.(\"{id}\", {selecting}, {packet});");
    let deadline = Instant::now() + WAIT;
    let result = loop {
        let Some(remaining) = deadline.checked_duration_since(Instant::now()) else { break None };
        if !current() || window.eval(&script).is_err() {
            break None;
        }
        // A new WebView may still be loading the document or its plugin callback.
        match receiver.recv_timeout(remaining.min(RETRY)) {
            Ok(value) => break Some(value),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break None,
        }
    };
    state.pending.lock().unwrap().remove(&key);
    result
}

#[derive(Clone)]
struct Candidate {
    plugin: Installed,
    title: String,
    enter: Enter,
    command_id: String,
}

#[derive(Clone)]
struct ResultGroup {
    candidate: Candidate,
    packet: Value,
    options: Vec<Value>,
}

#[derive(Default)]
pub(crate) struct MainPushState {
    query: Option<String>,
    started: Option<u32>,
    groups: Vec<Option<ResultGroup>>,
}

impl MainPushState {
    pub(crate) fn reset(&mut self, query: Option<String>) {
        self.query = query;
        self.clear_results();
    }

    pub(crate) fn clear_results(&mut self) {
        self.started = None;
        self.groups.clear();
    }
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct DisplayGroup {
    group_index: usize,
    feature_key: String,
    feature_explain: String,
    plugin_name: String,
    plugin_logo: Option<String>,
    items: Vec<DisplayItem>,
}

#[derive(Clone, Serialize)]
struct DisplayItem {
    text: String,
    title: Option<String>,
}

fn installed(app: &AppHandle, candidate: &Candidate) -> bool {
    if !app.state::<Mutex<Session>>().lock().unwrap().prefs.command_enabled(&candidate.command_id) {
        return false;
    }
    app.state::<Mutex<Registry>>().lock().unwrap().installed.iter().any(|plugin| {
        plugin.id == candidate.plugin.id && plugin.blob == candidate.plugin.blob
            && plugin.available() && plugin.main_push_enabled
    })
}

fn current(app: &AppHandle, revision: u32) -> bool {
    let state = app.state::<Mutex<Session>>();
    let session = state.lock().unwrap();
    session.search.revision() == revision && session.search.main_push.started == Some(revision)
}

fn query(app: &AppHandle, revision: u32, group_index: usize, candidate: Candidate) -> Option<()> {
    if !super::permissions::entry_allowed(app, &candidate.plugin.manifest.name, candidate.enter.kind()) { return None; }
    if !current(app, revision) || !installed(app, &candidate) {
        return None;
    }
    let window = if let Some(window) = app.get_webview_window(&runtime::label(&candidate.plugin.id)) {
        window
    } else {
        let bytes = read_installed_archive(&candidate.plugin).ok()?;
        let package = Arc::new(Package::parse(&bytes).ok()?);
        if !current(app, revision) || !installed(app, &candidate) {
            return None;
        }
        runtime::ensure_window(app, candidate.plugin.clone(), package, None).ok()?
    };
    let packet = serde_json::to_value(candidate.enter.clone()).ok()?;
    let value = request(&window, false, &packet, || current(app, revision))?;
    let mut options = Vec::new();
    let mut items = Vec::new();
    for option in value.as_array()?.iter().take(12) {
        let Some(text) = option.get("text").and_then(Value::as_str).filter(|text| !text.trim().is_empty()) else {
            continue;
        };
        items.push(DisplayItem {
            text: catalog::shorten(text, 180),
            title: option.get("title").and_then(Value::as_str).map(|title| catalog::shorten(title, 260)),
        });
        options.push(option.clone());
    }
    if items.is_empty() || !installed(app, &candidate) {
        return None;
    }
    let display = DisplayGroup {
        group_index,
        feature_key: format!("{}:{}", candidate.plugin.id, candidate.enter.code),
        feature_explain: catalog::shorten(&candidate.title, 120),
        plugin_name: catalog::shorten(candidate.plugin.manifest.title(), 100),
        plugin_logo: candidate.plugin.icon.clone(),
        items,
    };
    let state = app.state::<Mutex<Session>>();
    let mut session = state.lock().unwrap();
    if session.search.revision() != revision || session.search.main_push.started != Some(revision) {
        return None;
    }
    *session.search.main_push.groups.get_mut(group_index)? = Some(ResultGroup { candidate, packet, options });
    drop(session);
    let _ = app.emit_to("main", "launcher-main-push", (revision, display));
    Some(())
}

#[tauri::command]
pub async fn main_push_search(app: AppHandle, revision: u32, enabled: bool) -> Result<(), String> {
    let candidates = {
        let state = app.state::<Mutex<Session>>();
        let mut session = state.lock().unwrap();
        if session.search.revision() != revision || (enabled && session.search.main_push.started == Some(revision)) {
            return Ok(());
        }
        let mut candidates = Vec::new();
        if enabled {
            if let Some(query) = &session.search.main_push.query {
                let plugins = app.state::<Mutex<Registry>>();
                let plugins = plugins.lock().unwrap();
                let mut matching_plugins = 0;
                for plugin in plugins.installed.iter().filter(|plugin| plugin.available() && plugin.main_push_enabled) {
                    let commands = plugin.manifest.main_push_commands(query, session.clipboard.payload(), &plugin.id, &session.prefs);
                    if commands.is_empty() { continue; }
                    candidates.extend(commands.into_iter().map(|(title, enter, command_id)| Candidate {
                        plugin: plugin.clone(), title, enter, command_id,
                    }));
                    matching_plugins += 1;
                    if matching_plugins == 2 { break; }
                }
            }
        }
        session.search.main_push.started = enabled.then_some(revision);
        session.search.main_push.groups = vec![None; candidates.len()];
        candidates
    };
    let labels: HashSet<_> = candidates.iter().map(|candidate| runtime::label(&candidate.plugin.id)).collect();
    if enabled && !current(&app, revision) {
        return Ok(());
    }
    runtime::close_unused_background(&app, |label| !labels.contains(label));
    // Requests for different plugins may proceed independently. Keep a plugin's own feature queries in order.
    let mut work: Vec<Vec<(usize, Candidate)>> = Vec::new();
    for (index, candidate) in candidates.into_iter().enumerate() {
        if let Some(group) = work.last_mut().filter(|group| group[0].1.plugin.id == candidate.plugin.id) {
            group.push((index, candidate));
        } else {
            work.push(vec![(index, candidate)]);
        }
    }
    for group in work {
        let app = app.clone();
        tauri::async_runtime::spawn_blocking(move || {
            for (index, candidate) in group {
                query(&app, revision, index, candidate);
            }
        });
    }
    Ok(())
}

#[tauri::command]
pub async fn main_push_execute(
    app: AppHandle, revision: u32, group_index: usize, option_index: Option<usize>,
) -> Result<bool, String> {
    let group = {
        let state = app.state::<Mutex<Session>>();
        let session = state.lock().unwrap();
        if session.search.revision() != revision {
            return Err("动态搜索结果已刷新，请重新选择".into());
        }
        session.search.main_push.groups.get(group_index).and_then(Option::as_ref)
            .cloned().ok_or("动态搜索结果已失效")?
    };
    tauri::async_runtime::spawn_blocking(move || {
        if !installed(&app, &group.candidate) {
            return Err("插件已停用、更新或关闭了搜索栏推送".into());
        }
        let mut packet = group.packet;
        let window = app.get_webview_window(&runtime::label(&group.candidate.plugin.id))
            .ok_or("插件已关闭，请重新搜索")?;
        if let Some(index) = option_index {
            packet["option"] = group.options.get(index).cloned().ok_or("找不到所选动态结果")?;
            let open = request(&window, true, &packet, || installed(&app, &group.candidate))
                .and_then(|reply| reply.as_bool()).ok_or("插件未在限定时间内回应，请重试")?;
            if !open {
                return Ok(false);
            }
        }
        if !installed(&app, &group.candidate) {
            return Err("插件已停用、更新或关闭了搜索栏推送".into());
        }
        packet["from"] = Value::String("main".into());
        runtime::activate(&window, &packet)?;
        Ok(true)
    }).await.map_err(|error| error.to_string())?
}
