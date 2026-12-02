use crate::plugins::api_error::ApiError;
use super::{permissions, runtime};
use base64::{engine::general_purpose::STANDARD, Engine};
use serde::Deserialize;
use serde_json::{json, Value};
use std::{collections::HashMap, fs, io::Read, os::windows::fs::MetadataExt, path::{Component, Path, PathBuf}, sync::{LazyLock, Mutex}, time::UNIX_EPOCH};
use tauri::{AppHandle, Manager};
use tauri_plugin_dialog::DialogExt;

pub(super) const ROUTE: &str = "/_wtools/files";
const FILE_LIMIT: usize = 16 * 1024 * 1024;
struct Grant { path: PathBuf, directory: bool, writable: bool }
static GRANTS: LazyLock<Mutex<HashMap<String, Vec<Grant>>>> = LazyLock::new(|| Mutex::new(HashMap::new()));
static IO: Mutex<()> = Mutex::new(());

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields, rename_all = "camelCase")]
struct Options {
    title: String,
    default_path: String,
    properties: Vec<String>,
    filters: Vec<Filter>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Filter { name: String, extensions: Vec<String> }

pub(super) fn checked_path(path: &Path) -> Result<(), ApiError> {
    // Do not allow NT device paths, alternate data streams, or reparse-point escapes.
    let text = path.to_string_lossy();
    if text.len() > 16_384 || text.chars().any(char::is_control) || text.starts_with("\\\\") {
        return Err("仅支持本地磁盘路径".into());
    }
    let mut current = PathBuf::new();
    for component in path.components() {
        match component {
            Component::ParentDir => return Err("文件路径不能包含 ..".into()),
            Component::Normal(name) => {
                let name = name.to_string_lossy();
                let stem = name.split('.').next().unwrap_or("").to_ascii_uppercase();
                if name.contains(':') || name.ends_with('.') || name.ends_with(' ')
                    || matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$")
                    || (stem.len() == 4 && (stem.starts_with("COM") || stem.starts_with("LPT")) && matches!(stem.as_bytes()[3], b'1'..=b'9')) {
                    return Err("文件名包含不支持的 Windows 路径字符或设备名".into());
                }
            }
            _ => {}
        }
        current.push(component.as_os_str());
        match fs::symlink_metadata(&current) {
            Ok(metadata) if metadata.file_attributes() & 0x400 != 0 => return Err("不允许访问符号链接或重解析点".into()),
            Ok(_) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(ApiError::io(e)),
        }
    }
    Ok(())
}

fn root(id: &str, temporary: bool) -> Result<PathBuf, ApiError> {
    if !super::hex_hash(id) { return Err("无效的插件数据标识".into()); }
    let path = crate::platform::config_dir().map_err(ApiError::io)?
        .join(if temporary { "plugin-temp" } else { "plugin-data" }).join(id);
    checked_path(&path)?;
    fs::create_dir_all(&path).map_err(ApiError::io)?;
    Ok(path)
}

fn canonical_target(path: &Path) -> Result<PathBuf, ApiError> {
    if path.exists() { return fs::canonicalize(path).map_err(ApiError::io); }
    let parent = path.parent().ok_or("无效的文件路径")?;
    Ok(canonical_target(parent)?.join(path.file_name().ok_or("无效的文件名")?))
}

pub(super) fn resolve(id: &str, text: &str, write: bool) -> Result<PathBuf, ApiError> {
    if text.is_empty() { return Err("文件路径不能为空".into()); }
    let data = root(id, false)?;
    let temp = root(id, true)?;
    let input = Path::new(text);
    let path = if input.is_absolute() { input.to_path_buf() } else { data.join(input) };
    checked_path(&path)?;
    let target = canonical_target(&path)?;
    if target.starts_with(fs::canonicalize(data).map_err(ApiError::io)?)
        || target.starts_with(fs::canonicalize(temp).map_err(ApiError::io)?) {
        return Ok(path);
    }
    let grants = GRANTS.lock().map_err(|_| "文件授权不可用")?;
    if grants.get(id).is_some_and(|grants| grants.iter().any(|grant| {
        (!write || grant.writable) && (target == grant.path || (grant.directory && target.starts_with(&grant.path)))
    })) { return Ok(path); }
    Err(ApiError::denied("请先通过文件对话框选择此文件或目录"))
}

pub(super) fn cleanup(id: &str) {
    if let Ok(mut grants) = GRANTS.lock() { grants.remove(id); }
    super::batch_rename::cleanup(id);
}

fn grant(id: &str, path: PathBuf, directory: bool, writable: bool) -> Result<String, ApiError> {
    checked_path(&path)?;
    let canonical = canonical_target(&path)?;
    let mut grants = GRANTS.lock().map_err(|_| "文件授权不可用")?;
    let entries = grants.entry(id.to_owned()).or_default();
    if let Some(existing) = entries.iter_mut().find(|entry| entry.path == canonical) {
        existing.writable |= writable;
        existing.directory |= directory;
    } else {
        if entries.len() >= 256 { return Err(ApiError::limit("本次插件会话选择的路径超过 256 项")); }
        entries.push(Grant { path: canonical, directory, writable });
    }
    Ok(path.to_string_lossy().into_owned())
}

fn dialog(app: &AppHandle, label: &str, id: &str, save: bool, rename: bool, value: &Value) -> Result<Value, ApiError> {
    if !runtime::interactive(app, label) { return Err(ApiError::denied("请先激活插件窗口再选择文件")); }
    let options: Options = serde_json::from_value(value.clone()).map_err(|_| "无效的文件对话框选项")?;
    if options.title.len() > 512 || options.filters.len() > 16 || options.properties.iter().any(|p| !matches!(p.as_str(), "openFile" | "openDirectory" | "multiSelections")) {
        return Err("不支持的文件对话框选项".into());
    }
    if save && !options.properties.is_empty() { return Err("保存对话框不支持 properties".into()); }
    let window = app.get_webview_window(label).ok_or("插件窗口已关闭")?;
    let mut dialog = app.dialog().file().set_parent(&window);
    if !options.title.is_empty() { dialog = dialog.set_title(options.title); }
    if !options.default_path.is_empty() {
        let path = Path::new(&options.default_path);
        checked_path(path)?;
        if !path.is_absolute() { return Err("defaultPath 必须为本地绝对路径".into()); }
        if path.is_dir() { dialog = dialog.set_directory(path); }
        else {
            if let Some(parent) = path.parent() { dialog = dialog.set_directory(parent); }
            if let Some(name) = path.file_name() { dialog = dialog.set_file_name(name.to_string_lossy()); }
        }
    }
    for filter in options.filters {
        if filter.name.len() > 128 || filter.extensions.is_empty() || filter.extensions.len() > 32
            || filter.extensions.iter().any(|ext| ext.len() > 32 || !ext.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'*')) {
            return Err("无效的文件类型过滤器".into());
        }
        let extensions: Vec<_> = filter.extensions.iter().map(String::as_str).collect();
        dialog = dialog.add_filter(filter.name, &extensions);
    }
    let directory = options.properties.iter().any(|p| p == "openDirectory");
    if directory && options.properties.iter().any(|p| p == "openFile") { return Err("请选择文件或目录中的一种模式".into()); }
    let multiple = options.properties.iter().any(|p| p == "multiSelections");
    let paths = if save { dialog.blocking_save_file().map(|p| vec![p]) }
        else if directory && multiple { dialog.blocking_pick_folders() }
        else if directory { dialog.blocking_pick_folder().map(|p| vec![p]) }
        else if multiple { dialog.blocking_pick_files() }
        else { dialog.blocking_pick_file().map(|p| vec![p]) };
    if !runtime::is_running(app, label) || !permissions::allows(app, label, "filesystem") {
        return Err(ApiError::denied("插件已关闭或文件权限已撤销"));
    }
    let Some(paths) = paths else { return Ok(Value::Null); };
    if rename {
        let paths = paths.into_iter().map(|path| path.into_path().map_err(ApiError::operation))
            .collect::<Result<Vec<_>, _>>()?;
        super::batch_rename::authorize(id, paths.iter().map(PathBuf::as_path));
        return Ok(json!(paths));
    }
    let paths = paths.into_iter().map(|path| {
        grant(id, path.into_path().map_err(ApiError::operation)?, directory && !save, save || directory)
    }).collect::<Result<Vec<_>, ApiError>>()?;
    Ok(if save { paths.first().map_or(Value::Null, |path| json!(path)) } else { json!(paths) })
}

