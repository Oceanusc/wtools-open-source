use super::Registry;
use crate::platform;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::{
    fs, io,
    path::PathBuf,
    sync::{Condvar, Mutex},
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use tauri::{
    http::{header, Response, StatusCode},
    AppHandle, Manager, PhysicalPosition, WebviewUrl, WebviewWindowBuilder,
};

pub(super) const OPERATION: &str = "memos";
pub(super) const PLUGIN_NAME: &str = "wtools-memo";
const POPUP: &str = "memo-reminder";
const LIMIT: usize = 256;
const LAST_DATE: u64 = 253_402_300_799_999;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Memo {
    id: String,
    title: String,
    body: String,
    remind_at: Option<u64>,
    updated_at: u64,
    notified: bool,
}

impl Memo {
    fn due(&self, now: u64) -> bool {
        !self.notified && self.remind_at.is_some_and(|at| at <= now)
    }
}

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "camelCase", rename_all_fields = "camelCase")]
enum Request {
    List,
    Save {
        id: String,
        title: String,
        body: String,
        remind_at: Option<u64>,
    },
    Remove {
        id: String,
    },
}

struct Store {
    path: PathBuf,
    items: Vec<Memo>,
    load_error: Option<String>,
    delivery_pending_write: bool,
}

impl Store {
    fn load(path: Result<PathBuf, String>) -> Self {
        let mut store = Self {
            path: PathBuf::new(),
            items: Vec::new(),
            load_error: None,
            delivery_pending_write: false,
        };
        let result = path.and_then(|path| {
            store.path = path;
            match fs::read(&store.path) {
                Ok(bytes) => serde_json::from_slice(&bytes).map_err(|error| error.to_string()),
                Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Vec::new()),
                Err(error) => Err(error.to_string()),
            }
        });
        match result {
            Ok(items) => store.items = items,
            Err(error) => {
                store.load_error = Some(format!(
                    "无法读取备忘，已保留原文件。请修复后重启 WTools。{error}"
                ))
            }
        }
        store
    }

    fn write(&self, items: &[Memo]) -> Result<(), String> {
        let data = serde_json::to_vec(items).map_err(|error| error.to_string())?;
        let parent = self.path.parent().ok_or("找不到备忘存储目录")?;
        fs::create_dir_all(parent)
            .and_then(|_| platform::atomic_write(&self.path, &data))
            .map_err(|error| format!("无法保存备忘。{error}"))
    }

    fn apply(&mut self, request: Request, now: u64) -> Result<&[Memo], String> {
        if let Some(error) = &self.load_error {
            return Err(error.clone());
        }
        if matches!(request, Request::List) {
            return Ok(&self.items);
        }
        let mut next = self.items.clone();
        match request {
            Request::Save {
                id,
                title,
                body,
                remind_at,
            } => {
                let title = title.trim().to_owned();
                if !valid_id(&id)
                    || title.is_empty()
                    || title.encode_utf16().count() > 100
                    || body.encode_utf16().count() > 4000
                {
                    return Err("备忘的标题或内容无效".into());
                }
                let previous = next.iter().position(|memo| memo.id == id);
                let same_time = previous.is_some_and(|index| next[index].remind_at == remind_at);
                if !same_time && remind_at.is_some_and(|at| at <= now || at > LAST_DATE) {
                    return Err("请选择有效的未来日期和时间".into());
                }
                if let Some(index) = previous {
                    next.remove(index);
                } else if next.len() >= LIMIT {
                    return Err(format!("最多保存 {LIMIT} 条备忘"));
                }
                let notified =
                    same_time && previous.is_some_and(|index| self.items[index].notified);
                next.insert(
                    0,
                    Memo {
                        id,
                        title,
                        body,
                        remind_at,
                        updated_at: now,
                        notified,
                    },
                );
            }
            Request::Remove { id } => {
                if !valid_id(&id) {
                    return Err("无效的备忘编号".into());
                }
                next.retain(|memo| memo.id != id);
            }
            Request::List => unreachable!(),
        }
        self.write(&next)?;
        self.items = next;
        self.delivery_pending_write = false;
        Ok(&self.items)
    }

    fn flush_delivery(&mut self) {
        if self.delivery_pending_write && self.write(&self.items).is_ok() {
            self.delivery_pending_write = false;
        }
    }

    fn next_deadline(&self) -> Option<u64> {
        self.items
            .iter()
            .filter(|memo| !memo.notified)
            .filter_map(|memo| memo.remind_at)
            .min()
    }
}

