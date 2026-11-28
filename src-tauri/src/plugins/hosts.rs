use super::{
    archive::limited_read,
    digest, hex_hash,
};
use crate::{platform::shell, platform};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::{self, File, OpenOptions},
    io::{self, Write},
    net::IpAddr,
    os::windows::{ffi::OsStrExt, fs::MetadataExt},
    path::{Path, PathBuf},
    ptr::null,
    sync::Mutex,
    time::{SystemTime, UNIX_EPOCH},
};
use tauri::http::{header, Response, StatusCode};
use windows_sys::Win32::{
    Globalization::{MultiByteToWideChar, CP_ACP, MB_ERR_INVALID_CHARS},
    Storage::FileSystem::{ReplaceFileW, FILE_ATTRIBUTE_REPARSE_POINT},
};

pub(super) const OPERATION: &str = "hosts";
const WRITER: &str = "--wtools-write-hosts";
const LIMIT: usize = 256 * 1024;
const REQUEST_LIMIT: usize = 2 * 1024 * 1024;
const CHANGED: &str = "预览后系统 hosts 已被修改，请重新预览再应用。";
static OPERATIONS: Mutex<()> = Mutex::new(());

#[derive(Deserialize, Serialize)]
struct Profile {
    name: String,
    content: String,
    enabled: bool,
}

#[derive(Deserialize, Serialize)]
struct Workspace {
    public: String,
    profiles: Vec<Profile>,
}

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "camelCase")]
enum Request {
    Current,
    Load,
    Save {
        workspace: Workspace,
    },
    Preview {
        workspace: Workspace,
    },
    Apply {
        workspace: Workspace,
        expected: String,
    },
}

#[derive(Deserialize, Serialize)]
struct WriteRequest {
    expected: String,
    content: String,
}

fn paths(development: bool) -> Result<(PathBuf, PathBuf, PathBuf), String> {
    let target = system_hosts()?;
    let dir = super::folder()?.join(if development {
        "hosts-development"
    } else {
        "hosts"
    });
    Ok((
        target,
        dir.join("workspace.json"),
        dir.join("hosts.before-apply"),
    ))
}

fn system_hosts() -> Result<PathBuf, String> {
    platform::system()
        .map(|path| path.join("drivers").join("etc").join("hosts"))
        .ok_or_else(|| "找不到 Windows hosts 路径".into())
}

fn read_hosts(path: &Path) -> io::Result<Vec<u8>> {
    read_regular(path, LIMIT)
}

fn read_regular(path: &Path, limit: usize) -> io::Result<Vec<u8>> {
    let info = fs::symlink_metadata(path)?;
    if !info.is_file() || info.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
        return Err(io::Error::other("hosts 必须是普通文件"));
    }
    limited_read(File::open(path)?, limit)
}

fn decode_hosts(raw: &[u8]) -> Result<String, String> {
    let raw = raw.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(raw);
    if raw.contains(&0) {
        return Err("系统 hosts 含有 NUL 字符，请先转换为 UTF-8 文本。".into());
    }
    if let Ok(text) = std::str::from_utf8(raw) {
        return Ok(text.into());
    }
    let count = unsafe {
        MultiByteToWideChar(
            CP_ACP,
            MB_ERR_INVALID_CHARS,
            raw.as_ptr(),
            raw.len() as i32,
            std::ptr::null_mut(),
            0,
        )
    };
    if count > 0 {
        let mut wide = vec![0; count as usize];
        let written = unsafe {
            MultiByteToWideChar(
                CP_ACP,
                MB_ERR_INVALID_CHARS,
                raw.as_ptr(),
                raw.len() as i32,
                wide.as_mut_ptr(),
                count,
            )
        };
        if written == count {
            return String::from_utf16(&wide).map_err(|_| "无法解码系统 hosts".into());
        }
    }
    Err("无法解码系统 hosts，请先转换为 UTF-8 文本。".into())
}

fn load(target: &Path, state: &Path) -> Result<Workspace, String> {
    match File::open(state) {
        Ok(file) => {
            let data = limited_read(file, REQUEST_LIMIT).map_err(|error| error.to_string())?;
            serde_json::from_slice(&data).map_err(|error| format!("无法读取已保存方案：{error}"))
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            let raw = read_hosts(target).map_err(|error| format!("无法读取系统 hosts：{error}"))?;
            let workspace = Workspace {
                public: decode_hosts(&raw)?,
                profiles: Vec::new(),
            };
            save(state, &workspace)?;
            Ok(workspace)
        }
        Err(error) => Err(format!("无法打开方案文件：{error}")),
    }
}

fn clean(text: &str) -> bool {
    !text
        .chars()
        .any(|c| c.is_control() && !matches!(c, '\t' | '\n' | '\r'))
}

