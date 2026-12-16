use crate::{platform, app::session::Session};
use base64::{engine::general_purpose::STANDARD, Engine};
use serde::{Deserialize, Serialize};
use std::{fs, io::Read, path::Path, sync::Mutex};
use tauri::{AppHandle, Manager, WebviewWindow};
use tauri_plugin_dialog::DialogExt;

const MAX_WALLPAPER_BYTES: u64 = 10 * 1024 * 1024;
const ALLOWED_EXTENSIONS: [&str; 6] = ["png", "jpg", "jpeg", "webp", "gif", "bmp"];

fn default_window_opacity() -> f32 {
    1.0
}

fn default_wallpaper_opacity() -> f32 {
    0.35
}

fn default_bg_opacity() -> f32 {
    1.0
}

fn default_primary_color() -> String {
    "green".into()
}

fn default_custom_color() -> String {
    "#059669".into()
}

#[derive(Clone, Deserialize, PartialEq, Serialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Config {
    #[serde(default = "default_window_opacity")]
    pub window_opacity: f32,
    #[serde(default = "default_bg_opacity")]
    pub light_bg_opacity: f32,
    #[serde(default = "default_bg_opacity")]
    pub dark_bg_opacity: f32,
    #[serde(default = "default_primary_color")]
    pub primary_color: String,
    #[serde(default = "default_custom_color")]
    pub custom_color: String,
    pub wallpaper_file: Option<String>,
    pub avatar_file: Option<String>,
    #[serde(default = "default_wallpaper_opacity")]
    pub wallpaper_opacity: f32,
    pub wallpaper_blur: u32,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            window_opacity: default_window_opacity(),
            light_bg_opacity: default_bg_opacity(),
            dark_bg_opacity: default_bg_opacity(),
            primary_color: default_primary_color(),
            custom_color: default_custom_color(),
            wallpaper_file: None,
            avatar_file: None,
            wallpaper_opacity: default_wallpaper_opacity(),
            wallpaper_blur: 0,
        }
    }
}

