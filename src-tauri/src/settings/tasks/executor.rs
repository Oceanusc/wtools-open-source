use crate::{
    app::session::Session,
    launcher::{catalog::{self, ResultRow}, execution},
    plugins,
    settings::{config::ScheduledTaskItem, preferences::Preferences},
};
use std::sync::{Arc, Mutex};
use tauri::{AppHandle, Emitter, Manager};

pub(super) struct Targets {
    entries: Arc<[catalog::Entry]>,
    prefs: Preferences,
    registry: plugins::Registry,
}

impl Targets {
    pub fn snapshot(app: &AppHandle) -> Self {
        let state = app.state::<Mutex<Session>>();
        let (mut entries, prefs) = {
            let session = state.lock().unwrap();
            let entries = if session.catalog.is_loading() { Arc::default() } else { session.catalog.snapshot() };
            (entries, session.prefs.ranking_snapshot())
        };
        if entries.is_empty() { entries = catalog::load().0.into(); }
        let registry = app.state::<Mutex<plugins::Registry>>().lock().unwrap().search_snapshot();
        Self { entries, prefs, registry }
    }

    fn by_id(&self, id: &str) -> Option<ResultRow> {
        if !self.prefs.command_enabled(id) { return None; }
        catalog::command_by_id(&self.entries, &self.prefs, id)
            .or_else(|| self.registry.row_by_command_id(id))
    }

    // Search result limits, ranking and fuzzy matches must never select a scheduled action.
    pub fn resolve(&self, query: &str) -> Result<String, String> {
        if self.by_id(query).is_some() { return Ok(query.to_owned()); }
        let matches = |title: &str, id: &str| {
            self.prefs.command_enabled(id) && (title.eq_ignore_ascii_case(query)
                || self.prefs.command_overrides.get(id).is_some_and(|options| {
                    options.aliases.iter().any(|alias| alias.eq_ignore_ascii_case(query))
                }))
        };
        let local = catalog::managed_rows(&self.entries, &self.prefs).filter_map(|(row, available)| {
            let id = row.command_id()?;
            (available && matches(&row.title, id)).then(|| id.to_owned())
        });
        let plugins = self.registry.managed_commands().filter_map(|command| {
            (command.available && matches(&command.title, &command.id)
                && self.registry.row_by_command_id(&command.id).is_some()).then_some(command.id)
        });
        let mut ids = local.chain(plugins);
        let id = ids.next().ok_or("未找到可执行的指令，请检查名称、别名或指令 ID")?;
        if ids.any(|other| other != id) {
            return Err("存在同名指令，请使用「所有指令」中的指令 ID".into());
        }
        Ok(id)
    }
}

pub(super) enum Completion { Executed, Cancelled }

pub(super) async fn execute(app: &AppHandle, task: &ScheduledTaskItem) -> Result<Completion, String> {
    let handle = app.clone();
    let task = task.clone();
    let row = tauri::async_runtime::spawn_blocking(move || {
        let state = handle.state::<Mutex<Session>>();
        let unchanged = |item: &ScheduledTaskItem| item.id == task.id && item.enabled
            && item.command == task.command && item.cron == task.cron;
        let bound = state.lock().unwrap().prefs.modules.scheduled_tasks.iter()
            .find(|item| unchanged(item)).ok_or("任务已停用、移除或修改")?.command_id.clone();
        let targets = Targets::snapshot(&handle);
        let id = match &bound {
            Some(id) => id.clone(),
            None => targets.resolve(&task.command)?,
        };
        let row = targets.by_id(&id).ok_or("已绑定的指令不存在或已停用，请重新设置任务")?;
        let mut session = state.lock().unwrap();
        let index = session.prefs.modules.scheduled_tasks.iter()
            .position(|item| unchanged(item) && item.command_id == bound)
            .ok_or("任务已停用、移除或修改")?;
        // Bind pre-0.8.13 tasks on their first successful exact lookup.
        if bound.is_none() {
            session.prefs.update(|prefs| prefs.modules.scheduled_tasks[index].command_id = Some(id))?;
        }
        Ok::<_, String>(row)
    }).await.map_err(|error| error.to_string())??;
    let outcome = execution::execute_row(row, app.clone()).await?;
    if outcome.cancelled { return Ok(Completion::Cancelled); }
    if outcome.open_clipboard_history {
        crate::launcher::window::show(app);
        let _ = app.emit("launcher-open-history", ());
    }
    Ok(Completion::Executed)
}

#[test]
fn tasks_require_an_exact_unambiguous_enabled_target() {
    use crate::launcher::command_manager::Override;
    let mut targets = Targets {
        entries: Arc::from([]),
        prefs: Preferences::default(),
        registry: plugins::Registry::default(),
    };
    let id = "system-command:local-search";
    assert_eq!(targets.resolve("本地搜索").unwrap(), id);
    assert!(targets.resolve("本地搜").is_err());
    let alias = Override { enabled: true, aliases: vec!["my-alias".into()] };
    targets.prefs.command_overrides.insert(id.into(), alias.clone());
    assert_eq!(targets.resolve("MY-ALIAS").unwrap(), id);
    targets.prefs.command_overrides.insert("system-command:reload".into(), alias);
    assert!(targets.resolve("my-alias").is_err());
    targets.prefs.command_overrides.get_mut(id).unwrap().enabled = false;
    assert!(targets.by_id(id).is_none());
}
