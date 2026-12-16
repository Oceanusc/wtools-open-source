use crate::{platform::shell, clipboard::history, platform, settings::preferences::Preferences, platform::windows_settings};
use base64::{engine::general_purpose::STANDARD, Engine};
use nanoexpr::{ErrorKind, Evaluator, Functions, Math, PercentSign};
use pinyin::ToPinyin;
use std::{cmp::Reverse, collections::{BinaryHeap, HashMap, HashSet}, path::Path, sync::Arc};

pub const DEFAULT_TOOLS: &str = include_str!("../../../resources/tools.example.json");
mod discovery;
mod shortcuts;
mod payload;

pub use discovery::load;
pub(super) use discovery::refresh;
pub(crate) use discovery::restore;
pub(crate) use shortcuts::ShortcutIndex;
pub use payload::Payload;
use payload::TEXT_LIMIT;

#[derive(Clone)]
pub enum Action {
    Open(String),
    OpenSystem(windows_settings::Launch),
    System(windows_settings::Command),
    RunAsAdmin(String),
    Copy(String),
    SaveImage(Arc<arboard::ImageData<'static>>),
    EditTools,
    Reload,
    Plugin(crate::plugins::Invocation),
    OpenClipboardHistory,
    History(history::Record),
}

#[derive(Clone)]
pub struct ResultRow {
    pub kind: &'static str,
    pub title: String,
    pub detail: String,
    pub key: Option<String>,
    pub icon: Option<String>,
    pub action: Action,
    pub window_match: bool,
    pub recommendation_key: Option<String>,
    pub command_id: Option<String>,
}

impl ResultRow {
    pub fn shell_icon_path(&self) -> Option<&str> {
        if let Action::OpenSystem(launch) = &self.action {
            return Some(if windows_settings::is_settings_uri(&launch.target) {
                shell::SETTINGS_TARGET
            } else {
                &launch.target
            });
        }
        if self.kind != "app" {
            return None;
        }
        self.key.as_deref().map(|path| {
            if path == "ms-settings:" { shell::SETTINGS_TARGET } else { path }
        })
    }

    pub fn app_target(&self) -> Option<&str> {
        match &self.action {
            Action::Open(target) if self.kind == "app" => Some(target),
            Action::OpenSystem(launch) if launch.arguments.is_none() && launch.confirm.is_none()
                && Path::new(&launch.target).is_absolute() => Some(&launch.target),
            _ => None,
        }
    }

    pub fn shortcut_key(&self) -> Option<&str> {
        match &self.action {
            Action::Plugin(invocation) => invocation.shortcut_key.as_deref(),
            _ if matches!(self.kind, "app" | "system-setting" | "tool") => self.key.as_deref(),
            _ => None,
        }
    }

    pub fn command_id(&self) -> Option<&str> {
        self.command_id.as_deref().or_else(|| self.shortcut_key())
    }

    pub fn new(
        kind: &'static str,
        title: impl Into<String>,
        detail: impl Into<String>,
        action: Action,
    ) -> Self {
        Self {
            kind,
            title: title.into(),
            detail: detail.into(),
            icon: None,
            key: None,
            action,
            window_match: false,
            recommendation_key: None,
            command_id: None,
        }
    }
}

pub fn row_by_key(entries: &[Entry], key: &str) -> Option<ResultRow> {
    entries.iter().find(|entry| entry.available && entry.target == key).map(Entry::row)
}

pub fn shorten(s: &str, limit: usize) -> String {
    let mut chars = s.chars();
    let mut value: String = chars.by_ref().take(limit).collect();
    if chars.next().is_some() {
        value.push('…');
    }
    value
}

pub(crate) fn key(s: &str) -> String {
    s.chars()
        .filter(|c| !c.is_whitespace())
        .flat_map(char::to_lowercase)
        .collect()
}

#[derive(Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
struct Phonetics {
    full: String,
    initials: String,
}

pub(crate) struct IndexedKeyword {
    literal: String,
    phonetics: Phonetics,
}

impl IndexedKeyword {
    pub(crate) fn new(term: &str) -> Self {
        Self { literal: key(term), phonetics: phonetics(term) }
    }

