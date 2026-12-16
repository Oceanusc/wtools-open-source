pub(crate) mod commands;
pub(crate) mod cron;
mod executor;
mod wakeup;

use super::{config::ScheduledTaskItem, debug::push_debug_log};
use crate::{app::session::Session, launcher::catalog};
use chrono::Local;
use std::{
    collections::HashSet,
    sync::{
        atomic::{AtomicBool, Ordering},
        Mutex,
    },
};
use tauri::{AppHandle, Emitter, Manager};

#[derive(Default)]
pub(crate) struct Scheduler {
    running: Mutex<HashSet<String>>,
    wakeup: wakeup::Wakeup,
}

struct RunningTask(AppHandle, String);

impl Drop for RunningTask {
    fn drop(&mut self) {
        self.0.state::<Scheduler>().running.lock().unwrap().remove(&self.1);
    }
}

pub(crate) fn start(app: AppHandle) {
    static STARTED: AtomicBool = AtomicBool::new(false);
    if STARTED.swap(true, Ordering::AcqRel) {
        return;
    }
    crate::plugins::schedules::start(app.clone());
    {
        let state = app.state::<Mutex<Session>>();
        let mut session = state.lock().unwrap();
        if session
            .prefs
            .modules
            .scheduled_tasks
            .iter()
            .any(|task| task.last_result.as_deref() == Some("执行中"))
        {
            if let Err(error) = session.prefs.update(|prefs| {
                for task in &mut prefs.modules.scheduled_tasks {
                    if task.last_result.as_deref() == Some("执行中") {
                        task.last_result = Some("上次执行因程序退出而中断".into());
                    }
                }
            }) {
                push_debug_log(&error);
            }
        }
        let mut compiled = Vec::new();
        for task in session
            .prefs
            .modules
            .scheduled_tasks
            .iter()
            .filter(|task| task.enabled)
        {
            match wakeup::CompiledTask::from_config(task) {
                Ok(entry) => compiled.extend(entry),
                Err(error) => {
                    push_debug_log(&format!("定时任务 {} 的 Cron 无效：{error}", task.name))
                }
            }
        }
        app.state::<Scheduler>().wakeup.replace(compiled);
    }
    crate::app::supervise("定时任务", move || loop {
        let scheduler = app.state::<Scheduler>();
        let (revision, tasks) = scheduler.wakeup.snapshot();
        let now = Local::now();
        let minute = now.timestamp().div_euclid(60);
        for compiled in tasks.iter() {
            if !compiled.schedule.matches(now) {
                continue;
            }
            let task = &compiled.task;
            if !app
                .state::<Scheduler>()
                .running
                .lock()
                .unwrap()
                .insert(task.id.clone())
            {
                continue;
            }
            let guard = RunningTask(app.clone(), task.id.clone());
            match claim(&app, task, minute) {
                Ok(true) => {
                    let worker_app = app.clone();
                    let task = task.clone();
                    tauri::async_runtime::spawn(async move {
                        let _guard = guard;
                        let runner = worker_app.clone();
                        let job = task.clone();
                        let result = tauri::async_runtime::spawn(async move {
                            executor::execute(&runner, &job).await
                        }).await.unwrap_or_else(|_| Err("任务异常中止，请检查命令后重试".into()));
                        finish(&worker_app, &task, minute, result);
                    });
                }
                result => {
                    if let Err(error) = result {
                        push_debug_log(&format!("定时任务保存失败：{error}"));
                    }
                }
            }
        }
        scheduler.wakeup.wait(revision, minute);
    });
}

fn due(task: &ScheduledTaskItem, minute: i64) -> bool {
    task.enabled && task.last_run_minute.is_none_or(|last| last < minute)
}

fn claim(app: &AppHandle, task: &ScheduledTaskItem, minute: i64) -> Result<bool, String> {
    let state = app.state::<Mutex<Session>>();
    let mut session = state.lock().unwrap();
    let current = session
        .prefs
        .modules
        .scheduled_tasks
        .iter()
        .find(|current| current.id == task.id);
    if !current.is_some_and(|current| {
        due(current, minute) && current.cron == task.cron && current.command == task.command
    }) {
        return Ok(false);
    }
    session.prefs.update(|prefs| {
        let current = prefs
            .modules
            .scheduled_tasks
            .iter_mut()
            .find(|current| current.id == task.id)
            .unwrap();
        current.last_run_minute = Some(minute);
        current.last_result = Some("执行中".into());
    })?;
    drop(session);
    let _ = app.emit("scheduled-tasks-changed", ());
    Ok(true)
}

fn finish(app: &AppHandle, task: &ScheduledTaskItem, minute: i64, result: Result<executor::Completion, String>) {
    let message = match result {
        Ok(executor::Completion::Executed) => "执行成功".to_owned(),
        Ok(executor::Completion::Cancelled) => "已取消".to_owned(),
        Err(error) => format!("执行失败：{error}"),
    };
    push_debug_log(&format!("定时任务 {}：{message}", task.name));
    let state = app.state::<Mutex<Session>>();
    let mut session = state.lock().unwrap();
    // Configuration edits carry forward the stored claim. Finish that run even
    // if its Cron or command changed while the worker was executing.
    if let Some(index) = session
        .prefs
        .modules
        .scheduled_tasks
        .iter()
        .position(|current| current.id == task.id && current.last_run_minute == Some(minute))
    {
        if let Err(error) = session.prefs.update(|prefs| {
            let current = &mut prefs.modules.scheduled_tasks[index];
            current.last_result = Some(catalog::shorten(&message, 1000));
        }) {
            push_debug_log(&format!("无法保存任务结果：{error}"));
        }
    }
    drop(session);
    let _ = app.emit("scheduled-tasks-changed", ());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn persisted_claim_prevents_repeat_after_restart_or_clock_rollback() {
        let mut task: ScheduledTaskItem = serde_json::from_str(
            r#"{"id":"old-task","name":"test","cron":"* * * * *","command":"test","enabled":true}"#,
        )
        .unwrap();
        assert!(due(&task, 100));
        task.last_run_minute = Some(100);
        let restored: ScheduledTaskItem =
            serde_json::from_slice(&serde_json::to_vec(&task).unwrap()).unwrap();
        assert!(!due(&restored, 100));
        assert!(!due(&restored, 99));
        assert!(due(&restored, 101));
        task.enabled = false;
        assert!(!due(&task, 101));
    }
}
