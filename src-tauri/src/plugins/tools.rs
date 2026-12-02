use super::{api_error::ApiError, archive::Package, permissions, runtime, Registry};
use serde_json::{json, Value};
use std::{collections::{HashMap, HashSet}, sync::{atomic::{AtomicU64, Ordering}, mpsc, Arc, LazyLock, Mutex}, time::{Duration, Instant}};
use tauri::{AppHandle, Manager};

pub(super) const ROUTE: &str = "/_wtools/tools";
struct Reply { owner: String, token: String, send: mpsc::SyncSender<Result<Value, String>> }
static PENDING: LazyLock<Mutex<HashMap<String, Reply>>> = LazyLock::new(|| Mutex::new(HashMap::new()));
static NEXT: AtomicU64 = AtomicU64::new(1);
static ACTIVE: LazyLock<Mutex<HashSet<String>>> = LazyLock::new(|| Mutex::new(HashSet::new()));
struct Active(String);
impl Drop for Active { fn drop(&mut self) { ACTIVE.lock().unwrap().remove(&self.0); } }

pub(super) fn busy(label: &str) -> bool { ACTIVE.lock().unwrap().contains(label) }
pub(super) fn cancel(label: &str) { PENDING.lock().unwrap().retain(|_, reply| reply.owner != label); }

pub(super) fn perform(app: &AppHandle, label: &str, body: &[u8]) -> Result<Value, ApiError> {
    if !runtime::is_running(app, label) { return Err(ApiError::closed()); }
    if body.len() > 128 * 1024 { return Err(ApiError::limit("工具结果超过 128 KiB")); }
    let request: Value = serde_json::from_slice(body).map_err(|_| "工具结果不是有效 JSON")?;
    let id = request["id"].as_str().ok_or("缺少工具请求标识")?;
    let token = request["token"].as_str().ok_or("缺少页面标识")?;
    if !runtime::events::page_current(label, token) { return Err(ApiError::new("ERR_PAGE_RELOADED", "工具页面已重新加载")); }
    let reply = {
        let mut pending = PENDING.lock().unwrap();
        if !pending.get(id).is_some_and(|reply| reply.owner == label && reply.token == token) { return Err(ApiError::denied("工具请求已结束或不属于当前页面")); }
        pending.remove(id).unwrap()
    };
    let result = if let Some(error) = request["error"].as_str() { Err(error.chars().take(2048).collect()) }
        else { Ok(request["result"].clone()) };
    let _ = reply.send.send(result);
    Ok(json!(true))
}

fn list(app: &AppHandle) -> Result<Value, String> {
    let state = app.state::<Mutex<Registry>>();
    let registry = state.lock().unwrap();
    let mut tools = Vec::new();
    for plugin in registry.installed.iter().filter(|plugin| plugin.available()) {
        if !permissions::plugin_allows(app, &plugin.manifest.name, "shell") { continue; }
        for tool in &plugin.manifest.tools {
            if tools.len() >= 512 { return Err("MCP 工具总数超过 512 个，请停用不需要的插件".into()); }
            tools.push(json!({"name":format!("wtools_{}_{}", plugin.id, tool.name),
                "description":format!("{}：{}", plugin.manifest.title(), tool.description), "inputSchema":tool.input_schema}));
        }
    }
    Ok(json!({"tools":tools}))
}

