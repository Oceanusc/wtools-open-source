use crate::{sync::account, platform};
use base64::{engine::general_purpose::STANDARD, Engine};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    fs,
    path::{Path, PathBuf},
    ptr::null,
    sync::{Mutex, RwLock},
};
use tauri::http::StatusCode;
use windows_sys::Win32::Security::Cryptography::{
    BCryptCloseAlgorithmProvider, BCryptHash, BCryptOpenAlgorithmProvider, BCRYPT_ALG_HANDLE,
    BCRYPT_MD5_ALGORITHM,
};

pub const BLOB_BYTES: usize = 8 * 1024 * 1024;
pub const INDEX_BYTES: u64 = 512 * 1024;
pub const ROUTE: &str = "/_wtools/attachments";
const TOTAL_BYTES: usize = 64 * 1024 * 1024;
const MAX_RECORDS: usize = 128;
// Serialize mutations during remote publication, but only exclude readers
// while changing local files (including deletion of unreferenced blobs).
static WRITE: Mutex<()> = Mutex::new(());
static FILES: RwLock<()> = RwLock::new(());

pub type Index = BTreeMap<String, Attachment>;

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct Attachment {
    pub plugin: String,
    pub id: String,
    pub content_type: String,
    pub length: usize,
    pub md5: String,
    pub sha256: String,
}

fn root() -> Result<PathBuf, String> {
    platform::config_dir()
        .map(|path| path.join("plugin-attachments"))
        .map_err(|error| error.to_string())
}

fn hex(value: &str, length: usize) -> bool {
    value.len() == length
        && value
            .bytes()
            .all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase())
}

fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 512 && !id.chars().any(char::is_control)
}

fn valid_mime(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 128
        && value.contains('/')
        && value.bytes().all(|byte| (32..=126).contains(&byte))
}

fn key(plugin: &str, id: &str) -> String {
    format!("{plugin}:{id}")
}

pub fn validate(index: &Index) -> Result<(), String> {
    if index.len() > MAX_RECORDS
        || index
            .values()
            .try_fold(0usize, |total, entry| total.checked_add(entry.length))
            .is_none_or(|total| total > TOTAL_BYTES)
    {
        return Err("插件附件数量或总大小超过上限".into());
    }
    let mut digests = HashMap::new();
    for (id, entry) in index {
        if !hex(&entry.plugin, 64)
            || !valid_id(&entry.id)
            || id != &key(&entry.plugin, &entry.id)
            || !valid_mime(&entry.content_type)
            || entry.length > BLOB_BYTES
            || !hex(&entry.md5, 32)
            || !hex(&entry.sha256, 64)
        {
            return Err("插件附件索引含有无效记录".into());
        }
        let identity = (entry.sha256.as_str(), entry.length);
        if digests
            .insert(entry.md5.as_str(), identity)
            .is_some_and(|previous| previous != identity)
        {
            return Err("附件索引中的同一 MD5 对应不同内容".into());
        }
    }
    Ok(())
}

fn load(dir: &Path) -> Result<Index, String> {
    let file = match fs::File::open(dir.join("index.json")) {
        Ok(file) => file,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Index::new()),
        Err(error) => return Err(format!("无法读取附件索引：{error}")),
    };
    let index = serde_json::from_slice(&account::read_limited(file, INDEX_BYTES)?)
        .map_err(|error| format!("附件索引无效：{error}"))?;
    validate(&index)?;
    Ok(index)
}

pub fn snapshot() -> Result<Index, String> {
    let _guard = FILES.read().unwrap();
    load(&root()?)
}

fn md5(bytes: &[u8]) -> Result<String, String> {
    let mut algorithm: BCRYPT_ALG_HANDLE = std::ptr::null_mut();
    let mut hash = [0u8; 16];
    let status =
        unsafe { BCryptOpenAlgorithmProvider(&mut algorithm, BCRYPT_MD5_ALGORITHM, null(), 0) };
    if status < 0 {
        return Err("无法初始化附件摘要计算".into());
    }
    let status = unsafe {
        let status = BCryptHash(
            algorithm,
            null(),
            0,
            bytes.as_ptr(),
            bytes.len() as u32,
            hash.as_mut_ptr(),
            hash.len() as u32,
        );
        BCryptCloseAlgorithmProvider(algorithm, 0);
        status
    };
    if status < 0 {
        return Err("无法计算附件摘要".into());
    }
    Ok(hash.iter().map(|byte| format!("{byte:02x}")).collect())
}

pub fn verify(entry: &Attachment, bytes: &[u8]) -> Result<(), String> {
    if bytes.len() != entry.length
        || super::digest(bytes) != entry.sha256
        || md5(bytes)? != entry.md5
    {
        return Err("附件长度或摘要不匹配".into());
    }
    Ok(())
}

fn blob_path(dir: &Path, entry: &Attachment) -> PathBuf {
    dir.join("blobs").join(format!("{}.blob", entry.sha256))
}

pub fn blob(entry: &Attachment) -> Result<Option<Vec<u8>>, String> {
    let file = match fs::File::open(blob_path(&root()?, entry)) {
        Ok(file) => file,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error.to_string()),
    };
    let bytes = account::read_limited(file, BLOB_BYTES as u64)?;
    verify(entry, &bytes)?;
    Ok(Some(bytes))
}