impl Config {
    fn normalize(&mut self) {
        self.window_opacity = if self.window_opacity.is_finite() {
            self.window_opacity.clamp(0.3, 1.0)
        } else {
            1.0
        };
        self.light_bg_opacity = if self.light_bg_opacity.is_finite() {
            self.light_bg_opacity.clamp(0.0, 1.0)
        } else {
            1.0
        };
        self.dark_bg_opacity = if self.dark_bg_opacity.is_finite() {
            self.dark_bg_opacity.clamp(0.0, 1.0)
        } else {
            1.0
        };
        if !["green", "blue", "purple", "orange", "red", "pink", "custom"]
            .contains(&self.primary_color.as_str())
        {
            self.primary_color = default_primary_color();
        }
        if !self.custom_color.starts_with('#') || self.custom_color.len() != 7 {
            self.custom_color = default_custom_color();
        }
        self.wallpaper_opacity = if self.wallpaper_opacity.is_finite() {
            self.wallpaper_opacity.clamp(0.0, 1.0)
        } else {
            0.35
        };
        self.wallpaper_blur = self.wallpaper_blur.min(40);
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConfigUpdate {
    pub window_opacity: Option<f32>,
    pub light_bg_opacity: Option<f32>,
    pub dark_bg_opacity: Option<f32>,
    pub primary_color: Option<String>,
    pub custom_color: Option<String>,
    pub wallpaper_opacity: Option<f32>,
    pub wallpaper_blur: Option<u32>,
    pub clear_wallpaper: Option<bool>,
    pub clear_avatar: Option<bool>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    pub window_opacity: f32,
    pub light_bg_opacity: f32,
    pub dark_bg_opacity: f32,
    pub primary_color: String,
    pub custom_color: String,
    // Omitted means unchanged, explicit null clears the cached image.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub wallpaper_data_url: Option<Option<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub avatar_data_url: Option<Option<String>>,
    pub wallpaper_opacity: f32,
    pub wallpaper_blur: u32,
}

fn mime_for_extension(ext: &str) -> &'static str {
    match ext.to_ascii_lowercase().as_str() {
        "jpg" | "jpeg" => "image/jpeg",
        "webp" => "image/webp",
        "gif" => "image/gif",
        "bmp" => "image/bmp",
        _ => "image/png",
    }
}

fn valid_wallpaper_filename(name: &str) -> bool {
    !name.is_empty()
        && !name.contains(['/', '\\', '\0'])
        && Path::new(name)
            .extension()
            .and_then(|ext| ext.to_str())
            .is_some_and(|ext| ALLOWED_EXTENSIONS.contains(&ext.to_ascii_lowercase().as_str()))
}

fn read_image(path: &Path) -> Result<Vec<u8>, String> {
    let mut bytes = Vec::new();
    fs::File::open(path)
        .and_then(|file| file.take(MAX_WALLPAPER_BYTES + 1).read_to_end(&mut bytes))
        .map_err(|error| format!("无法读取图片：{error}"))?;
    if bytes.len() as u64 > MAX_WALLPAPER_BYTES {
        return Err("图片不能超过 10 MB".into());
    }
    Ok(bytes)
}

fn image_url(ext: &str, bytes: &[u8]) -> String {
    let mut url = format!("data:{};base64,", mime_for_extension(ext));
    STANDARD.encode_string(bytes, &mut url);
    url
}

fn load_image_data_url(file_name: Option<&str>) -> Option<String> {
    let name = file_name?;
    if !valid_wallpaper_filename(name) {
        return None;
    }
    let path = platform::config_dir().ok()?.join(name);
    let bytes = read_image(&path).ok()?;
    let ext = Path::new(name).extension()?.to_str()?;
    Some(image_url(ext, &bytes))
}

impl Snapshot {
    fn from_config(config: &Config) -> Self {
        Self {
            window_opacity: config.window_opacity,
            light_bg_opacity: config.light_bg_opacity,
            dark_bg_opacity: config.dark_bg_opacity,
            primary_color: config.primary_color.clone(),
            custom_color: config.custom_color.clone(),
            wallpaper_data_url: None,
            avatar_data_url: None,
            wallpaper_opacity: config.wallpaper_opacity,
            wallpaper_blur: config.wallpaper_blur,
        }
    }
}

#[test]
fn image_updates_distinguish_unchanged_clear_and_replace() {
    let mut snapshot = Snapshot::from_config(&Config::default());
    let json = serde_json::to_value(&snapshot).unwrap();
    assert!(json.get("wallpaperDataUrl").is_none() && json.get("avatarDataUrl").is_none());
    snapshot.wallpaper_data_url = Some(None);
    snapshot.avatar_data_url = Some(Some(image_url("png", b"abc")));
    let json = serde_json::to_value(snapshot).unwrap();
    assert_eq!(json.get("wallpaperDataUrl"), Some(&serde_json::Value::Null));
    assert_eq!(json["avatarDataUrl"], "data:image/png;base64,YWJj");
}

fn remove_wallpaper_file(name: &str) {
    if !valid_wallpaper_filename(name) {
        return;
    }
    if let Ok(dir) = platform::config_dir() {
        let _ = fs::remove_file(dir.join(name));
    }
}

#[tauri::command]
pub async fn launcher_appearance_config(
    app: AppHandle,
    config: Option<ConfigUpdate>,
) -> Result<Snapshot, String> {
    tauri::async_runtime::spawn_blocking(move || {
        appearance_config(&app.state::<Mutex<Session>>(), config)
    }).await.map_err(|error| error.to_string())?
}

fn appearance_config(state: &Mutex<Session>, config: Option<ConfigUpdate>) -> Result<Snapshot, String> {
    let mut session = state.lock().unwrap();
    let Some(update) = config else {
        let current = session.prefs.appearance.clone();
        drop(session);
        let mut snapshot = Snapshot::from_config(&current);
        snapshot.wallpaper_data_url = Some(load_image_data_url(current.wallpaper_file.as_deref()));
        snapshot.avatar_data_url = Some(load_image_data_url(current.avatar_file.as_deref()));
        return Ok(snapshot);
    };
    let mut next = session.prefs.appearance.clone();
    if let Some(opacity) = update.window_opacity {
        next.window_opacity = opacity;
    }
    if let Some(opacity) = update.light_bg_opacity {
        next.light_bg_opacity = opacity;
    }
    if let Some(opacity) = update.dark_bg_opacity {
        next.dark_bg_opacity = opacity;
    }
    if let Some(color) = update.primary_color {
        next.primary_color = color;
    }
    if let Some(color) = update.custom_color {
        next.custom_color = color;
    }
    if let Some(opacity) = update.wallpaper_opacity {
        next.wallpaper_opacity = opacity;
    }
    if let Some(blur) = update.wallpaper_blur {
        next.wallpaper_blur = blur;
    }
    let removed_wallpaper = if update.clear_wallpaper == Some(true) {
        next.wallpaper_file.take()
    } else {
        None
    };
    let removed_avatar = if update.clear_avatar == Some(true) {
        next.avatar_file.take()
    } else {
        None
    };
    next.normalize();
    session
        .prefs
        .update(|prefs| prefs.appearance = next.clone())
        .map_err(|error| format!("无法保存外观设置：{error}"))?;
    drop(session);
    if let Some(old_name) = removed_wallpaper {
        remove_wallpaper_file(&old_name);
    }
    if let Some(old_name) = removed_avatar {
        remove_wallpaper_file(&old_name);
    }
    let mut snapshot = Snapshot::from_config(&next);
    if update.clear_wallpaper == Some(true) {
        snapshot.wallpaper_data_url = Some(None);
    }
    if update.clear_avatar == Some(true) {
        snapshot.avatar_data_url = Some(None);
    }
    Ok(snapshot)
}

async fn pick_image_into(
    window: WebviewWindow,
    prefix: &'static str,
    is_avatar: bool,
) -> Result<Option<Snapshot>, String> {
    let app = window.app_handle().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let file = window
            .dialog()
            .file()
            .set_parent(&window)
            .add_filter("图片文件", &ALLOWED_EXTENSIONS)
            .blocking_pick_file();
        let Some(file) = file else { return Ok(None); };
        let path = file.into_path().map_err(|error| error.to_string())?;
        save_image(&app.state::<Mutex<Session>>(), &path, prefix, is_avatar).map(Some)
    }).await.map_err(|error| error.to_string())?
}

