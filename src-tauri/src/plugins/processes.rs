use crate::platform;
use base64::{engine::general_purpose::STANDARD, Engine};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::{BTreeSet, HashMap},
    os::windows::process::CommandExt,
    path::Path,
    process::Command,
    sync::Mutex,
    time::{Duration, Instant},
};
use tauri::http::{header, Response, StatusCode};
use windows_sys::Win32::{
    Foundation::{CloseHandle, HANDLE, WAIT_OBJECT_0},
    System::Threading::{
        OpenProcess, TerminateProcess, WaitForSingleObject, CREATE_NO_WINDOW, PROCESS_SYNCHRONIZE,
        PROCESS_TERMINATE,
    },
};

pub(super) const OPERATION: &str = "processes";

const FIELDS: &str = "ProcessId,Name,ExecutablePath,WorkingSetSize,@{n='Started';e={if ($_.CreationDate) { $_.CreationDate.ToUniversalTime().Ticks.ToString() }}}";

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Process {
    process_id: u32,
    name: String,
    executable_path: Option<String>,
    working_set_size: Option<u64>,
    started: Option<String>,
    #[serde(default)]
    command_line: Option<String>,
}

#[derive(Clone, Eq, Ord, PartialEq, PartialOrd, Serialize)]
struct Port {
    port: u16,
    protocol: &'static str,
}

#[derive(Clone, Serialize)]
struct Row {
    pid: u32,
    identity: String,
    name: String,
    path: String,
    mem: u64,
    cpu: Option<f64>,
    ports: BTreeSet<Port>,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct Snapshot {
    rows: Vec<Row>,
    port_warning: &'static str,
}

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "camelCase")]
enum Request {
    Snapshot,
    Details { pid: u32, identity: String },
    Reveal { pid: u32, identity: String },
    Change { pid: u32, identity: String, restart: bool },
}

static SNAPSHOT: Mutex<Option<(Instant, Snapshot)>> = Mutex::new(None);
static ACTION: Mutex<()> = Mutex::new(());

fn run_powershell(script: &str) -> Result<Vec<u8>, String> {
    let program = platform::system()
        .ok_or("找不到 Windows 系统目录")?
        .join("WindowsPowerShell/v1.0/powershell.exe");
    let script = format!("$ErrorActionPreference='Stop';[Console]::OutputEncoding=[Text.UTF8Encoding]::new();{script}");
    let encoded = STANDARD.encode(script.encode_utf16().flat_map(u16::to_le_bytes).collect::<Vec<_>>());
    let output = Command::new(program)
        .args(["-NoProfile", "-NonInteractive", "-EncodedCommand", &encoded])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|error| format!("无法启动 Windows 进程查询：{error}"))?;
    if !output.status.success() {
        return Err("Windows 进程查询失败".into());
    }
    Ok(output.stdout)
}

fn process_rows(pid: Option<u32>) -> Result<Vec<Process>, String> {
    let query = pid.map_or(String::new(), |pid| format!(" -Filter 'ProcessId = {pid}'"));
    let fields = if pid.is_some() { format!("{FIELDS},CommandLine") } else { FIELDS.into() };
    let output = run_powershell(&format!(
        "$rows=@(Get-CimInstance Win32_Process{query} | Select-Object {fields}); ConvertTo-Json -InputObject $rows -Compress"
    ))?;
    serde_json::from_slice(&output).map_err(|error| format!("无法读取 Windows 进程列表：{error}"))
}

fn parse_netstat(stdout: &str) -> HashMap<u32, BTreeSet<Port>> {
    let mut ports = HashMap::<u32, BTreeSet<Port>>::new();
    for line in stdout.lines() {
        let mut fields = line.split_whitespace();
        let protocol = match fields.next() {
            Some("TCP") => "TCP",
            Some("UDP") => "UDP",
            _ => continue,
        };
        let Some(port) = fields.next().and_then(|v| v.rsplit_once(':')).and_then(|(_, v)| v.parse::<u16>().ok()) else {
            continue;
        };
        let Some(pid) = fields.last().and_then(|v| v.parse::<u32>().ok()) else {
            continue;
        };
        if pid != 0 && port != 0 {
            ports.entry(pid).or_default().insert(Port { port, protocol });
        }
    }
    ports
}

fn read_ports() -> Option<HashMap<u32, BTreeSet<Port>>> {
    let output = Command::new(platform::system()?.join("netstat.exe"))
        .arg("-ano")
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .ok()?;
    output.status.success().then(|| parse_netstat(&String::from_utf8_lossy(&output.stdout)))
}

fn snapshot() -> Result<Snapshot, String> {
    let mut cache = SNAPSHOT.lock().unwrap();
    if let Some((_, data)) = cache.as_ref().filter(|(time, _)| time.elapsed() < Duration::from_secs(2)) {
        return Ok(data.clone());
    }
    let mut ports = read_ports();
    let port_warning = if ports.is_some() { "" } else { "暂时无法读取 Windows TCP / UDP 端口。" };
    let rows = process_rows(None)?.into_iter().filter(|row| row.process_id != 0).map(|row| Row {
        pid: row.process_id,
        identity: row.started.unwrap_or_default(),
        name: row.name,
        path: row.executable_path.unwrap_or_default(),
        mem: row.working_set_size.unwrap_or_default(),
        cpu: None,
        ports: ports.as_mut().and_then(|ports| ports.remove(&row.process_id)).unwrap_or_default(),
    }).collect();
    let data = Snapshot { rows, port_warning };
    *cache = Some((Instant::now(), data.clone()));
    Ok(data)
}

