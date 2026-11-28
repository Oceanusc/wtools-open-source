use crate::{launcher::catalog, launcher::watch::{refresh_catalog, CatalogRefresh}, platform};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use sha2::{Digest, Sha256};
use std::{collections::HashSet, fs, sync::Mutex};
use tauri::{AppHandle, WebviewWindow};
use tauri_plugin_dialog::DialogExt;

static WRITES: Mutex<()> = Mutex::new(());

#[derive(Deserialize, Serialize)]
pub struct Tool {
    pub name: String,
    pub target: String,
    #[serde(default)]
    pub keywords: Vec<String>,
    #[serde(flatten)]
    extra: Map<String, Value>,
}

impl Tool {
    pub fn enabled(&self) -> bool {
        self.extra.get("enabled").and_then(Value::as_bool).unwrap_or(true)
    }
}

#[derive(Serialize)]
pub struct Snapshot {
    revision: String,
    tools: Vec<Tool>,
}

#[derive(Deserialize)]
pub struct Mutation {
    revision: String,
    index: Option<usize>,
    input: Option<ToolInput>,
}

#[derive(Deserialize)]
struct ToolInput {
    name: String,
    target: String,
    keywords: Vec<String>,
    enabled: bool,
}

fn revision(bytes: &[u8]) -> String {
    use std::fmt::Write;
    let mut revision = String::with_capacity(64);
    for byte in Sha256::digest(bytes) {
        write!(revision, "{byte:02x}").unwrap();
    }
    revision
}

fn read() -> Result<(Vec<u8>, Vec<Tool>), String> {
    let bytes = match platform::read_config_file("tools.json") {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => catalog::DEFAULT_TOOLS.as_bytes().to_vec(),
        Err(error) => return Err(format!("无法读取 tools.json：{error}")),
    };
    let body = std::str::from_utf8(&bytes).map_err(|_| "tools.json 需要使用 UTF-8 编码")?;
    let mut tools: Vec<Tool> = serde_json::from_str(body.trim_start_matches('\u{feff}'))
        .map_err(|error| format!("tools.json 格式有误：{error}"))?;
    tools.retain(|tool| {
        !(tool.name == "ZTools 源码"
            && tool.target == "https://github.com/ZToolsCenter/ZTools"
            && tool.keywords == ["ztools", "github", "源代码"]
            && tool.extra.is_empty())
    });
    Ok((bytes, tools))
}

pub fn load() -> Result<Vec<Tool>, String> {
    read().map(|(_, tools)| tools)
}

fn edit(tools: &mut Vec<Tool>, index: Option<usize>, input: Option<ToolInput>) -> Result<(), String> {
    if let Some(input) = input {
        let name = input.name.trim();
        let target = input.target.trim();
        if name.is_empty() || !catalog::valid_tool_target(target) {
            return Err("请填写名称，并使用本地绝对路径或 HTTP(S) 网址作为目标".into());
        }
        let tool = if let Some(index) = index {
            tools.get_mut(index).ok_or("本地命令已变更，请重新加载")?
        } else {
            tools.push(Tool {
                name: String::new(), target: String::new(), keywords: Vec::new(), extra: Map::new(),
            });
            tools.last_mut().unwrap()
        };
        if input.keywords != tool.keywords {
            let mut seen = HashSet::new();
            tool.keywords = input.keywords.iter().map(|keyword| keyword.trim()).filter(|keyword| {
                !keyword.is_empty() && seen.insert(keyword.to_lowercase())
            }).map(str::to_owned).collect();
        }
        tool.name = name.to_owned();
        tool.target = target.to_owned();
        if input.enabled != tool.enabled() {
            if input.enabled {
                tool.extra.remove("enabled");
            } else {
                tool.extra.insert("enabled".into(), Value::Bool(false));
            }
        }
    } else {
        let index = index.filter(|index| *index < tools.len()).ok_or("本地命令已变更，请重新加载")?;
        tools.remove(index);
    }
    Ok(())
}

#[tauri::command]
pub async fn local_command_settings(app: AppHandle, mutation: Option<Mutation>) -> Result<Snapshot, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let _write = WRITES.lock().unwrap();
        let (mut bytes, mut tools) = read()?;
        if let Some(mutation) = mutation {
            if mutation.revision != revision(&bytes) {
                return Err("tools.json 已在其他地方修改，请重新加载".into());
            }
            edit(&mut tools, mutation.index, mutation.input)?;
            bytes = serde_json::to_vec_pretty(&tools).map_err(|error| error.to_string())?;
            bytes.push(b'\n');
            let dir = platform::config_dir().map_err(|error| error.to_string())?;
            fs::create_dir_all(&dir).map_err(|error| error.to_string())?;
            platform::atomic_write(&dir.join("tools.json"), &bytes)
                .map_err(|error| format!("无法保存本地命令：{error}"))?;
            refresh_catalog(&app, CatalogRefresh::Changed);
        }
        Ok(Snapshot { revision: revision(&bytes), tools })
    }).await.map_err(|error| error.to_string())?
}

#[tauri::command]
pub async fn pick_local_command_target(window: WebviewWindow, directory: bool) -> Result<Option<String>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let dialog = window.dialog().file().set_parent(&window);
        let selected = if directory { dialog.blocking_pick_folder() } else { dialog.blocking_pick_file() };
        selected.map(|file| file.into_path().map(|path| path.to_string_lossy().into_owned())
            .map_err(|error| error.to_string())).transpose()
    }).await.map_err(|error| error.to_string())?
}

#[tauri::command]
pub(crate) fn edit_tools() -> Result<(), String> {
    let dir = platform::config_dir().map_err(|e| e.to_string())?;
    let file = dir.join("tools.json");
    {
        let _write = WRITES.lock().unwrap();
        if !file.try_exists().map_err(|e| e.to_string())? {
            fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
            platform::atomic_write(&file, catalog::DEFAULT_TOOLS.as_bytes())
                .map_err(|e| format!("无法初始化 tools.json：{e}"))?;
        }
    }
    platform::edit_tools(&file)
}
