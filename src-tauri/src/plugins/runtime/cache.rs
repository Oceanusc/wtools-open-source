use super::Running;
use crate::plugins::{files, hex_hash};
use std::{
    fs,
    path::{Path, PathBuf},
};

// Custom arguments replace Wry's defaults. Keep those defaults and use the same
// flags for every window sharing a profile. Plugin resources are served locally.
pub(super) const BROWSER_ARGS: &str = concat!(
    "--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection ",
    "--autoplay-policy=no-user-gesture-required ",
    "--disable-gpu-shader-disk-cache --disk-cache-size=1048576",
);

pub(crate) fn profile_roots(dir: &Path) -> impl Iterator<Item = PathBuf> {
    [dir.join("plugin-webviews"), dir.join("plugins/todo-webviews")]
        .into_iter()
        .filter(|path| files::checked_path(path).is_ok())
}

// Only disposable caches under the two profile layouts created by WTools.
// In particular, CacheStorage, IndexedDB and Local Storage may hold user data.
pub(crate) fn owner(relative: &Path) -> Option<&str> {
    let mut parts = relative.parent()?.iter();
    let id = match parts.next()?.to_str()? {
        "plugin-webviews" => parts.next()?.to_str()?,
        "plugins" if parts.next()? == "todo-webviews" => {
            parts.next()?.to_str()?.strip_prefix("plugin-")?.strip_suffix("-sticky")?
        }
        _ => return None,
    };
    if !hex_hash(id) || parts.next()? != "EBWebView" {
        return None;
    }
    match parts.next()?.to_str()? {
        "GrShaderCache" | "ShaderCache" | "GPUPersistentCache" | "component_crx_cache" => Some(id),
        "Default" => match parts.next()?.to_str()? {
            "Cache" | "Code Cache" | "GPUCache" | "DawnGraphiteCache" | "DawnWebGPUCache" => Some(id),
            _ => None,
        },
        _ => None,
    }
}

pub(crate) fn remove_file(running: &Running, id: &str, path: &Path) -> bool {
    if files::checked_path(path).is_err() {
        return false;
    }
    // Window creation registers the profile before opening WebView2. Keep that
    // registration serialized with a single unlink, never with a directory scan.
    let windows = running.0.lock().unwrap();
    if windows.values().any(|plugin| plugin.data_id == id) {
        return false;
    }
    fs::remove_file(path).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognizes_only_disposable_plugin_caches() {
        let id = "a".repeat(64);
        let root = Path::new("plugin-webviews").join(&id).join("EBWebView");
        for path in [
            "GrShaderCache/data_3",
            "component_crx_cache/metadata.json",
            "Default/Cache/Cache_Data/index",
            "Default/Code Cache/js/index",
        ] {
            assert_eq!(owner(&root.join(path)), Some(id.as_str()));
        }
        let sticky = format!("plugins/todo-webviews/plugin-{id}-sticky/EBWebView/Default/GPUCache/data_0");
        assert_eq!(owner(Path::new(&sticky)), Some(id.as_str()));
        for path in [
            "Default/Local Storage/leveldb/data",
            "Default/IndexedDB/Cache/data",
            "Default/Service Worker/CacheStorage/data",
            "Default/Network/Cookies",
            "Default/CacheStorage/data",
            "WidevineCdm/file",
            "Default/Cache",
        ] {
            assert_eq!(owner(&root.join(path)), None);
        }
        assert_eq!(owner(Path::new("plugin-webviews/invalid/EBWebView/ShaderCache/data")), None);
        assert_eq!(owner(&Path::new("plugin-data").join(&id).join("EBWebView/ShaderCache/data")), None);
    }
}
