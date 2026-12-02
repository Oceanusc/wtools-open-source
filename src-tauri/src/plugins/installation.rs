use super::{
    archive::{self, limited_read, Package, DOWNLOAD_LIMIT},
    bundled, close, digest, folder, hex_hash, id,
    manifest::{self, Manifest},
    notify, official::Tool, runtime, Installed, InstalledSummary, Registry,
};
use crate::{launcher::catalog, platform};
use base64::{engine::general_purpose::STANDARD, Engine};
use semver::Version;
use std::{fs, path::PathBuf, sync::Mutex};
use tauri::{AppHandle, Manager};
use tauri_plugin_dialog::{DialogExt, MessageDialogButtons};

pub(super) const MARKET_SOURCE: &str = "market";

fn remove_unused(blob: &str) {
    if hex_hash(blob) {
        if let Ok(root) = folder() {
            let _ = fs::remove_file(root.join(format!("{blob}.pkg")));
        }
    }
}

struct PreparedPackage {
    manifest: Manifest,
    icon: Option<String>,
    native_tool: Option<Tool>,
}

impl PreparedPackage {
    fn parse(bytes: &[u8]) -> Result<Self, String> {
        let package = Package::parse(bytes)?;
        let manifest = Manifest::parse(&package)?;
        let icon = package_icon(&manifest, &package);
        let native_tool = Tool::verified(&manifest.name, &package);
        Ok(Self { manifest, icon, native_tool })
    }
}

pub(super) fn package_icon(manifest: &Manifest, package: &Package) -> Option<String> {
    let path = archive::safe_path(&manifest.logo)?;
    let mime = runtime::mime(&path);
    let bytes = package.get(&path)?;
    (mime.starts_with("image/") && bytes.len() <= 64 * 1024)
        .then(|| format!("data:{mime};base64,{}", STANDARD.encode(bytes)))
}

enum InstallRequest {
    Example,
    Package {
        previous_blob: Option<String>,
        changed_message: &'static str,
    },
    Development {
        directory: PathBuf,
        previous_blob: Option<String>,
    },
}

impl Registry {
    fn install_target(&self, name: &str, source: &str) -> Result<Option<&Installed>, String> {
        if self.note.is_some() {
            return Err("先修复插件索引后再安装".into());
        }
        if source != "builtin" && name.eq_ignore_ascii_case(bundled::EXAMPLE_NAME) {
            return Err("包名与内置插件冲突".into());
        }
        let id = id(name);
        let previous = self.installed.iter().find(|plugin| plugin.id == id);
        if previous.is_none() && Tool::named(name).is_none()
            && self.installed.iter().filter(|p| Tool::named(&p.manifest.name).is_none()).count() >= 64
        {
            return Err("最多安装 64 个插件".into());
        }
        if previous.is_some_and(|plugin| plugin.source != source && !plugin.is_legacy_bundled()) {
            return Err("此名称已有来自其他来源的插件，请先在「已安装」中卸载旧副本".into());
        }
        Ok(previous)
    }
}