fn save_image(state: &Mutex<Session>, source_path: &Path, prefix: &str, is_avatar: bool) -> Result<Snapshot, String> {
    let ext = source_path
        .extension()
        .and_then(|value| value.to_str())
        .map(|value| value.to_ascii_lowercase())
        .filter(|value| ALLOWED_EXTENSIONS.contains(&value.as_str()))
        .ok_or("请选择 PNG、JPG、WebP、GIF 或 BMP 格式的图片")?;

    let bytes = read_image(source_path)?;
    let dir = platform::config_dir().map_err(|error| error.to_string())?;
    fs::create_dir_all(&dir).map_err(|error| error.to_string())?;
    let mut snapshot = commit_image(&dir, prefix, &ext, &bytes, |target_name| {
        let mut session = state.lock().unwrap();
        let old_name = if is_avatar {
            session.prefs.appearance.avatar_file.clone()
        } else {
            session.prefs.appearance.wallpaper_file.clone()
        };
        let mut next = session.prefs.appearance.clone();
        if is_avatar {
            next.avatar_file = Some(target_name.to_owned());
        } else {
            next.wallpaper_file = Some(target_name.to_owned());
        }
        next.normalize();
        session.prefs.update(|prefs| prefs.appearance = next.clone())
            .map_err(|error| format!("无法保存外观设置：{error}"))?;
        Ok((Snapshot::from_config(&next), old_name))
    })?;
    let url = Some(Some(image_url(&ext, &bytes)));
    if is_avatar {
        snapshot.avatar_data_url = url;
    } else {
        snapshot.wallpaper_data_url = url;
    }
    Ok(snapshot)
}

#[tauri::command]
pub async fn pick_search_wallpaper(
    window: WebviewWindow,
) -> Result<Option<Snapshot>, String> {
    pick_image_into(window, "wallpaper", false).await
}

#[tauri::command]
pub async fn pick_search_avatar(
    window: WebviewWindow,
) -> Result<Option<Snapshot>, String> {
    pick_image_into(window, "avatar", true).await
}

fn commit_image(
    dir: &Path, prefix: &str, ext: &str, bytes: &[u8],
    save: impl FnOnce(&str) -> Result<(Snapshot, Option<String>), String>,
) -> Result<Snapshot, String> {
    // Never overwrite the image referenced by the last committed state.json.
    let mut guid: windows_sys::core::GUID = unsafe { std::mem::zeroed() };
    if unsafe { windows_sys::Win32::System::Com::CoCreateGuid(&mut guid) } < 0 {
        return Err("无法生成图片文件名".into());
    }
    let target_name = format!("{prefix}-{:08x}{:04x}{:04x}{:016x}.{ext}",
        guid.data1, guid.data2, guid.data3, u64::from_be_bytes(guid.data4));
    platform::atomic_write(&dir.join(&target_name), bytes)
        .map_err(|error| format!("无法保存图片：{error}"))?;

    match save(&target_name) {
        Ok((snapshot, old)) => {
            if let Some(old) = old.filter(|name| name != &target_name && valid_wallpaper_filename(name)) {
                let _ = fs::remove_file(dir.join(old));
            }
            Ok(snapshot)
        }
        Err(error) => {
            let _ = fs::remove_file(dir.join(target_name));
            Err(error)
        }
    }
}

#[test]
fn failed_same_extension_replacement_keeps_old_image() {
    let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
    let dir = std::env::temp_dir().join(format!("wtools-image-{}-{stamp}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let old = dir.join("wallpaper.png");
    fs::write(&old, b"old").unwrap();
    let result = commit_image(&dir, "wallpaper", "png", b"new", |name| {
        assert_ne!(name, "wallpaper.png");
        assert_eq!(fs::read(dir.join(name)).unwrap(), b"new");
        Err("write failed".into())
    });
    assert!(result.is_err());
    assert_eq!(fs::read(&old).unwrap(), b"old");
    assert_eq!(fs::read_dir(&dir).unwrap().count(), 1);
    fs::remove_file(old).unwrap();
    fs::remove_dir(dir).unwrap();
}