fn validate(workspace: &Workspace) -> Result<(), String> {
    let mut names = BTreeSet::new();
    let mut total = workspace.public.len();
    if workspace.profiles.len() > 64 || !clean(&workspace.public) {
        return Err("最多支持 64 个方案，配置不能包含二进制字符。".into());
    }
    for profile in &workspace.profiles {
        let name = profile.name.trim();
        if name.is_empty() || name.chars().count() > 80 || name.chars().any(char::is_control) {
            return Err("请为每套方案填写有效名称（最多 80 个字符）。".into());
        }
        if !names.insert(name.to_lowercase()) {
            return Err(format!("方案名称重复：{name}"));
        }
        if !clean(&profile.content) {
            return Err(format!("方案「{name}」包含无效字符。"));
        }
        total = total.saturating_add(profile.content.len());
    }
    if total > LIMIT {
        return Err("所有配置的文本总大小不能超过 256 KiB。".into());
    }
    Ok(())
}

fn save(path: &Path, workspace: &Workspace) -> Result<(), String> {
    validate(workspace)?;
    let bytes = serde_json::to_vec(workspace).map_err(|error| error.to_string())?;
    fs::create_dir_all(path.parent().unwrap())
        .and_then(|_| platform::atomic_write(path, &bytes))
        .map_err(|error| format!("无法保存方案：{error}"))
}

fn merge(workspace: &Workspace) -> Result<String, String> {
    validate(workspace)?;
    let mut blocks = vec![workspace.public.as_str()];
    blocks.extend(
        workspace
            .profiles
            .iter()
            .filter(|profile| profile.enabled)
            .map(|profile| profile.content.as_str()),
    );
    let mut content = String::new();
    for block in blocks {
        let normalized = block.replace("\r\n", "\n").replace('\r', "\n");
        let text = normalized.trim_end_matches('\n');
        if !text.is_empty() {
            if !content.is_empty() {
                content.push_str("\r\n");
            }
            content.push_str(&text.replace('\n', "\r\n"));
            content.push_str("\r\n");
        }
    }
    if content.len() > LIMIT {
        return Err("合并后的 hosts 超过 256 KiB。".into());
    }
    Ok(content)
}

fn conflicts(content: &str) -> Vec<String> {
    let mut addresses = BTreeMap::new();
    let mut conflicts = BTreeSet::new();
    for line in content.lines() {
        let mut fields = line
            .split('#')
            .next()
            .unwrap_or_default()
            .split_whitespace();
        let Some(ip) = fields.next().and_then(|field| field.parse::<IpAddr>().ok()) else {
            continue;
        };
        for host in fields {
            let key = (
                host.trim_end_matches('.').to_ascii_lowercase(),
                ip.is_ipv4(),
            );
            if addresses
                .insert(key.clone(), ip)
                .is_some_and(|previous| previous != ip)
            {
                conflicts.insert(key.0);
            }
        }
    }
    conflicts.into_iter().take(20).collect()
}

fn checked_current(target: &Path, expected: &str) -> io::Result<Vec<u8>> {
    let raw = read_hosts(target)?;
    if digest(&raw) != expected {
        return Err(io::Error::new(io::ErrorKind::AlreadyExists, CHANGED));
    }
    Ok(raw)
}

fn write_temp(dir: &Path, bytes: &[u8]) -> io::Result<PathBuf> {
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let path = dir.join(format!(".wtools-hosts-{}-{nonce}.tmp", std::process::id()));
    let mut output = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&path)?;
    let result = output.write_all(bytes).and_then(|_| output.sync_all());
    drop(output);
    if result.is_err() {
        let _ = fs::remove_file(&path);
    }
    result.map(|()| path)
}

fn replace(target: &Path, request: &WriteRequest) -> io::Result<()> {
    if !hex_hash(&request.expected) || request.content.len() > LIMIT || !clean(&request.content) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "hosts 写入请求无效",
        ));
    }
    let tmp = write_temp(target.parent().unwrap(), request.content.as_bytes())?;
    let recovery = tmp.with_extension("backup");
    let result = (|| {
        checked_current(target, &request.expected)?;
        let to_wide = |path: &Path| {
            path.as_os_str()
                .encode_wide()
                .chain([0])
                .collect::<Vec<_>>()
        };
        let target = to_wide(target);
        let replacement = to_wide(&tmp);
        let backup = to_wide(&recovery);
        if unsafe {
            ReplaceFileW(
                target.as_ptr(),
                replacement.as_ptr(),
                backup.as_ptr(),
                0,
                null(),
                null(),
            )
        } == 0
        {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    })();
    let _ = fs::remove_file(tmp);
    if result.is_ok() {
        let _ = fs::remove_file(recovery);
    } else if !target.exists() && recovery.is_file() {
        fs::rename(recovery, target)?;
    }
    result
}