fn commit(dir: &Path, index: &Index, incoming: &[(Attachment, Vec<u8>)]) -> Result<(), String> {
    validate(index)?;
    let _files = FILES.write().unwrap();
    let blob_dir = dir.join("blobs");
    fs::create_dir_all(&blob_dir).map_err(|error| error.to_string())?;
    for (entry, bytes) in incoming {
        verify(entry, bytes)?;
        platform::atomic_write(&blob_path(dir, entry), bytes).map_err(|error| error.to_string())?;
    }
    let bytes = serde_json::to_vec(index).map_err(|error| error.to_string())?;
    if bytes.len() as u64 > INDEX_BYTES {
        return Err("插件附件索引超过大小上限".into());
    }
    platform::atomic_write(&dir.join("index.json"), &bytes).map_err(|error| error.to_string())?;
    let retain: HashSet<_> = index.values().map(|entry| entry.sha256.as_str()).collect();
    if let Ok(files) = fs::read_dir(blob_dir) {
        for file in files.flatten() {
            let name = file.file_name();
            if name
                .to_str()
                .and_then(|name| name.strip_suffix(".blob"))
                .is_some_and(|digest| hex(digest, 64) && !retain.contains(digest))
            {
                let _ = fs::remove_file(file.path());
            }
        }
    }
    Ok(())
}

pub fn apply(
    expected: &Index,
    next: &Index,
    incoming: &[(Attachment, Vec<u8>)],
    publish: impl FnOnce() -> Result<(), String>,
) -> Result<(), String> {
    let _guard = WRITE.lock().unwrap();
    let dir = root()?;
    if load(&dir)? != *expected {
        return Err("同步期间本机附件发生变化，请重试".into());
    }
    // Keep changes from plugin windows out of the remote publish and local commit.
    publish()?;
    if next != expected || !incoming.is_empty() {
        commit(&dir, next, incoming)?;
    }
    Ok(())
}

#[derive(Deserialize)]
#[serde(
    tag = "operation",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
enum Request {
    Post {
        id: String,
        content_type: String,
        data: String,
    },
    Get {
        id: String,
    },
    Type {
        id: String,
    },
    Remove {
        id: String,
    },
}

fn handle(plugin: &str, request: Request) -> Result<Value, String> {
    let id = match &request {
        Request::Post { id, .. }
        | Request::Get { id }
        | Request::Type { id }
        | Request::Remove { id } => id,
    };
    if !valid_id(id) {
        return Err("附件 ID 无效".into());
    }
    let key = key(plugin, id);
    let reading = matches!(&request, Request::Get { .. } | Request::Type { .. });
    let _write = (!reading).then(|| WRITE.try_lock().map_err(|_| "附件暂时忙，请重试")).transpose()?;
    let _read = reading.then(|| FILES.read().unwrap());
    let dir = root()?;
    let mut index = load(&dir)?;
    match request {
        Request::Post { id, content_type, data } => {
            if index.contains_key(&key) {
                return Ok(json!({
                    "error": true, "name": "conflict", "message": "附件已存在", "id": id,
                }));
            }
            if !valid_mime(&content_type) {
                return Err("附件类型无效".into());
            }
            let bytes = STANDARD.decode(data).map_err(|_| "附件不是有效的 Base64 数据")?;
            if bytes.len() > BLOB_BYTES {
                return Err("单个附件最多 8 MiB".into());
            }
            let entry = Attachment {
                plugin: plugin.to_owned(), id: id.clone(), content_type,
                length: bytes.len(), md5: md5(&bytes)?, sha256: super::digest(&bytes),
            };
            index.insert(key, entry.clone());
            commit(&dir, &index, &[(entry, bytes)])?;
            Ok(json!({ "ok": true, "id": id }))
        }
        Request::Get { .. } => {
            let Some(entry) = index.get(&key) else { return Ok(Value::Null) };
            Ok(blob(entry)?.map_or(Value::Null, |bytes| Value::String(STANDARD.encode(bytes))))
        }
        Request::Type { .. } => Ok(index.get(&key).map_or(Value::Null, |entry| {
            json!({ "type": entry.content_type, "length": entry.length, "md5": entry.md5, "digest": format!("md5-{}", entry.md5) })
        })),
        Request::Remove { id } => {
            if index.remove(&key).is_some() {
                commit(&dir, &index, &[])?;
            }
            Ok(json!({ "ok": true, "id": id }))
        }
    }
}

pub fn serve(plugin: &str, bytes: &[u8]) -> (StatusCode, Vec<u8>) {
    if !hex(plugin, 64) {
        return (StatusCode::FORBIDDEN, Vec::new());
    }
    if bytes.len() > BLOB_BYTES.div_ceil(3) * 4 + 2048 {
        return (StatusCode::PAYLOAD_TOO_LARGE, Vec::new());
    }
    let Ok(request) = serde_json::from_slice(bytes) else {
        return (StatusCode::BAD_REQUEST, Vec::new());
    };
    match handle(plugin, request) {
        Ok(value) => (
            StatusCode::OK,
            serde_json::to_vec(&value).unwrap_or_default(),
        ),
        Err(error) => (
            StatusCode::BAD_REQUEST,
            serde_json::to_vec(&json!({ "error": error })).unwrap_or_default(),
        ),
    }
}
