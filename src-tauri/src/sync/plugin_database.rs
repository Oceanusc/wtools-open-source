use super::{binding, refresh, AutoBinding, SyncManager, protocol::{auth, device_id, pull_document, push_document, server_url}, socket::Socket};
use crate::{platform, plugins::database};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::fs;
use tauri::{AppHandle, Manager};

#[derive(Deserialize, Serialize)]
struct Checkpoint { digest: String, revision: String }

fn digest(value: &Value) -> Result<String, String> {
    Ok(super::protocol::hex(&Sha256::digest(serde_json::to_vec(value).map_err(|error| error.to_string())?)))
}

pub(crate) fn run(app: &AppHandle, id: &str, resolution: Option<(String, bool)>, permitted: impl Fn() -> bool) -> Result<Value, String> {
    let manager = app.state::<SyncManager>();
    let _running = manager.running.try_lock().map_err(|_| "同步正在进行，请稍后重试")?;
    let profile = binding(app)?;
    let account = AutoBinding::for_session(&profile);
    let path = platform::config_dir().map_err(|error| error.to_string())?
        .join(format!("sync-plugin-db-{}-{id}.json", account.key));
    let prior: Option<Checkpoint> = match fs::File::open(&path) {
        Ok(file) => Some(serde_json::from_slice(&super::account::read_limited(file, 4096)?).map_err(|_| "插件同步进度文件无效，已保留原文件")?),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
        Err(error) => return Err(error.to_string()),
    };
    if !permitted() { return Err("插件窗口或同步权限已变化".into()); }
    let local = database::snapshot(id)?;
    database::validate_snapshot(&local)?;
    let local_digest = digest(&local)?;
    let endpoint = server_url(&profile.server)?;
    let device = device_id()?;
    let mut socket = Socket::connect(&endpoint)?;
    if !auth(&socket, &profile.session.token, &device)? {
        let token = refresh(app, &profile)?.token;
        socket = Socket::connect(&endpoint)?;
        if !auth(&socket, &token, &device)? { return Err("同步服务拒绝了账号授权".into()); }
    }
    let doc_id = format!("PLUGIN/wtools-plugin/{id}/database-v1");
    let remote = pull_document(&socket, &doc_id)?;
    let parent = remote.as_ref().map(|remote| remote.revision.as_str());
    let remote_value = remote.as_ref().and_then(|remote| remote.value.as_ref()).map(|remote| remote.get("database").ok_or("云端插件数据库内容缺失")).transpose()?;
    if let Some(remote) = remote_value { database::validate_snapshot(remote)?; }
    if !permitted() { return Err("插件窗口或同步权限已变化，已停止同步".into()); }
    if AutoBinding::for_session(&binding(app)?) != account { return Err("同步账号已变化".into()); }
    let stamp = digest(&json!([account.key, id, local_digest, parent]))?;
    let decision = resolution.as_ref().filter(|(revision, _)| revision == &stamp).map(|(_, remote)| *remote);
    if resolution.is_some() && decision.is_none() { return Err("数据库版本已变化，请重新同步并确认冲突".into()); }
    let save = |snapshot: &Value, revision: String| -> Result<(), String> {
        let bytes = serde_json::to_vec(&Checkpoint { digest: digest(snapshot)?, revision }).map_err(|error| error.to_string())?;
        platform::atomic_write(&path, &bytes).map_err(|error| error.to_string())
    };
    if let Some(remote_value) = remote_value {
        if remote_value == &local {
            save(&local, parent.unwrap_or_default().to_owned())?;
            return Ok(json!({"status":"upToDate"}));
        }
        let local_changed = prior.as_ref().is_none_or(|prior| prior.digest != local_digest);
        let remote_changed = prior.as_ref().is_none_or(|prior| Some(prior.revision.as_str()) != parent);
        if decision.is_none() && local_changed && remote_changed { return Ok(json!({"status":"conflict", "revision":stamp})); }
        if decision == Some(true) || (decision.is_none() && !local_changed && remote_changed) {
            // Account changes share manager.running; local writes use the database's own compare-and-save lock.
            database::replace_snapshot(app, id, "sync", &local, remote_value, &permitted)?;
            save(remote_value, parent.unwrap_or_default().to_owned())?;
            return Ok(json!({"status":"downloaded"}));
        }
    } else if prior.is_some() && decision.is_none() {
        // A deleted cloud copy must not silently recreate data from another device.
        return Ok(json!({"status":"conflict", "revision":stamp}));
    } else if decision == Some(true) {
        return Err("云端数据库已不存在，请保留本地副本或重新同步".into());
    }
    if !permitted() { return Err("插件窗口或同步权限已变化，未上传".into()); }
    let revision = push_document(&socket, &doc_id, json!({"database":local}), parent)?;
    save(&local, revision)?;
    Ok(json!({"status":"uploaded"}))
}
