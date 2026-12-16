pub(crate) mod account;
mod socket;
use crate::{platform, sync::socket::Socket, app::session::Session};
pub mod attachment_sync;
pub(crate) mod plugin_database;
pub(crate) mod automatic;
mod protocol;

pub use automatic::AutoBinding;
use automatic::{record_result, AutoState};
use protocol::{auth, device_id, pull_document, push_document, server_url};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    fs, sync::{Condvar, LazyLock, Mutex},
};
use tauri::{AppHandle, Emitter, Manager, State};

const PRIVATE_FILE: &str = "private-sync.dat";
const DOC: &str = "PLUGIN/wtools-launcher/preferences-v1";

#[derive(Clone, Deserialize, Serialize)]
struct PrivateSession {
    server: String,
    session: account::Session,
}

pub struct SyncManager {
    private: LazyLock<Mutex<Option<PrivateSession>>>,
    running: Mutex<()>,
    automatic: Mutex<AutoState>,
    wake: Condvar,
}

impl SyncManager {
    pub fn load() -> Self {
        Self {
            private: LazyLock::new(|| Mutex::new(account::read_secret(PRIVATE_FILE).ok().flatten())),
            running: Mutex::new(()),
            automatic: Mutex::new(AutoState::default()),
            wake: Condvar::new(),
        }
    }
}

#[derive(Serialize)]
pub struct SyncIdentity {
    server: String,
    username: String,
}

#[derive(Clone, Copy, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum Provider {
    Official,
    Private,
}

#[derive(Clone, Deserialize, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Appearance {
    theme: String,
    list_mode: bool,
    compact_header: bool,
}

