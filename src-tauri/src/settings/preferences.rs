use crate::{launcher::catalog::keyword_matches, platform};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, HashSet},
    fs, io,
    path::Path,
};

const STATE_FILE: &str = "state.json";
const RECENT_LIMIT: usize = 24;

#[derive(Clone, Default, Serialize, Deserialize)]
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
}

impl Preferences {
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
        Self::from_read(platform::read_config_file(STATE_FILE))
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
            load_error: Some(format!("无法读取 state.json，已保留原文件。请修复后重启 WTools：{error}")),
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
        fs::create_dir_all(dir).map_err(|error| error.to_string())?;
        let bytes = serde_json::to_vec(&next).map_err(|error| error.to_string())?;
        platform::atomic_write(&dir.join(STATE_FILE), &bytes).map_err(|error| error.to_string())?;
        *self = next;
        Ok(())
    }

    pub(crate) fn record_recent(&mut self, key: String) -> Result<(), String> {
        self.update(|prefs| {
            prefs.recent.retain(|item| item != &key);
            prefs.recent.insert(0, key);
            prefs.recent.truncate(RECENT_LIMIT);
        })
    }
}