fn store(
    app: AppHandle,
    bytes: Vec<u8>,
    package: PreparedPackage,
    source: String,
    request: InstallRequest,
) -> Result<InstalledSummary, String> {
    let PreparedPackage { mut manifest, icon, native_tool } = package;
    let native_tool = if source == "development" {
        Tool::named(&manifest.name)
    } else {
        native_tool
    };
    if Tool::named(&manifest.name).is_some() && native_tool.is_none() {
        return Err("当前 WTools 未授权此官方工具包，请使用市场提供的兼容版本".into());
    }
    let id = id(&manifest.name);
    let blob = digest(&bytes);
    let state = app.state::<Mutex<Registry>>();
    let mut registry = state.lock().unwrap();
    let previous = registry.install_target(&manifest.name, &source)?;
    let development_dir = match request {
        InstallRequest::Example => {
            if let Some(previous) = previous {
                return Ok(previous.into());
            }
            None
        }
        InstallRequest::Package { previous_blob, changed_message } => {
            if previous.map(|plugin| plugin.blob.as_str()) != previous_blob.as_deref() {
                return Err(changed_message.into());
            }
            None
        }
        InstallRequest::Development {
            directory,
            previous_blob,
        } => {
            if previous.map(|plugin| plugin.blob.as_str()) != previous_blob.as_deref() {
                return Err("开发目录已注册或状态已变更，请从插件详情重载".into());
            }
            if previous.is_some_and(|plugin| plugin.development_dir.as_ref() != Some(&directory)) {
                return Err("开发目录已变更，请重新注册".into());
            }
            Some(directory)
        }
    };
    let enabled = previous.is_none_or(|p| p.enabled);
    let mut dynamic_feature_codes = Vec::new();
    if let Some(previous) = previous {
        for feature in &previous.manifest.features {
            if previous.dynamic_feature_codes.contains(&feature.code)
                && !manifest.features.iter().any(|current| current.code == feature.code)
                && manifest.features.len() < 128 {
                manifest.features.push(feature.clone());
                dynamic_feature_codes.push(feature.code.clone());
            }
        }
    }
    let main_push_enabled =
        previous.is_some_and(|p| p.main_push_enabled) && manifest.supports_main_push();
    let old_blob = previous.map(|p| p.blob.clone());
    let plugin = Installed {
        dynamic_feature_codes,
        id: id.clone(),
        manifest,
        blob: blob.clone(),
        source,
        enabled,
        memo_access: native_tool == Some(Tool::Memo),
        icon,
        main_push_enabled,
        main_push_scanned: true,
        development_dir,
    };
    let root = folder()?;
    fs::create_dir_all(&root).map_err(|e| e.to_string())?;
    let path = root.join(format!("{blob}.pkg"));
    let new_blob = !path.exists();
    if new_blob {
        platform::atomic_write(&path, &bytes).map_err(|e| e.to_string())?;
    }
    if let Err(e) = registry.update(|next| {
        next.retain(|p| p.id != id);
        next.push(plugin.clone());
        next.sort_by(|a, b| a.manifest.title().cmp(b.manifest.title()));
        Ok(())
    }) {
        if new_blob {
            remove_unused(&blob);
        }
        return Err(format!("无法保存插件索引：{e}"));
    }
    let unused = old_blob.filter(|old| !registry.installed.iter().any(|p| p.blob == *old));
    if let Some(old) = &unused {
        remove_unused(old);
    }
    drop(registry);
    // An updated window should read the new archive on its next launch.
    close(&app, &id);
    notify(&app);
    Ok((&plugin).into())
}

fn register_development(
    app: AppHandle,
    directory: PathBuf,
    previous: Option<Installed>,
) -> Result<InstalledSummary, String> {
    let (directory, bytes) = archive::development_archive(&directory)?;
    let mut package = PreparedPackage::parse(&bytes)?;
    package.manifest.name = format!("dev/{}", package.manifest.name);
    if !manifest::valid_name(&package.manifest.name) {
        return Err("开发插件名称过长".into());
    }
    if previous
        .as_ref()
        .is_some_and(|plugin| plugin.manifest.name != package.manifest.name)
    {
        return Err("plugin.json 的名称已变化，请重新注册该目录".into());
    }
    let previous_blob = previous.map(|plugin| plugin.blob);
    store(
        app,
        bytes,
        package,
        "development".into(),
        InstallRequest::Development {
            directory,
            previous_blob,
        },
    )
}

#[tauri::command]
pub async fn plugin_development_register(
    window: tauri::WebviewWindow,
) -> Result<Option<InstalledSummary>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let Some(directory) = window
            .dialog()
            .file()
            .set_parent(&window)
            .blocking_pick_folder()
        else {
            return Ok(None);
        };
        let directory = directory.into_path().map_err(|error| error.to_string())?;
        register_development(window.app_handle().clone(), directory, None).map(Some)
    })
    .await
    .map_err(|error| error.to_string())?
}

