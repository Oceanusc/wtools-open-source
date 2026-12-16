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
    pub backup_bytes: u64,
    pub recovery_needed: bool,
    pub clipboard_bytes: u64,
    pub database_bytes: u64,
    pub profile_bytes: u64,
    pub running_plugins: Vec<PluginUsage>,
    pub plugin_count: usize,
    pub clipboard_count: usize,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginUsage {
    name: String,
    windows: usize,
    bytes: u64,
    private_bytes: Option<u64>,
}

fn private_bytes(pid: u32) -> Option<u64> {
    use windows_sys::Win32::{Foundation::CloseHandle, System::{
        ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS_EX},
        Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION},
    }};
    unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if process.is_null() { return None; }
        let mut memory: PROCESS_MEMORY_COUNTERS_EX = std::mem::zeroed();
        memory.cb = std::mem::size_of_val(&memory) as u32;
        let ok = K32GetProcessMemoryInfo(process, std::ptr::addr_of_mut!(memory).cast(), memory.cb);
        CloseHandle(process);
        (ok != 0).then_some(memory.PrivateUsage as u64)
    }
}

// Query only on demand. The parent and its children may share a WebView2 environment.
fn plugin_usage(app: &AppHandle) -> std::collections::BTreeMap<String, PluginUsage> {
    use std::collections::{BTreeMap, HashSet};
    use webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2Environment8;
    use windows::core::Interface;
    let mut usage = BTreeMap::new();
    let (send, receive) = std::sync::mpsc::channel();
    for (id, name, label) in app.state::<Running>().resources() {
        let Some(window) = app.get_webview_window(&label) else { continue };
        let row = usage.entry(id.clone()).or_insert(PluginUsage { name, windows: 0, bytes: 0, private_bytes: None });
        row.windows += 1;
        let send = send.clone();
        let _ = window.with_webview(move |view| unsafe {
            let Ok(env) = view.environment().cast::<ICoreWebView2Environment8>() else { return };
            let Ok(processes) = env.GetProcessInfos() else { return };
            let mut count = 0;
            if processes.Count(&mut count).is_err() { return; }
            for i in 0..count {
                let Ok(info) = processes.GetValueAtIndex(i) else { continue };
                let mut pid = 0;
                if info.ProcessId(&mut pid).is_ok() && pid > 0 {
                    let _ = send.send((id.clone(), pid as u32));
                }
            }
        });
    }
    drop(send);
    let mut seen = HashSet::new();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(1);
    while let Ok((id, pid)) = receive.recv_timeout(deadline.saturating_duration_since(std::time::Instant::now())) {
        if !seen.insert((id.clone(), pid)) { continue; }
        if let (Some(row), Some(bytes)) = (usage.get_mut(&id), private_bytes(pid)) {
            *row.private_bytes.get_or_insert(0) += bytes;
        }
    }
    usage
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

#[cfg(test)]
fn data_sizes(dir: &Path) -> (u64, u64) {
    measure(dir, |_, _| {})
}

fn measure(dir: &Path, mut count: impl FnMut(&Path, u64)) -> (u64, u64) {
    let mut total = 0u64;
    let mut cached = 0u64;
    visit_files(dir, |path, size| {
        total = total.saturating_add(size);
        let Ok(relative) = path.strip_prefix(dir) else { return };
        count(relative, size);
        if cache::owner(relative).is_some() {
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
pub async fn settings_restore_backup(app: AppHandle) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || {
        let dir = platform::config_dir().map_err(|e| e.to_string())?;
        app.state::<Mutex<crate::app::session::Session>>().lock().unwrap().prefs.recover(&dir)
    }).await.map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn settings_data_summary(app: AppHandle) -> Result<DataSummary, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let dir = platform::config_dir().map_err(|error| error.to_string())?;
        let mut usage = plugin_usage(&app);
        let mut clipboard_bytes = 0;
        let mut database_bytes = 0;
        let mut profile_bytes = 0;
        let mut backup_bytes = 0;
        let (total_bytes, plugin_cache_bytes) = measure(&dir, |path, bytes| {
            if path == Path::new(super::preferences::BACKUP) { backup_bytes = bytes; }
            if path.starts_with("clipboard") { clipboard_bytes += bytes; }
            let id = if path.starts_with("plugin-databases") {
                database_bytes += bytes;
                path.file_stem().and_then(|s| s.to_str())
            } else if path.starts_with("plugin-webviews") {
                profile_bytes += bytes;
                path.iter().nth(1).and_then(|s| s.to_str())
            } else if path.starts_with("plugins/todo-webviews") {
                profile_bytes += bytes;
                path.iter().nth(2).and_then(|s| s.to_str())
                    .and_then(|s| s.strip_prefix("plugin-")?.strip_suffix("-sticky"))
            } else { None };
            if let Some(row) = id.and_then(|id| usage.get_mut(id)) {
                row.bytes += bytes;
            }
        });
        let recovery_needed = app.state::<Mutex<crate::app::session::Session>>().lock().unwrap().prefs.load_error().is_some();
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
            state_bytes, backup_bytes, recovery_needed, clipboard_bytes, database_bytes, profile_bytes,
            running_plugins: usage.into_values().collect(),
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
