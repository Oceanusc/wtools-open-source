use crate::plugins::api_error::ApiError;
use crate::platform;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, VecDeque}, fs, io::Read, path::{Path, PathBuf},
    sync::{Arc, Mutex, Weak}, time::{SystemTime, UNIX_EPOCH},
};
use tauri::{AppHandle, http::Response};

pub(super) const ROUTE: &str = "/_wtools/database";
const STORE_LIMIT: usize = 16 * 1024 * 1024;
const DOCUMENT_LIMIT: usize = 1024 * 1024;
static LOCKS: Mutex<BTreeMap<PathBuf, Weak<Mutex<()>>>> = Mutex::new(BTreeMap::new());
static CACHE: Mutex<VecDeque<CachedStore>> = Mutex::new(VecDeque::new());
const CACHE_ENTRIES: usize = 8;
const CACHE_BYTES: u64 = STORE_LIMIT as u64;

#[derive(Default, Deserialize, Serialize)]
struct Store {
    #[serde(default)]
    sequence: u64,
    migrated: bool,
    documents: BTreeMap<String, Value>,
    values: BTreeMap<String, Value>,
}

fn database_lock(path: &Path) -> Arc<Mutex<()>> {
    let mut locks = LOCKS.lock().unwrap();
    if let Some(lock) = locks.get(path).and_then(Weak::upgrade) { return lock; }
    locks.retain(|_, lock| lock.strong_count() > 0);
    let lock = Arc::new(Mutex::new(()));
    locks.insert(path.to_owned(), Arc::downgrade(&lock));
    lock
}

#[derive(PartialEq)]
struct FileStamp {
    bytes: u64,
    created: SystemTime,
    modified: SystemTime,
}

impl FileStamp {
    fn read(file: &fs::File) -> Option<Self> {
        let meta = file.metadata().ok()?;
        Some(Self { bytes: meta.len(), created: meta.created().ok()?, modified: meta.modified().ok()? })
    }
}

struct CachedStore {
    path: PathBuf,
    stamp: FileStamp,
    store: Store,
}

// Move the parsed store out while its database lock is held. Never hold CACHE during I/O.
fn take_cached(path: &Path) -> Option<CachedStore> {
    let mut cache = CACHE.lock().unwrap();
    let index = cache.iter().position(|entry| entry.path == path)?;
    cache.remove(index)
}

fn remember(entry: CachedStore) {
    let mut evicted = Vec::new();
    let mut cache = CACHE.lock().unwrap();
    let mut bytes = cache.iter().map(|item| item.stamp.bytes).sum::<u64>() + entry.stamp.bytes;
    while cache.len() >= CACHE_ENTRIES || bytes > CACHE_BYTES {
        let Some(old) = cache.pop_front() else { return };
        bytes -= old.stamp.bytes;
        evicted.push(old);
    }
    cache.push_back(entry);
    drop(cache);
}

pub(crate) fn release_cache() {
    let entries = std::mem::take(&mut *CACHE.lock().unwrap());
    drop(entries);
}

fn key(value: &str) -> Result<(), ApiError> {
    if value.is_empty() || value.len() > 1024 || value.chars().any(char::is_control) {
        return Err("记录标识必须为 1–1024 字节且不含控制字符".into());
    }
    Ok(())
}

fn conflict(id: &str) -> Value {
    json!({"error": true, "name": "conflict", "code": "ERR_CONFLICT", "message": "记录已被修改，请重新读取后重试", "id": id})
}

fn document_size(doc: &Value) -> Result<(), ApiError> {
    if !doc.is_object() { return Err("文档必须为 JSON 对象".into()); }
    if serde_json::to_vec(doc).map_err(ApiError::operation)?.len() > DOCUMENT_LIMIT { return Err(ApiError::limit("文档不能超过 1 MiB")); }
    Ok(())
}