    pub(crate) fn matches(&self, normalized: &str) -> bool {
        !normalized.is_empty() && normalized.len() <= 256
            && (self.literal.contains(normalized) || self.phonetics.full.contains(normalized)
                || self.phonetics.initials.starts_with(normalized))
    }
}

pub(crate) fn keyword_matches(term: &str, query: &str) -> bool {
    let query = key(query);
    if query.is_empty() || query.len() > 256 {
        return false;
    }
    if key(term).contains(&query) {
        return true;
    }
    let py = phonetics(term);
    py.full.contains(&query) || py.initials.starts_with(&query)
}

fn phonetics(s: &str) -> Phonetics {
    let mut full = String::new();
    let mut initials = String::new();
    let mut word_start = true;
    for c in s.chars() {
        if let Some(py) = c.to_pinyin() {
            full.push_str(py.plain());
            if let Some(first) = py.plain().chars().next() {
                initials.push(first);
            }
            word_start = true;
        } else if c.is_alphanumeric() {
            full.extend(c.to_lowercase());
            if word_start {
                initials.extend(c.to_lowercase());
            }
            word_start = false;
        } else {
            word_start = true;
        }
    }
    Phonetics { full, initials }
}

// A missing byte rules out a substring. Collisions only cause a normal score check.
fn byte_mask(text: &str) -> u64 {
    text.bytes().fold(0, |mask, byte| mask | (1u64 << (byte & 63)))
}

#[derive(Clone, PartialEq, Eq)]
pub struct Entry {
    name: String,
    target: String,
    kind: &'static str,
    lookup: String,
    search_mask: u64,
    phonetics: Phonetics,
    aliases: Vec<String>,
    app_identity: Option<String>,
    system_launch: Option<windows_settings::Launch>,
    category: Option<String>,
    available: bool,
}

impl Entry {
    fn new(name: String, target: String, kind: &'static str, aliases: Vec<String>) -> Self {
        let phonetics = phonetics(&name);
        Self::with_phonetics(name, target, kind, aliases, phonetics)
    }

    fn with_phonetics(name: String, target: String, kind: &'static str, aliases: Vec<String>, mut phonetics: Phonetics) -> Self {
        let lookup = key(&name);
        // The literal lookup is always tried first. Avoid storing/scanning it twice.
        if phonetics.full == lookup {
            phonetics.full = String::new();
        }
        let aliases: Vec<_> = aliases.iter().map(|s| key(s)).collect();
        let search_mask = byte_mask(&lookup) | byte_mask(&phonetics.full)
            | byte_mask(&phonetics.initials)
            | aliases.iter().fold(0, |mask, alias| mask | byte_mask(alias));
        Self {
            name,
            target,
            kind,
            lookup,
            phonetics,
            aliases,
            search_mask,
            app_identity: None,
            system_launch: None,
            category: None,
            available: true,
        }
    }

    fn score(&self, q: &str) -> Option<u8> {
        if q.is_empty() {
            return Some(10);
        }
        if self.lookup == q {
            return Some(0);
        }
        if self.lookup.starts_with(q) {
            return Some(1);
        }
        if self.aliases.iter().any(|s| s == q) {
            return Some(2);
        }
        if self.lookup.contains(q) {
            return Some(3);
        }
        if self.phonetics.full == q || self.phonetics.initials == q {
            return Some(4);
        }
        if self.phonetics.full.starts_with(q) || self.phonetics.initials.starts_with(q) {
            return Some(5);
        }
        if self.phonetics.full.contains(q) || self.aliases.iter().any(|s| s.contains(q)) {
            return Some(6);
        }
        None
    }

