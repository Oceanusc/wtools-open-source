use super::{
    account, binding, platform, refresh, AutoBinding, Resolution, SyncManager,
    protocol::{auth, device_id, hex, pull_document, push_document, revision_number, server_url},
};
use crate::{plugins::attachments::{self, Attachment, Index, BLOB_BYTES, INDEX_BYTES}, sync::socket::Socket};
use reqwest::{blocking::Client, redirect::Policy, Url};
use serde::Serialize;
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeSet, HashMap, HashSet},
    fs,
    path::Path,
    time::Duration,
};
use tauri::{AppHandle, Manager};

const DOC: &str = "PLUGIN/wtools-launcher/attachments-v1";

#[derive(Serialize)]
#[serde(tag = "status", rename_all = "camelCase")]
pub enum AttachmentResult {
    Synced {
        uploaded: usize,
        downloaded: usize,
        records: usize,
    },
    Conflict {
        revision: String,
        count: usize,
    },
}

fn checkpoint(path: &Path) -> Result<Option<Index>, String> {
    let file = match fs::File::open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error.to_string()),
    };
    let value = serde_json::from_slice(&account::read_limited(file, INDEX_BYTES)?)
        .map_err(|error| format!("附件同步进度无效：{error}"))?;
    attachments::validate(&value)?;
    Ok(Some(value))
}

fn same_account(app: &AppHandle, account: &AutoBinding) -> Result<(), String> {
    let profile = binding(app)?;
    if AutoBinding::for_session(&profile) != *account {
        return Err("同步账号已切换，请重新同步附件".into());
    }
    Ok(())
}

fn stamp(account: &AutoBinding, revision: Option<&str>, local: &Index) -> Result<String, String> {
    let mut hash = Sha256::new();
    hash.update(account.key.as_bytes());
    hash.update(b"\n");
    hash.update(revision.unwrap_or("").as_bytes());
    hash.update(b"\n");
    hash.update(serde_json::to_vec(local).map_err(|error| error.to_string())?);
    Ok(hex(&hash.finalize()))
}

fn merge(
    local: &Index,
    remote: &Index,
    base: &Index,
    missing_remote: bool,
    decision: Option<bool>,
) -> (Index, usize) {
    let keys: BTreeSet<_> = local.keys().chain(remote.keys()).collect();
    let mut next = Index::new();
    let mut conflicts = 0;
    for key in keys {
        let local = local.get(key);
        let remote = remote.get(key);
        let baseline = base.get(key);
        let selected = if local == remote || (!missing_remote && remote == baseline) {
            local
        } else if !missing_remote && local == baseline {
            remote
        } else {
            conflicts += 1;
            if decision == Some(true) {
                remote
            } else {
                local
            }
        };
        if let Some(record) = selected {
            next.insert(key.clone(), record.clone());
        }
    }
    (next, conflicts)
}

fn blob_url(endpoint: &Url, entry: &Attachment) -> Result<Url, String> {
    endpoint
        .join(&format!("api/sync/attachments/blobs/md5-{}", entry.md5))
        .map_err(|error| error.to_string())
}

fn manifest(index: &Index, parent: Option<&str>) -> Value {
    let revision = parent
        .and_then(revision_number)
        .unwrap_or(0)
        .saturating_add(1);
    let stubs: Map<String, Value> = index
        .iter()
        .map(|(id, entry)| {
            let name = hex(&Sha256::digest(id.as_bytes()));
            (
                name,
                json!({
                    "stub": true, "digest": format!("md5-{}", entry.md5),
                    "content_type": entry.content_type, "length": entry.length, "revpos": revision,
                }),
            )
        })
        .collect();
    json!({ "attachments": index, "_attachments": stubs })
}

