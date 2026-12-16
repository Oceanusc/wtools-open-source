use crate::{launcher::catalog, platform::icons, plugins, input::shortcuts, app::session::Session};
use serde::{Deserialize, Serialize};
use std::{collections::HashSet, sync::Mutex};
use tauri::{AppHandle, Emitter, Manager};

const PAGE_SIZE: usize = 30;

#[derive(Clone, Deserialize, PartialEq, Serialize)]
pub struct Override {
    pub enabled: bool,
    pub aliases: Vec<String>,
}

pub struct Definition {
    pub id: String,
    pub(crate) title: String,
    source: String,
    category: &'static str,
    rule_kind: String,
    pub available: bool,
    pub shortcut_supported: bool,
    icon: Option<String>,
    shell_icon_path: Option<String>,
}

impl Definition {
    pub fn plugin(
        id: String, title: &str, source: &str, rule_kind: &str, available: bool, icon: Option<String>,
    ) -> Self {
        Self {
            shortcut_supported: plugins::is_plugin_shortcut(&id),
            id,
            title: title.to_owned(),
            source: source.to_owned(),
            category: "plugin",
            rule_kind: rule_kind.to_owned(),
            available,
            icon,
            shell_icon_path: None,
        }
    }
}

fn definitions<'a>(entries: &'a [catalog::Entry], prefs: &'a crate::settings::preferences::Preferences, registry: &'a plugins::Registry) -> impl Iterator<Item = Definition> + 'a {
    catalog::managed_rows(entries, prefs).filter_map(|(row, available)| {
        let id = row.command_id()?.to_owned();
        let shortcut_supported = row.shortcut_key().is_some();
        let shell_icon_path = row.icon.is_none().then(|| row.shell_icon_path().map(str::to_owned)).flatten();
        let category = match row.kind {
            "app" => "app",
            "tool" => "tool",
            _ => "system",
        };
        Some(Definition {
            id,
            title: row.title,
            source: row.detail,
            category,
            rule_kind: "text".into(),
            available,
            shortcut_supported,
            icon: row.icon,
            shell_icon_path,
        })
    }).chain(registry.managed_commands())
}

pub fn find(session: &Session, registry: &plugins::Registry, id: &str) -> Option<Definition> {
    definitions(session.catalog.entries(), &session.prefs, registry).find(|command| command.id == id)
}

#[derive(Default, Serialize)]
pub struct CategoryCounts {
    all: usize,
    app: usize,
    system: usize,
    tool: usize,
    plugin: usize,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct DisplayCommand {
    id: String,
    title: String,
    source: String,
    category: &'static str,
    rule_kind: String,
    enabled: bool,
    available: bool,
    aliases: Vec<String>,
    shortcut: Option<String>,
    shortcut_supported: bool,
    copy_selection: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    icon: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    icon_sources: Option<Vec<icons::IconSource>>,
}

#[derive(Serialize)]
pub struct CommandCatalog {
    rows: Vec<DisplayCommand>,
    page: usize,
    pages: usize,
    total: usize,
    counts: CategoryCounts,
    loading: bool,
}

#[tauri::command]
pub async fn command_catalog(
    app: AppHandle, query: String, category: String, page: usize,
) -> Result<CommandCatalog, String> {
    tauri::async_runtime::spawn_blocking(move || load_catalog(&app, &query, &category, page))
        .await.map_err(|error| error.to_string())
}

fn load_catalog(app: &AppHandle, query: &str, category: &str, page: usize) -> CommandCatalog {
    let state = app.state::<Mutex<Session>>();
    let session = state.lock().unwrap();
    let prefs = session.prefs.ranking_snapshot();
    let entries = session.catalog.snapshot();
    let loading = session.catalog.is_loading();
    drop(session);
    let registry = app.state::<Mutex<plugins::Registry>>().lock().unwrap().search_snapshot();
    let query = catalog::shorten(query.trim(), 256);
    let lower = query.to_lowercase();
    let mut ids = HashSet::new();
    let mut counts = CategoryCounts::default();
    let mut commands: Vec<_> = definitions(&entries, &prefs, &registry)
        .filter(|command| {
            let matches_query = query.is_empty()
                || catalog::keyword_matches(&command.title, &query)
                || command.source.to_lowercase().contains(&lower)
                || prefs.alias_matches(&command.id, &query);
            if !matches_query || !ids.insert(command.id.clone()) {
                return false;
            }
            counts.all += 1;
            match command.category {
                "app" => counts.app += 1,
                "tool" => counts.tool += 1,
                "plugin" => counts.plugin += 1,
                _ => counts.system += 1,
            }
            category == "all" || command.category == category
        })
        .collect();
    commands.sort_unstable_by(|a, b| (&a.title, &a.source, &a.id).cmp(&(&b.title, &b.source, &b.id)));
    let total = commands.len();
    let pages = total.div_ceil(PAGE_SIZE).max(1);
    let page = page.clamp(1, pages);
    let rows = commands.into_iter().skip((page - 1) * PAGE_SIZE).take(PAGE_SIZE).map(|command| {
        let settings = prefs.command_overrides.get(&command.id);
        let icon_sources = command.icon.is_none()
            .then(|| command.shell_icon_path.as_deref().and_then(icons::sources))
            .flatten();
        DisplayCommand {
            title: catalog::shorten(&command.title, 180),
            source: catalog::shorten(&command.source, 320),
            category: command.category,
            rule_kind: command.rule_kind,
            enabled: settings.is_none_or(|options| options.enabled),
            available: command.available,
            aliases: settings.map_or_else(Vec::new, |options| options.aliases.clone()),
            shortcut: prefs.command_hotkeys.get(&command.id).cloned(),
            shortcut_supported: command.shortcut_supported,
            copy_selection: prefs.selection_shortcuts.contains(&command.id),
            icon: command.icon,
            icon_sources,
            id: command.id,
        }
    }).collect();
    CommandCatalog { rows, page, pages, total, counts, loading }
}

#[tauri::command]
pub fn set_command_options(app: AppHandle, id: String, options: Override) -> Result<(), String> {
    let mut aliases = Vec::new();
    let mut seen = HashSet::new();
    for alias in options.aliases {
        let alias = alias.trim();
        if alias.is_empty() || !seen.insert(alias.to_lowercase()) { continue; }
        if alias.chars().count() > 100 || alias.chars().any(char::is_control) || aliases.len() == 20 {
            return Err("请填写不超过 20 个别名，每项最多 100 个字符".into());
        }
        aliases.push(alias.to_owned());
    }

    let state = app.state::<Mutex<Session>>();
    let mut session = state.lock().unwrap();
    let registry = app.state::<Mutex<plugins::Registry>>();
    if find(&session, &registry.lock().unwrap(), &id).is_none() {
        return Err("这条指令已变更，请重新加载".into());
    }
    session.prefs
        .update(|prefs| {
            if options.enabled && aliases.is_empty() {
                prefs.command_overrides.remove(&id);
            } else {
                prefs.command_overrides.insert(id, Override { enabled: options.enabled, aliases });
            }
        })
        .map_err(|error| format!("无法保存指令设置：{error}"))?;
    session.search.invalidate_commands();
    drop(session);
    shortcuts::refresh_command_bindings(&app);
    let _ = app.emit("command-options-changed", ());
    Ok(())
}