    fn row(&self) -> ResultRow {
        let (detail, action) = if let Some(launch) = &self.system_launch {
            let category = self.category.as_deref().unwrap_or("系统");
            (format!("Windows · {category}"), Action::OpenSystem(launch.clone()))
        } else {
            (self.target.clone(), Action::Open(self.target.clone()))
        };
        let mut row = ResultRow::new(self.kind, &self.name, detail, action);
        row.key = Some(self.target.clone());
        row
    }
}

fn is_web(s: &str) -> bool {
    let lower = s.to_ascii_lowercase();
    let host = lower
        .strip_prefix("https://")
        .or_else(|| lower.strip_prefix("http://"));
    host.is_some_and(|p| !p.split(['/', '?', '#']).next().unwrap_or("").is_empty())
        && !s.chars().any(|c| c.is_whitespace() || c.is_control())
}

fn is_path(s: &str) -> bool {
    Path::new(s).is_absolute() && !s.chars().any(char::is_control)
}

pub fn valid_tool_target(target: &str) -> bool {
    is_web(target) || is_path(target)
}

fn text_rows(s: &str, pasted: bool) -> Vec<ResultRow> {
    const CALCULATOR_INPUT_LIMIT: usize = 256;

    let mut rows = Vec::new();
    let input = s.trim();
    if is_web(input) {
        rows.push(ResultRow::new(
            "link",
            "在浏览器打开",
            input,
            Action::Open(input.into()),
        ));
    }
    let path = input.trim_matches('"');
    if is_path(path) {
        rows.push(ResultRow::new(
            "file",
            "打开文件或文件夹",
            path,
            Action::Open(path.into()),
        ));
    }
    if (input.starts_with('{') || input.starts_with('[')) && input.len() <= TEXT_LIMIT {
        if let Ok(v) = serde_json::from_str::<serde_json::Value>(input) {
            if let (Ok(pretty), Ok(compact)) =
                (serde_json::to_string_pretty(&v), serde_json::to_string(&v))
            {
                rows.push(ResultRow::new(
                    "json",
                    "格式化 JSON",
                    "复制缩进后的 JSON",
                    Action::Copy(pretty),
                ));
                rows.push(ResultRow::new(
                    "json",
                    "压缩 JSON",
                    "复制单行 JSON",
                    Action::Copy(compact),
                ));
            }
        }
    }
    if input.len() <= CALCULATOR_INPUT_LIMIT {
        let expr = input.strip_prefix('=').unwrap_or(input).trim();
        if (input.starts_with('=') || expr.contains(['+', '-', '*', '/', '^', '%', '(']))
            && expr.chars().any(|c| c.is_ascii_digit())
            && expr
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "+-*/^%.(), ".contains(c))
        {
            let signum = Functions(|name: &str, args: &[f64]| match (name, args) {
                ("signum", [value]) => Some(Ok(value.signum())),
                ("signum", _) => Some(Err(ErrorKind::ArgumentCount)),
                _ => None,
            });
            let context = (Math, signum);
            // The input limit also bounds nesting and comma-separated arguments.
            let evaluator = Evaluator::<_, { CALCULATOR_INPUT_LIMIT / 2 }>::new(&context)
                .max_depth(CALCULATOR_INPUT_LIMIT)
                .percent_sign(PercentSign::Remainder);
            if let Ok(n) = evaluator.evaluate::<f64>(expr) {
                if n.is_finite() {
                    let result = n.to_string();
                    rows.push(ResultRow::new(
                        "calc",
                        result.clone(),
                        "复制计算结果",
                        Action::Copy(result),
                    ));
                }
            }
        }
    }
    if pasted {
        let stats = format!("{} 个字符 · {} 行", s.chars().count(), s.lines().count());
        rows.push(ResultRow::new(
            "text",
            "统计文本",
            &stats,
            Action::Copy(stats.clone()),
        ));
        rows.push(ResultRow::new(
            "text",
            "复制原文",
            "保留原始空格和换行",
            Action::Copy(s.into()),
        ));
    }
    rows
}

pub fn search(
    entries: &[Entry],
    prefs: &Preferences,
    input: &str,
    payload: Option<&Payload>,
) -> Vec<ResultRow> {
    search_with_apps(entries, prefs, input, payload, true, &std::sync::atomic::AtomicBool::new(false))
}