#[tauri::command]
pub async fn plugin_development_reload(
    app: AppHandle,
    id: String,
) -> Result<InstalledSummary, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let previous = app
            .state::<Mutex<Registry>>()
            .lock()
            .unwrap()
            .installed
            .iter()
            .find(|plugin| plugin.id == id && plugin.source == "development")
            .cloned()
            .ok_or("找不到已注册的开发插件")?;
        let directory = previous
            .development_dir
            .clone()
            .ok_or("开发目录路径已丢失")?;
        register_development(app, directory, Some(previous))
    })
    .await
    .map_err(|error| error.to_string())?
}

#[tauri::command]
pub async fn plugin_install_example(app: AppHandle) -> Result<InstalledSummary, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let bytes = bundled::example_archive()?;
        let package = PreparedPackage::parse(&bytes)?;
        store(app, bytes, package, "builtin".into(), InstallRequest::Example)
    })
    .await
    .map_err(|error| error.to_string())?
}

pub(super) fn market_target(
    app: &AppHandle,
    name: &str,
    version: &Version,
) -> Result<Option<String>, String> {
    let state = app.state::<Mutex<Registry>>();
    let registry = state.lock().unwrap();
    let Some(previous) = registry.install_target(name, MARKET_SOURCE)? else {
        return Ok(None);
    };
    if previous.is_legacy_bundled() {
        return Ok(Some(previous.blob.clone()));
    }
    let current = Version::parse(&previous.manifest.version)
        .map_err(|_| "无法识别已安装版本，请从「已安装插件」管理")?;
    if !version.cmp_precedence(&current).is_gt() {
        return Err("已安装此版本或更新版本".into());
    }
    Ok(Some(previous.blob.clone()))
}

pub(super) fn install_market_package(
    app: AppHandle,
    bytes: Vec<u8>,
    name: &str,
    version: &str,
    previous_blob: Option<String>,
) -> Result<InstalledSummary, String> {
    if !matches!(archive::Format::detect(&bytes), archive::Format::Zip) {
        return Err("市场插件包必须是 ZIP 文件".into());
    }
    let package = PreparedPackage::parse(&bytes)?;
    if package.manifest.name != name || package.manifest.version != version {
        return Err("插件包的标识或版本与市场目录不符".into());
    }
    store(
        app,
        bytes,
        package,
        MARKET_SOURCE.into(),
        InstallRequest::Package {
            previous_blob,
            changed_message: "插件在下载期间发生变化，请刷新市场后重试",
        },
    )
}

#[tauri::command]
pub async fn plugin_import(app: AppHandle) -> Result<Option<InstalledSummary>, String> {
    let mut dialog = app
        .dialog()
        .file()
        .add_filter("插件包", &["zip", "zpx", "asar"]);
    if let Some(parent) = app.get_webview_window("main") {
        dialog = dialog.set_parent(&parent);
    }
    tauri::async_runtime::spawn_blocking(move || {
        let Some(chosen) = dialog.blocking_pick_file() else {
            return Ok(None);
        };
        let chosen = chosen.into_path().map_err(|e| e.to_string())?;
        let file = fs::File::open(chosen).map_err(|e| format!("无法打开插件包：{e}"))?;
        let bytes =
            limited_read(file, DOWNLOAD_LIMIT).map_err(|e| format!("无法读取插件包：{e}"))?;
        let package = PreparedPackage::parse(&bytes)?;
        let manifest = &package.manifest;
        let (previous_blob, action) = {
            let state = app.state::<Mutex<Registry>>();
            let registry = state.lock().unwrap();
            match registry.install_target(&manifest.name, "local")? {
                Some(plugin) => (
                    Some(plugin.blob.clone()),
                    format!(
                        "将替换本机的 {} 版本。",
                        preview_text(&plugin.manifest.version, 64)
                    ),
                ),
                None => (None, "将作为本地插件安装。".to_owned()),
            }
        };
        let format = archive::Format::detect(&bytes)
            .extension()
            .to_ascii_uppercase();
        let author = preview_text(&manifest.author, 80);
        let author = if author.is_empty() {
            "未声明"
        } else {
            &author
        };
        let mut preview = app
            .dialog()
            .message(format!(
            "{}\n插件标识  {}\n版本  {}\n作者  {author}\n包格式  {format}\n功能数  {}\n\n{action}",
            preview_text(manifest.title(), 100), manifest.name,
            preview_text(&manifest.version, 64), manifest.features.len(),
        ))
            .title("预览本地插件")
            .buttons(MessageDialogButtons::OkCancelCustom(
                "导入".into(),
                "取消".into(),
            ));
        if let Some(parent) = app.get_webview_window("main") {
            preview = preview.parent(&parent);
        }
        if !preview.blocking_show() {
            return Ok(None);
        }
        store(
            app,
            bytes,
            package,
            "local".into(),
            InstallRequest::Package {
                previous_blob,
                changed_message: "已安装的插件在预览期间发生变化，请重新导入",
            },
        )
        .map(Some)
    })
    .await
    .map_err(|e| e.to_string())?
}