fn validate(store: &Store) -> Result<(), ApiError> {
    for (id, doc) in &store.documents {
        key(id)?;
        document_size(doc)?;
        if doc["_id"].as_str() != Some(id.as_str()) || doc["_rev"].as_str().is_none_or(str::is_empty) {
            return Err(ApiError::new("ERR_DATA_CORRUPT", "数据库文档标识或修订号无效，已保留原文件"));
        }
    }
    for (id, value) in &store.values {
        key(id)?;
        if serde_json::to_vec(value).map_err(ApiError::operation)?.len() > DOCUMENT_LIMIT {
            return Err(ApiError::limit("单项设置不能超过 1 MiB"));
        }
    }
    Ok(())
}

fn apply(store: &mut Store, request: &Value) -> Result<(Value, bool), ApiError> {
    let op = request["op"].as_str().ok_or("缺少数据库操作")?;
    let id = request["id"].as_str().unwrap_or("");
    match op {
        "bulkDocs" => {
            let docs = request["docs"].as_array().filter(|docs| !docs.is_empty() && docs.len() <= 256)
                .ok_or("批量操作须包含 1–256 个文档")?;
            let mut changed = false;
            let mut results = Vec::with_capacity(docs.len());
            for doc in docs {
                let operation = if doc["_deleted"] == true {
                    json!({"op": "remove", "id": doc["_id"], "rev": doc["_rev"]})
                } else {
                    let mut doc = doc.clone();
                    if let Some(object) = doc.as_object_mut() { object.remove("_deleted"); }
                    json!({"op": "put", "doc": doc})
                };
                match apply(store, &operation) {
                    Ok((result, written)) => { results.push(result); changed |= written; }
                    Err(error) => results.push(json!({"error": true, "id": doc["_id"].as_str().unwrap_or(""), "code": error.code, "message": error.message})),
                }
            }
            Ok((json!(results), changed))
        }
        "migrate" => {
            if store.migrated { return Ok((json!(true), false)); }
            let docs = request["documents"].as_object().ok_or("无效的旧文档数据")?;
            let values = request["values"].as_object().ok_or("无效的旧设置数据")?;
            for (id, doc) in docs {
                key(id)?;
                document_size(doc)?;
                if doc["_id"].as_str() != Some(id.as_str()) || doc["_rev"].as_str().is_none_or(str::is_empty) {
                    return Err("旧文档标识或修订号无效，原始数据已保留".into());
                }
                store.documents.entry(id.clone()).or_insert_with(|| doc.clone());
            }
            for (id, value) in values {
                key(id)?;
                if serde_json::to_vec(value).map_err(ApiError::operation)?.len() > DOCUMENT_LIMIT {
                    return Err(ApiError::limit("旧设置超过 1 MiB，原始数据已保留"));
                }
                store.values.entry(id.clone()).or_insert_with(|| value.clone());
            }
            store.migrated = true;
            Ok((json!(true), true))
        }
        "migrationState" => Ok((json!(store.migrated), false)),
        "get" | "kvGet" => {
            key(id)?;
            let records = if op == "get" { &store.documents } else { &store.values };
            Ok((records.get(id).cloned().unwrap_or(Value::Null), false))
        }
        "put" => {
            let mut doc = request["doc"].clone();
            document_size(&doc)?;
            let stamp = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_nanos();
            let id = match doc.get("_id") {
                None => format!("doc-{stamp}-{}", super::digest(doc.to_string())),
                Some(Value::String(id)) => id.clone(),
                _ => return Err("文档 _id 必须为字符串".into()),
            };
            key(&id)?;
            let previous = store.documents.get(&id);
            if previous.is_some_and(|old| old["_rev"].as_str() != doc["_rev"].as_str())
                || (previous.is_none() && !doc["_rev"].is_null()) {
                return Ok((conflict(&id), false));
            }
            let generation = previous.and_then(|old| old["_rev"].as_str())
                .and_then(|rev| rev.split('-').next()?.parse::<u64>().ok()).unwrap_or(0)
                .checked_add(1).ok_or("文档修订次数超过上限")?;
            let rev = format!("{generation}-{}", super::digest(format!("{stamp}:{}", doc)));
            doc["_id"] = json!(id);
            doc["_rev"] = json!(rev);
            document_size(&doc)?;
            store.documents.insert(id.clone(), doc);
            Ok((json!({"ok": true, "id": id, "rev": rev}), true))
        }
        "remove" => {
            key(id)?;
            let Some(old) = store.documents.get(id) else { return Ok((json!({"ok": true, "id": id}), false)); };
            if old["_rev"].as_str() != request["rev"].as_str() {
                return Ok((conflict(id), false));
            }
            store.documents.remove(id);
            Ok((json!({"ok": true, "id": id}), true))
        }
        "kvSet" => {
            key(id)?;
            let value = request.get("value").ok_or("缺少设置值")?;
            if serde_json::to_vec(value).map_err(ApiError::operation)?.len() > DOCUMENT_LIMIT {
                return Err(ApiError::limit("单项设置不能超过 1 MiB"));
            }
            store.values.insert(id.to_owned(), value.clone());
            Ok((Value::Null, true))
        }
        "kvRemove" => {
            key(id)?;
            let changed = store.values.remove(id).is_some();
            Ok((Value::Null, changed))
        }
        _ => Err("不支持的数据库操作".into()),
    }
}