struct PluginStore {
    id: String,
    label: String,
    store: Mutex<Store>,
}

impl PluginStore {
    fn load(name: &str, file: &str) -> Self {
        let id = super::id(name);
        let label = super::runtime::label(&id);
        let store = Store::load(super::folder().map(|root| root.join(file)));
        Self {
            id,
            label,
            store: Mutex::new(store),
        }
    }

    fn enabled(&self, registry: &Registry) -> bool {
        registry
            .installed
            .iter()
            .any(|plugin| plugin.id == self.id && plugin.available() && plugin.memo_access)
    }
}

pub(crate) struct Memos {
    stores: [PluginStore; 2],
    changed: Mutex<bool>,
    schedule: Condvar,
}

impl Memos {
    pub(crate) fn load() -> Self {
        Self {
            stores: [
                PluginStore::load(PLUGIN_NAME, "memos.json"),
                PluginStore::load(&format!("dev/{PLUGIN_NAME}"), "memos-development.json"),
            ],
            changed: Mutex::new(false),
            schedule: Condvar::new(),
        }
    }

    pub(super) fn wake_scheduler(&self) {
        *self.changed.lock().unwrap() = true;
        self.schedule.notify_one();
    }

    fn wait_for_change(&self, timeout: Option<Duration>) {
        let changed = self.changed.lock().unwrap();
        let mut changed = match timeout {
            Some(delay) => {
                self.schedule
                    .wait_timeout_while(changed, delay, |changed| !*changed)
                    .unwrap()
                    .0
            }
            None => self
                .schedule
                .wait_while(changed, |changed| !*changed)
                .unwrap(),
        };
        *changed = false;
    }

    fn schedule_delay(&self, registry: &Registry, now: u64) -> Option<Duration> {
        self.stores
            .iter()
            .filter_map(|plugin| {
                let store = plugin.store.lock().unwrap();
                if store.delivery_pending_write {
                    return Some(Duration::from_secs(2));
                }
                if !plugin.enabled(registry) {
                    return None;
                }
                store.next_deadline().map(|deadline| {
                    // Recheck wall-clock time periodically while a reminder is pending.
                    let delay = deadline.saturating_sub(now);
                    Duration::from_millis(if delay == 0 { 2000 } else { delay.min(30_000) })
                })
            })
            .min()
    }
}

fn valid_id(id: &str) -> bool {
    id.len() == 32
        && id
            .bytes()
            .all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase())
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

pub(super) fn serve(app: &AppHandle, label: &str, access: bool, body: &[u8]) -> Response<Vec<u8>> {
    let reply = |status: StatusCode, body| {
        Response::builder()
            .status(status)
            .header(header::CONTENT_TYPE, "application/json; charset=utf-8")
            .header(header::CACHE_CONTROL, "no-store")
            .body(body)
            .unwrap()
    };
    let error =
        |status, message| reply(status, json!({ "error": message }).to_string().into_bytes());
    let memos = app.state::<Memos>();
    let registry = app.state::<Mutex<Registry>>();
    let registry = registry.lock().unwrap();
    let Some(plugin) = memos
        .stores
        .iter()
        .find(|plugin| access && plugin.label == label && plugin.enabled(&registry))
    else {
        return error(StatusCode::FORBIDDEN, "备忘录访问受限");
    };
    if body.len() > 32 * 1024 {
        return error(StatusCode::PAYLOAD_TOO_LARGE, "备忘内容太长");
    }
    let Ok(request) = serde_json::from_slice::<Request>(body) else {
        return error(StatusCode::BAD_REQUEST, "无效的备忘录请求");
    };
    let changed = !matches!(request, Request::List);
    let mut store = plugin.store.lock().unwrap();
    match store.apply(request, now()) {
        Ok(items) => {
            if changed {
                memos.wake_scheduler();
            }
            reply(StatusCode::OK, serde_json::to_vec(items).unwrap())
        }
        Err(message) => error(StatusCode::BAD_REQUEST, &message),
    }
}

