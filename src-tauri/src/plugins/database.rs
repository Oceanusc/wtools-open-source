use crate::plugins::api_error::ApiError;
use crate::platform;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{collections::BTreeMap, fs, io::Read, path::Path, sync::Mutex, time::{SystemTime, UNIX_EPOCH}};
use tauri::{AppHandle, http::Response};

pub(super) const ROUTE: &str = "/_wtools/database";
const STORE_LIMIT: usize = 16 * 1024 * 1024;
const DOCUMENT_LIMIT: usize = 1024 * 1024;
static WRITE: Mutex<()> = Mutex::new(());

#[derive(Default, Deserialize, Serialize)]
struct Store {
    #[serde(default)]
    sequence: u64,
    migrated: bool,
    documents: BTreeMap<String, Value>,
    values: BTreeMap<String, Value>,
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
        "allDocs" => {
            let filter = &request["filter"];
            let docs: Vec<_> = match filter {
                Value::Null => store.documents.values().cloned().collect(),
                Value::String(prefix) => store.documents.iter().filter(|(id, _)| id.starts_with(prefix)).map(|(_, doc)| doc.clone()).collect(),
                Value::Array(ids) => {
                    if ids.iter().any(|id| !id.is_string()) { return Err("文档 ID 列表无效".into()); }
                    ids.iter().filter_map(|id| store.documents.get(id.as_str().unwrap()).cloned()).collect()
                }
                _ => return Err("allDocs 接受 ID 前缀或 ID 数组".into()),
            };
            Ok((json!(docs), false))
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

fn read_store(path: &Path) -> Result<Store, ApiError> {
    let store = match fs::File::open(path) {
        Ok(file) => {
            let mut bytes = Vec::new();
            file.take((STORE_LIMIT + 1) as u64).read_to_end(&mut bytes).map_err(ApiError::io)?;
            if bytes.len() > STORE_LIMIT { return Err(ApiError::limit("插件数据库超过 16 MiB 上限")); }
            serde_json::from_slice::<Store>(&bytes).map_err(|e| ApiError::new("ERR_DATA_CORRUPT", format!("数据库损坏，已保留原文件：{e}")))?
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Store::default(),
        Err(e) => return Err(ApiError::io(e)),
    };
    validate(&store)?;
    Ok(store)
}

fn execute_with_change(path: &Path, request: &Value, publish: impl FnOnce(Value)) -> Result<Value, ApiError> {
    let _guard = WRITE.lock().map_err(|_| "数据库写入锁不可用")?;
    let mut store = read_store(path)?;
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
        let _guard = WRITE.lock().map_err(|_| "数据库写入锁不可用")?;
        Ok(snapshot_value(&read_store(&snapshot_path(id)?)?))
    };
    get().map_err(|error| error.to_string())
}

pub(crate) fn replace_snapshot(app: &AppHandle, id: &str, source: &str, expected: &Value, next: &Value, permitted: impl Fn() -> bool) -> Result<(), String> {
    validate_snapshot(next)?;
    let replace = || -> Result<(), ApiError> {
        let _guard = WRITE.lock().map_err(|_| "数据库写入锁不可用")?;
        if !permitted() { return Err(ApiError::denied("同步期间窗口或权限已变化")); }
        let path = snapshot_path(id)?;
        let mut store = read_store(&path)?;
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

pub(super) fn serve(app: &AppHandle, label: &str, body: &[u8]) -> Response<Vec<u8>> {
    let result = (|| {
        let id = super::runtime::data_id(app, label).ok_or_else(ApiError::closed)?;
        if !super::hex_hash(&id) { return Err("无效的插件数据标识".into()); }
        if body.len() > STORE_LIMIT { return Err(ApiError::limit("数据库请求超过 16 MiB 上限")); }
        let request = serde_json::from_slice(body).map_err(|_| "无效的数据库请求")?;
        let path = platform::config_dir().map_err(ApiError::operation)?.join("plugin-databases").join(format!("{id}.json"));
        execute_with_change(&path, &request, |mut event| {
            event["source"] = json!(label);
            super::runtime::events::database_changed(app, &id, event);
        })
    })();
    super::api_error::response(result)
}

#[cfg(test)]
mod tests {
    use super::*;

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
