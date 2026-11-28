use crate::{platform::shell, clipboard::history, platform, settings::preferences::Preferences, platform::windows_settings};
use base64::{engine::general_purpose::STANDARD, Engine};
use nanoexpr::{ErrorKind, Evaluator, Functions, Math, PercentSign};
use pinyin::ToPinyin;
use std::{collections::HashSet, path::Path, sync::Arc};

pub const DEFAULT_TOOLS: &str = include_str!("../../../resources/tools.example.json");
mod discovery;
mod payload;

pub use discovery::load;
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

fn key(s: &str) -> String {
    s.chars()
        .filter(|c| !c.is_whitespace())
        .flat_map(char::to_lowercase)
        .collect()
}

#[derive(PartialEq, Eq)]
struct Phonetics {
    full: String,
    initials: String,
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

#[derive(PartialEq, Eq)]
pub struct Entry {
    name: String,
    target: String,
    kind: &'static str,
    lookup: String,
    phonetics: Phonetics,
    aliases: Vec<String>,
    app_identity: Option<String>,
    system_launch: Option<windows_settings::Launch>,
    category: Option<String>,
    available: bool,
}

impl Entry {
    fn new(name: String, target: String, kind: &'static str, aliases: Vec<String>) -> Self {
        let lookup = key(&name);
        let phonetics = phonetics(&name);
        Self {
            name,
            target,
            kind,
            lookup,
            phonetics,
            aliases: aliases.iter().map(|s| key(s)).collect(),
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
    let mut hits: Vec<_> = entries
        .iter()
        .filter_map(|e| {
            if !e.available || !prefs.command_enabled(&e.target) {
                return None;
            }
            let score = e.score(&q).or_else(|| prefs.alias_matches(&e.target, &q).then_some(2))?;
            let pinned = prefs.pins.iter().position(|t| t == &e.target);
            let recent = prefs.recent.iter().position(|t| t == &e.target);
            let panel_pinned = prefs.panel_pins.contains(&e.target);
            let name_len = if q.is_empty() { 0 } else { e.name.chars().count() };
            Some((
                score,
                pinned.unwrap_or(usize::MAX),
                name_len,
                recent.unwrap_or(usize::MAX),
                !panel_pinned,
                e,
            ))
        })
        .collect();
    hits.sort_unstable_by(|a, b| {
        (a.0, a.1, a.2, a.3, a.4, &a.5.name, &a.5.target)
            .cmp(&(b.0, b.1, b.2, b.3, b.4, &b.5.name, &b.5.target))
    });
    let mut remaining = 80usize;
    let mut shown_apps = HashSet::new();
    rows.extend(hits.into_iter().filter_map(|(_, pin, _, recent, not_panel_pinned, entry)| {
        let saved = pin != usize::MAX || recent != usize::MAX || !not_panel_pinned;
        if q.is_empty() && !saved && entry.kind == "system-setting" {
            return None;
        }
        if entry.app_identity.as_ref().is_some_and(|id| !shown_apps.insert(id))
            && (entry.kind == "app" || !saved)
        {
            return None;
        }
        if remaining == 0 && !(q.is_empty() && saved) {
            return None;
        }
        remaining = remaining.saturating_sub(1);
        Some(entry.row())
    }));
    rows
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
