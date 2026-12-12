use super::{digest, manifest::Enter, Installed, Invocation, Registry};
use crate::{
    launcher::catalog::{self, Action, Payload, ResultRow},
    platform,
    settings::preferences::Preferences,
};

const SHORTCUT_PREFIX: &str = "plugin-command:";
const WINDOW_SHORTCUT_PREFIX: &str = "plugin-window-command:";
const CONTENT_SHORTCUT_PREFIX: &str = "plugin-content-command:";

pub fn is_plugin_shortcut(key: &str) -> bool {
    key.starts_with(SHORTCUT_PREFIX) || is_window_shortcut(key) || is_content_shortcut(key)
}

pub fn is_window_shortcut(key: &str) -> bool {
    key.starts_with(WINDOW_SHORTCUT_PREFIX)
}

pub fn is_content_shortcut(key: &str) -> bool {
    key.starts_with(CONTENT_SHORTCUT_PREFIX)
}

pub(super) fn keyword_shortcut_key(id: &str, code: &str, keyword: &str) -> String {
    let command = serde_json::json!([code, keyword]);
    format!("{SHORTCUT_PREFIX}{id}:{command}")
}

pub(super) fn rule_shortcut_key(id: &str, code: &str, rule: &serde_json::Value) -> String {
    let prefix = if rule.get("type").and_then(serde_json::Value::as_str) == Some("window") {
        WINDOW_SHORTCUT_PREFIX
    } else {
        CONTENT_SHORTCUT_PREFIX
    };
    let command = serde_json::json!([code, digest(rule.to_string())]);
    format!("{prefix}{id}:{command}")
}

impl Registry {
    pub fn rows(
        &self,
        query: &str,
        context: Option<&Payload>,
        prefs: &Preferences,
        recommendation_pins: &[String],
    ) -> Vec<ResultRow> {
        self.rows_until_cancelled(query, context, prefs, recommendation_pins, &std::sync::atomic::AtomicBool::new(false))
    }

    pub(crate) fn rows_until_cancelled(
        &self, query: &str, context: Option<&Payload>, prefs: &Preferences,
        recommendation_pins: &[String], cancelled: &std::sync::atomic::AtomicBool,
    ) -> Vec<ResultRow> {
        let mut rows = Vec::new();
        let mut recommendations = Vec::new();
        let query = query.trim();
        if query.len() > 64 * 1024 {
            return rows;
        }
        let normalized = catalog::key(query);
        for plugin in self.installed.iter().filter(|p| p.available()) {
            if cancelled.load(std::sync::atomic::Ordering::Relaxed) { return Vec::new(); }
            let manifest = &plugin.manifest;
            let mut commands = manifest.commands(query, &normalized, context, &plugin.id, prefs);
            let entry_id = format!("plugin:{}", plugin.id);
            if context.is_none()
                && prefs.command_enabled(&entry_id)
                && (query.is_empty()
                    || manifest.matches_name(&normalized)
                    || prefs.alias_matches(&entry_id, query))
                && !commands
                    .iter()
                    .any(|(_, enter, _)| !enter.is_recommendation())
                && !manifest.disabled_keyword_matches(query, &normalized, &plugin.id, prefs)
            {
                commands.push((
                    manifest.title().to_owned(),
                    manifest.default_enter(),
                    entry_id,
                ));
            }
            for (title, enter, id) in commands {
                if enter.is_recommendation() {
                    recommendations.push(self.command_row(plugin, title, enter, id));
                } else if query.is_empty() || rows.len() < 32 {
                    rows.push(self.command_row(plugin, title, enter, id));
                }
            }
        }
        let ranks: std::collections::HashMap<_, _> = recommendation_pins.iter()
            .enumerate().rev().map(|(i, key)| (key, i)).collect();
        recommendations.sort_by_key(|row| {
            row.recommendation_key
                .as_ref()
                .and_then(|key| ranks.get(key).copied())
                .unwrap_or(usize::MAX)
        });
        rows.extend(recommendations.into_iter().take(80));
        rows
    }

    pub fn window_rows(
        &self,
        query: &str,
        window: &platform::WindowInfo,
        prefs: &Preferences,
    ) -> Vec<ResultRow> {
        const LIMIT: usize = 32;
        let mut rows = Vec::new();
        let query = query.trim();
        for plugin in self.installed.iter().filter(|plugin| plugin.available()) {
            let commands = plugin.manifest.window_commands(
                query,
                window,
                LIMIT - rows.len(),
                &plugin.id,
                prefs,
            );
            rows.extend(
                commands
                    .into_iter()
                    .map(|(title, enter, id)| self.command_row(plugin, title, enter, id)),
            );
            if rows.len() >= LIMIT {
                break;
            }
        }
        rows
    }