fn read_store(path: &Path, read_only: bool) -> Result<(Store, Option<FileStamp>), ApiError> {
    // Writes and sync always validate the current file, even if its timestamps were preserved.
    let cached = take_cached(path);
    let file = match fs::File::open(path) {
        Ok(file) => file,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok((Store::default(), None)),
        Err(e) => return Err(ApiError::io(e)),
    };
    let stamp = if read_only { FileStamp::read(&file) } else { None };
    if let Some(entry) = cached {
        if Some(&entry.stamp) == stamp.as_ref() { return Ok((entry.store, stamp)); }
    }
    let mut bytes = Vec::new();
    file.take((STORE_LIMIT + 1) as u64).read_to_end(&mut bytes).map_err(ApiError::io)?;
    if bytes.len() > STORE_LIMIT { return Err(ApiError::limit("插件数据库超过 16 MiB 上限")); }
    let store = serde_json::from_slice::<Store>(&bytes)
        .map_err(|e| ApiError::new("ERR_DATA_CORRUPT", format!("数据库损坏，已保留原文件：{e}")))?;
    validate(&store)?;
    Ok((store, stamp))
}

fn execute_with_change(path: &Path, request: &Value, publish: impl FnOnce(Value)) -> Result<Value, ApiError> {
    let lock = database_lock(path);
    let _guard = lock.lock().map_err(|_| "数据库写入锁不可用")?;
    let read_only = matches!(request["op"].as_str(), Some("get" | "kvGet" | "migrationState"));
    let (mut store, stamp) = read_store(path, read_only)?;
    let (result, changed) = apply(&mut store, request)?;
    if changed {
        store.sequence = store.sequence.checked_add(1).ok_or_else(|| ApiError::limit("数据库变更序号超过上限"))?;
        let bytes = serde_json::to_vec(&store).map_err(ApiError::operation)?;
        if bytes.len() > STORE_LIMIT { return Err(ApiError::limit("插件数据库超过 16 MiB 上限")); }
        fs::create_dir_all(path.parent().ok_or("无效的数据库目录")?).map_err(ApiError::io)?;
        platform::atomic_write(path, &bytes).map_err(ApiError::io)?;
        let op = request["op"].as_str().unwrap_or("");
        let scope = if op.starts_with("kv") { "storage" } else if op == "migrate" { "all" } else { "documents" };
        publish(json!({"scope": scope, "operation": op, "id": result.get("id").unwrap_or(&request["id"]), "rev": result.get("rev"), "sequence": store.sequence}));
    } else if let Some(stamp) = stamp {
        remember(CachedStore { path: path.to_owned(), stamp, store });
    }
    Ok(result)
}

