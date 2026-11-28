use crate::{
    launcher::catalog::{self, Action, Payload, ResultRow},
    clipboard::history, platform::icons,
    clipboard::commands::ClipboardTag,
    plugins::{self, main_push::MainPushState},
    settings::preferences::Preferences,
    app::session::Session,
};
use serde::Serialize;
use std::{
    sync::{LazyLock, Mutex},
    time::Instant,
};
use tauri::{AppHandle, Manager, State};

#[derive(Default)]
pub(crate) struct SearchState {
    rows: Vec<ResultRow>,
    revision: u32,
    pub(crate) main_push: MainPushState,
}

impl SearchState {
    pub(crate) fn revision(&self) -> u32 {
        self.revision
    }

    pub(crate) fn row(&self, revision: u32, index: usize) -> Result<&ResultRow, String> {
        if self.revision != revision {
            return Err("搜索结果已刷新，请重新选择".into());
        }
        self.rows.get(index).ok_or_else(|| "找不到所选结果".into())
    }

    pub(crate) fn clear_rows(&mut self) {
        self.rows.clear();
        self.revision = self.revision.wrapping_add(1);
    }

    pub(crate) fn release_memory(&mut self) {
        self.rows = Vec::new();
        self.main_push = MainPushState::default();
        self.revision = self.revision.wrapping_add(1);
    }

    pub(crate) fn invalidate_commands(&mut self) {
        self.revision = self.revision.wrapping_add(1);
        self.main_push.clear_results();
    }

    fn replace(&mut self, rows: Vec<ResultRow>, query: Option<String>) {
        self.rows = rows;
        self.revision = self.revision.wrapping_add(1);
        self.main_push.reset(query);
    }
}

#[cfg(test)]
mod cache_tests {
    use super::*;