pub(super) fn search_with_apps(
    entries: &[Entry],
    prefs: &Preferences,
    input: &str,
    payload: Option<&Payload>,
    include_apps: bool,
    cancelled: &std::sync::atomic::AtomicBool,
) -> Vec<ResultRow> {
    match payload {
        Some(Payload::Text(s)) => return text_rows(s, true),
        Some(Payload::Image(i)) => {
            return vec![ResultRow::new(
                "image",
                "将图片另存为 PNG",
                format!("{} × {} 像素", i.width, i.height),
                Action::SaveImage(Arc::clone(i)),
            )]
        }
        Some(Payload::Files(files)) => {
            let mut rows = Vec::new();
            if files.len() == 1 {
                let first = &files[0];
                let full = first.display().to_string();
                rows.push(ResultRow::new(
                    "file",
                    "打开所选项目",
                    &full,
                    Action::Open(full.clone()),
                ));
                if let Some(parent) = first.parent() {
                    let parent = parent.display().to_string();
                    rows.push(ResultRow::new(
                        "file",
                        "打开所在目录",
                        &parent,
                        Action::Open(parent.clone()),
                    ));
                }
                rows.push(ResultRow::new(
                    "system",
                    "在终端打开",
                    "使用所选文件所在目录或所选文件夹",
                    Action::System(windows_settings::Command::OpenTerminal {
                        path: first.clone(), allow_file: true,
                    }),
                ));
            }
            let paths = files
                .iter()
                .map(|p| p.to_string_lossy())
                .collect::<Vec<_>>()
                .join("\r\n");
            rows.push(ResultRow::new(
                "file",
                "复制全部路径",
                format!("{} 个项目", files.len()),
                Action::Copy(paths),
            ));
            return rows;
        }
        None => {}
    }

    let input = input.trim();
    let q = key(input);
    let mut rows = text_rows(input, false);
    if q.chars().count() > 256 {
        return rows;
    }
    if !q.is_empty() {
        rows.extend(system_commands(prefs, Some(&q)));
    }
    // Keep the first position even when an imported configuration contains duplicates.
    fn ranks(items: &[String]) -> HashMap<&str, usize> {
        items.iter().enumerate().rev().map(|(i, s)| (s.as_str(), i)).collect()
    }
    let mut rankings = None;
    let query_mask = byte_mask(&q);
    let overrides = &prefs.command_overrides;
    let hits: Vec<_> = entries
        .iter()
        .enumerate()
        .take_while(|(index, _)| index % 128 != 0 || !cancelled.load(std::sync::atomic::Ordering::Relaxed))
        .filter_map(|(index, e)| {
            if (!include_apps && e.kind == "app") || !e.available {
                return None;
            }
            let options = if overrides.is_empty() { None } else { overrides.get(&e.target) };
            if options.is_some_and(|o| !o.enabled) {
                return None;
            }
            let literal = if e.search_mask & query_mask == query_mask { e.score(&q) } else { None };
            let score = literal.or_else(|| {
                options?.aliases.iter().any(|a| keyword_matches(a, &q)).then_some(2)
            })?;
            let (pins, recents, panel) = rankings.get_or_insert_with(|| (
                ranks(&prefs.pins), ranks(&prefs.recent),
                prefs.panel_pins.iter().map(String::as_str).collect::<HashSet<_>>(),
            ));
            let pinned = pins.get(e.target.as_str()).copied();
            let recent = recents.get(e.target.as_str()).copied();
            let panel_pinned = panel.contains(e.target.as_str());
            let saved = pinned.is_some() || recent.is_some() || panel_pinned;
            if q.is_empty() && !saved && e.kind == "system-setting" {
                return None;
            }
            let name_len = if q.is_empty() { 0 } else { e.name.chars().count() };
            Some(Reverse((
                score,
                pinned.unwrap_or(usize::MAX),
                name_len,
                recent.unwrap_or(usize::MAX),
                !panel_pinned,
                &e.name, &e.target, index,
            )))
        })
        .collect();
    // Heapify once, then pop only enough unique results. Empty queries rank all
    // saved entries first (same score and name length), including those beyond 80.
    if cancelled.load(std::sync::atomic::Ordering::Relaxed) { return Vec::new(); }
    let mut hits = BinaryHeap::from(hits);
    let mut remaining = 80usize;
    let mut shown_apps = HashSet::new();
    while let Some(Reverse((_, pin, _, recent, not_panel_pinned, _, _, index))) = hits.pop() {
        let entry = &entries[index];
        let saved = pin != usize::MAX || recent != usize::MAX || !not_panel_pinned;
        if remaining == 0 && !(q.is_empty() && saved) {
            break;
        }
        if entry.app_identity.as_ref().is_some_and(|id| !shown_apps.insert(id))
            && (entry.kind == "app" || !saved)
        {
            continue;
        }
        remaining = remaining.saturating_sub(1);
        rows.push(entry.row());
    }
    rows
}

