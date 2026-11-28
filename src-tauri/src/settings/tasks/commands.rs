use super::{wakeup::CompiledTask, Scheduler};
use crate::{app::session::Session, settings::config::ScheduledTaskItem};
use std::{collections::HashSet, sync::Mutex};
use tauri::State;

#[tauri::command]
pub(crate) fn settings_scheduled_tasks(
    state: State<'_, Mutex<Session>>,
    scheduler: State<'_, Scheduler>,
    tasks: Option<Vec<ScheduledTaskItem>>,
) -> Result<Vec<ScheduledTaskItem>, String> {
    let mut session = state.lock().unwrap();
    let Some(mut tasks) = tasks else {
        return Ok(session.prefs.modules.scheduled_tasks.clone());
    };
    if tasks.len() > 128 {
        return Err("最多配置 128 个定时任务".into());
    }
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
        let previous = session
            .prefs
            .modules
            .scheduled_tasks
            .iter()
            .find(|old| old.id == task.id);
        task.last_run_minute = previous.and_then(|old| old.last_run_minute);
        task.last_result = previous.and_then(|old| old.last_result.clone());
        compiled.extend(CompiledTask::from_config(task)?);
    }
    session
        .prefs
        .update(|prefs| prefs.modules.scheduled_tasks = tasks.clone())?;
    scheduler.wakeup.replace(compiled);
    Ok(tasks)
}
