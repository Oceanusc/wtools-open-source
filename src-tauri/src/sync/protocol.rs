use crate::{platform, sync::socket::Socket};
use reqwest::Url;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    fs,
    time::{SystemTime, UNIX_EPOCH},
};
use windows_sys::{core::GUID, Win32::System::Com::CoCreateGuid};

pub(super) struct RemoteDocument {
    pub(super) value: Option<Value>,
    pub(super) revision: String,
}

pub(super) fn server_url(input: &str) -> Result<Url, String> {
    let mut url = Url::parse(input.trim()).map_err(|_| "同步服务器地址格式不正确")?;
    match url.scheme() {
        "wss" => url
            .set_scheme("https")
            .map_err(|_| "服务器地址格式不正确")?,
        "ws" => url.set_scheme("http").map_err(|_| "服务器地址格式不正确")?,
        "http" | "https" => {}
        _ => return Err("服务器地址需使用 HTTP(S) 或 WS(S)".into()),
    }
    if url.host_str().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.path() != "/"
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return Err("请填写同步服务器的根地址".into());
    }
    Ok(url)
}

pub(super) fn device_id() -> Result<String, String> {
    let root = platform::config_dir().map_err(|e| e.to_string())?;
    let path = root.join("sync-device");
    if let Ok(id) = fs::read_to_string(&path) {
        if id.len() == 32 && id.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Ok(id);
        }
    }
    let mut guid: GUID = unsafe { std::mem::zeroed() };
    if unsafe { CoCreateGuid(&mut guid) } < 0 {
        return Err("无法创建同步设备标识".into());
    }
    let id = format!(
        "{:08x}{:04x}{:04x}{}",
        guid.data1,
        guid.data2,
        guid.data3,
        hex(&guid.data4)
    );
    fs::create_dir_all(&root).map_err(|e| e.to_string())?;
    platform::atomic_write(&path, id.as_bytes()).map_err(|e| e.to_string())?;
    Ok(id)
}

pub(super) fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write;
    bytes
        .iter()
        .fold(String::with_capacity(bytes.len() * 2), |mut out, byte| {
            let _ = write!(out, "{byte:02x}");
            out
        })
}

pub(super) fn auth(socket: &Socket, token: &str, device: &str) -> Result<bool, String> {
    socket.send(&json!({ "type": "auth", "token": token, "deviceId": device, "deviceName": "WTools", "protocolVersion": 2 }))?;
    let reply = socket.receive()?;
    Ok(reply.get("type").and_then(Value::as_str) == Some("auth_ok"))
}

fn expected(socket: &Socket, kind: &str) -> Result<Value, String> {
    for _ in 0..8 {
        let reply = socket.receive()?;
        match reply.get("type").and_then(Value::as_str) {
            Some(actual) if actual == kind => return Ok(reply),
            Some("error" | "push_missing") => {
                let message = reply
                    .get("message")
                    .and_then(Value::as_str)
                    .unwrap_or("同步服务拒绝了请求");
                return Err(crate::launcher::catalog::shorten(message, 160));
            }
            _ => {}
        }
    }
    Err("同步服务未确认操作".into())
}

pub(super) fn revision_number(value: &str) -> Option<u64> {
    let (number, digest) = value.split_once('-')?;
    if digest.is_empty() || digest.len() > 128 || !digest.bytes().all(|b| b.is_ascii_alphanumeric())
    {
        return None;
    }
    number.parse().ok()
}

pub(super) fn pull_document(
    socket: &Socket,
    doc_id: &str,
) -> Result<Option<RemoteDocument>, String> {
    socket.send(&json!({"type":"pull", "since":0, "snapshot":true, "protocolVersion":2}))?;
    let reply = expected(socket, "changes")?;
    let changes = reply
        .get("changes")
        .and_then(Value::as_array)
        .ok_or("同步服务未返回文档列表")?;
    let mut winner = None;
    for change in changes
        .iter()
        .filter(|change| change.get("docId").and_then(Value::as_str) == Some(doc_id))
    {
        if change.get("isWinner").and_then(Value::as_bool) == Some(false) {
            continue;
        }
        let revision = change
            .get("rev")
            .and_then(Value::as_str)
            .ok_or("云端文档缺少版本")?;
        let sequence = change.get("seq").and_then(Value::as_u64).unwrap_or(0);
        let generation = revision_number(revision).ok_or("云端文档版本无效")?;
        let order = (sequence, generation);
        if winner
            .as_ref()
            .is_none_or(|(current, _, _)| order >= *current)
        {
            winner = Some((order, revision, change));
        }
    }
    let Some((_, revision, change)) = winner else {
        return Ok(None);
    };
    let value = if change.get("deleted").and_then(Value::as_bool) == Some(true) {
        None
    } else {
        Some(
            change
                .get("doc")
                .filter(|doc| doc.is_object())
                .cloned()
                .ok_or("同步文档缺少内容")?,
        )
    };
    Ok(Some(RemoteDocument {
        value,
        revision: revision.to_owned(),
    }))
}

pub(super) fn push_document(
    socket: &Socket,
    doc_id: &str,
    mut document: Value,
    parent: Option<&str>,
) -> Result<String, String> {
    let timestamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64;
    let bytes = serde_json::to_vec(&document).map_err(|error| error.to_string())?;
    let mut digest = Sha256::new();
    digest.update(parent.unwrap_or("").as_bytes());
    digest.update(&bytes);
    let generation = parent
        .and_then(revision_number)
        .unwrap_or(0)
        .checked_add(1)
        .ok_or("同步文档版本超出范围")?;
    let revision = format!("{generation}-{}", hex(&digest.finalize()[..16]));
    let history: Vec<_> = std::iter::once(revision.as_str()).chain(parent).collect();
    document["_id"] = Value::String(doc_id.to_owned());
    document["_rev"] = Value::String(revision.clone());
    socket.send(&json!({
        "type":"push", "protocolVersion":2, "changes":[{
            "seq":timestamp, "docId":doc_id, "rev":revision, "parentRev":parent,
            "revisionHistory":history, "deleted":false, "timestamp":timestamp, "docType":"doc",
            "doc":document
        }]
    }))?;
    expected(socket, "push_ok")?;
    Ok(revision)
}
