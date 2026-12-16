use crate::{launcher::catalog::keyword_matches, platform};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, HashSet},
    fs, io,
    path::Path,
};

const STATE_FILE: &str = "state.json";
pub(super) const BACKUP: &str = "state.backup.dat";
const RECENT_LIMIT: usize = 24;
pub(crate) const PIN_LIMIT: usize = 80;

pub(crate) fn validate_pin(key: &str) -> Result<(), String> {
    if key.is_empty() || key.contains('\0') { return Err("固定项目标无效".into()); }
    if key.len() > 2048 { return Err("固定项目标不能超过 2048 字节".into()); }
    Ok(())
}

#[test]
fn pin_limit_counts_bytes_and_noop_does_not_create_state() {
    assert!(validate_pin(&"a".repeat(2048)).is_ok());
    assert!(validate_pin(&"中".repeat(683)).is_err());
    let dir = std::env::temp_dir().join(format!("wtools-noop-{}", std::process::id()));
    let mut prefs = Preferences::default();
    prefs.update_in(&dir, |p| p.pins.clear()).unwrap();
    assert!(!dir.exists());
}

#[test]
fn ranking_revision_ignores_unrelated_writes() {
    let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
    let dir = std::env::temp_dir().join(format!("wtools-ranking-{}-{stamp}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let mut prefs = Preferences::default();
    prefs.update_in(&dir, |p| p.appearance.wallpaper_blur = 8).unwrap();
    assert_eq!(prefs.ranking_revision, 0);
    prefs.update_in(&dir, |p| p.pins.push("notes".into())).unwrap();
    assert_eq!(prefs.ranking_revision, 1);
    prefs.update_in(&dir, |p| p.command_overrides.clear()).unwrap();
    assert_eq!(prefs.ranking_revision, 1);
    prefs.update_in(&dir, |p| { p.command_hotkeys.insert("notes".into(), "F2".into()); }).unwrap();
    prefs.update_in(&dir, |p| { p.selection_shortcuts.insert("notes".into()); }).unwrap();
    assert_eq!(prefs.ranking_revision, 3);
    let snapshot = prefs.ranking_snapshot();
    assert_eq!(snapshot.command_hotkeys["notes"], "F2");
    assert!(snapshot.selection_shortcuts.contains("notes"));
    fs::remove_file(dir.join(STATE_FILE)).unwrap();
    fs::remove_file(dir.join(BACKUP)).unwrap();
    fs::remove_dir(dir).unwrap();
}

#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Preferences {
    pub recent: Vec<String>,
    pub pins: Vec<String>,
    pub panel_pins: Vec<String>,
    pub recommendation_pins: Vec<String>,
    pub wake: crate::input::wake::Config,
    pub appearance: crate::settings::appearance::Config,
    pub general: crate::settings::general::Config,
    pub modules: crate::settings::config::ExtraModulesConfig,
    pub launcher_hotkey: Option<String>,
    pub command_hotkeys: BTreeMap<String, String>,
    pub selection_shortcuts: HashSet<String>,
    pub command_overrides: BTreeMap<String, crate::launcher::command_manager::Override>,
    pub sync_appearance: Option<crate::sync::Appearance>,
    pub auto_sync: Option<crate::sync::AutoBinding>,
    pub auto_sync_conflict: Option<String>,
    #[serde(skip)]
    load_error: Option<String>,
    #[serde(skip)]
    pub(crate) ranking_revision: u64,
}

impl Preferences {
    // Only fields read by catalog ranking and plugin matching.
    pub(crate) fn ranking_snapshot(&self) -> Self {
        Self {
            pins: self.pins.clone(),
            command_hotkeys: self.command_hotkeys.clone(),
            selection_shortcuts: self.selection_shortcuts.clone(),
            recent: self.recent.clone(),
            panel_pins: self.panel_pins.clone(),
            recommendation_pins: self.recommendation_pins.clone(),
            command_overrides: self.command_overrides.clone(),
            ranking_revision: self.ranking_revision,
            ..Self::default()
        }
    }

    pub fn command_enabled(&self, id: &str) -> bool {
        self.command_overrides
            .get(id)
            .is_none_or(|options| options.enabled)
    }

    pub fn alias_matches(&self, id: &str, query: &str) -> bool {
        self.command_overrides.get(id).is_some_and(|options| {
            options
                .aliases
                .iter()
                .any(|alias| keyword_matches(alias, query))
        })
    }

    pub fn load() -> Self {
        let data = platform::read_config_file(STATE_FILE);
        let existing = data.is_ok();
        let prefs = Self::from_read(data);
        if existing && prefs.load_error.is_none() {
            if let Ok(dir) = platform::config_dir() {
                if !dir.join(BACKUP).is_file() { prefs.backup(&dir); }
            }
        }
        prefs
    }

    fn backup(&self, dir: &Path) {
        let save = || -> Result<(), String> {
            let mut snapshot = self.clone();
            snapshot.recent.clear();
            let mut bytes = serde_json::to_vec(&snapshot).map_err(|e| e.to_string())?;
            let encrypted = crate::sync::account::transform(&mut bytes, true)?;
            platform::atomic_write(&dir.join(BACKUP), &encrypted).map_err(|e| e.to_string())
        };
        if let Err(error) = save() {
            super::debug::push_debug_log(&format!("无法更新配置备份：{error}"));
        }
    }

    pub(super) fn recover(&mut self, dir: &Path) -> Result<(), String> {
        if self.load_error.is_none() { return Err("配置正常，无需恢复".into()); }
        let path = dir.join(STATE_FILE);
        let original = fs::read(&path).map_err(|e| e.to_string())?;
        if serde_json::from_slice::<Self>(&original).is_ok() {
            return Err("当前配置已可读取，请重启 WTools".into());
        }
        let mut backup = fs::read(dir.join(BACKUP)).map_err(|e| e.to_string())?;
        let bytes = crate::sync::account::transform(&mut backup, false)?;
        serde_json::from_slice::<Self>(&bytes).map_err(|e| format!("配置备份无效：{e}"))?;
        let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_nanos();
        platform::atomic_write(&dir.join(format!("state.corrupt-{stamp}.json")), &original)
            .map_err(|e| format!("无法保留损坏的原文件：{e}"))?;
        platform::atomic_write(&path, &bytes).map_err(|e| e.to_string())?;
        // Keep writes blocked until the registered hotkeys and services reload together.
        self.load_error = Some("配置已恢复，请重启 WTools 后继续使用".into());
        Ok(())
    }

    fn from_read(data: io::Result<Vec<u8>>) -> Self {
        let error = match data {
            Ok(bytes) => match serde_json::from_slice(&bytes) {
                Ok(preferences) => return preferences,
                Err(error) => error.to_string(),
            },
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Self::default(),
            Err(error) => error.to_string(),
        };
        Self {
            load_error: Some(format!("无法读取 state.json，已保留原文件。可在「我的数据」恢复备份，或手动修复后重启 WTools：{error}")),
            ..Self::default()
        }
    }

    pub(crate) fn load_error(&self) -> Option<&str> {
        self.load_error.as_deref()
    }

    /// Publish the edited preferences only after the atomic write succeeds.
    pub(crate) fn update(&mut self, edit: impl FnOnce(&mut Self)) -> Result<(), String> {
        let dir = platform::config_dir().map_err(|error| error.to_string())?;
        self.update_in(&dir, edit)
    }

    fn update_in(&mut self, dir: &Path, edit: impl FnOnce(&mut Self)) -> Result<(), String> {
        if let Some(error) = &self.load_error {
            return Err(error.clone());
        }
        let mut next = self.clone();
        edit(&mut next);
        if next == *self { return Ok(()); }
        fs::create_dir_all(dir).map_err(|error| error.to_string())?;
        let bytes = serde_json::to_vec(&next).map_err(|error| error.to_string())?;
        platform::atomic_write(&dir.join(STATE_FILE), &bytes).map_err(|error| error.to_string())?;
        let recent = std::mem::replace(&mut next.recent, self.recent.clone());
        let backup = next != *self || !dir.join(BACKUP).is_file();
        next.recent = recent;
        if backup { next.backup(dir); }
        let changed = self.recent != next.recent || self.pins != next.pins
            || self.panel_pins != next.panel_pins || self.recommendation_pins != next.recommendation_pins
            || self.command_overrides != next.command_overrides
            || self.command_hotkeys != next.command_hotkeys || self.selection_shortcuts != next.selection_shortcuts;
        next.ranking_revision = self.ranking_revision.wrapping_add(u64::from(changed));
        *self = next;
        Ok(())
    }

    pub(crate) fn record_recent(&mut self, key: String) -> Result<(), String> {
        if self.recent_is_current(&key) {
            return Ok(());
        }
        self.update(|prefs| {
            prefs.recent.retain(|item| item != &key);
            prefs.recent.insert(0, key);
            prefs.recent.truncate(RECENT_LIMIT);
        })
    }

    fn recent_is_current(&self, key: &str) -> bool {
        self.load_error.is_none() && self.recent.len() <= RECENT_LIMIT
            && self.recent.first().is_some_and(|first| first == key)
            && !self.recent.iter().skip(1).any(|other| other == key)
    }
}

#[test]
fn repeated_launch_only_skips_a_normalized_recent_list() {
    let mut prefs = Preferences::default();
    assert!(!prefs.recent_is_current("a"));
    prefs.recent = vec!["a".into(), "b".into()];
    assert!(prefs.recent_is_current("a"));
    assert!(!prefs.recent_is_current("b"));
    prefs.recent.push("a".into());
    assert!(!prefs.recent_is_current("a"));
}

#[test]
#[ignore = "manual release benchmark"]
fn benchmark_repeated_launch() {
    let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
    let dir = std::env::temp_dir().join(format!("wtools-recent-{}-{stamp}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let mut prefs = Preferences::default();
    prefs.update_in(&dir, |p| p.recent = (0..RECENT_LIMIT).map(|i| format!("app-{i}")).collect()).unwrap();
    for skip in [false, true] {
        let start = std::time::Instant::now();
        let mut updates = 0;
        for _ in 0..100 {
            let key = std::hint::black_box("app-0").to_owned();
            if skip && prefs.recent_is_current(&key) { continue; }
            prefs.update_in(&dir, |p| {
                p.recent.retain(|item| item != &key);
                p.recent.insert(0, key);
                p.recent.truncate(RECENT_LIMIT);
            }).unwrap();
            updates += 1;
        }
        println!("100 repeated launches skip={skip} update_calls={updates} elapsed={:?}", start.elapsed());
    }
    fs::remove_file(dir.join(STATE_FILE)).unwrap();
    fs::remove_file(dir.join(BACKUP)).unwrap();
    fs::remove_dir(dir).unwrap();
}

#[test]
fn recovery_keeps_broken_file_and_excludes_recent_history() {
    let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
    let dir = std::env::temp_dir().join(format!("wtools-recover-{stamp}"));
    let mut prefs = Preferences::default();
    prefs.update_in(&dir, |prefs| {
        prefs.pins.push("calculator".into());
        prefs.recent.push("private".into());
    }).unwrap();
    assert!(prefs.recover(&dir).is_err());
    let path = dir.join(STATE_FILE);
    fs::write(&path, b"broken").unwrap();
    let mut protected = Preferences::from_read(fs::read(&path));
    protected.recover(&dir).unwrap();
    assert!(protected.update_in(&dir, |p| p.pins.clear()).is_err());
    let restored = Preferences::from_read(fs::read(&path));
    assert_eq!(restored.pins, ["calculator"]);
    assert!(restored.recent.is_empty());
    assert!(fs::read_dir(&dir).unwrap().flatten().any(|e| fs::read(e.path()).unwrap() == b"broken"));
    fs::remove_dir_all(dir).unwrap();
}