pub(super) fn perform(app: &AppHandle, label: &str, body: &[u8]) -> Result<Value, ApiError> {
    let id = runtime::data_id(app, label).ok_or("当前插件无权访问文件")?;
    if !permissions::allows(app, label, "filesystem") { return Err(ApiError::denied("插件未获文件权限")); }
    if body.len() > FILE_LIMIT.div_ceil(3) * 4 + 64 * 1024 { return Err("文件请求过大".into()); }
    let request: Value = serde_json::from_slice(body).map_err(|_| "无效的文件请求")?;
    let op = request["op"].as_str().ok_or("缺少文件操作")?;
    match op {
        "dataPath" => return Ok(json!(root(&id, false)?.to_string_lossy())),
        "tempPath" => return Ok(json!(root(&id, true)?.to_string_lossy())),
        "openDialog" | "saveDialog" | "renameDialog" =>
            return dialog(app, label, &id, op == "saveDialog", op == "renameDialog", &request["options"]),
        "renameInspect" | "renameCheck" | "renameExecute" =>
            return super::batch_rename::perform(app, label, &id, op, &request),
        _ => {}
    }
    let _guard = IO.lock().map_err(|_| "文件操作锁不可用")?;
    let write = matches!(op, "writeFile" | "mkdir");
    let path = resolve(&id, request["path"].as_str().ok_or("缺少文件路径")?, write)?;
    if write && !runtime::interactive(app, label) { return Err(ApiError::denied("请先激活插件窗口再写入文件")); }
    match op {
        "readFile" => {
            let file = fs::File::open(path).map_err(ApiError::io)?;
            if !file.metadata().map_err(ApiError::io)?.is_file() { return Err("请选择普通文件".into()); }
            let mut data = Vec::new();
            file.take((FILE_LIMIT + 1) as u64).read_to_end(&mut data).map_err(ApiError::io)?;
            if data.len() > FILE_LIMIT { return Err(ApiError::limit("单个文件不能超过 16 MiB")); }
            Ok(json!(STANDARD.encode(data)))
        }
        "writeFile" => {
            let data = STANDARD.decode(request["data"].as_str().ok_or("缺少文件数据")?).map_err(|_| "无效的文件编码")?;
            if data.len() > FILE_LIMIT { return Err(ApiError::limit("单个文件不能超过 16 MiB")); }
            if request["overwrite"].as_bool() == Some(true) {
                crate::platform::atomic_write(&path, &data).map_err(ApiError::io)?;
            } else {
                use std::io::Write;
                let mut file = fs::OpenOptions::new().write(true).create_new(true).open(&path).map_err(ApiError::io)?;
                file.write_all(&data).and_then(|_| file.sync_all()).map_err(ApiError::io)?;
            }
            Ok(json!(true))
        }
        "mkdir" => { fs::create_dir_all(path).map_err(ApiError::io)?; Ok(json!(true)) }
        "readDir" => {
            let entries = fs::read_dir(path).map_err(ApiError::io)?;
            let mut result = Vec::new();
            for entry in entries {
                if result.len() >= 4096 { return Err(ApiError::limit("目录项目超过 4096 项")); }
                let entry = entry.map_err(ApiError::io)?;
                let metadata = fs::symlink_metadata(entry.path()).map_err(ApiError::io)?;
                result.push(json!({"name": entry.file_name().to_string_lossy(), "isFile": metadata.is_file(), "isDirectory": metadata.is_dir(), "isSymlink": metadata.file_attributes() & 0x400 != 0}));
            }
            Ok(json!(result))
        }
        "stat" => {
            let info = fs::metadata(path).map_err(ApiError::io)?;
            Ok(json!({"isFile": info.is_file(), "isDirectory": info.is_dir(), "size": info.len(), "modifiedAt": info.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map(|d| d.as_millis() as u64)}))
        }
        _ => Err("不支持的文件操作".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dangerous_windows_paths_are_rejected_before_io() {
        for path in ["C:\\safe\\..\\other", "C:\\safe\\file.txt:stream", "\\\\server\\share", "C:\\safe\\NUL.txt", "C:\\safe\\trailing."] {
            assert!(checked_path(Path::new(path)).is_err());
        }
    }
}
