use crate::{
    launcher::watch::CatalogState, clipboard::commands::ClipboardContext,
    launcher::search::SearchState, launcher::window::WindowState, settings::preferences::Preferences,
};

// Search and command execution read these states together under the launcher lock.
#[derive(Default)]
pub(crate) struct Session {
    pub(crate) prefs: Preferences,
    pub(crate) catalog: CatalogState,
    pub(crate) clipboard: ClipboardContext,
    pub(crate) search: SearchState,
    pub(crate) window: WindowState,
    pub(crate) hotkey: String,
}

impl Session {
    pub(crate) fn load() -> Self {
        Self {
            prefs: Preferences::load(),
            ..Self::default()
        }
    }
}
