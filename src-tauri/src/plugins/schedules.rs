use super::{api_error::ApiError, archive::Package, runtime, Registry};
use chrono::{DateTime, Local};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{collections::{HashMap, HashSet}, fs, io::Read, sync::{atomic::{AtomicU64, Ordering}, mpsc, Arc, Condvar, LazyLock, Mutex}, time::Duration};
use tauri::{AppHandle, Manager};
use tauri_plugin_dialog::{DialogExt, MessageDialogButtons};

pub(super) const ROUTE: &str = "/_wtools/plugin-schedules";
const STORE_LIMIT: usize = 512 * 1024;
static NEXT: AtomicU64 = AtomicU64::new(1);
#[derive(Clone, Deserialize, Serialize)]
#[serde(untagged)]
enum Trigger { Once(i64), Cron { cron: String, #[serde(rename = "startTime")] start: Option<i64>, #[serde(rename = "endTime")] end: Option<i64> } }
#[derive(Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct Task {
    plugin: String, code: String, label: String, trigger: Trigger, enabled: bool,
    #[serde(default)] last_run_minute: Option<i64>,
    #[serde(default)] in_flight: Option<String>,
    #[serde(default)] last_result: Option<String>,
    #[serde(default)] success_count: u64,
    #[serde(default)] failure_count: u64,
}
#[derive(Default)]
struct Engine { loaded: bool, tasks: Vec<Task>, error: Option<String> }
static ENGINE: LazyLock<(Mutex<Engine>, Condvar)> = LazyLock::new(|| (Mutex::new(Engine::default()), Condvar::new()));
struct Reply { owner: String, send: mpsc::SyncSender<Result<(), String>> }
static REPLIES: LazyLock<Mutex<HashMap<String, Reply>>> = LazyLock::new(|| Mutex::new(HashMap::new()));

pub(super) fn busy(label: &str) -> bool { REPLIES.lock().unwrap().values().any(|reply| reply.owner == label) }

fn validate_trigger(trigger: &Trigger) -> Result<(), ApiError> {
    match trigger {
        Trigger::Once(time) if *time > 0 => Ok(()),
        Trigger::Cron { cron, start, end } => {
            crate::settings::tasks::cron::Schedule::parse(cron).map_err(ApiError::operation)?;
            if start.zip(*end).is_some_and(|(start, end)| start >= end) { return Err("任务结束时间必须晚于开始时间".into()); }
            Ok(())
        }
        _ => Err("无效的一次性任务时间".into()),
    }
}

fn load() -> Result<Vec<Task>, ApiError> {
    let path = super::folder().map_err(ApiError::operation)?.join("schedules.json");
    let file = match fs::File::open(path) { Ok(file) => file, Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()), Err(e) => return Err(ApiError::io(e)) };
    let mut bytes = Vec::new();
    file.take((STORE_LIMIT + 1) as u64).read_to_end(&mut bytes).map_err(ApiError::io)?;
    if bytes.len() > STORE_LIMIT { return Err(ApiError::limit("插件任务数据超过 512 KiB")); }
    let tasks: Vec<Task> = serde_json::from_slice(&bytes).map_err(|_| ApiError::new("ERR_DATA_CORRUPT", "插件任务数据损坏，原文件已保留"))?;
    let mut keys = HashSet::new();
    if tasks.len() > 128 { return Err(ApiError::limit("插件任务超过 128 项")); }
    for task in &tasks {
        if !super::hex_hash(&task.plugin) || task.code.is_empty() || task.code.len() > 128 || !keys.insert((&task.plugin, &task.code)) { return Err("插件任务记录无效".into()); }
        validate_trigger(&task.trigger)?;
    }
    Ok(tasks)
}

fn commit(engine: &mut Engine, tasks: Vec<Task>) -> Result<(), ApiError> {
    let bytes = serde_json::to_vec(&tasks).map_err(ApiError::operation)?;
    if bytes.len() > STORE_LIMIT { return Err(ApiError::limit("插件任务数据超过 512 KiB")); }
    let root = super::folder().map_err(ApiError::operation)?;
    fs::create_dir_all(&root).map_err(ApiError::io)?;
    crate::platform::atomic_write(&root.join("schedules.json"), &bytes).map_err(ApiError::io)?;
    engine.tasks = tasks;
    ENGINE.1.notify_all();
    Ok(())
}

