use super::{discovery::{app_aliases, app_identity, internet_shortcut_identity}, phonetics, Entry, Phonetics};
use crate::{platform::{self, shell}, sync::account};
use serde::{Deserialize, Serialize};
use std::{collections::{BTreeMap, HashSet}, fs, os::windows::fs::MetadataExt, path::{Path, PathBuf}};

// Bump the format when name normalization, pinyin or deduplication changes.
const FILE: &str = "shortcut-index-v2.dat";
const MAX_BYTES: u64 = 8 * 1024 * 1024;

#[derive(Serialize, Deserialize, PartialEq, Eq, Clone, Copy)]
struct Stamp {
    created: u64,
    written: u64,
    size: u64,
    attributes: u32,
}

impl Stamp {
    fn from_metadata(meta: &fs::Metadata) -> Self {
        Self {
            created: meta.creation_time(), written: meta.last_write_time(),
            size: meta.file_size(), attributes: meta.file_attributes(),
        }
    }
}

#[derive(Serialize, Deserialize, PartialEq, Eq)]
struct Shortcut {
    stamp: Stamp,
    name: String,
    aliases: Vec<String>,
    phonetics: Phonetics,
    app_id: Option<String>,
    identity: Option<String>,
    retry: bool,
}

impl Shortcut {
    fn describe(target: &str, stamp: Stamp, shell: Option<&shell::Catalog>) -> Self {
        let path = Path::new(target);
        let stem = path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
        let extension = path.extension().unwrap_or_default().to_string_lossy();
        let link = extension.eq_ignore_ascii_case("lnk");
        let info = shell.filter(|_| link).and_then(|shell| shell.describe_path(target));
        let (name, aliases, app_id, identity, retry) = if let Some(info) = info {
            let mut aliases = app_aliases(&info);
            aliases.push(stem);
            let identity = app_identity(&info);
            (info.name, aliases, info.id.map(|id| id.to_lowercase()), identity, false)
        } else {
            let identity = if extension.eq_ignore_ascii_case("url") {
                internet_shortcut_identity(path)
            } else { None };
            (stem, Vec::new(), None, identity, link)
        };
        Self { stamp, phonetics: phonetics(&name), name, aliases, app_id, identity, retry }
    }
}

// Only verified shortcuts and AppsFolder identifiers can be restored.
// System operations and custom commands always come from their original sources.
#[derive(Default, Serialize, Deserialize)]
pub(crate) struct ShortcutIndex {
    files: BTreeMap<String, Shortcut>,
    pub(super) packages: Vec<Package>,
    #[serde(skip)]
    pub(super) sources: Option<super::discovery::Sources>,
    #[serde(skip)]
    pruned: bool,
}

#[derive(Serialize, Deserialize, PartialEq, Eq)]
pub(super) struct Package {
    pub target: String,
    pub name: String,
    pub id: Option<String>,
    pub aliases: Vec<String>,
    pub identity: Option<String>,
    pub phonetics: Phonetics,
}

impl ShortcutIndex {
    pub(crate) fn read() -> Self {
        let read = || {
            let file = fs::File::open(platform::config_dir().ok()?.join(FILE)).ok()?;
            let mut bytes = account::read_limited(file, MAX_BYTES).ok()?;
            let plain = account::transform(&mut bytes, false).ok()?;
            serde_json::from_slice::<Self>(&plain).ok()
        };
        let mut index = read().unwrap_or_default();
        let roots = platform::start_folders();
        let count = index.files.len() + index.packages.len();
        index.files.retain(|target, item| {
            let path = Path::new(target);
            roots.iter().any(|root| path.starts_with(root))
                && !path.components().any(|c| matches!(c, std::path::Component::ParentDir))
                && path.extension().and_then(|ext| ext.to_str()).is_some_and(supported)
                && path.metadata().is_ok_and(|meta| meta.is_file() && Stamp::from_metadata(&meta) == item.stamp)
        });
        index.packages.retain(|item| valid_package(&item.target, item.id.as_deref()));
        index.pruned = count != index.files.len() + index.packages.len();
        index
    }

    pub(super) fn populated(&self) -> bool {
        !self.files.is_empty() || !self.packages.is_empty()
    }

    pub(super) fn save(&self) -> Result<(), String> {
        let mut bytes = serde_json::to_vec(self).map_err(|e| e.to_string())?;
        if bytes.len() as u64 > MAX_BYTES { return Ok(()); }
        // Deduplication identities may include private shortcut arguments.
        let encrypted = account::transform(&mut bytes, true)?;
        if encrypted.len() as u64 > MAX_BYTES { return Ok(()); }
        let dir = platform::config_dir().map_err(|e| e.to_string())?;
        fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        platform::atomic_write(&dir.join(FILE), &encrypted).map_err(|e| e.to_string())
    }

    pub(super) fn update(
        &mut self, shell: Option<&shell::Catalog>, roots: Option<&[PathBuf]>, force: bool, persist: bool,
    ) -> bool {
        let started = crate::settings::debug::enabled().then(std::time::Instant::now);
        let files = enumerate(roots.map_or_else(platform::start_folders, |paths| paths.to_vec()));
        let mut reused = 0;
        let scanned = files.len();
        let mut changed = std::mem::take(&mut self.pruned);
        self.files.retain(|target, _| {
            let keep = files.contains_key(target) || roots.is_some_and(|roots|
                !roots.iter().any(|root| Path::new(target).starts_with(root)));
            if !keep {
                changed = true;
                if persist { platform::icons::invalidate(target); }
            }
            keep
        });
        for (target, stamp) in files {
            let previous = self.files.get(&target);
            if !force && previous.is_some_and(|entry| entry.stamp == stamp && !entry.retry) {
                reused += 1;
                continue;
            }
            let next = Shortcut::describe(&target, stamp, shell);
            if previous != Some(&next) {
                if persist && previous.is_some() { platform::icons::invalidate(&target); }
                self.files.insert(target, next);
                changed = true;
            }
        }
        if let Some(started) = started {
            crate::settings::debug::push_debug_log(&format!(
                "快捷方式共检查 {scanned} 条，复用 {reused} 条，处理耗时 {} ms", started.elapsed().as_millis()
            ));
        }
        changed
    }

