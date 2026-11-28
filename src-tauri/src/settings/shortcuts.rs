use crate::app::session::Session;
use serde::Serialize;
use std::sync::Mutex;
use tauri::State;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ShortcutEntry {
    pub command_id: String,
    pub shortcut: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AliasEntry {
    pub command_id: String,
    pub aliases: Vec<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ShortcutsSnapshot {
    pub launcher_hotkey: String,
    pub command_hotkeys: Vec<ShortcutEntry>,
    pub aliases: Vec<AliasEntry>,
}

#[tauri::command]
pub fn settings_shortcuts_snapshot(state: State<'_, Mutex<Session>>) -> ShortcutsSnapshot {
    let session = state.lock().unwrap();
    let launcher_hotkey = session.hotkey.clone();
    let command_hotkeys = session
        .prefs
        .command_hotkeys
        .iter()
        .map(|(command_id, shortcut)| ShortcutEntry {
            command_id: command_id.clone(),
            shortcut: shortcut.clone(),
        })
        .collect();
    let aliases = session
        .prefs
        .command_overrides
        .iter()
        .filter(|(_, ov)| !ov.aliases.is_empty())
        .map(|(command_id, ov)| AliasEntry {
            command_id: command_id.clone(),
            aliases: ov.aliases.clone(),
        })
        .collect();
    ShortcutsSnapshot {
        launcher_hotkey,
        command_hotkeys,
        aliases,
    }
}