fn run(
    app: &AppHandle,
    resolution: Option<Resolution>,
) -> Result<AttachmentResult, String> {
    let manager = app.state::<SyncManager>();
    let _running = manager.running.try_lock().map_err(|_| "同步正在进行")?;
    let profile = binding(app)?;
    let account = AutoBinding::for_session(&profile);
    let path = platform::config_dir()
        .map_err(|error| error.to_string())?
        .join(format!("sync-attachments-{}.json", account.key));
    let prior = checkpoint(&path)?;
    let local = attachments::snapshot()?;
    let endpoint = server_url(&profile.server)?;
    let device = device_id()?;
    let mut token = profile.session.token.clone();
    let mut socket = Socket::connect(&endpoint)?;
    if !auth(&socket, &token, &device)? {
        token = refresh(app, &profile)?.token;
        socket = Socket::connect(&endpoint)?;
        if !auth(&socket, &token, &device)? {
            return Err("同步服务拒绝了附件授权".into());
        }
    }
    let document = pull_document(&socket, DOC)?;
    let parent = document.as_ref().map(|document| document.revision.as_str());
    let remote_value = document
        .as_ref()
        .and_then(|document| document.value.as_ref());
    let remote: Index = match remote_value {
        Some(value) => serde_json::from_value(
            value
                .get("attachments")
                .cloned()
                .ok_or("云端附件索引缺失")?,
        )
        .map_err(|error| format!("云端附件索引无效：{error}"))?,
        None => Index::new(),
    };
    attachments::validate(&remote)?;
    let revision = stamp(&account, parent, &local)?;
    let decision = resolution
        .as_ref()
        .filter(|choice| choice.revision == revision)
        .map(|choice| choice.use_remote);
    let empty = Index::new();
    let baseline = prior.as_ref().unwrap_or(&empty);
    let (next, conflicts) = merge(
        &local,
        &remote,
        baseline,
        !baseline.is_empty() && remote_value.is_none(),
        decision,
    );
    if resolution.is_some() && decision.is_none() && conflicts == 0 {
        return Err("附件状态已变化，请重新同步".into());
    }
    if conflicts != 0 && decision.is_none() {
        return Ok(AttachmentResult::Conflict {
            revision,
            count: conflicts,
        });
    }
    attachments::validate(&next)?;
    same_account(app, &account)?;

    let http = Client::builder()
        .redirect(Policy::none())
        .timeout(Duration::from_secs(20))
        .connect_timeout(Duration::from_secs(8))
        .build()
        .map_err(|error| error.to_string())?;
    let known: HashMap<_, _> = remote
        .values()
        .map(|entry| (entry.md5.as_str(), (entry.sha256.as_str(), entry.length)))
        .collect();
    let mut processed = HashSet::new();
    let mut incoming = Vec::new();
    let mut uploaded = 0;
    for entry in next
        .values()
        .filter(|entry| processed.insert(entry.md5.as_str()))
    {
        same_account(app, &account)?;
        let remote_has = match known.get(entry.md5.as_str()) {
            Some(identity) if *identity == (entry.sha256.as_str(), entry.length) => true,
            Some(_) => return Err("本机和云端使用同一 MD5 的附件内容不同".into()),
            None => false,
        };
        let local_blob = match attachments::blob(entry) {
            Ok(blob) => blob,
            Err(_) if remote_has => None,
            Err(error) => return Err(error),
        };
        match (local_blob, remote_has) {
            (Some(bytes), false) => {
                let reply = http
                    .put(blob_url(&endpoint, entry)?)
                    .bearer_auth(&token)
                    .header("X-Device-Id", device.as_str())
                    .header("Content-Type", entry.content_type.as_str())
                    .body(bytes)
                    .send()
                    .map_err(|error| format!("上传插件附件失败：{error}"))?;
                if !reply.status().is_success() {
                    return Err(format!(
                        "服务器拒绝上传附件（HTTP {}）",
                        reply.status().as_u16()
                    ));
                }
                uploaded += 1;
            }
            (None, true) => {
                let reply = http
                    .get(blob_url(&endpoint, entry)?)
                    .bearer_auth(&token)
                    .send()
                    .map_err(|error| format!("下载插件附件失败：{error}"))?;
                if !reply.status().is_success() {
                    return Err(format!(
                        "服务器未返回附件（HTTP {}）",
                        reply.status().as_u16()
                    ));
                }
                let bytes = account::read_limited(reply, BLOB_BYTES as u64)?;
                attachments::verify(entry, &bytes)?;
                incoming.push((entry.clone(), bytes));
            }
            (None, false) => return Err("本机附件内容缺失，无法同步".into()),
            (Some(_), true) => {}
        }
    }

    // Preflight without blocking plugin writes. apply rechecks the local index,
    // and the server checks the parent revision on publication.
    let latest = pull_document(&socket, DOC)?;
    if latest.as_ref().map(|document| document.revision.as_str()) != parent {
        return Err("同步期间云端附件发生变化，请重新同步".into());
    }
    let outgoing = (next != remote).then(|| manifest(&next, parent));
    attachments::apply(&local, &next, &incoming, || {
        same_account(app, &account)?;
        if let Some(outgoing) = outgoing {
            let pushed = push_document(&socket, DOC, outgoing, parent)?;
            let latest = pull_document(&socket, DOC)?;
            if !latest.is_some_and(|document| document.revision == pushed) {
                return Err("服务器附件版本已变化，请重新同步".into());
            }
        }
        same_account(app, &account)
    })?;
    let bytes = serde_json::to_vec(&next).map_err(|error| error.to_string())?;
    platform::atomic_write(&path, &bytes)
        .map_err(|error| format!("无法保存附件同步进度：{error}"))?;
    Ok(AttachmentResult::Synced {
        uploaded,
        downloaded: incoming.len(),
        records: next.len(),
    })
}

#[tauri::command]
pub async fn sync_plugin_attachments(
    app: AppHandle,
    resolution: Option<Resolution>,
) -> Result<AttachmentResult, String> {
    tauri::async_runtime::spawn_blocking(move || run(&app, resolution))
        .await
        .map_err(|error| error.to_string())?
}