fn ensure(engine: &mut Engine) -> Result<(), ApiError> {
    if !engine.loaded {
        engine.loaded = true;
        match load() {
            Ok(mut tasks) => {
                let interrupted = tasks.iter_mut().filter(|task| task.in_flight.is_some()).map(|task| {
                    task.in_flight = None;
                    task.last_result = Some("上次执行因宿主退出而中断".into());
                    task.failure_count = task.failure_count.saturating_add(1);
                }).count();
                if interrupted > 0 {
                    if let Err(error) = commit(engine, tasks) { engine.error = Some(error.to_string()); }
                } else { engine.tasks = tasks; }
            }
            Err(error) => engine.error = Some(error.to_string()),
        }
    }
    if let Some(error) = &engine.error { return Err(ApiError::new("ERR_DATA_CORRUPT", error.clone())); }
    Ok(())
}

fn due(task: &Task, now: DateTime<Local>) -> bool {
    if !task.enabled || task.in_flight.is_some() || task.last_run_minute.is_some_and(|minute| minute >= now.timestamp().div_euclid(60)) { return false; }
    match &task.trigger {
        Trigger::Once(time) => *time <= now.timestamp_millis(),
        Trigger::Cron { cron, start, end } => start.is_none_or(|time| now.timestamp_millis() >= time)
            && end.is_none_or(|time| now.timestamp_millis() < time)
            && crate::settings::tasks::cron::Schedule::parse(cron).is_ok_and(|schedule| schedule.matches(now)),
    }
}

pub(crate) fn start(app: AppHandle) {
    crate::app::supervise("插件调度", move || loop {
        let candidates: Vec<_> = app.state::<Mutex<Registry>>().lock().unwrap().installed.iter().filter(|p| p.available()).map(|p| (p.id.clone(),p.manifest.name.clone())).collect();
        let allowed: HashSet<_> = candidates.into_iter().filter(|(_,name)| super::permissions::plugin_allows(&app,name,"shell")).map(|(id,_)|id).collect();
        let now = Local::now();
        let mut engine = ENGINE.0.lock().unwrap();
        if ensure(&mut engine).is_err() || !engine.tasks.iter().any(|task| task.enabled) {
            drop(ENGINE.1.wait_timeout(engine, Duration::from_secs(60)).unwrap());
            continue;
        }
        let mut next = engine.tasks.clone();
        let mut claimed = Vec::new();
        let mut changed = false;
        for index in 0..next.len() {
            if matches!(&next[index].trigger, Trigger::Cron { end: Some(end), .. } if now.timestamp_millis() >= *end) && next[index].enabled {
                next[index].enabled = false; changed = true;
            }
            if !allowed.contains(&next[index].plugin) || !due(&next[index], now) { continue; }
            if next.iter().filter(|task| task.in_flight.is_some()).count() >= 4 || next.iter().any(|task| task.plugin == next[index].plugin && task.in_flight.is_some()) { continue; }
            let task = &mut next[index];
            task.in_flight = Some(format!("{}-{}", now.timestamp_millis(), NEXT.fetch_add(1, Ordering::Relaxed)));
            task.last_run_minute = Some(now.timestamp().div_euclid(60));
            task.last_result = Some("执行中".into());
            if matches!(task.trigger, Trigger::Once(_)) { task.enabled = false; }
            claimed.push(task.clone()); changed = true;
        }
        if changed {
            if let Err(error) = commit(&mut engine, next) { crate::settings::debug::push_debug_log(&format!("插件任务保存失败：{error}")); claimed.clear(); }
        }
        drop(engine);
        for task in claimed {
            let handle = app.clone();
            tauri::async_runtime::spawn_blocking(move || {
                let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| execute(&handle, &task)))
                    .unwrap_or_else(|_| Err(ApiError::operation("插件任务异常中止，请检查插件日志")));
                let mut engine = ENGINE.0.lock().unwrap();
                let mut next = engine.tasks.clone();
                if let Some(current) = next.iter_mut().find(|current| current.plugin == task.plugin && current.code == task.code && current.in_flight == task.in_flight) {
                    current.in_flight = None;
                    if result.is_ok() { current.success_count = current.success_count.saturating_add(1); }
                    else { current.failure_count = current.failure_count.saturating_add(1); }
                    current.last_result = Some(match result { Ok(()) => "执行成功".into(), Err(error) => format!("执行失败：{error}").chars().take(1000).collect() });
                    if let Err(error) = commit(&mut engine, next) { crate::settings::debug::push_debug_log(&format!("插件任务结果保存失败：{error}")); }
                }
            });
        }
        let engine = ENGINE.0.lock().unwrap();
        drop(ENGINE.1.wait_timeout(engine, Duration::from_secs(1)).unwrap());
    });
}

