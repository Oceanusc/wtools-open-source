use super::{wakeup::CompiledTask, Scheduler};
use crate::{app::session::Session, settings::config::ScheduledTaskItem};
use std::{collections::HashSet, sync::Mutex};
use tauri::{AppHandle, Manager};

#[tauri::command]
pub(crate) async fn settings_scheduled_tasks(
    app: AppHandle,
    tasks: Option<Vec<ScheduledTaskItem>>,
) -> Result<Vec<ScheduledTaskItem>, String> {
    tauri::async_runtime::spawn_blocking(move || save_tasks(&app, tasks))
        .await.map_err(|error| error.to_string())?
}

fn save_tasks(app: &AppHandle, tasks: Option<Vec<ScheduledTaskItem>>) -> Result<Vec<ScheduledTaskItem>, String> {
    let state = app.state::<Mutex<Session>>();
    let session = state.lock().unwrap();
    let Some(mut tasks) = tasks else {
        return Ok(session.prefs.modules.scheduled_tasks.clone());
    };
    if tasks.len() > 128 {
        return Err("最多配置 128 个定时任务".into());
    }
    let previous_tasks = session.prefs.modules.scheduled_tasks.clone();
    drop(session);
    let mut targets = None;
    let mut ids = HashSet::new();
    let mut compiled = Vec::new();
    for task in &mut tasks {
        task.name = task.name.trim().to_owned();
        task.command = task.command.trim().to_owned();
        if task.id.is_empty()
            || !ids.insert(task.id.clone())
            || task.id.len() > 128
            || task.name.is_empty()
            || task.name.len() > 256
            || task.command.is_empty()
            || task.command.len() > 4096
        {
            return Err("任务标识、名称或指令无效，标识必须唯一".into());
        }
        let previous = previous_tasks.iter().find(|old| old.id == task.id && old.command == task.command);
        task.command_id = match previous {
            Some(old) if old.command_id.is_some() || !task.enabled || old.enabled => old.command_id.clone(),
            _ if task.enabled => Some(targets.get_or_insert_with(|| super::executor::Targets::snapshot(app))
                .resolve(&task.command).map_err(|error| format!("{}：{error}", task.name))?),
            _ => None,
        };
        compiled.extend(CompiledTask::from_config(task)?);
    }
    let mut session = state.lock().unwrap();
    for task in &mut tasks {
        let previous = session.prefs.modules.scheduled_tasks.iter().find(|old| old.id == task.id);
        if let Some(old) = previous.filter(|old| old.command == task.command && old.command_id.is_some()) {
            task.command_id.clone_from(&old.command_id);
        }
        task.last_run_minute = previous.and_then(|old| old.last_run_minute);
        task.last_result = previous.and_then(|old| old.last_result.clone());
    }
    session
        .prefs
        .update(|prefs| prefs.modules.scheduled_tasks = tasks.clone())?;
    app.state::<Scheduler>().wakeup.replace(compiled);
    Ok(tasks)
}
