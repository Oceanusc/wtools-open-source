use crate::plugins::runtime::{cache, Running};
use crate::{platform, plugins};
use serde::Serialize;
use std::{fs, path::Path, sync::Mutex};
use tauri::{AppHandle, Manager};

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DataSummary {
    pub config_dir: String,
    pub total_bytes: u64,
    pub plugin_cache_bytes: u64,
    pub state_bytes: u64,
    pub plugin_count: usize,
    pub clipboard_count: usize,
}

fn visit_files(path: &Path, mut visit: impl FnMut(&Path, u64)) {
    let mut pending = vec![path.to_path_buf()];
    while let Some(directory) = pending.pop() {
        let Ok(entries) = fs::read_dir(directory) else {
            continue;
        };
        for entry in entries.flatten() {
            let Ok(metadata) = entry.metadata() else {
                continue;
            };
            // Windows junctions can point outside the data directory or form cycles.
            use std::os::windows::fs::MetadataExt;
            if metadata.file_attributes() & 0x400 != 0 {
                continue;
            }
            if metadata.is_dir() {
                pending.push(entry.path());
            } else if metadata.is_file() {
                visit(&entry.path(), metadata.len());
            }
        }
    }
}

fn data_sizes(dir: &Path) -> (u64, u64) {
    let mut total = 0u64;
    let mut cached = 0u64;
    visit_files(dir, |path, size| {
        total = total.saturating_add(size);
        if path.strip_prefix(dir).ok().and_then(cache::owner).is_some() {
            cached = cached.saturating_add(size);
        }
    });
    (total, cached)
}

#[derive(Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CacheCleanup {
    cleared_bytes: u64,
    skipped_files: usize,
}

fn clear_plugin_cache(dir: &Path, running: &Running) -> CacheCleanup {
    let mut result = CacheCleanup::default();
    for root in cache::profile_roots(dir) {
        visit_files(&root, |path, size| {
            let Some(id) = path.strip_prefix(dir).ok().and_then(cache::owner) else {
                return;
            };
            if cache::remove_file(running, id, path) {
                result.cleared_bytes = result.cleared_bytes.saturating_add(size);
            } else {
                result.skipped_files += 1;
            }
        });
    }
    result
}

#[tauri::command]
pub async fn settings_clear_plugin_cache(app: AppHandle) -> Result<CacheCleanup, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let dir = platform::config_dir().map_err(|error| error.to_string())?;
        Ok(clear_plugin_cache(&dir, &app.state::<Running>()))
    })
    .await
    .map_err(|error| error.to_string())?
}

#[tauri::command]
pub async fn settings_data_summary(app: AppHandle) -> Result<DataSummary, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let dir = platform::config_dir().map_err(|error| error.to_string())?;
        let (total_bytes, plugin_cache_bytes) = data_sizes(&dir);
        let state_bytes = fs::metadata(dir.join("state.json"))
            .map(|m| m.len())
            .unwrap_or(0);
        let plugin_count = app
            .state::<Mutex<plugins::Registry>>()
            .lock()
            .unwrap()
            .installed()
            .len();
        let clipboard_count = app.state::<crate::clipboard::history::History>().len();
        Ok(DataSummary {
            config_dir: dir.to_string_lossy().into_owned(),
            total_bytes,
            plugin_cache_bytes,
            state_bytes,
            plugin_count,
            clipboard_count,
        })
    })
    .await
    .map_err(|error| error.to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_nested_files_in_an_isolated_directory() {
        let unique = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root =
            std::env::temp_dir().join(format!("wtools-data-test-{}-{unique}", std::process::id()));
        let nested = root.join("nested");
        fs::create_dir_all(&nested).unwrap();
        fs::write(root.join("state.json"), b"{}").unwrap();
        fs::write(nested.join("data.bin"), b"abcdef").unwrap();
        assert_eq!(data_sizes(&root), (8, 0));
        assert_eq!(data_sizes(&root.join("missing")), (0, 0));
        fs::remove_file(root.join("state.json")).unwrap();
        fs::remove_file(nested.join("data.bin")).unwrap();
        fs::remove_dir(&nested).unwrap();
        fs::remove_dir(&root).unwrap();
    }

    #[test]
    fn clears_only_counted_cache_files_and_keeps_persistent_storage() {
        let unique = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = std::env::temp_dir().join(format!("wtools-cache-test-{}-{unique}", std::process::id()));
        let profile = root.join("plugin-webviews").join("a".repeat(64)).join("EBWebView");
        let cache = profile.join("Default/Code Cache/js");
        let storage = profile.join("Default/Local Storage/leveldb");
        fs::create_dir_all(&cache).unwrap();
        fs::create_dir_all(&storage).unwrap();
        fs::write(cache.join("index"), b"code").unwrap();
        fs::write(storage.join("data"), b"saved").unwrap();
        assert_eq!(data_sizes(&root), (9, 4));
        let result = clear_plugin_cache(&root, &Running::default());
        assert_eq!((result.cleared_bytes, result.skipped_files), (4, 0));
        assert_eq!(data_sizes(&root), (5, 0));
        assert_eq!(fs::read(storage.join("data")).unwrap(), b"saved");
        fs::remove_dir_all(&root).unwrap();
    }
}
