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
    sync::{atomic::{AtomicBool, Ordering}, Arc, LazyLock, Mutex},
    time::Instant,
};
use tauri::{AppHandle, Manager};

#[derive(Default)]
pub(crate) struct SearchState {
    latest: Option<(String, u64, Arc<AtomicBool>)>,
    ranking: Option<Arc<Preferences>>,
    rows: Vec<ResultRow>,
    revision: u32,
    pub(crate) main_push: MainPushState,
}

impl SearchState {
    fn begin(&mut self, page: String, request: u64) -> Result<Arc<AtomicBool>, String> {
        if let Some((owner, latest, cancelled)) = &self.latest {
            if owner == &page && request <= *latest {
                return Err("搜索已更新".into());
            }
            cancelled.store(true, Ordering::Relaxed);
        }
        let flag = Arc::new(AtomicBool::new(false));
        self.latest = Some((page, request, Arc::clone(&flag)));
        Ok(flag)
    }

    fn ranking(&mut self, prefs: &Preferences) -> Arc<Preferences> {
        if let Some(snapshot) = &self.ranking {
            if snapshot.ranking_revision == prefs.ranking_revision {
                return Arc::clone(snapshot);
            }
        }
        let snapshot = Arc::new(prefs.ranking_snapshot());
        self.ranking = Some(Arc::clone(&snapshot));
        snapshot
    }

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
        if let Some((_, _, cancelled)) = &self.latest { cancelled.store(true, Ordering::Relaxed); }
        self.rows = Vec::new();
        self.ranking = None;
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
    fn requests_cancel_older_work_even_if_invocations_arrive_out_of_order() {
        let mut state = SearchState::default();
        let old = state.begin("page".into(), 1).unwrap();
        let latest = state.begin("page".into(), 3).unwrap();
        assert!(old.load(Ordering::Relaxed));
        assert!(state.begin("page".into(), 2).is_err());
        assert!(!latest.load(Ordering::Relaxed));
        state.release_memory();
        assert!(latest.load(Ordering::Relaxed));
        assert!(state.begin("new".into(), 1).is_ok());
    }