fn current(pid: u32, identity: &str) -> Result<Process, String> {
    if pid == 0 || identity.is_empty() || identity.len() > 32 {
        return Err("进程身份不可用，请刷新列表。".into());
    }
    process_rows(Some(pid))?.into_iter()
        .find(|row| row.started.as_deref() == Some(identity))
        .ok_or_else(|| "进程已退出或 PID 已变更，请刷新列表。".into())
}

fn original_arguments(command: &str) -> Option<&str> {
    let command = command.trim_start();
    if let Some(quoted) = command.strip_prefix('"') {
        return quoted.split_once('"').map(|(_, tail)| tail.trim_start_matches([' ', '\t']));
    }
    if command.is_empty() {
        return None;
    }
    let first_end = command.find([' ', '\t']).unwrap_or(command.len());
    Some(command[first_end..].trim_start_matches([' ', '\t']))
}

fn restart_info(row: &Process) -> Option<(&Path, &str)> {
    let path = Path::new(row.executable_path.as_deref()?);
    if !path.is_absolute() || !path.is_file() || !path.parent().is_some_and(Path::is_dir) {
        return None;
    }
    Some((path, original_arguments(row.command_line.as_deref()?)?))
}

struct ProcessHandle(HANDLE);

impl Drop for ProcessHandle {
    fn drop(&mut self) {
        unsafe { CloseHandle(self.0); }
    }
}

fn change(pid: u32, identity: &str, restart: bool) -> Result<Value, String> {
    let _operation = ACTION.lock().unwrap();
    let host = std::process::id();
    if pid <= 4 || pid == host {
        return Err("此进程由系统或 WTools 管理。".into());
    }
    let handle = unsafe { OpenProcess(PROCESS_SYNCHRONIZE | PROCESS_TERMINATE, 0, pid) };
    if handle.is_null() {
        return Err("无法打开进程，可能已退出或权限不足。".into());
    }
    let handle = ProcessHandle(handle);
    let row = current(pid, identity)?;
    let launch = if restart {
        Some(restart_info(&row).ok_or("无法读取完整的启动参数或进程路径。")?)
    } else {
        None
    };
    if unsafe { TerminateProcess(handle.0, 1) } == 0 {
        return Err("无法关闭进程，可能已退出或权限不足。".into());
    }
    *SNAPSHOT.lock().unwrap() = None;
    if unsafe { WaitForSingleObject(handle.0, 3500) } != WAIT_OBJECT_0 {
        return Err("进程未在等待时间内退出。".into());
    }
    match launch {
        None => Ok(Value::Null),
        Some((path, arguments)) => {
            let mut command = Command::new(path);
            command.current_dir(path.parent().unwrap());
            if !arguments.is_empty() {
                command.raw_arg(arguments);
            }
            let child = command.spawn().map_err(|error| format!("原进程已关闭，新进程启动失败：{error}"))?;
            *SNAPSHOT.lock().unwrap() = None;
            Ok(json!(child.id()))
        }
    }
}

fn handle(request: Request) -> Result<Value, String> {
    match request {
        Request::Snapshot => Ok(json!(snapshot()?)),
        Request::Details { pid, identity } => {
            let row = current(pid, &identity)?;
            Ok(json!({
                "path": row.executable_path,
                "commandLine": row.command_line,
                "canRestart": restart_info(&row).is_some(),
            }))
        }
        Request::Reveal { pid, identity } => {
            let row = current(pid, &identity)?;
            let path = row.executable_path.as_deref().filter(|value| Path::new(value).is_file()).ok_or("进程路径不可用。")?;
            let explorer = platform::windows().ok_or("找不到 Windows 目录")?.join("explorer.exe");
            platform::open_with_arguments(&explorer.to_string_lossy(), Some(&format!("/select,\"{path}\"")))?;
            Ok(Value::Null)
        }
        Request::Change { pid, identity, restart } => change(pid, &identity, restart),
    }
}

pub(super) fn serve(body: &[u8], background: bool) -> Response<Vec<u8>> {
    let result = if body.len() > 1024 {
        (StatusCode::PAYLOAD_TOO_LARGE, json!({"error": "请求超过体积限制。"}))
    } else {
        match serde_json::from_slice::<Request>(body) {
            Err(_) => (StatusCode::BAD_REQUEST, json!({"error": "无效的进程操作。"})),
            Ok(request) if !background || matches!(request, Request::Snapshot) => match handle(request) {
                Ok(value) => (StatusCode::OK, value),
                Err(error) => (StatusCode::CONFLICT, json!({"error": error})),
            },
            Ok(_) => (StatusCode::FORBIDDEN, json!({"error": "请先打开进程管理窗口。"})),
        }
    };
    Response::builder().status(result.0)
        .header(header::CONTENT_TYPE, "application/json; charset=utf-8")
        .header(header::CACHE_CONTROL, "no-store")
        .body(serde_json::to_vec(&result.1).unwrap()).unwrap()
}