fn snapshot_path(id: &str) -> Result<std::path::PathBuf, ApiError> {
    if !super::hex_hash(id) { return Err("无效的插件数据标识".into()); }
    Ok(platform::config_dir().map_err(ApiError::io)?.join("plugin-databases").join(format!("{id}.json")))
}

fn snapshot_value(store: &Store) -> Value { json!({"documents": store.documents, "values": store.values}) }

pub(crate) fn validate_snapshot(value: &Value) -> Result<(), String> {
    let check = || -> Result<(), ApiError> {
        let bytes = serde_json::to_vec(value).map_err(ApiError::operation)?;
        if bytes.len() > STORE_LIMIT - 1024 { return Err(ApiError::limit("同步数据库超过 16 MiB 上限")); }
        if !value["documents"].is_object() || !value["values"].is_object() { return Err("同步数据库结构无效".into()); }
        let store: Store = serde_json::from_value(json!({"migrated": true, "documents": value["documents"], "values": value["values"]}))
            .map_err(|_| "同步数据库结构无效")?;
        validate(&store)
    };
    check().map_err(|error| error.to_string())
}

pub(crate) fn snapshot(id: &str) -> Result<Value, String> {
    let get = || -> Result<Value, ApiError> {
        let path = snapshot_path(id)?;
        let lock = database_lock(&path);
        let _guard = lock.lock().map_err(|_| "数据库写入锁不可用")?;
        let (store, _) = read_store(&path, false)?;
        Ok(snapshot_value(&store))
    };
    get().map_err(|error| error.to_string())
}

pub(crate) fn replace_snapshot(app: &AppHandle, id: &str, source: &str, expected: &Value, next: &Value, permitted: impl Fn() -> bool) -> Result<(), String> {
    validate_snapshot(next)?;
    let replace = || -> Result<(), ApiError> {
        let path = snapshot_path(id)?;
        let lock = database_lock(&path);
        let _guard = lock.lock().map_err(|_| "数据库写入锁不可用")?;
        if !permitted() { return Err(ApiError::denied("同步期间窗口或权限已变化")); }
        let (mut store, _) = read_store(&path, false)?;
        if snapshot_value(&store) != *expected { return Err(ApiError::new("ERR_CONFLICT", "本地数据库在同步期间发生变化，请重试")); }
        store.documents = serde_json::from_value(next["documents"].clone()).map_err(ApiError::operation)?;
        store.values = serde_json::from_value(next["values"].clone()).map_err(ApiError::operation)?;
        store.migrated = true;
        store.sequence = store.sequence.checked_add(1).ok_or("数据库变更序号超过上限")?;
        let bytes = serde_json::to_vec(&store).map_err(ApiError::operation)?;
        if bytes.len() > STORE_LIMIT { return Err(ApiError::limit("数据库超过 16 MiB")); }
        fs::create_dir_all(path.parent().ok_or("数据库路径无效")?).map_err(ApiError::io)?;
        platform::atomic_write(&path, &bytes).map_err(ApiError::io)?;
        super::runtime::events::database_changed(app, id, json!({"scope":"all", "operation":"sync", "id":null,
            "rev":null, "sequence":store.sequence, "source":source}));
        Ok(())
    };
    replace().map_err(|error| error.to_string())
}

#[cfg(test)]
fn execute(path: &Path, request: &Value) -> Result<Value, ApiError> {
    execute_with_change(path, request, |_| {})
}