    #[test]
    fn sleep_releases_row_storage_and_invalidates_existing_references() {
        let mut state = SearchState { rows: Vec::with_capacity(128), ..Default::default() };
        let revision = state.revision();
        state.release_memory();
        assert_eq!(state.rows.capacity(), 0);
        assert_ne!(state.revision(), revision);
        assert!(state.row(revision, 0).is_err());
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct UiRow {
    kind: &'static str,
    title: String,
    detail: String,
    pinnable: bool,
    pinned: bool,
    pin_order: Option<usize>,
    recent_order: Option<usize>,
    window_match: bool,
    recommendation: bool,
    recommendation_pinned: bool,
    clipboard_shortcut: bool,
    selection_shortcut: bool,
    copy_selection: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    shortcut: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    icon: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    history: Option<HistoryPreview>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct HistoryPreview {
    id: String,
    created_at: u64,
    favorite: bool,
    size: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    text: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    files: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    image: Option<String>,
}

impl HistoryPreview {
    fn from_record(record: &history::Record) -> Self {
        let (size, text, files, image) = match &record.payload {
            Payload::Text(text) => (
                format!("{} 字符", text.chars().count()),
                Some(catalog::shorten(text, 4000)), None, None,
            ),
            Payload::Files(paths) => (
                format!("{} 个项目", paths.len()), None,
                Some(paths.iter().take(100).map(|path| {
                    path.file_name().unwrap_or(path.as_os_str()).to_string_lossy().into_owned()
                }).collect()), None,
            ),
            Payload::Image(image) => (
                format!("{} × {}", image.width, image.height), None, None,
                record.thumbnail().map(str::to_owned),
            ),
        };
        Self {
            id: record.id.clone(),
            created_at: record.created_at_ms(),
            favorite: record.favorite,
            size,
            text,
            files,
            image,
        }
    }
}

impl UiRow {
    fn from_result(row: &ResultRow, prefs: &Preferences) -> Self {
        let key = row.key.as_ref();
        let recommendation_key = row.recommendation_key.as_ref();
        let shortcut_key = row.shortcut_key();
        let history = match &row.action {
            Action::History(record) => Some(HistoryPreview::from_record(record)),
            _ => None,
        };
        Self {
            kind: row.kind,
            title: catalog::shorten(&row.title, 180),
            detail: catalog::shorten(&row.detail, 300),
            icon: row.icon.clone(),
            history,
            pinnable: key.is_some() && recommendation_key.is_none(),
            pinned: key.is_some_and(|key| prefs.pins.contains(key)),
            pin_order: key.and_then(|key| prefs.pins.iter().position(|item| item == key)),
            recent_order: key.and_then(|key| prefs.recent.iter().position(|item| item == key)),
            window_match: row.window_match,
            recommendation: recommendation_key.is_some(),
            recommendation_pinned: recommendation_key
                .is_some_and(|key| prefs.recommendation_pins.contains(key)),
            clipboard_shortcut: shortcut_key.is_some_and(plugins::is_content_shortcut),
            selection_shortcut: matches!(&row.action, Action::Plugin(plugin) if plugin.supports_selection_copy()),
            copy_selection: shortcut_key.is_some_and(|key| prefs.selection_shortcuts.contains(key)),
            shortcut: shortcut_key
                .and_then(|key| prefs.command_hotkeys.get(key))
                .cloned(),
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SearchResponse {
    revision: u32,
    rows: Vec<UiRow>,
    input: Option<ClipboardTag>,
    total: usize,
    history_count: usize,
    loading: bool,
    note: Option<String>,
    hotkey: String,
}

#[tauri::command]
pub(crate) fn search(
    query: String,
    history: bool,
    history_filter: Option<history::Filter>,
    state: State<'_, Mutex<Session>>,
    plugins: State<'_, Mutex<plugins::Registry>>,
    clipboard: State<'_, history::History>,
) -> SearchResponse {
    static TRACE_SEARCH: LazyLock<bool> = LazyLock::new(|| {
        cfg!(debug_assertions)
            && std::env::var_os("WTOOLS_TRACE_SEARCH").is_some_and(|value| value == "1")
    });
    let started = (*TRACE_SEARCH).then(Instant::now);
    let mut s = state.lock().unwrap();
    let acquired = started.map(|_| Instant::now());
    let query = catalog::shorten(&query, 65_536);
    let records = history.then(|| clipboard.snapshot(history_filter.unwrap_or_default()));
    let history_count = records.as_ref().map_or_else(|| clipboard.len(), Vec::len);
    let context = s.clipboard.payload();
    let rows = if let Some(records) = records {
        let q = query.trim().to_lowercase();
        records
            .into_iter()
            .filter(|record| {
                q.is_empty()
                    || match &record.payload {
                        Payload::Text(text) => text.to_lowercase().contains(&q),
                        Payload::Files(paths) => paths
                            .iter()
                            .any(|path| path.to_string_lossy().to_lowercase().contains(&q)),
                        Payload::Image(_) => record.payload.label().to_lowercase().contains(&q),
                    }
            })
            .map(|record| {
                ResultRow::new(
                    record.payload.kind(),
                    record.payload.label(),
                    "查看可用操作",
                    Action::History(record),
                )
            })
            .collect()
    } else {
        let plugins = plugins.lock().unwrap();
        let plugin_rows = plugins.rows(&query, context, &s.prefs, &s.prefs.recommendation_pins);
        // Regex pattern matches should not jump ahead of name/pinyin-matched apps when typing text.
        let (mut results, deferred_regex): (Vec<_>, Vec<_>) =
            if context.is_none() && !query.trim().is_empty() {
                plugin_rows.into_iter().partition(|row| {
                    !matches!(&row.action, Action::Plugin(plugin) if plugin.is_regex_match())
                })
            } else {
                (plugin_rows, Vec::new())
            };
        results.extend(catalog::search(
            s.catalog.entries(),
            &s.prefs,
            &query,
            context,
        ));
        results.extend(deferred_regex);
        if !s.prefs.general.local_app_search {
            results.retain(|row| row.kind != "app");
        }
        if let Some(window) = s.window.foreground() {
            if context.is_none() {
                results.extend(catalog::window_directory_rows(&query, window));
            }
            results.extend(plugins.window_rows(&query, window, &s.prefs));
        }
        if context.is_none()
            && !query.trim().is_empty()
            && !query.trim_start().starts_with('=')
            && !results
                .iter()
                .any(|row| row.recommendation_key.is_none() && !row.window_match)
        {
            results.extend(catalog::fallback_rows(&s.prefs));
        }
        results
    };
    s.search.replace(rows, (!history).then_some(query));
    let response = SearchResponse {
        revision: s.search.revision(),
        rows: s
            .search
            .rows
            .iter()
            .map(|row| UiRow::from_result(row, &s.prefs))
            .collect(),
        input: if history {
            None
        } else {
            s.clipboard.tag().cloned()
        },
        total: s.catalog.entries().len(),
        history_count,
        loading: s.catalog.is_loading(),
        note: s.prefs.load_error().or_else(|| s.catalog.note()).map(str::to_owned),
        hotkey: s.hotkey.clone(),
    };
    drop(s);
    if let (Some(started), Some(acquired)) = (started, acquired) {
        eprintln!(
            "launcher_search history={history} rows={} lock_wait_us={} search_us={}",
            response.rows.len(),
            acquired.duration_since(started).as_micros(),
            acquired.elapsed().as_micros(),
        );
    }
    response
}

#[tauri::command]
pub(crate) async fn row_icons(
    app: AppHandle,
    revision: u32,
    indices: Vec<usize>,
) -> Vec<(usize, Option<Vec<icons::IconSource>>)> {
    let state = app.state::<Mutex<Session>>();
    let paths: Vec<_> = {
        let session = state.lock().unwrap();
        if session.search.revision() != revision {
            return Vec::new();
        }
        indices
            .into_iter()
            .take(24)
            .filter_map(|index| {
                let row = session.search.rows.get(index)?;
                Some((index, row.shell_icon_path()?.to_owned()))
            })
            .collect()
    };
    if paths.is_empty() {
        return Vec::new();
    }
    tauri::async_runtime::spawn_blocking(move || {
        paths
            .into_iter()
            .map(|(index, path)| (index, icons::sources(&path)))
            .collect()
    })
    .await
    .unwrap_or_default()
}