impl Appearance {
    fn valid(&self) -> bool {
        matches!(self.theme.as_str(), "system" | "dark" | "light")
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppearanceChange {
    theme: Option<String>,
    list_mode: Option<bool>,
    compact_header: Option<bool>,
}

#[derive(Clone, Deserialize, Serialize, PartialEq)]
struct Snapshot {
    appearance: Appearance,
    pins: Vec<String>,
}

impl Snapshot {
    fn validate(&self) -> Result<(), String> {
        use crate::settings::preferences::{validate_pin, PIN_LIMIT};
        for (index, key) in self.pins.iter().enumerate() {
            validate_pin(key).map_err(|error| format!("第 {} 个固定项无法同步：{error}", index + 1))?;
        }
        if !self.appearance.valid()
            || self.pins.len() > PIN_LIMIT
            || self.pins.iter().collect::<std::collections::HashSet<_>>().len() != self.pins.len()
        {
            return Err("同步数据包含无效的设置".into());
        }
        Ok(())
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Resolution {
    revision: String,
    use_remote: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase", tag = "status")]
pub enum SyncResult {
    Uploaded,
    Downloaded,
    UpToDate,
    Conflict { revision: String },
}

#[derive(Deserialize, Serialize)]
struct Checkpoint {
    snapshot: Snapshot,
    revision: String,
}

struct Remote {
    value: Option<Snapshot>,
    revision: String,
}

fn settings_stamp(account: &AutoBinding, local: &Snapshot, revision: &str) -> Result<String, String> {
    let bytes = serde_json::to_vec(&(account, local, revision)).map_err(|error| error.to_string())?;
    Ok(protocol::hex(&Sha256::digest(bytes)))
}

fn pull(socket: &Socket) -> Result<Option<Remote>, String> {
    let Some(remote) = pull_document(socket, DOC)? else { return Ok(None) };
    let value = remote.value.map(|doc| {
        let snapshot: Snapshot = serde_json::from_value(doc.get("preferences").cloned().unwrap_or(Value::Null))
            .map_err(|_| "云端设置文档格式无效")?;
        snapshot.validate()?;
        Ok::<_, String>(snapshot)
    }).transpose()?;
    Ok(Some(Remote { value, revision: remote.revision }))
}

fn push(socket: &Socket, snapshot: &Snapshot, parent: Option<&str>) -> Result<String, String> {
    push_document(socket, DOC, json!({ "preferences": snapshot }), parent)
}

#[tauri::command]
pub fn sync_private_status(manager: State<'_, SyncManager>) -> Option<SyncIdentity> {
    manager.private.lock().unwrap().as_ref().map(|profile| SyncIdentity {
        server: profile.server.clone(), username: profile.session.profile.username.clone(),
    })
}

#[tauri::command]
pub async fn sync_private_login(app: AppHandle, server: String, username: String, password: String) -> Result<SyncIdentity, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let manager = app.state::<SyncManager>();
        let _running = manager.running.try_lock().map_err(|_| "正在处理同步请求")?;
        let address = server_url(&server)?.origin().ascii_serialization();
        if address == "https://z-tools.top" { return Err("请填写私有同步服务器地址".into()); }
        let session = account::password_session(&address, username, password)?;
        let identity = SyncIdentity { server: address.clone(), username: session.profile.username.clone() };
        let profile = Some(PrivateSession { server: address, session });
        account::write_secret(PRIVATE_FILE, &profile)?;
        *manager.private.lock().unwrap() = profile;
        Ok(identity)
    }).await.map_err(|_| "无法登录同步服务器".to_string())?
}

#[tauri::command]
pub fn sync_private_logout(manager: State<'_, SyncManager>) -> Result<(), String> {
    let _running = manager.running.try_lock().map_err(|_| "正在处理同步请求")?;
    account::write_secret::<PrivateSession>(PRIVATE_FILE, &None)?;
    *manager.private.lock().unwrap() = None;
    Ok(())
}

fn binding(app: &AppHandle) -> Result<PrivateSession, String> {
    app.state::<SyncManager>().private.lock().unwrap().clone()
        .ok_or_else(|| "请先登录私有同步服务器".into())
}

fn refresh(app: &AppHandle, profile: &PrivateSession) -> Result<account::Session, String> {
    let updated = account::refresh_session(&profile.server, &profile.session)?;
    let data = updated.as_ref().map(|session| PrivateSession { server: profile.server.clone(), session: session.clone() });
    account::write_secret(PRIVATE_FILE, &data)?;
    *app.state::<SyncManager>().private.lock().unwrap() = data;
    updated.ok_or_else(|| "同步会话已过期，请重新登录".into())
}

#[tauri::command]
pub fn sync_appearance(
    state: State<'_, Mutex<Session>>,
    initial: Appearance,
    change: Option<AppearanceChange>,
) -> Result<Appearance, String> {
    let mut state = state.lock().unwrap();
    let mut value = state.prefs.sync_appearance.clone().filter(Appearance::valid).unwrap_or(initial);
    if let Some(change) = change {
        if let Some(theme) = change.theme { value.theme = theme; }
        if let Some(list_mode) = change.list_mode { value.list_mode = list_mode; }
        if let Some(compact_header) = change.compact_header { value.compact_header = compact_header; }
    }
    if !value.valid() {
        return Err("外观设置无效".into());
    }
    if state.prefs.sync_appearance.as_ref() != Some(&value) {
        state.prefs
            .update(|prefs| prefs.sync_appearance = Some(value.clone()))
            .map_err(|error| format!("无法保存外观设置：{error}"))?;
    }
    Ok(value)
}

#[tauri::command]
pub async fn sync_now(app: AppHandle, resolution: Option<Resolution>) -> Result<SyncResult, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let manager = app.state::<SyncManager>();
        let _running = manager.running.try_lock().map_err(|_| "同步正在进行")?;
        let profile = binding(&app)?;
        let account = AutoBinding::for_session(&profile);
        let result = sync_settings(&app, &profile, &account, resolution, false);
        record_result(&app, &account, &result);
        result
    }).await.map_err(|_| "无法处理同步请求".to_string())?
}

fn check_local(state: &Session, local: &Snapshot, account: Option<&AutoBinding>) -> Result<(), String> {
    if account.is_some() && state.prefs.auto_sync.as_ref() != account {
        return Err("自动同步设置已变化".into());
    }
    if state.prefs.sync_appearance.as_ref() != Some(&local.appearance) || state.prefs.pins != local.pins {
        return Err("本机设置在同步期间发生变化，请重新同步".into());
    }
    Ok(())
}