fn preview_text(input: &str, limit: usize) -> String {
    let sanitized: String = input
        .chars()
        .map(|character| {
            if character.is_control() {
                ' '
            } else {
                character
            }
        })
        .collect();
    catalog::shorten(sanitized.trim(), limit)
}

pub(super) fn read_installed_archive(installed: &Installed) -> Result<Vec<u8>, String> {
    if installed.is_legacy_bundled() {
        return Err("请先从插件市场安装此工具".into());
    }
    let path = folder()?.join(format!("{}.pkg", installed.blob));
    let file = fs::File::open(path).map_err(|error| format!("无法打开已安装插件：{error}"))?;
    let bytes = limited_read(file, DOWNLOAD_LIMIT).map_err(|error| error.to_string())?;
    if digest(&bytes) != installed.blob {
        return Err("插件包内容已改变，请重新安装".into());
    }
    Ok(bytes)
}

#[tauri::command]
pub async fn plugin_export(app: AppHandle, id: String) -> Result<bool, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let installed = {
            let state = app.state::<Mutex<Registry>>();
            let registry = state.lock().unwrap();
            registry
                .installed
                .iter()
                .find(|plugin| plugin.id == id && !plugin.is_legacy_bundled())
                .cloned()
                .ok_or("插件未安装")?
        };
        let bytes = read_installed_archive(&installed)?;
        let extension = archive::Format::detect(&bytes).extension();
        let mut dialog = app
            .dialog()
            .file()
            .add_filter("插件包", &[extension])
            .set_file_name(format!(
                "{}-plugin.{extension}",
                installed.manifest.name.replace('/', "-")
            ));
        if let Some(parent) = app.get_webview_window("main") {
            dialog = dialog.set_parent(&parent);
        }
        let Some(chosen) = dialog.blocking_save_file() else {
            return Ok(false);
        };
        let mut path = chosen.into_path().map_err(|error| error.to_string())?;
        if path.extension().is_none() {
            path.set_extension(extension);
        }
        platform::atomic_write(&path, &bytes)
            .map_err(|error| format!("无法导出插件包：{error}"))?;
        Ok(true)
    })
    .await
    .map_err(|error| error.to_string())?
}

#[tauri::command]
pub fn plugin_uninstall(app: AppHandle, id: String) -> Result<(), String> {
    let state = app.state::<Mutex<Registry>>();
    let mut s = state.lock().unwrap();
    let plugin = s
        .installed
        .iter()
        .find(|p| p.id == id && !p.is_legacy_bundled())
        .ok_or("插件未安装")?;
    let blob = plugin.blob.clone();
    let unused = s.update(|next| {
        next.retain(|p| p.id != id);
        Ok(!next.iter().any(|p| p.blob == blob))
    })?;
    if unused {
        remove_unused(&blob);
    }
    drop(s);
    close(&app, &id);
    notify(&app);
    Ok(())
}