// Serialize borrowed documents directly into the protocol response. Even a list
// containing the same ID repeatedly cannot allocate an unbounded result tree.
fn documents_response(store: &Store, request: &Value) -> Result<Vec<u8>, ApiError> {
    const ID_LIMIT: usize = 4096;
    let options = &request["options"];
    if !options.is_null() && !options.is_object() { return Err("分页参数必须为对象".into()); }
    let offset = match options.get("offset") {
        None => 0,
        Some(value) => value.as_u64().ok_or("offset 必须为非负整数")? as usize,
    };
    let limit = match options.get("limit") {
        None => usize::MAX,
        Some(value) => value.as_u64().filter(|n| (1..=4096).contains(n))
            .ok_or("limit 须为 1–4096 的整数")? as usize,
    };
    let documents = &store.documents;
    let iter: Box<dyn Iterator<Item = &Value> + '_> = match &request["filter"] {
        Value::Null => Box::new(documents.values()),
        Value::String(prefix) => Box::new(documents.range(prefix.clone()..)
            .take_while(move |(id, _)| id.starts_with(prefix.as_str())).map(|(_, doc)| doc)),
        Value::Array(ids) => {
            if ids.len() > ID_LIMIT { return Err(ApiError::limit("单次最多查询 4096 个文档 ID，请分批读取")); }
            if ids.iter().any(|id| !id.is_string()) { return Err("文档 ID 列表无效".into()); }
            Box::new(ids.iter().filter_map(|id| documents.get(id.as_str()?)))
        }
        _ => return Err("allDocs 接受 ID 前缀或 ID 数组".into()),
    };
    let mut bytes = br#"{"value":["#.to_vec();
    for (index, doc) in iter.skip(offset).take(limit).enumerate() {
        if index != 0 { bytes.push(b','); }
        serde_json::to_writer(&mut bytes, doc).map_err(ApiError::operation)?;
        if bytes.len() + 2 > STORE_LIMIT {
            return Err(ApiError::limit("查询结果超过 16 MiB，请使用 offset 和 limit 分页读取"));
        }
    }
    bytes.extend_from_slice(b"]}");
    Ok(bytes)
}

fn read_documents(path: &Path, request: &Value) -> Result<Response<Vec<u8>>, ApiError> {
    let lock = database_lock(path);
    let _guard = lock.lock().map_err(|_| "数据库读取锁不可用")?;
    let (store, stamp) = read_store(path, true)?;
    let bytes = documents_response(&store, request);
    if let Some(stamp) = stamp {
        remember(CachedStore { path: path.to_owned(), stamp, store });
    }
    Response::builder().header("Content-Type", "application/json; charset=utf-8")
        .header("Cache-Control", "no-store").body(bytes?).map_err(ApiError::operation)
}