fn elevated_replace(dir: &Path, request: &WriteRequest) -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|error| error.to_string())?;
    let bytes = serde_json::to_vec(request).map_err(|error| error.to_string())?;
    let input = write_temp(dir, &bytes).map_err(|error| format!("无法建立写入请求：{error}"))?;
    let arguments = format!("{WRITER} \"{}\" {}", input.display(), digest(&bytes));
    let result = shell::run_elevated_and_wait(exe.as_os_str(), &arguments);
    let _ = fs::remove_file(input);
    match result? {
        0 => Ok(()),
        3 => Err(CHANGED.into()),
        code => Err(format!("管理员进程无法写入系统 hosts（错误代码 {code}）。")),
    }
}

pub(crate) fn writer_entry() -> Option<i32> {
    let mut args = std::env::args_os().skip(1);
    if args.next().as_deref() != Some(std::ffi::OsStr::new(WRITER)) {
        return None;
    }
    let result = (|| -> Result<(), io::Error> {
        let input = args
            .next()
            .filter(|path| Path::new(path).is_absolute())
            .ok_or(io::ErrorKind::InvalidInput)?;
        let hash = args
            .next()
            .and_then(|hash| hash.into_string().ok())
            .filter(|hash| hex_hash(hash))
            .ok_or(io::ErrorKind::InvalidInput)?;
        if args.next().is_some() {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        let bytes = read_regular(Path::new(&input), REQUEST_LIMIT)?;
        if digest(&bytes) != hash {
            return Err(io::ErrorKind::InvalidData.into());
        }
        let request: WriteRequest = serde_json::from_slice(&bytes)?;
        let target = system_hosts().map_err(io::Error::other)?;
        replace(&target, &request)
    })();
    Some(match result {
        Ok(()) => 0,
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => 3,
        Err(error) => error.raw_os_error().unwrap_or(1).saturating_add(100),
    })
}

fn perform(development: bool, request: Request) -> Result<Value, String> {
    let _lock = OPERATIONS.lock().unwrap();
    let (target, state, backup) = paths(development)?;
    perform_at(&target, &state, &backup, request)
}

fn perform_at(
    target: &Path,
    state: &Path,
    backup: &Path,
    request: Request,
) -> Result<Value, String> {
    match request {
        Request::Current => {
            let raw = read_hosts(target).map_err(|error| format!("无法读取系统 hosts：{error}"))?;
            Ok(json!(decode_hosts(&raw)?))
        }
        Request::Load => Ok(json!(load(target, state)?)),
        Request::Save { workspace } => {
            save(state, &workspace)?;
            Ok(json!(null))
        }
        Request::Preview { workspace } => {
            let content = merge(&workspace)?;
            let raw = read_hosts(target).map_err(|error| format!("无法读取系统 hosts：{error}"))?;
            Ok(json!({
                "conflicts": conflicts(&content),
                "current": decode_hosts(&raw)?,
                "expected": digest(raw),
                "content": content,
            }))
        }
        Request::Apply {
            workspace,
            expected,
        } => {
            let content = merge(&workspace)?;
            let raw = checked_current(target, &expected).map_err(|error| error.to_string())?;
            save(state, &workspace)?;
            if raw != content.as_bytes() {
                platform::atomic_write(backup, &raw)
                    .map_err(|error| format!("无法备份系统 hosts：{error}"))?;
                let write = WriteRequest { expected, content };
                match replace(target, &write) {
                    Ok(()) => {}
                    Err(error) if error.kind() == io::ErrorKind::PermissionDenied => {
                        elevated_replace(state.parent().unwrap(), &write)?;
                    }
                    Err(error) => return Err(error.to_string()),
                }
            }
            Ok(json!(null))
        }
    }
}

pub(super) fn serve(development: Option<bool>, body: &[u8]) -> Response<Vec<u8>> {
    let (status, data) = match development {
        None => (
            StatusCode::FORBIDDEN,
            json!({"error": "系统 hosts 访问受限"}),
        ),
        Some(_) if body.len() > REQUEST_LIMIT => (
            StatusCode::PAYLOAD_TOO_LARGE,
            json!({"error": "配置内容超出上限"}),
        ),
        Some(development) => match serde_json::from_slice(body) {
            Ok(request) => match perform(development, request) {
                Ok(value) => (StatusCode::OK, value),
                Err(error) => (StatusCode::BAD_REQUEST, json!({ "error": error })),
            },
            Err(_) => (
                StatusCode::BAD_REQUEST,
                json!({"error": "无效的 hosts 请求"}),
            ),
        },
    };
    Response::builder()
        .status(status)
        .header(header::CONTENT_TYPE, "application/json; charset=utf-8")
        .header(header::CACHE_CONTROL, "no-store")
        .body(data.to_string().into_bytes())
        .unwrap()
}