fn execute(app: &AppHandle, task: &Task) -> Result<(), ApiError> {
    let installed = app.state::<Mutex<Registry>>().lock().unwrap().installed.iter().find(|plugin| plugin.id == task.plugin && plugin.available()).cloned().ok_or_else(ApiError::closed)?;
    let package = Arc::new(Package::parse(&super::read_installed_archive(&installed).map_err(ApiError::operation)?).map_err(ApiError::operation)?);
    let keep_background = installed.main_push_enabled;
    let window = runtime::ensure_window(app, installed, package, None).map_err(ApiError::operation)?;
    let label = window.label().to_owned();
    let result = (|| {
        if !super::permissions::allows(app, &label, "shell") { return Err(ApiError::denied("插件未获后台任务的系统操作权限")); }
        runtime::events::wait_ready(&label, 15_000)?;
        if !super::permissions::allows(app, &label, "shell") { return Err(ApiError::denied("任务执行前权限已撤销")); }
        let run = task.in_flight.clone().ok_or("缺少任务执行标识")?;
        let (send, receive) = mpsc::sync_channel(1);
        REPLIES.lock().unwrap().insert(run.clone(), Reply { owner: label.clone(), send });
        let sent = runtime::events::enqueue(app, &label, json!({"type":"scheduleTrigger", "runId":run, "code":task.code}));
        let result = sent.and_then(|_| receive.recv_timeout(Duration::from_secs(30)).map_err(|error| match error { mpsc::RecvTimeoutError::Timeout => ApiError::new("ERR_TIMEOUT", "插件任务处理超时"), mpsc::RecvTimeoutError::Disconnected => ApiError::closed() })?.map_err(ApiError::operation));
        REPLIES.lock().unwrap().remove(&run);
        result
    })();
    if !keep_background { runtime::close_background(app, &task.plugin); }
    result
}

pub(super) fn cancel(label: &str) {
    REPLIES.lock().unwrap().retain(|_, reply| reply.owner != label);
}