fn call(app: &AppHandle, name: &str, arguments: Value, active: &dyn Fn() -> bool) -> Result<Value, String> {
    if !arguments.is_object() || arguments.to_string().len() > 64 * 1024 { return Err("工具参数须为不超过 64 KiB 的 JSON 对象".into()); }
    let (installed, tool_name) = {
        let state = app.state::<Mutex<Registry>>();
        let registry = state.lock().unwrap();
        registry.installed.iter().filter(|plugin| plugin.available()).find_map(|plugin| {
            plugin.manifest.tools.iter().find(|tool| format!("wtools_{}_{}", plugin.id, tool.name) == name)
                .map(|tool| (plugin.clone(), tool.name.clone()))
        }).ok_or("工具不存在或插件已停用")?
    };
    if !active() || !permissions::plugin_allows(app, &installed.manifest.name, "shell") { return Err("MCP 服务或插件系统操作权限已关闭".into()); }
    let plugin_id = installed.id.clone();
    let label = runtime::label(&plugin_id);
    let active_call = {
        let mut calls = ACTIVE.lock().unwrap();
        if calls.len() >= 8 || !calls.insert(label.clone()) { return Err("工具正在执行，请稍后重试".into()); }
        Active(label.clone())
    };
    let package = Arc::new(Package::parse(&super::read_installed_archive(&installed)?)?);
    let existed = app.get_webview_window(&label).is_some();
    let keep_background = installed.main_push_enabled;
    let window = runtime::ensure_window(app, installed, package, None)?;
    let result = (|| -> Result<Value, String> {
        let ready_deadline = Instant::now() + Duration::from_secs(15);
        loop {
            if !active() || !runtime::is_running(app, &label) || !permissions::allows(app, &label, "shell") {
                return Err("MCP 服务、工具页面或插件权限已变化".into());
            }
            match runtime::events::wait_ready(&label, 100) {
                Ok(_) => break,
                Err(error) if error.code == "ERR_TIMEOUT" && Instant::now() < ready_deadline => {}
                Err(error) => return Err(error.to_string()),
            }
        }
        let token = runtime::events::page_token(&label).ok_or("工具页面未就绪")?;
        let (send, receive) = mpsc::sync_channel(1);
        let id = format!("tool-{}", NEXT.fetch_add(1, Ordering::Relaxed));
        {
            let mut pending = PENDING.lock().unwrap();
            if pending.len() >= 8 || pending.values().any(|reply| reply.owner == label) { return Err("工具正在执行，请稍后重试".into()); }
            pending.insert(id.clone(), Reply { owner:label.clone(), token:token.clone(), send });
        }
        let run = (|| -> Result<Value, String> {
            if !active() || !permissions::allows(app, &label, "shell") { return Err("MCP 服务或插件权限已关闭".into()); }
            runtime::events::enqueue(app, &label, json!({"type":"toolCall", "id":id, "name":tool_name, "arguments":arguments}))
                .map_err(|error| error.to_string())?;
            let deadline = Instant::now() + Duration::from_secs(30);
            loop {
                if !active() || !runtime::events::page_current(&label, &token) || !permissions::allows(app, &label, "shell") {
                    return Err("MCP 服务、工具页面或插件权限已变化，已取消等待".into());
                }
                match receive.recv_timeout(Duration::from_millis(100)) {
                    Ok(result) => return result,
                    Err(mpsc::RecvTimeoutError::Disconnected) => return Err("工具页面已关闭或重新加载".into()),
                    Err(mpsc::RecvTimeoutError::Timeout) if Instant::now() >= deadline => return Err("工具执行超过 30 秒，已取消等待".into()),
                    Err(_) => {}
                }
            }
        })();
        PENDING.lock().unwrap().remove(&id);
        if run.is_err() { let _ = runtime::events::enqueue(app, &label, json!({"type":"toolCancel", "id":id})); }
        run
    })();
    drop(active_call);
    if !existed && !keep_background { runtime::close_background(app, &plugin_id); }
    drop(window);
    result
}

pub(crate) fn dispatch(app: &AppHandle, request: &Value, active: &dyn Fn() -> bool) -> Option<Value> {
    let id = request.get("id").cloned().unwrap_or(Value::Null);
    let failure = |code, message: &str| Some(json!({"jsonrpc":"2.0", "id":id, "error":{"code":code,"message":message}}));
    if request["jsonrpc"] != "2.0" || !request.is_object() || !request["method"].is_string()
        || (!id.is_null() && !id.is_string() && !id.is_number()) {
        return failure(-32600, "Invalid Request");
    }
    if request.get("id").is_none() { return None; }
    let params = &request["params"];
    let result = match request["method"].as_str().unwrap_or("") {
        "initialize" => {
            let requested = params["protocolVersion"].as_str().unwrap_or("");
            let version = if matches!(requested, "2025-03-26" | "2025-06-18" | "2025-11-25") { requested } else { "2025-03-26" };
            Ok(json!({"protocolVersion":version, "capabilities":{"tools":{"listChanged":false}},
                "serverInfo":{"name":"WTools", "version":app.package_info().version.to_string()}}))
        }
        "ping" => Ok(json!({})),
        "tools/list" => list(app),
        "tools/call" => {
            let Some(name) = params["name"].as_str() else { return failure(-32602, "Missing tool name"); };
            let arguments = params.get("arguments").cloned().unwrap_or_else(|| json!({}));
            if !arguments.is_object() { return failure(-32602, "Tool arguments must be an object"); }
            let result = match call(app, name, arguments, active) {
                Ok(value) => json!({"content":[{"type":"text","text":value.to_string()}], "isError":false}),
                Err(error) => json!({"content":[{"type":"text","text":error}], "isError":true}),
            };
            Ok(result)
        }
        _ => return failure(-32601, "Method not found"),
    };
    match result {
        Ok(result) => Some(json!({"jsonrpc":"2.0", "id":id, "result":result})),
        Err(error) => failure(-32603, &error),
    }
}