// The caller holds the same running lock for manual and automatic sync.
fn sync_settings(
    app: &AppHandle,
    profile: &PrivateSession,
    account: &AutoBinding,
    resolution: Option<Resolution>,
    automatic: bool,
) -> Result<SyncResult, String> {
    let local_state = app.state::<Mutex<Session>>();
    let auto_binding = automatic.then_some(account);
    let local = {
        let state = local_state.lock().unwrap();
        if automatic && state.prefs.auto_sync.as_ref() != auto_binding {
            return Err("自动同步设置已变化".into());
        }
        let appearance = state.prefs.sync_appearance.clone().ok_or("外观设置尚未初始化")?;
        Snapshot { appearance, pins: state.prefs.pins.clone() }
    };
    local.validate()?;
    let folder = platform::config_dir().map_err(|error| error.to_string())?;
    let path = folder.join(format!("sync-{}.json", account.key));
    let prior = match fs::File::open(&path) {
        Ok(file) => {
            let bytes = account::read_limited(file, 256 * 1024)?;
            match serde_json::from_slice::<Checkpoint>(&bytes) {
                Ok(checkpoint) => Some(checkpoint),
                Err(error) if automatic => return Err(format!("同步进度文件格式无效：{error}")),
                Err(_) => None,
            }
        }
        Err(error) if automatic && error.kind() != std::io::ErrorKind::NotFound => {
            return Err(format!("无法读取同步进度：{error}"));
        }
        Err(_) => None,
    };
    let endpoint = server_url(&profile.server)?;
    let device = device_id()?;
    let mut socket = Socket::connect(&endpoint)?;
    if !auth(&socket, &profile.session.token, &device)? {
        let session = refresh(app, profile)?;
        socket = Socket::connect(&endpoint)?;
        if !auth(&socket, &session.token, &device)? {
            return Err("同步服务拒绝了账号授权".into());
        }
    }
    let remote = pull(&socket)?;
    let active = binding(app)?;
    if AutoBinding::for_session(&active) != *account {
        return Err("账号已切换，请重新同步".into());
    }

    let mut state = local_state.lock().unwrap();
    check_local(&state, &local, auto_binding)?;
    let save = |snapshot: Snapshot, revision: String| {
        let bytes = serde_json::to_vec(&Checkpoint { snapshot, revision }).map_err(|error| error.to_string())?;
        platform::atomic_write(&path, &bytes).map_err(|error| format!("无法保存同步进度：{error}"))
    };
    let parent = remote.as_ref().map(|remote| remote.revision.as_str());
    let remote_missing = remote.as_ref().is_none_or(|remote| remote.value.is_none());
    if remote_missing && resolution.is_some() {
        return Err("云端设置版本已变化，请点击「立即同步」重新检查".into());
    }
    if remote_missing && automatic && (remote.is_some() || prior.is_some()) {
        return Err("云端设置副本已不存在，可通过「立即同步」重新建立".into());
    }
    if let Some(Remote { value: Some(snapshot), revision }) = remote.as_ref() {
        if snapshot == &local {
            if prior.as_ref().is_none_or(|previous| previous.revision != *revision || previous.snapshot != local) {
                save(local, revision.clone())?;
            }
            return Ok(SyncResult::UpToDate);
        }
        // The checkpoint keeps the server revision. Only the confirmation binds both copies.
        let stamp = settings_stamp(account, &local, revision)?;
        let decision = resolution.as_ref().filter(|choice| choice.revision == stamp).map(|choice| choice.use_remote);
        let local_changed = prior.as_ref().is_none_or(|previous| previous.snapshot != local);
        let remote_changed = prior.as_ref().is_none_or(|previous| previous.revision != *revision);
        if decision.is_none() && (resolution.is_some() || (local_changed && remote_changed)) {
            return Ok(SyncResult::Conflict { revision: stamp });
        }
        if decision == Some(true) || (decision.is_none() && !local_changed && remote_changed) {
            state.prefs
                .update(|prefs| {
                    prefs.pins = snapshot.pins.clone();
                    prefs.sync_appearance = Some(snapshot.appearance.clone());
                })
                .map_err(|error| format!("无法保存云端设置：{error}"))?;
            drop(state);
            let _ = app.emit_to("main", "sync-appearance-changed", ());
            let _ = app.emit("catalog-loaded", ());
            save(snapshot.clone(), revision.clone())?;
            return Ok(SyncResult::Downloaded);
        }
    }
    drop(state);
    let revision = push(&socket, &local, parent)?;
    save(local, revision)?;
    Ok(SyncResult::Uploaded)
}

#[test]
fn settings_confirmation_tracks_account_and_both_versions() {
    let mut account = AutoBinding { provider: Provider::Private, key: "alice".into() };
    let mut local = Snapshot {
        appearance: Appearance { theme: "system".into(), list_mode: false, compact_header: false },
        pins: vec!["app".into()],
    };
    let stamp = settings_stamp(&account, &local, "1-a").unwrap();
    assert_eq!(stamp, settings_stamp(&account, &local, "1-a").unwrap());
    assert_ne!(stamp, settings_stamp(&account, &local, "2-b").unwrap());
    local.pins.push("new".into());
    assert_ne!(stamp, settings_stamp(&account, &local, "1-a").unwrap());
    local.pins.pop();
    local.appearance.list_mode = true;
    assert_ne!(stamp, settings_stamp(&account, &local, "1-a").unwrap());
    local.appearance.list_mode = false;
    account.key = "bob".into();
    assert_ne!(stamp, settings_stamp(&account, &local, "1-a").unwrap());
}
