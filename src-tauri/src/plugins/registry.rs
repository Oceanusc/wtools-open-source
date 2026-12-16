use super::{
    archive::limited_read,
    bundled,
    manifest::{Enter, Manifest},
    official,
};
use crate::{launcher::catalog, platform};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{fs, path::PathBuf, sync::Arc};

#[derive(Clone)]
pub struct Invocation {
    pub(super) id: String,
    pub(super) enter: Enter,
    pub(crate) shortcut_key: Option<String>,
}

impl Invocation {
    pub fn supports_selection_copy(&self) -> bool {
        self.enter.is_text_content_rule()
    }

    pub fn is_regex_match(&self) -> bool {
        self.enter.is_regex()
    }
}

#[derive(Clone, Deserialize, Serialize)]
pub struct Installed {
    pub id: String,
    pub manifest: Manifest,
    #[serde(default)]
    pub(super) dynamic_feature_codes: Vec<String>,
    pub(super) blob: String,
    pub(super) source: String,
    pub(super) enabled: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(super) memo_access: bool,
    #[serde(default)]
    pub(super) icon: Option<String>,
    #[serde(default)]
    pub(super) main_push_enabled: bool,
    #[serde(default)]
    pub(super) main_push_scanned: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) development_dir: Option<PathBuf>,
}

impl Installed {
    pub(super) fn display_icon(&self) -> Option<String> {
        self.icon.clone().or_else(|| {
            (self.source == "builtin" && self.manifest.name == bundled::EXAMPLE_NAME)
                .then(bundled::example_icon)
        })
    }

    pub(super) fn available(&self) -> bool {
        self.enabled && !self.is_legacy_bundled() && self.manifest.runtime_unavailable().is_none()
    }

    pub(super) fn is_legacy_bundled(&self) -> bool {
        // Keep the previous settings for an explicit market install.
        self.source == "builtin" && official::Tool::named(&self.manifest.name).is_some()
    }
}

#[derive(Clone, Serialize)]
pub struct InstalledSummary {
    id: String,
    name: String,
    title: String,
    description: String,
    version: String,
    author: String,
    source: String,
    enabled: bool,
    removable: bool,
    #[serde(rename = "unavailableReason", skip_serializing_if = "Option::is_none")]
    unavailable_reason: Option<&'static str>,
    #[serde(rename = "developmentDir", skip_serializing_if = "Option::is_none")]
    development_dir: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    logo: Option<String>,
}

impl From<&Installed> for InstalledSummary {
    fn from(p: &Installed) -> Self {
        Self {
            id: p.id.clone(),
            name: p.manifest.name.clone(),
            title: catalog::shorten(p.manifest.title(), 100),
            description: catalog::shorten(&p.manifest.description, 500),
            version: p.manifest.version.clone(),
            author: catalog::shorten(&p.manifest.author, 80),
            enabled: p.available(),
            unavailable_reason: p.manifest.runtime_unavailable(),
            removable: true,
            development_dir: p
                .development_dir
                .as_ref()
                .map(|path| path.to_string_lossy().into_owned()),
            logo: p.display_icon(),
            source: p.source.clone(),
        }
    }
}

pub(super) fn digest(bytes: impl AsRef<[u8]>) -> String {
    encode_digest(Sha256::digest(bytes))
}

fn encode_digest(bytes: impl IntoIterator<Item = u8>) -> String {
    use std::fmt::Write;
    let mut out = String::with_capacity(64);
    for byte in bytes {
        write!(out, "{byte:02x}").unwrap();
    }
    out
}

pub(super) fn id(name: &str) -> String {
    digest(name.to_ascii_lowercase())
}
pub(super) fn hex_hash(hash: &str) -> bool {
    hash.len() == 64
        && hash
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}

#[derive(Default)]
pub struct Registry {
    pub(super) installed: Arc<Vec<Installed>>,
    pub(super) note: Option<String>,
}

pub(super) fn folder() -> Result<PathBuf, String> {
    platform::config_dir()
        .map(|p| p.join("plugins"))
        .map_err(|e| e.to_string())
}

impl Registry {
    pub(crate) fn search_snapshot(&self) -> Self {
        Self { installed: self.installed.clone(), note: self.note.clone() }
    }

    pub(crate) fn same_plugins(&self, snapshot: &Self) -> bool {
        Arc::ptr_eq(&self.installed, &snapshot.installed)
    }

    pub fn load() -> Self {
        let read = (|| -> Result<Vec<Installed>, String> {
            let at = folder()?.join("registry.json");
            let raw = match fs::File::open(at) {
                Ok(file) => limited_read(file, 8 * 1024 * 1024).map_err(|e| e.to_string())?,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(vec![]),
                Err(e) => return Err(e.to_string()),
            };
            let installed: Vec<Installed> =
                serde_json::from_slice(&raw).map_err(|e| e.to_string())?;
            if installed.len() > 64 + official::Tool::COUNT
                || installed
                    .iter()
                    .filter(|p| official::Tool::named(&p.manifest.name).is_none())
                    .count()
                    > 64
                || installed
                    .iter()
                    .any(|p| !hex_hash(&p.blob) || p.id != id(&p.manifest.name))
            {
                return Err("插件索引中的记录无效".into());
            }
            Ok(installed)
        })();
        match read {
            Ok(installed) => Self {
                installed: Arc::new(installed),
                ..Self::default()
            },
            Err(e) => Self {
                note: Some(format!("无法读取插件索引，未改动原文件：{e}")),
                ..Self::default()
            },
        }
    }