pub(super) fn perform(app: &AppHandle, label: &str, body: &[u8]) -> Result<Value, ApiError> {
    let id = runtime::data_id(app, label).ok_or_else(ApiError::closed)?;
    if body.len() > 16 * 1024 { return Err(ApiError::limit("任务请求超过 16 KiB")); }
    let request: Value = serde_json::from_slice(body).map_err(|_| "无效的插件任务请求")?;
    if request["op"] == "complete" {
        let run = request["runId"].as_str().ok_or("缺少任务执行标识")?;
        let mut replies = REPLIES.lock().unwrap();
        if !replies.get(run).is_some_and(|reply| reply.owner == label) { return Err(ApiError::new("ERR_NOT_FOUND", "任务已结束")); }
        let reply = replies.remove(run).unwrap();
        let result = if request["success"] == true { Ok(()) } else { Err(request["error"].as_str().unwrap_or("任务处理失败").chars().take(1000).collect()) };
        let _ = reply.send.try_send(result);
        return Ok(json!(true));
    }
    if !super::permissions::allows(app, label, "shell") { return Err(ApiError::denied("插件未获任务权限")); }
    if request["op"] == "request" {
        if !runtime::interactive(app, label) { return Err(ApiError::denied("请激活插件窗口后请求创建任务")); }
        let code = request["schedule"]["code"].as_str().filter(|s| !s.is_empty() && s.len() <= 128 && !s.chars().any(char::is_control)).ok_or("任务 code 须为 1–128 字节且不能包含控制字符")?.to_owned();
        let title = request["schedule"]["label"].as_str().filter(|s| !s.trim().is_empty() && s.len() <= 256).ok_or("任务名称不能为空或超过 256 字节")?.to_owned();
        let trigger: Trigger = serde_json::from_value(request["schedule"]["trigger"].clone()).map_err(|_| "无效的任务触发条件")?;
        validate_trigger(&trigger)?;
        if matches!(trigger, Trigger::Once(time) if time <= Local::now().timestamp_millis()) { return Err("一次性任务时间必须在未来".into()); }
        if matches!(&trigger, Trigger::Cron { end:Some(end),.. } if *end <= Local::now().timestamp_millis()) { return Err("重复任务的结束时间必须在未来".into()); }
        let window = app.get_webview_window(label).ok_or_else(ApiError::closed)?;
        let description = match &trigger { Trigger::Once(time) => DateTime::from_timestamp_millis(*time).ok_or("无效的任务时间")?.with_timezone(&Local).to_string(), Trigger::Cron { cron, .. } => format!("Cron：{cron}（本地时间）") };
        let (plugin_title,plugin_name) = app.state::<Mutex<Registry>>().lock().unwrap().installed.iter().find(|plugin|plugin.id==id).map(|plugin|(plugin.manifest.title().to_owned(),plugin.manifest.name.clone())).ok_or_else(ApiError::closed)?;
        let question = format!("{plugin_title}（{plugin_name}）请求创建或替换后台任务：\n\n{title}\n{description}\n\n任务仅在 WTools 运行期间执行。是否允许？");
        if !app.dialog().message(question).title("允许插件定时任务").parent(&window).buttons(MessageDialogButtons::OkCancelCustom("允许".into(), "取消".into())).blocking_show() { return Ok(json!(false)); }
        if !runtime::is_running(app, label) || !super::permissions::allows(app, label, "shell") { return Err(ApiError::denied("插件已关闭或权限已撤销")); }
        let mut engine = ENGINE.0.lock().unwrap(); ensure(&mut engine)?;
        if engine.tasks.iter().any(|task| task.plugin == id && task.code == code && task.in_flight.is_some()) { return Err("任务执行中，请等待结束后再修改".into()); }
        if !engine.tasks.iter().any(|task| task.plugin == id && task.code == code) && (engine.tasks.len() >= 128 || engine.tasks.iter().filter(|task| task.plugin == id).count() >= 16) { return Err(ApiError::limit("每插件最多 16 项任务，宿主合计最多 128 项")); }
        let mut next = engine.tasks.clone(); next.retain(|task| task.plugin != id || task.code != code);
        next.push(Task { plugin:id, code, label:title, trigger, enabled:true, last_run_minute:None, in_flight:None, last_result:None, success_count:0, failure_count:0 });
        commit(&mut engine, next)?;
        return Ok(json!(true));
    }
    let mut engine = ENGINE.0.lock().unwrap(); ensure(&mut engine)?;
    if request["op"] == "get" { return Ok(json!(engine.tasks.iter().filter(|task| task.plugin == id).collect::<Vec<_>>())); }
    if request["op"] == "remove" {
        let code = request["code"].as_str().ok_or("缺少任务 code")?;
        if engine.tasks.iter().any(|task| task.plugin == id && task.code == code && task.in_flight.is_some()) { return Err("任务执行中，请等待结束后再移除".into()); }
        let mut next = engine.tasks.clone(); next.retain(|task| task.plugin != id || task.code != code);
        commit(&mut engine, next)?; return Ok(json!(true));
    }
    Err("不支持的任务操作".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn persisted_claim_blocks_duplicate_runs_and_clock_rollback() {
        let now=Local::now();
        let mut task=Task {plugin:"test".into(),code:"once".into(),label:"once".into(),trigger:Trigger::Once(now.timestamp_millis()-1),enabled:true,last_run_minute:None,in_flight:None,last_result:None,success_count:0,failure_count:0};
        assert!(due(&task,now));
        task.last_run_minute=Some(now.timestamp().div_euclid(60));
        let restored:Task=serde_json::from_value(json!(task)).unwrap();
        assert!(!due(&restored,now));
        task.last_run_minute=Some(now.timestamp().div_euclid(60)+1);
        assert!(!due(&task,now));
        assert!(validate_trigger(&Trigger::Cron {cron:"invalid".into(),start:None,end:None}).is_err());
    }
}
