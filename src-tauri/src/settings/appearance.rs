use crate::{platform, app::session::Session};
use base64::{engine::general_purpose::STANDARD, Engine};
use serde::{Deserialize, Serialize};
use std::{fs, path::Path, sync::Mutex};
use tauri::{State, WebviewWindow};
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

#[derive(Clone, Deserialize, Serialize)]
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
    pub has_wallpaper: bool,
    pub wallpaper_data_url: Option<String>,
    pub has_avatar: bool,
    pub avatar_data_url: Option<String>,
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

fn load_image_data_url(file_name: Option<&str>) -> Option<String> {
    let name = file_name?;
    if !valid_wallpaper_filename(name) {
        return None;
    }
    let path = platform::config_dir().ok()?.join(name);
    let bytes = fs::read(&path).ok()?;
    let ext = Path::new(name).extension()?.to_str()?;
    let mime = mime_for_extension(ext);
    Some(format!("data:{mime};base64,{}", STANDARD.encode(bytes)))
}

impl Snapshot {
    fn from_config(config: &Config) -> Self {
        let wallpaper_data_url = load_image_data_url(config.wallpaper_file.as_deref());
        let avatar_data_url = load_image_data_url(config.avatar_file.as_deref());
        Self {
            window_opacity: config.window_opacity,
            light_bg_opacity: config.light_bg_opacity,
            dark_bg_opacity: config.dark_bg_opacity,
            primary_color: config.primary_color.clone(),
            custom_color: config.custom_color.clone(),
            has_wallpaper: wallpaper_data_url.is_some(),
            wallpaper_data_url,
            has_avatar: avatar_data_url.is_some(),
            avatar_data_url,
            wallpaper_opacity: config.wallpaper_opacity,
            wallpaper_blur: config.wallpaper_blur,
        }
    }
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
pub fn launcher_appearance_config(
    state: State<'_, Mutex<Session>>,
    config: Option<ConfigUpdate>,
) -> Result<Snapshot, String> {
    let mut session = state.lock().unwrap();
    let Some(update) = config else {
        return Ok(Snapshot::from_config(&session.prefs.appearance));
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
    Ok(Snapshot::from_config(&next))
}

async fn pick_image_into(
    window: WebviewWindow,
    state: State<'_, Mutex<Session>>,
    prefix: &str,
    is_avatar: bool,
) -> Result<Option<Snapshot>, String> {
    let selected = tauri::async_runtime::spawn_blocking(move || {
        let file = window
            .dialog()
            .file()
            .set_parent(&window)
            .add_filter("图片文件", &ALLOWED_EXTENSIONS)
            .blocking_pick_file();
        file.map(|item| item.into_path().map_err(|error| error.to_string()))
            .transpose()
    })
    .await
    .map_err(|error| error.to_string())??;

    let Some(source_path) = selected else {
        return Ok(None);
    };
    let ext = source_path
        .extension()
        .and_then(|value| value.to_str())
        .map(|value| value.to_ascii_lowercase())
        .filter(|value| ALLOWED_EXTENSIONS.contains(&value.as_str()))
        .ok_or("请选择 PNG、JPG、WebP、GIF 或 BMP 格式的图片")?;

    let metadata = fs::metadata(&source_path).map_err(|error| format!("无法读取图片：{error}"))?;
    if metadata.len() > MAX_WALLPAPER_BYTES {
        return Err("图片不能超过 10 MB".into());
    }
    let bytes = fs::read(&source_path).map_err(|error| format!("无法读取图片：{error}"))?;
    let dir = platform::config_dir().map_err(|error| error.to_string())?;
    fs::create_dir_all(&dir).map_err(|error| error.to_string())?;
    let target_name = format!("{prefix}.{ext}");
    platform::atomic_write(&dir.join(&target_name), &bytes)
        .map_err(|error| format!("无法保存图片：{error}"))?;

    let mut session = state.lock().unwrap();
    let old_name = if is_avatar {
        session.prefs.appearance.avatar_file.clone()
    } else {
        session.prefs.appearance.wallpaper_file.clone()
    };
    let mut next = session.prefs.appearance.clone();
    if is_avatar {
        next.avatar_file = Some(target_name.clone());
    } else {
        next.wallpaper_file = Some(target_name.clone());
    }
    next.normalize();
    session
        .prefs
        .update(|prefs| prefs.appearance = next.clone())
        .map_err(|error| format!("无法保存外观设置：{error}"))?;
    drop(session);

    if let Some(old) = old_name.filter(|name| name != &target_name) {
        remove_wallpaper_file(&old);
    }
    Ok(Some(Snapshot::from_config(&next)))
}

#[tauri::command]
pub async fn pick_search_wallpaper(
    window: WebviewWindow,
    state: State<'_, Mutex<Session>>,
) -> Result<Option<Snapshot>, String> {
    pick_image_into(window, state, "wallpaper", false).await
}

#[tauri::command]
pub async fn pick_search_avatar(
    window: WebviewWindow,
    state: State<'_, Mutex<Session>>,
) -> Result<Option<Snapshot>, String> {
    pick_image_into(window, state, "avatar", true).await
}