#[test]
fn search_keeps_pinyin_initials_aliases_and_overrides() {
    let mut prefs = Preferences::default();
    let entries = [
        Entry::new("记事本".into(), "notes".into(), "app", vec![]),
        Entry::new("Example App".into(), "example".into(), "app", vec!["工具箱".into()]),
    ];
    prefs.command_overrides.insert("notes".into(), crate::launcher::command_manager::Override {
        enabled: true, aliases: vec!["memo".into()],
    });
    for q in ["jsb", "jishiben", "memo", "ea", "exampleapp", "具箱", "事本"] {
        assert!(search(&entries, &prefs, q, None).iter().any(|row| row.kind == "app"), "{q}");
    }
    prefs.command_overrides.get_mut("notes").unwrap().enabled = false;
    assert!(!search(&entries, &prefs, "memo", None).iter().any(|row| row.kind == "app"));
}

#[test]
fn search_keeps_saved_overflow_and_fills_after_deduplication() {
    let mut prefs = Preferences::default();
    let mut entries: Vec<_> = (0..170)
        .map(|i| Entry::new("example".into(), format!("app{i:03}"), "app", vec![]))
        .collect();
    prefs.pins = entries.iter().take(85).rev().map(|e| e.target.clone()).collect();
    prefs.panel_pins.push("app169".into());
    let rows = search(&entries, &prefs, "", None);
    assert_eq!(rows.len(), 86);
    assert_eq!(rows[0].key.as_deref(), Some("app084"));
    assert_eq!(rows[85].key.as_deref(), Some("app169"));
    for entry in &mut entries[..85] {
        entry.app_identity = Some("shared".into());
    }
    let rows = search(&entries, &prefs, "example", None);
    assert_eq!(rows.iter().filter(|row| row.kind == "app").count(), 80);
}

#[test]
#[ignore = "manual release benchmark"]
fn benchmark_catalog_search() {
    let mut prefs = Preferences::default();
    let entries: Vec<_> = (0..10_000)
        .map(|i| Entry::new(format!("Example {i}"), format!("app{i}"), "app", vec![]))
        .collect();
    prefs.pins = (0..64).map(|i| format!("app{}", i * 113)).collect();
    prefs.recent = (0..24).map(|i| format!("app{}", i * 79)).collect();
    for query in ["", "exa", "9876", "missing"] {
        let mut samples = Vec::new();
        for _ in 0..101 {
            let start = std::time::Instant::now();
            std::hint::black_box(search(&entries, &prefs, query, None));
            samples.push(start.elapsed().as_micros());
        }
        samples.sort_unstable();
        println!("query={query:?} median={}us p95={}us", samples[50], samples[95]);
    }
}

#[test]
fn excluded_apps_do_not_consume_search_slots() {
    let prefs = Preferences::default();
    let mut entries: Vec<_> = (0..81)
        .map(|i| Entry::new("needle".into(), format!("app{i}"), "app", vec![]))
        .collect();
    entries.push(Entry::new("needle setting".into(), "setting".into(), "system-setting", vec![]));
    let rows = search_with_apps(&entries, &prefs, "needle", None, false, &std::sync::atomic::AtomicBool::new(false));
    assert!(rows.iter().any(|row| row.title == "needle setting"));
    assert!(!rows.iter().any(|row| row.kind == "app"));
    assert_eq!(search(&entries, &prefs, "needle", None).iter().filter(|row| row.kind == "app").count(), 80);
}

pub fn window_directory_rows(query: &str, window: &platform::WindowInfo) -> Vec<ResultRow> {
    let Some(path) = &window.directory else { return Vec::new() };
    let path_text = path.to_string_lossy();
    let query = query.trim();
    [
        ("复制当前目录路径", ["复制路径", "copy path"], Action::Copy(path_text.to_string())),
        ("在终端打开", ["打开终端", "terminal"], Action::System(windows_settings::Command::OpenTerminal {
            path: path.clone(), allow_file: false,
        })),
    ].into_iter().filter_map(|(title, aliases, action)| {
        if !query.is_empty() && !std::iter::once(title).chain(aliases).any(|term| keyword_matches(term, query)) {
            return None;
        }
        let mut row = ResultRow::new("system", title, path_text.as_ref(), action);
        row.window_match = true;
        Some(row)
    }).collect()
}

fn local_search_icon() -> String {
    format!(
        "data:image/png;base64,{}",
        STANDARD.encode(include_bytes!("../../../../ui/assets/local-search.png"))
    )
}

