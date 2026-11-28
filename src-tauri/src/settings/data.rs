use crate::{platform, plugins};
use serde::Serialize;
use std::{fs, path::Path, sync::Mutex};
use tauri::{AppHandle, Manager};

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DataSummary {
    pub config_dir: String,
    pub total_bytes: u64,
    pub state_bytes: u64,
    pub plugin_count: usize,
    pub clipboard_count: usize,
}

fn dir_size(path: &Path) -> u64 {
    let mut pending = vec![path.to_path_buf()];
    let mut total = 0u64;
    while let Some(directory) = pending.pop() {
        let Ok(entries) = fs::read_dir(directory) else {
            continue;
        };
        for entry in entries.flatten() {
            let Ok(metadata) = entry.path().symlink_metadata() else {
                continue;
            };
            // Windows junctions can point outside the data directory or form cycles.
            use std::os::windows::fs::MetadataExt;
            if metadata.file_attributes() & 0x400 != 0 {
                continue;
            }
            if metadata.is_dir() {
                pending.push(entry.path());
            } else {
                total = total.saturating_add(metadata.len());
            }
        }
    }
    total
}

#[tauri::command]
pub async fn settings_data_summary(app: AppHandle) -> Result<DataSummary, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let dir = platform::config_dir().map_err(|error| error.to_string())?;
        let total_bytes = dir_size(&dir);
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
        assert_eq!(dir_size(&root), 8);
        assert_eq!(dir_size(&root.join("missing")), 0);
        fs::remove_file(root.join("state.json")).unwrap();
        fs::remove_file(nested.join("data.bin")).unwrap();
        fs::remove_dir(&nested).unwrap();
        fs::remove_dir(&root).unwrap();
    }
}
