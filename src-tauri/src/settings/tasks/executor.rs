use crate::{
    app::session::Session,
    launcher::{catalog, execution},
    plugins,
    settings::config::ScheduledTaskItem,
};
use std::sync::Mutex;
use tauri::{AppHandle, Emitter, Manager};

pub(super) async fn execute(app: &AppHandle, task: &ScheduledTaskItem) -> Result<(), String> {
    let handle = app.clone();
    let query = task.command.clone();
    let row =
        tauri::async_runtime::spawn_blocking(move || {
            let state = handle.state::<Mutex<Session>>();
            let load = state.lock().unwrap().catalog.entries().is_empty();
            let loaded = load.then(|| catalog::load().0);
            let session = state.lock().unwrap();
            let registry = handle.state::<Mutex<plugins::Registry>>();
            let registry = registry.lock().unwrap();
            let entries = loaded
                .as_deref()
                .unwrap_or_else(|| session.catalog.entries());
            if let Some(row) = catalog::managed_rows(entries, &session.prefs)
                .find(|(row, available)| *available && row.command_id() == Some(query.as_str()))
                .map(|(row, _)| row)
                .or_else(|| registry.row_by_command_id(&query))
            {
                return Ok(row);
            }
            let mut rows = catalog::search(entries, &session.prefs, &query, None);
            rows.extend(registry.rows(&query, None, &session.prefs, &[]));
            let exact: Vec<_> =
                rows.iter()
                    .filter(|row| {
                        row.title.eq_ignore_ascii_case(&query)
                            || row.command_id().is_some_and(|id| {
                                id == query
                                    || session.prefs.command_overrides.get(id).is_some_and(
                                        |options| {
                                            options
                                                .aliases
                                                .iter()
                                                .any(|alias| alias.eq_ignore_ascii_case(&query))
                                        },
                                    )
                            })
                    })
                    .cloned()
                    .collect();
            if exact.len() == 1 {
                return Ok(exact.into_iter().next().unwrap());
            }
            if exact.is_empty() && rows.len() == 1 {
                return Ok(rows.remove(0));
            }
            Err("目标指令不存在或有多个匹配，请填写唯一的指令名、别名或指令 ID".to_owned())
        })
        .await
        .map_err(|error| error.to_string())??;
    let enabled = app
        .state::<Mutex<Session>>()
        .lock()
        .unwrap()
        .prefs
        .modules
        .scheduled_tasks
        .iter()
        .any(|current| {
            current.id == task.id
                && current.enabled
                && current.command == task.command
                && current.cron == task.cron
        });
    if !enabled {
        return Err("任务已停用、移除或修改".into());
    }
    let outcome = execution::execute_row(row, app.clone()).await?;
    if outcome.open_clipboard_history {
        crate::launcher::window::show(app);
        let _ = app.emit("launcher-open-history", ());
    }
    Ok(())
}