pub(crate) fn start(app: AppHandle) {
    crate::app::supervise("备忘提醒", move || loop {
        let memos = app.state::<Memos>();
        for plugin in &memos.stores {
            plugin.store.lock().unwrap().flush_delivery();
        }
        if let Err(error) = deliver(&app) {
            eprintln!("无法显示备忘提醒：{error}");
        }
        let registry = app.state::<Mutex<Registry>>();
        let delay = memos.schedule_delay(&registry.lock().unwrap(), now());
        memos.wait_for_change(delay);
    });
}

fn deliver(app: &AppHandle) -> tauri::Result<()> {
    if app.get_webview_window(POPUP).is_some() {
        return Ok(());
    }
    let target = {
        let memos = app.state::<Memos>();
        let registry = app.state::<Mutex<Registry>>();
        let registry = registry.lock().unwrap();
        let now = now();
        memos
            .stores
            .iter()
            .enumerate()
            .filter(|(_, plugin)| plugin.enabled(&registry))
            .find_map(|(index, plugin)| {
                let store = plugin.store.lock().unwrap();
                let mut due: Vec<_> = store.items.iter().filter(|memo| memo.due(now)).collect();
                due.sort_by_key(|memo| memo.remind_at);
                (!due.is_empty())
                    .then(|| (index, due.into_iter().take(8).cloned().collect::<Vec<_>>()))
            })
    };
    let Some((target, due)) = target else {
        return Ok(());
    };
    let window = prepare_popup(app, &due)?;
    let handle = app.clone();
    app.run_on_main_thread(move || {
        let shown = {
            let memos = handle.state::<Memos>();
            let registry = handle.state::<Mutex<Registry>>();
            let registry = registry.lock().unwrap();
            let plugin = &memos.stores[target];
            let mut store = plugin.store.lock().unwrap();
            // A note may have been deleted, edited or rescheduled while WebView2 started.
            if plugin.enabled(&registry) && due.iter().all(|memo| store.items.contains(memo)) {
                match window.show() {
                    Ok(()) => {
                        for memo in &mut store.items {
                            if due.contains(memo) {
                                memo.notified = true;
                            }
                        }
                        store.delivery_pending_write = true;
                        memos.wake_scheduler();
                        true
                    }
                    Err(error) => {
                        eprintln!("无法显示备忘提醒：{error}");
                        false
                    }
                }
            } else {
                false
            }
        };
        if !shown {
            let _ = window.destroy();
        }
    })
}

fn prepare_popup(app: &AppHandle, due: &[Memo]) -> tauri::Result<tauri::WebviewWindow> {
    let cards: Vec<_> = due
        .iter()
        .map(|memo| {
            json!({
                "title": memo.title,
                "body": crate::launcher::catalog::shorten(&memo.body, 160),
            })
        })
        .collect();
    let cursor = app.cursor_position().ok();
    let monitor = cursor
        .and_then(|point| app.monitor_from_point(point.x, point.y).ok().flatten())
        .or(app.primary_monitor()?);
    let height = if cards.len() == 1 { 154.0 } else { 270.0 };
    let window =
        WebviewWindowBuilder::new(app, POPUP, WebviewUrl::App("windows/memo-reminder/index.html".into()))
            .title("WTools 备忘提醒")
            .inner_size(364.0, height)
            .visible(false)
            .focused(false)
            .focusable(false)
            .decorations(false)
            .always_on_top(true)
            .skip_taskbar(true)
            .resizable(false)
            .initialization_script(format!("window.memoReminderCards = {};", json!(cards)))
            .build()?;
    let result = (|| {
        if let Some(monitor) = monitor {
            let work = monitor.work_area();
            let scale = monitor.scale_factor();
            let margin = (16.0 * scale).round() as i32;
            // Place the window on the target monitor before sizing it for that monitor's DPI.
            window.set_position(work.position)?;
            window.set_size(tauri::LogicalSize::new(364.0, height))?;
            let size = window.outer_size()?;
            window.set_position(PhysicalPosition::new(
                work.position.x + (work.size.width as i32 - size.width as i32 - margin).max(0),
                work.position.y + (work.size.height as i32 - size.height as i32 - margin).max(0),
            ))?;
        }
        Ok(())
    })();
    if result.is_err() {
        let _ = window.destroy();
    }
    result.map(|()| window)
}