    #[test]
    fn ranking_tracks_saved_preferences() {
        let mut state = SearchState::default();
        let mut prefs = Preferences::default();
        let first = state.ranking(&prefs);
        assert!(Arc::ptr_eq(&first, &state.ranking(&prefs)));
        prefs.pins.push("notes".into());
        prefs.ranking_revision += 1;
        assert_eq!(state.ranking(&prefs).pins, ["notes"]);
        assert!(first.pins.is_empty());
        state.release_memory();
        assert!(state.ranking.is_none());
    }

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
    #[serde(skip_serializing_if = "Option::is_none")]
    selection_key: Option<String>,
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
pub(crate) struct HistoryPreview {
    deferred: bool,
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
    fn from_record(record: &history::Record, full: bool) -> Self {
        let deferred = !full && match &record.payload {
            history::Stored::Text(_) => record.text_len().unwrap_or_default() > 150,
            history::Stored::Files(paths) => paths.len() > 4,
            history::Stored::Image(_) => true,
        };
        let (size, text, files, image) = match &record.payload {
            history::Stored::Text(text) => (
                format!("{} 字符", record.text_len().unwrap_or_default()),
                Some(catalog::shorten(text, if full { 4000 } else { 150 })), None, None,
            ),
            history::Stored::Files(paths) => (
                format!("{} 个项目", paths.len()), None,
                Some(paths.iter().take(if full { 100 } else { 4 }).map(|path| {
                    path.file_name().unwrap_or(path.as_os_str()).to_string_lossy().into_owned()
                }).collect()), None,
            ),
            history::Stored::Image(image) => (
                format!("{} × {}", image.width, image.height), None, None,
                if full { record.thumbnail() } else { None },
            ),
        };
        Self {
            deferred,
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

#[test]
fn summaries_defer_long_unicode_and_file_lists() {
    let record = history::Record::new("a".into(), Payload::Text("中".repeat(5000).into()), false);
    let short = HistoryPreview::from_record(&record, false);
    assert!(short.deferred);
    assert_eq!(short.text.unwrap().chars().count(), 151);
    let full = HistoryPreview::from_record(&record, true);
    assert!(!full.deferred);
    assert_eq!(full.text.unwrap().chars().count(), 4001);
    let paths = (0..6).map(|i| std::path::PathBuf::from(i.to_string())).collect::<Vec<_>>();
    let record = history::Record::new("b".into(), Payload::Files(paths.into()), false);
    assert_eq!(HistoryPreview::from_record(&record, false).files.unwrap().len(), 4);
    assert_eq!(HistoryPreview::from_record(&record, true).files.unwrap().len(), 6);
}

#[tauri::command]
pub(crate) async fn history_preview(
    app: AppHandle, revision: u32, indices: Vec<usize>,
) -> Result<Vec<HistoryPreview>, String> {
    if indices.len() > 8 { return Err("预览请求过多".into()); }
    let mut records = Vec::with_capacity(indices.len());
    {
        let state = app.state::<Mutex<Session>>();
        let session = state.lock().unwrap();
        for index in indices {
            let Action::History(record) = &session.search.row(revision, index)?.action else {
                return Err("请选择剪贴板记录".into());
            };
            records.push(record.clone());
        }
    }
    tauri::async_runtime::spawn_blocking(move || {
        records.iter().map(|record| HistoryPreview::from_record(record, true)).collect()
    }).await.map_err(|e| e.to_string())
}

impl UiRow {
    fn from_result(row: &ResultRow, prefs: &Preferences, history: Option<HistoryPreview>) -> Self {
        let key = row.key.as_ref();
        let recommendation_key = row.recommendation_key.as_ref();
        let shortcut_key = row.shortcut_key();
        let pin_order = key.and_then(|key| prefs.pins.iter().position(|item| item == key));

        Self {
            selection_key: row.command_id().or_else(|| row.key.as_deref()).map(str::to_owned),
            kind: row.kind,
            title: catalog::shorten(&row.title, 180),
            detail: catalog::shorten(&row.detail, 300),
            icon: row.icon.clone(),
            history,
            pinnable: key.is_some() && recommendation_key.is_none(),
            pinned: pin_order.is_some(),
            pin_order,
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

// Overlap UTF-8 blocks so a match may span two blocks.
#[cfg(test)]
fn history_text_matches(record: &history::Record, lower_query: &str) -> bool {
    matches_until_cancelled(record, lower_query, &AtomicBool::new(false))
}

fn matches_until_cancelled(record: &history::Record, lower_query: &str, cancelled: &AtomicBool) -> bool {
    let history::Stored::Text(text) = &record.payload else { return false };
    const BLOCK: usize = 8192;
    if lower_query.is_empty() {
        return true;
    }
    // Basic Han characters have no case mappings. Avoid allocating a lowercase
    // copy even when the surrounding text contains mixed-case Latin or Greek.
    let literal = lower_query.chars().all(|ch| ('一'..='鿿').contains(&ch));
    if text.len() < BLOCK {
        return if literal { text.contains(lower_query) } else { text.to_lowercase().contains(lower_query) };
    }
    // Preserve contextual Unicode casing (e.g. final sigma) across block boundaries.
    if !literal && !record.ascii_case_only(cancelled) {
        return !cancelled.load(Ordering::Relaxed) && text.to_lowercase().contains(lower_query);
    }
    let block = BLOCK.max(lower_query.len() * 2);
    let mut buffer = String::new();
    let mut remaining = text.as_ref();
    loop {
        if cancelled.load(Ordering::Relaxed) { return false; }
        let end = remaining.floor_char_boundary(block);
        let chunk = &remaining[..end];
        let haystack = if literal { chunk } else {
            buffer.clear();
            buffer.push_str(chunk);
            buffer.make_ascii_lowercase();
            buffer.as_str()
        };
        if haystack.contains(lower_query) { return true; }
        if end == remaining.len() { return false; }
        let start = remaining.floor_char_boundary(end - lower_query.len() + 1);
        remaining = &remaining[start..];
    }
}

#[test]
#[ignore = "manual release benchmark"]
fn benchmark_history_search() {
    let text = "中文记录 ABC ".repeat(60_000);
    for query in ["未匹配", "记录 xyz", "missing"] {
        benchmark_history_query(&text, query);
    }
}

#[cfg(test)]
fn benchmark_history_query(text: &str, query: &str) {
    let record = history::Record::new("bench".into(), Payload::Text(text.into()), false);
    for direct in [false, true] {
        let mut samples = Vec::new();
        for _ in 0..101 {
            let start = Instant::now();
            let input = std::hint::black_box(text);
            let found = if direct { history_text_matches(std::hint::black_box(&record), query) }
                else { input.to_lowercase().contains(query) };
            assert!(!found);
            samples.push(start.elapsed().as_micros());
        }
        samples.sort_unstable();
        println!("history {query:?} bytes={} direct={direct} median={}us p95={}us", text.len(), samples[50], samples[95]);
    }
}

#[test]
fn history_matches_across_blocks_and_preserves_unicode() {
    for text in [
        "X".repeat(8190) + "AbCd",
        "ΟΣ 中文 İ".repeat(2000),
        "X".repeat(8191) + "中AbCd文",
        "文".repeat(2730) + "A😀BcD结束",
        "X".repeat(8190) + "ǅKΣ",
    ] {
        let record = history::Record::new("test".into(), Payload::Text(text.as_str().into()), false);
        for query in ["abcd", "cd", "ος", "中文", "未匹配", "中文 i", "中abcd文", "a😀bcd", "ǆkς", "i\u{307}", "missing", ""] {
            assert_eq!(history_text_matches(&record, query), text.to_lowercase().contains(query));
        }
    }
}

#[test]
fn cancelled_search_does_not_poison_case_cache() {
    let text = "A".repeat(8190) + &"中".repeat(4000);
    let record = history::Record::new("test".into(), Payload::Text(text.into()), false);
    let query = "a".repeat(4000) + &"中".repeat(3000);
    assert!(!matches_until_cancelled(&record, &query, &AtomicBool::new(true)));
    assert!(history_text_matches(&record, &query));
    assert!(history_text_matches(&record, &"中".repeat(3500)));
}

fn same_input(left: Option<&Payload>, right: Option<&Payload>) -> bool {
    match (left, right) {
        (None, None) => true,
        (Some(Payload::Text(a)), Some(Payload::Text(b))) => Arc::ptr_eq(a, b),
        (Some(Payload::Image(a)), Some(Payload::Image(b))) => Arc::ptr_eq(a, b),
        (Some(Payload::Files(a)), Some(Payload::Files(b))) => Arc::ptr_eq(a, b),
        _ => false,
    }
}

#[test]
fn clipboard_snapshot_detects_replacement_and_clear() {
    let initial = Payload::Text("example".into());
    let snapshot = initial.clone();
    let replacement = Payload::Text("changed".into());
    assert!(same_input(Some(&initial), Some(&snapshot)));
    assert!(!same_input(Some(&snapshot), Some(&replacement)));
    assert!(!same_input(Some(&snapshot), None));
    assert!(!same_input(None, Some(&replacement)));
    assert!(same_input(None, None));
}

fn rank_rows(
    query: &str, entries: &[catalog::Entry], prefs: &Preferences, include_apps: bool,
    context: Option<&Payload>, window: Option<&crate::platform::WindowInfo>, plugins: &plugins::Registry,
    cancelled: &AtomicBool,
) -> Vec<ResultRow> {
    let ranked = catalog::search_with_apps(entries, prefs, query, context, include_apps, cancelled);
    if cancelled.load(Ordering::Relaxed) { return Vec::new(); }
    let plugin_rows = plugins.rows_until_cancelled(query, context, prefs, &prefs.recommendation_pins, cancelled);
    if cancelled.load(Ordering::Relaxed) { return Vec::new(); }
    // Regex pattern matches should not jump ahead of name/pinyin-matched apps when typing text.
    let (mut results, deferred_regex): (Vec<_>, Vec<_>) =
        if context.is_none() && !query.trim().is_empty() {
            plugin_rows.into_iter().partition(|row| {
                !matches!(&row.action, Action::Plugin(plugin) if plugin.is_regex_match())
            })
        } else {
            (plugin_rows, Vec::new())
        };
    results.extend(ranked);
    results.extend(deferred_regex);
    if !include_apps {
        results.retain(|row| row.kind != "app");
    }
    if let Some(window) = window {
        if context.is_none() {
            results.extend(catalog::window_directory_rows(query, window));
        }
        results.extend(plugins.window_rows(query, window, prefs));
    }
    if context.is_none()
        && !query.trim().is_empty()
        && !query.trim_start().starts_with('=')
        && !results
            .iter()
            .any(|row| row.recommendation_key.is_none() && !row.window_match)
    {
        results.extend(catalog::fallback_rows(prefs));
    }
    results
}

#[tauri::command]
pub(crate) async fn search(
    app: AppHandle,
    query: String,
    page: String,
    request_id: u64,
    history: bool,
    history_filter: Option<history::Filter>,
) -> Result<SearchResponse, String> {
    static TRACE_SEARCH: LazyLock<bool> = LazyLock::new(|| {
        cfg!(debug_assertions)
            && std::env::var_os("WTOOLS_TRACE_SEARCH").is_some_and(|value| value == "1")
    });
    let started = (*TRACE_SEARCH || crate::settings::debug::enabled()).then(Instant::now);

    let state = app.state::<Mutex<Session>>();
    let (cancelled, initial_wait) = {
        let mut session = state.lock().unwrap();
        let wait = started.map(|since| since.elapsed());
        (session.search.begin(page, request_id)?, wait)
    };
    tauri::async_runtime::spawn_blocking(move || search_snapshot(&app, query, history, history_filter, &cancelled, started, initial_wait, *TRACE_SEARCH))
        .await.map_err(|error| error.to_string())?
}

fn search_snapshot(
    app: &AppHandle, query: String, history: bool, history_filter: Option<history::Filter>,
    cancelled: &AtomicBool, started: Option<Instant>, mut lock_wait: Option<std::time::Duration>, trace: bool,
) -> Result<SearchResponse, String> {
    if cancelled.load(Ordering::Relaxed) { return Err("搜索已更新".into()); }
    let state = app.state::<Mutex<Session>>();
    let plugins = app.state::<Mutex<plugins::Registry>>();
    let clipboard = app.state::<history::History>();
    let query = catalog::shorten(&query, 65_536);
    let records = history.then(|| clipboard.snapshot(history_filter.unwrap_or_default()));
    let history_count = records.as_ref().map_or_else(|| clipboard.ready().map_or(0, history::Store::len), Vec::len);
    let history_rows = records.map(|records| {
        let q = query.trim().to_lowercase();
        records
            .into_iter()
            .take_while(|_| !cancelled.load(Ordering::Relaxed))
            .filter(|record| {
                q.is_empty()
                    || match &record.payload {
                        history::Stored::Text(_) => matches_until_cancelled(record, &q, cancelled),
                        history::Stored::Files(paths) => paths
                            .iter()
                            .any(|path| path.to_string_lossy().to_lowercase().contains(&q)),
                        history::Stored::Image(_) => record.payload.label().to_lowercase().contains(&q),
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
            .collect::<Vec<_>>()
    });
    // Only summaries cross IPC until a record is visible or expanded.
    let history_ui = history_rows.as_ref().map(|rows| {
        // History rows have no command bindings or pin keys.
        let prefs = Preferences::default();
        rows.iter().take_while(|_| !cancelled.load(Ordering::Relaxed)).map(|row| {
            let Action::History(record) = &row.action else { unreachable!() };
            UiRow::from_result(row, &prefs, Some(HistoryPreview::from_record(record, false)))
        }).collect::<Vec<_>>()
    });
    let waiting = started.map(|_| Instant::now());
    let mut s = state.lock().unwrap();
    if cancelled.load(Ordering::Relaxed) { return Err("搜索已更新".into()); }
    if let (Some(total), Some(since)) = (&mut lock_wait, waiting) { *total += since.elapsed(); }
    if s.window.low_memory {
        return Err("启动器已休眠".into());
    }
    let (rows, ui_rows) = if let Some(rows) = history_rows {
        (rows, history_ui.unwrap_or_default())
    } else {
        let mut attempts = 0;
        loop {
            attempts += 1;
            // Clipboard payloads and foreground windows share immutable storage.
            // Keep JSON formatting, regex matching and ranking outside both locks.
            let entries = s.catalog.snapshot();
            let include_apps = s.prefs.general.local_app_search;
            let input = s.clipboard.payload().cloned();
            let window = s.window.foreground_snapshot();
            let Session { search, prefs, .. } = &mut *s;
            let prefs = search.ranking(prefs);
            drop(s);
            let waiting = started.map(|_| Instant::now());
            let snapshot = plugins.lock().unwrap().search_snapshot();
            if let (Some(total), Some(since)) = (&mut lock_wait, waiting) { *total += since.elapsed(); }
            let ranked = rank_rows(&query, &entries, &prefs, include_apps,
                input.as_ref(), window.as_deref(), &snapshot, cancelled);
            let ui_rows = ranked.iter().take_while(|_| !cancelled.load(Ordering::Relaxed))
                .map(|row| UiRow::from_result(row, &prefs, None)).collect();
            let waiting = started.map(|_| Instant::now());
            s = state.lock().unwrap();
            if cancelled.load(Ordering::Relaxed) { return Err("搜索已更新".into()); }
            if s.window.low_memory {
                return Err("启动器已休眠".into());
            }
            let plugins = plugins.lock().unwrap();
            if let (Some(total), Some(since)) = (&mut lock_wait, waiting) {
                *total += since.elapsed();
            }
            let same_window = match (&window, s.window.foreground_snapshot()) {
                (None, None) => true,
                (Some(old), Some(current)) => Arc::ptr_eq(old, &current),
                _ => false,
            };
            if same_window && same_input(input.as_ref(), s.clipboard.payload())
                && prefs.ranking_revision == s.prefs.ranking_revision
                && include_apps == s.prefs.general.local_app_search && plugins.same_plugins(&snapshot)
                && Arc::ptr_eq(&entries, &s.catalog.snapshot())
            {
                break (ranked, ui_rows);
            }
            // Retry from a fresh snapshot without holding either lock during ranking.
            if attempts >= 3 {
                return Err("搜索内容正在变化，请重试".into());
            }
        }
    };
    s.search.replace(rows, (!history).then_some(query));
    let response = SearchResponse {
        revision: s.search.revision(),
        rows: ui_rows,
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
    if let (Some(started), Some(lock_wait)) = (started, lock_wait) {
        let elapsed = started.elapsed().as_micros() as u64;
        let wait = lock_wait.as_micros() as u64;
        if crate::settings::debug::enabled() {
            crate::settings::debug::record_search(history, elapsed, wait);
        }
        if trace {
            eprintln!("launcher_search history={history} rows={} lock_wait_us={wait} search_us={elapsed}", response.rows.len());
        }
    }
    crate::app::updates::confirm_startup();
    Ok(response)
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
        let state = app.state::<Mutex<Session>>();
        paths
            .into_iter()
            .take_while(|_| state.lock().unwrap().search.revision() == revision)
            .map(|(index, path)| (index, icons::sources(&path)))
            .collect()
    })
    .await
    .unwrap_or_default()
}