    pub(super) fn entries(&self) -> (Vec<Entry>, HashSet<String>, HashSet<String>) {
        let mut seen = HashSet::new();
        let mut ids = HashSet::new();
        let mut entries = Vec::with_capacity(self.files.len());
        for (target, item) in &self.files {
            if !seen.insert(target.to_lowercase()) { continue; }
            if let Some(id) = &item.app_id { ids.insert(id.clone()); }
            let mut entry = Entry::with_phonetics(item.name.clone(), target.clone(), "app",
                item.aliases.clone(), item.phonetics.clone());
            entry.app_identity.clone_from(&item.identity);
            entries.push(entry);
        }
        (entries, seen, ids)
    }
}

fn valid_package(target: &str, app_id: Option<&str>) -> bool {
    let Some(id) = target.strip_prefix("shell:AppsFolder\\") else { return false };
    if id.is_empty() || id.chars().any(char::is_control) { return false; }
    if !id.contains(['\\', '/', ':']) { return true; }
    // AppsFolder also returns IDs such as {KnownFolderGuid}\Vendor\App.exe.
    // Keep the full shell namespace target and require its original AppUserModelID.
    if app_id != Some(id.to_lowercase().as_str()) { return false; }
    if id.starts_with("https://") || id.starts_with("http://") {
        return tauri::Url::parse(id).is_ok_and(|url| url.has_host());
    }
    let Some((root, rest)) = id.split_once('\\') else { return false };
    let drive = root.len() == 2 && root.as_bytes()[0].is_ascii_alphabetic() && root.ends_with(':');
    let known_folder = root.len() == 38 && root.starts_with('{') && root.ends_with('}')
        && root.as_bytes()[1..37].iter().enumerate().all(|(i, c)| {
            if matches!(i, 8 | 13 | 18 | 23) { *c == b'-' } else { c.is_ascii_hexdigit() }
        });
    (drive || known_folder) && !rest.contains([':', '/'])
        && rest.split('\\').all(|part| !matches!(part, "" | "." | ".."))
}

#[test]
fn restore_accepts_known_folder_ids_without_treating_them_as_commands() {
    let id = r"{6d809377-6af0-444b-8957-a3773f02200e}\Vendor\Notes.exe";
    let target = format!(r"shell:AppsFolder\{id}");
    assert!(valid_package(&target, Some(&id.to_lowercase())));
    assert!(!valid_package(&target, None));
    assert!(!valid_package(id, Some(id)));
    assert!(!valid_package(r"shell:AppsFolder\C:\..\cmd.exe", Some(r"c:\..\cmd.exe")));
}

fn supported(extension: &str) -> bool {
    ["lnk", "url", "appref-ms"].iter().any(|ext| extension.eq_ignore_ascii_case(ext))
}

fn enumerate(mut pending: Vec<PathBuf>) -> BTreeMap<String, Stamp> {
    let mut files = BTreeMap::new();
    while let Some(dir) = pending.pop() {
        let Ok(children) = fs::read_dir(dir) else { continue };
        for child in children.flatten() {
            let Ok(meta) = child.metadata() else { continue };
            let path = child.path();
            if meta.is_dir() {
                if meta.file_attributes() & 0x400 == 0 { pending.push(path); }
                continue;
            }
            let Some(extension) = path.extension().and_then(|ext| ext.to_str()) else { continue };
            if !supported(extension) { continue; }
            if let Some(target) = path.to_str() {
                files.insert(target.to_owned(), Stamp::from_metadata(&meta));
            }
        }
    }
    files
}

#[test]
fn scoped_refresh_preserves_other_roots_and_rechecks_changed_files() {
    let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
    let dir = std::env::temp_dir().join(format!("wtools-shortcuts-{}-{stamp}", std::process::id()));
    let a = dir.join("a");
    let b = dir.join("b");
    fs::create_dir_all(&a).unwrap();
    fs::create_dir(&b).unwrap();
    let first = a.join("文档.url");
    let second = b.join("other.appref-ms");
    fs::write(&first, "URL=https://example.org/a").unwrap();
    fs::write(&second, "").unwrap();
    let mut index = ShortcutIndex::default();
    assert!(index.update(None, Some(&[a.clone(), b.clone()]), false, false));
    let mut restored: ShortcutIndex = serde_json::from_slice(&serde_json::to_vec(&index).unwrap()).unwrap();
    let roots = std::slice::from_ref(&a);
    assert!(!restored.update(None, Some(roots), false, false));
    fs::write(&first, "URL=https://example.org/changed").unwrap();
    assert!(restored.update(None, Some(roots), false, false));
    assert_eq!(restored.entries().0.len(), 2);
    fs::remove_file(&first).unwrap();
    assert!(restored.update(None, Some(roots), false, false));
    let entries = restored.entries().0;
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].target, second.to_str().unwrap());
    fs::remove_file(second).unwrap();
    fs::remove_dir(a).unwrap();
    fs::remove_dir(b).unwrap();
    fs::remove_dir(dir).unwrap();
}