fn system_commands(prefs: &Preferences, query: Option<&str>) -> Vec<ResultRow> {
    use windows_settings::Command;
    let mut rows = Vec::new();
    let mut push = |id: &str, title: &str, aliases: &[&str], detail: &str, action: Action| {
        let id = format!("system-command:{id}");
        if query.is_some_and(|q| {
            !prefs.command_enabled(&id)
                || !(keyword_matches(title, q)
                    || aliases.iter().any(|term| key(term).contains(q))
                    || prefs.alias_matches(&id, q))
        }) {
            return;
        }
        let mut row = ResultRow::new("system", title, detail, action);
        if matches!(row.action, Action::System(Command::LocalSearch)) {
            row.icon = Some(local_search_icon());
        }
        row.command_id = Some(id);
        rows.push(row);
    };
    push(
        "clipboard-history",
        "剪贴板历史",
        &["剪切板历史", "clipboard"],
        "搜索和使用剪贴板记录",
        Action::OpenClipboardHistory,
    );
    for (id, name, alias, detail, action) in [
        ("local-search", "本地搜索", "文件搜索 文件夹 Everything", "搜索本地文件和文件夹", Command::LocalSearch),
        ("clear-recent", "清除使用记录", "clear history", "清除应用和指令的使用记录", Command::ClearRecent),
        ("stop-plugins", "停止所有插件", "stop plugins", "关闭正在运行的插件窗口", Command::StopPlugins),
        ("lock", "锁屏", "lock screen", "锁定 Windows 会话", Command::Lock),
        ("sleep", "睡眠", "sleep", "让 Windows 进入睡眠", Command::Sleep),
        ("screenshot", "截图并复制到剪贴板", "screenshot", "打开 Windows 区域截图", Command::ScreenCapture),
        ("window-info", "窗口信息", "window info", "查看呼出前的窗口、进程和尺寸", Command::WindowInfo),
        ("block-wakeup", "添加到唤醒黑名单", "wakeup blacklist", "屏蔽呼出前的前台应用", Command::BlockWakeupApp),
    ] {
        push(id, name, &[alias], detail, Action::System(action));
    }
    if let Some(shutdown) = platform::system().map(|dir| dir.join("shutdown.exe")) {
        for (id, name, alias, arguments, confirm) in [
            ("shutdown", "关机", "shutdown", "/s /t 0", "确定要关闭电脑吗？"),
            ("restart", "重启", "restart", "/r /t 0", "确定要重启电脑吗？"),
            ("logoff", "注销", "logoff", "/l", "确定要注销当前 Windows 会话吗？"),
        ] {
            let launch = windows_settings::Launch {
                target: shutdown.to_string_lossy().into_owned(),
                arguments: Some(arguments.to_owned()),
                confirm: Some(confirm.to_owned()),
                operation: None,
            };
            push(id, name, &[alias], "Windows 电源和会话", Action::OpenSystem(launch));
        }
    }
    push("edit-tools", "编辑自定义命令", &["tools", "编辑命令"], "打开 tools.json", Action::EditTools);
    push("reload", "刷新应用索引", &["reload"], "重新扫描 Windows 应用、快捷方式和自定义命令", Action::Reload);
    rows
}

pub(crate) fn command_by_id(entries: &[Entry], prefs: &Preferences, id: &str) -> Option<ResultRow> {
    if id.starts_with("system-command:") {
        return system_commands(prefs, None).into_iter().find(|row| row.command_id() == Some(id));
    }
    row_by_key(entries, id)
}

pub fn fallback_rows(prefs: &Preferences) -> Vec<ResultRow> {
    let id = "system-command:local-search";
    if !prefs.command_enabled(id) {
        return Vec::new();
    }
    let mut row = ResultRow::new(
        "system",
        "本地搜索",
        "搜索本地文件和文件夹",
        Action::System(windows_settings::Command::LocalSearch),
    );
    row.icon = Some(local_search_icon());
    row.command_id = Some(id.to_owned());
    vec![row]
}

pub fn managed_rows<'a>(entries: &'a [Entry], prefs: &Preferences) -> impl Iterator<Item = (ResultRow, bool)> + 'a {
    entries.iter().map(|entry| (entry.row(), entry.available))
        .chain(system_commands(prefs, None).into_iter().map(|row| (row, true)))
}