    pub(super) fn update<T>(
        &mut self,
        edit: impl FnOnce(&mut Vec<Installed>) -> Result<T, String>,
    ) -> Result<T, String> {
        let mut next = self.installed.as_ref().clone();
        let result = edit(&mut next)?;
        self.persist(&next)?;
        self.installed = Arc::new(next);
        Ok(result)
    }

    fn persist(&self, installed: &[Installed]) -> Result<(), String> {
        if let Some(note) = &self.note {
            return Err(note.clone());
        }
        let root = folder()?;
        fs::create_dir_all(&root).map_err(|e| e.to_string())?;
        let bytes = serde_json::to_vec(&installed).map_err(|e| e.to_string())?;
        if bytes.len() > 8 * 1024 * 1024 { return Err("插件索引超过 8 MiB，未改动已有数据".into()); }
        platform::atomic_write(&root.join("registry.json"), &bytes).map_err(|e| e.to_string())
    }

    pub(crate) fn installed(&self) -> Vec<InstalledSummary> {
        self.installed
            .iter()
            .filter(|p| !p.is_legacy_bundled())
            .map(Into::into)
            .collect()
    }

    pub fn plugin_name(&self, invocation: &Invocation) -> Option<String> {
        self.installed
            .iter()
            .find(|plugin| plugin.id == invocation.id)
            .map(|plugin| plugin.manifest.name.clone())
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    pub(in crate::plugins) fn example() -> Installed {
        let manifest = Manifest::parse(
            &super::super::archive::Package::parse(&bundled::example_archive().unwrap()).unwrap(),
        )
        .unwrap();
        Installed {
            dynamic_feature_codes: Vec::new(),
            id: id(&manifest.name),
            manifest,
            blob: digest("isolated-test"),
            source: "test".into(),
            enabled: true,
            memo_access: false,
            icon: None,
            main_push_enabled: false,
            main_push_scanned: true,
            development_dir: None,
        }
    }

    #[test]
    fn snapshot_matches_example_keywords_and_survives_replacement() {
        let mut registry = Registry { installed: Arc::new(vec![example()]), note: None };
        let snapshot = registry.search_snapshot();
        registry.installed = Arc::default();
        assert!(!registry.same_plugins(&snapshot));
        let prefs = crate::settings::preferences::Preferences::default();
        for (query, label) in [("文本统计", "文本统计"), ("wb tj", "文本统计"), ("TEXT STATS", "text stats")] {
            assert!(snapshot.rows(query, None, &prefs, &[]).iter().any(|row| row.title == label), "{query}");
            assert!(registry.rows(query, None, &prefs, &[]).is_empty());
        }
    }

    #[test]
    #[ignore = "manual release benchmark"]
    fn benchmark_plugin_search() {
        let installed = (0..64).map(|i| {
            let mut plugin = example();
            plugin.id = format!("test-{i}");
            plugin
        }).collect();
        let registry = Registry { installed: Arc::new(installed), note: None };
        let prefs = crate::settings::preferences::Preferences::default();
        for query in ["wbtj", "missing"] {
            let mut samples = Vec::new();
            for _ in 0..101 {
                let start = std::time::Instant::now();
                std::hint::black_box(registry.rows(query, None, &prefs, &[]));
                samples.push(start.elapsed().as_micros());
            }
            samples.sort_unstable();
            println!("64 example plugins {query:?} median={}us p95={}us", samples[50], samples[95]);
        }
    }

    #[test]
    fn rejected_edits_and_failed_persistence_preserve_memory() {
        let mut registry = Registry {
            installed: Arc::new(vec![example()]),
            note: Some("test write blocked".into()),
        };
        let snapshot = registry.search_snapshot();
        assert!(registry.same_plugins(&snapshot));
        assert!(!registry.same_plugins(&Registry::default()));
        let original = serde_json::to_vec(registry.installed.as_ref()).unwrap();
        let rejected: Result<(), String> = registry.update(|next| {
            next.clear();
            Err("invalid edit".into())
        });
        assert_eq!(rejected.unwrap_err(), "invalid edit");
        assert_eq!(serde_json::to_vec(registry.installed.as_ref()).unwrap(), original);
        let failed = registry.update(|next| {
            next.clear();
            Ok(())
        });
        assert_eq!(failed.unwrap_err(), "test write blocked");
        assert!(registry.same_plugins(&snapshot));
        assert_eq!(serde_json::to_vec(registry.installed.as_ref()).unwrap(), original);
    }
}