pub(super) fn serve(app: &AppHandle, label: &str, body: &[u8]) -> Response<Vec<u8>> {
    let result = (|| {
        let id = super::runtime::data_id(app, label).ok_or_else(ApiError::closed)?;
        let path = snapshot_path(&id)?;
        if body.len() > STORE_LIMIT { return Err(ApiError::limit("数据库请求超过 16 MiB 上限")); }
        let request: Value = serde_json::from_slice(body).map_err(|_| "无效的数据库请求")?;
        if request["op"] == "allDocs" { return read_documents(&path, &request); }
        execute_with_change(&path, &request, |mut event| {
            event["source"] = json!(label);
            super::runtime::events::database_changed(app, &id, event);
        }).map(|value| super::api_error::response(Ok(value)))
    })();
    result.unwrap_or_else(|error| super::api_error::response(Err(error)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_docs_pages_preserve_order_duplicates_and_bounds() {
        let mut store = Store::default();
        for id in ["a1", "a2", "b"] {
            store.documents.insert(id.into(), json!({"_id": id}));
        }
        let page = |request: Value| {
            let response = documents_response(&store, &request).unwrap();
            serde_json::from_slice::<Value>(&response).unwrap()["value"].clone()
        };
        assert_eq!(page(json!({"filter":"a","options":{"offset":1,"limit":2}})), json!([{"_id":"a2"}]));
        assert_eq!(page(json!({"filter":["b","absent","a1","a1"],"options":{"offset":1}})),
            json!([{"_id":"a1"},{"_id":"a1"}]));
        assert_eq!(page(json!({"options":{"offset":10}})), json!([]));
        assert!(documents_response(&store, &json!({"options":{"limit":0}})).is_err());
        assert_eq!(documents_response(&store, &json!({"filter":vec!["b";4097]})).unwrap_err().code, "ERR_LIMIT_EXCEEDED");
    }

    #[test]
    fn bulk_operations_keep_input_order_and_report_conflicts_without_losing_valid_items() {
        let mut store = Store::default();
        let (created, _) = apply(&mut store, &json!({"op":"put", "doc":{"_id":"note", "text":"original"}})).unwrap();
        let (result, changed) = apply(&mut store, &json!({"op":"bulkDocs", "docs":[
            {"_id":"note", "text":"stale"},
            {"_id":"new", "text":"created"},
            42,
            {"_id":"note", "_rev":created["rev"], "_deleted":true}
        ]})).unwrap();
        assert!(changed);
        assert_eq!(result[0]["code"], "ERR_CONFLICT");
        assert_eq!(result[1]["ok"], true);
        assert_eq!(result[2]["code"], "ERR_INVALID_ARGUMENT");
        assert_eq!(result[3]["ok"], true);
        assert!(!store.documents.contains_key("note"));
        assert_eq!(store.documents["new"]["text"], "created");
    }

    #[test]
    fn remote_snapshots_require_matching_document_ids_and_revisioned_records() {
        assert!(validate_snapshot(&json!({"documents":{}, "values":{"theme":"dark"}})).is_ok());
        assert!(validate_snapshot(&json!({"documents":{"a":{"_id":"other", "_rev":"1-a"}}, "values":{}})).is_err());
        assert!(validate_snapshot(&json!({"documents":{"a":{"_id":"a"}}, "values":{}})).is_err());
        assert!(validate_snapshot(&json!({"documents":{}, "values":[]})).is_err());
    }

    #[test]
    fn stale_updates_and_deletions_preserve_the_latest_document() {
        let mut store = Store::default();
        let (created, _) = apply(&mut store, &json!({"op": "put", "doc": {"_id": "note", "text": "first"}})).unwrap();
        let first_rev = created["rev"].clone();
        let (saved, _) = apply(&mut store, &json!({"op": "put", "doc": {"_id": "note", "_rev": first_rev, "text": "second"}})).unwrap();
        assert_eq!(saved["ok"], true);
        let (stale, changed) = apply(&mut store, &json!({"op": "put", "doc": {"_id": "note", "_rev": first_rev, "text": "lost"}})).unwrap();
        assert_eq!(stale["name"], "conflict");
        assert!(!changed);
        let (stale, _) = apply(&mut store, &json!({"op": "remove", "id": "note", "rev": first_rev})).unwrap();
        assert_eq!(stale["name"], "conflict");
        assert_eq!(store.documents["note"]["text"], "second");
    }

    #[test]
    fn migration_is_once_only_and_preserves_existing_disk_records() {
        let mut store = Store::default();
        apply(&mut store, &json!({"op": "kvSet", "id": "theme", "value": "new"})).unwrap();
        let request = json!({"op": "migrate", "values": {"theme": "old", "size": 4}, "documents": {"a": {"_id": "a", "_rev": "1-legacy"}}});
        apply(&mut store, &request).unwrap();
        assert_eq!(store.values["theme"], "new");
        store.documents.remove("a");
        apply(&mut store, &request).unwrap();
        assert!(!store.documents.contains_key("a"));
        assert_eq!(store.values["size"], 4);
    }

    #[test]
    fn concurrent_database_operations_share_only_their_own_lock() {
        let first = database_lock(Path::new("first.json"));
        let _guard = first.lock().unwrap();
        assert!(Arc::ptr_eq(&first, &database_lock(Path::new("first.json"))));
        assert!(database_lock(Path::new("second.json")).try_lock().is_ok());
    }

    #[test]
    fn cached_reads_follow_writes_external_changes_and_removal() {
        let root = std::env::temp_dir().join(format!("wtools-db-cache-{}", SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos()));
        let path = root.join("data.json");
        let get = json!({"op":"kvGet", "id":"theme"});
        let set = json!({"op":"kvSet", "id":"theme", "value":"dark"});
        execute(&path, &set).unwrap();
        assert_eq!(execute(&path, &get).unwrap(), "dark");
        assert_eq!(execute(&path, &get).unwrap(), "dark");
        execute(&path, &json!({"op":"kvSet", "id":"theme", "value":"light"})).unwrap();
        assert_eq!(execute(&path, &get).unwrap(), "light");
        fs::write(&path, b"invalid").unwrap();
        assert!(execute(&path, &get).is_err());
        assert!(execute(&path, &set).is_err());
        assert_eq!(fs::read(&path).unwrap(), b"invalid");
        fs::remove_file(&path).unwrap();
        execute(&path, &set).unwrap();
        assert_eq!(execute(&path, &get).unwrap(), "dark");
        fs::remove_file(&path).unwrap();
        assert!(execute(&path, &get).unwrap().is_null());
        fs::remove_dir(root).unwrap();
    }

    #[test]
    fn disk_records_survive_reopening_and_remain_isolated() {
        let root = std::env::temp_dir().join(format!("wtools-db-test-{}", SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos()));
        let first = root.join("first.json");
        let second = root.join("second.json");
        execute(&first, &json!({"op": "kvSet", "id": "key", "value": 42})).unwrap();
        assert_eq!(execute(&first, &json!({"op": "kvGet", "id": "key"})).unwrap(), 42);
        assert!(execute(&second, &json!({"op": "kvGet", "id": "key"})).unwrap().is_null());
        fs::remove_file(first).unwrap();
        fs::remove_dir(root).unwrap();
    }

    #[test]
    fn corrupt_store_is_never_replaced_with_empty_data() {
        let root = std::env::temp_dir().join(format!("wtools-db-corrupt-{}", SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos()));
        fs::create_dir(&root).unwrap();
        let path = root.join("data.json");
        fs::write(&path, b"{\"unrelated\":true}").unwrap();
        assert!(execute(&path, &json!({"op": "kvSet", "id": "key", "value": 42})).is_err());
        assert_eq!(fs::read(&path).unwrap(), b"{\"unrelated\":true}");
        fs::remove_file(path).unwrap();
        fs::remove_dir(root).unwrap();
    }

    #[test]
    fn changes_are_published_only_after_commit_and_never_for_conflicts() {
        let root = std::env::temp_dir().join(format!("wtools-db-changes-{}", SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos()));
        let path = root.join("data.json");
        let saved = execute_with_change(&path, &json!({"op": "put", "doc": {"_id": "note", "text": "saved"}}), |event| {
            assert_eq!(event["sequence"], 1);
            assert_eq!(event["scope"], "documents");
            let committed: Store = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
            assert_eq!(committed.documents["note"]["text"], "saved");
        }).unwrap();
        let stale = execute_with_change(&path, &json!({"op": "put", "doc": {"_id": "note", "text": "stale"}}), |_| panic!("conflict must not publish")).unwrap();
        assert_eq!(stale["code"], "ERR_CONFLICT");
        execute_with_change(&path, &json!({"op": "get", "id": "note"}), |_| panic!("read must not publish")).unwrap();
        execute_with_change(&path, &json!({"op": "remove", "id": "note", "rev": saved["rev"]}), |event| assert_eq!(event["sequence"], 2)).unwrap();
        fs::remove_file(path).unwrap();
        fs::remove_dir(root).unwrap();
    }
}