    fn command_row(
        &self,
        plugin: &Installed,
        title: String,
        enter: Enter,
        command_id: String,
    ) -> ResultRow {
        let shortcut_key = is_plugin_shortcut(&command_id).then(|| command_id.clone());
        let manifest = &plugin.manifest;
        let window_match = enter.is_window_match();
        let recommendation_key = enter
            .is_recommendation()
            .then(|| serde_json::json!([&plugin.id, &enter.code, &title]).to_string());
        let mut row = ResultRow::new(
            "plugin",
            title,
            manifest.title(),
            Action::Plugin(Invocation {
                id: plugin.id.clone(),
                enter,
                shortcut_key,
            }),
        );
        row.window_match = window_match;
        row.recommendation_key = recommendation_key;
        row.command_id = Some(command_id);
        row.key = Some(format!("plugin:{}", plugin.id));
        row.icon = plugin.display_icon();
        row
    }

    pub fn shortcut_row(&self, key: &str) -> Option<ResultRow> {
        let (id, command) = key.strip_prefix(SHORTCUT_PREFIX)?.split_once(':')?;
        let plugin = self
            .installed
            .iter()
            .find(|plugin| plugin.id == id && plugin.available())?;
        let (code, keyword): (String, String) = serde_json::from_str(command).ok()?;
        let enter = plugin.manifest.keyword_enter(&code, &keyword)?;
        Some(self.command_row(plugin, keyword, enter, key.to_owned()))
    }

    pub(crate) fn row_by_command_id(&self, key: &str) -> Option<ResultRow> {
        if let Some(row) = self.shortcut_row(key) {
            return Some(row);
        }
        let id = key.strip_prefix("plugin:")?;
        let plugin = self
            .installed
            .iter()
            .find(|plugin| plugin.id == id && plugin.available())?;
        Some(self.command_row(
            plugin,
            plugin.manifest.title().to_owned(),
            plugin.manifest.default_enter(),
            key.to_owned(),
        ))
    }

    pub fn shortcut_available(&self, key: &str) -> bool {
        if is_window_shortcut(key) || is_content_shortcut(key) {
            self.rule_binding(key).is_some_and(|(plugin, code, rule)| {
                plugin
                    .manifest
                    .shortcut_rule(&code, &rule, is_window_shortcut(key))
                    .is_some()
            })
        } else {
            self.shortcut_row(key).is_some()
        }
    }

    pub fn window_shortcut_row(
        &self,
        key: &str,
        window: &platform::WindowInfo,
    ) -> Option<ResultRow> {
        let (plugin, code, rule) = self.rule_binding(key)?;
        let (title, enter) = plugin.manifest.window_shortcut(&code, &rule, window)?;
        Some(self.command_row(plugin, title, enter, key.to_owned()))
    }

    pub fn content_shortcut_row(&self, key: &str, context: &Payload) -> Option<ResultRow> {
        let (plugin, code, rule) = self.rule_binding(key)?;
        let (title, enter) = plugin.manifest.content_shortcut(&code, &rule, context)?;
        Some(self.command_row(plugin, title, enter, key.to_owned()))
    }

    pub fn text_selection_shortcut(&self, key: &str) -> bool {
        is_content_shortcut(key)
            && self
                .rule_binding(key)
                .and_then(|(plugin, code, rule)| plugin.manifest.shortcut_rule(&code, &rule, false))
                .and_then(|(_, rule)| rule.get("type").and_then(serde_json::Value::as_str))
                .is_some_and(|kind| matches!(kind, "regex" | "over"))
    }

    fn rule_binding(&self, key: &str) -> Option<(&Installed, String, String)> {
        let (id, command) = key
            .strip_prefix(WINDOW_SHORTCUT_PREFIX)
            .or_else(|| key.strip_prefix(CONTENT_SHORTCUT_PREFIX))?
            .split_once(':')?;
        let plugin = self
            .installed
            .iter()
            .find(|plugin| plugin.id == id && plugin.available())?;
        let (code, rule) = serde_json::from_str::<(String, String)>(command).ok()?;
        Some((plugin, code, rule))
    }

    pub fn managed_commands(
        &self,
    ) -> impl Iterator<Item = crate::launcher::command_manager::Definition> + '_ {
        self.installed
            .iter()
            .filter(|plugin| {
                !plugin.is_legacy_bundled() && plugin.manifest.runtime_unavailable().is_none()
            })
            .flat_map(|plugin| {
                let source = plugin.manifest.title();
                let icon = plugin.display_icon();
                let entry = crate::launcher::command_manager::Definition::plugin(
                    format!("plugin:{}", plugin.id),
                    source,
                    source,
                    "entry",
                    plugin.enabled,
                    icon.clone(),
                );
                std::iter::once(entry).chain(plugin.manifest.declared_commands(&plugin.id).map(
                    move |(id, title, kind)| {
                        crate::launcher::command_manager::Definition::plugin(
                            id,
                            title,
                            source,
                            kind,
                            plugin.enabled,
                            icon.clone(),
                        )
                    },
                ))
            })
    }
}
