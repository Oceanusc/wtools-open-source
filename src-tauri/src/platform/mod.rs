pub(crate) mod icons;
pub(crate) mod menu_icons;
pub(crate) mod shell;
pub(crate) mod windows_settings;
pub(crate) mod screenshot;
pub(crate) mod screen_picker;
mod foreground;

pub use foreground::{
    capture_text, restored_clipboard_sequence, selection_clipboard_busy, ForegroundWindow, WindowInfo,
};

use std::{
    ffi::OsString,
    fs,
    io::Write,
    os::windows::{ffi::OsStringExt, process::CommandExt},
    path::{Path, PathBuf},
    process::Command,
    ptr::{null, null_mut},
    time::{SystemTime, UNIX_EPOCH},
};
use windows_sys::{
    core::GUID,
    Win32::{
        Foundation::{HWND, RECT},
        Graphics::Gdi::{GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST},
        System::Com::CoTaskMemFree,
        UI::{
            Input::KeyboardAndMouse::IsWindowEnabled,
            Shell::*,
            WindowsAndMessaging::{
                GetDesktopWindow, GetForegroundWindow, GetShellWindow, GetWindow, GetWindowRect,
                MessageBoxW, GW_OWNER, IDOK, MB_DEFBUTTON2, MB_ICONWARNING, MB_OKCANCEL,
                SW_SHOWNORMAL,
            },
        },
    },
};

pub fn folder(id: &GUID) -> Option<PathBuf> {
    // SHGetKnownFolderPath returns a task allocator buffer containing a NUL-terminated path.
    unsafe {
        let mut raw = null_mut();
        if SHGetKnownFolderPath(id, 0, null_mut(), &mut raw) < 0 || raw.is_null() {
            return None;
        }
        let mut len = 0;
        while *raw.add(len) != 0 {
            len += 1;
        }
        let path = OsString::from_wide(std::slice::from_raw_parts(raw, len));
        CoTaskMemFree(raw.cast());
        Some(path.into())
    }
}

pub fn start_folders() -> Vec<PathBuf> {
    [
        &FOLDERID_Programs,
        &FOLDERID_CommonPrograms,
        &FOLDERID_Desktop,
        &FOLDERID_PublicDesktop,
    ]
    .into_iter()
    .filter_map(folder)
    .collect()
}

pub fn system() -> Option<PathBuf> {
    folder(&FOLDERID_System)
}

pub fn windows() -> Option<PathBuf> {
    folder(&FOLDERID_Windows)
}

#[cfg(test)]
pub(crate) static TEST_CONFIG: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();

pub fn config_dir() -> std::io::Result<PathBuf> {
    #[cfg(test)]
    if let Some(dir) = TEST_CONFIG.get() { return Ok(dir.clone()); }
    folder(&FOLDERID_LocalAppData)
        .map(|dir| dir.join("WTools"))
        .ok_or_else(|| std::io::Error::other("找不到本地应用数据目录"))
}

pub fn valid_executable_name(name: &str) -> bool {
    name.len() > 4
        && name.encode_utf16().count() <= 255
        && name.to_ascii_lowercase().ends_with(".exe")
        && !name.chars().any(|character| character.is_control() || "\\/:*?\"<>|".contains(character))
}

pub fn read_config_file(name: &str) -> std::io::Result<Vec<u8>> {
    fs::read(config_dir()?.join(name))
}

fn wide(value: &str) -> Vec<u16> {
    value.encode_utf16().chain(Some(0)).collect()
}

pub fn open(target: &str) -> Result<(), String> {
    open_with_arguments(target, None)
}

pub fn open_with_arguments(target: &str, arguments: Option<&str>) -> Result<(), String> {
    if target.contains('\0') {
        return Err("目标包含无效字符".into());
    }
    if arguments.is_none() && shell::is_app_target(target) {
        return shell::open(target);
    }
    let target = wide(target);
    let arguments = arguments.map(wide);
    let verb = wide("open");
    let result = unsafe {
        ShellExecuteW(
            null_mut(),
            verb.as_ptr(),
            target.as_ptr(),
            arguments.as_ref().map_or(null(), |value| value.as_ptr()),
            null(),
            SW_SHOWNORMAL,
        )
    } as isize;
    if result > 32 {
        Ok(())
    } else {
        Err(format!("无法打开目标（Windows 错误 {result}）"))
    }
}

pub fn terminal_alias() -> Option<PathBuf> {
    let alias = folder(&FOLDERID_LocalAppData)?.join("Microsoft/WindowsApps/wt.exe");
    alias.is_file().then_some(alias)
}

pub fn open_terminal(path: &Path, allow_file: bool) -> Result<(), String> {
    let directory = if path.is_dir() {
        path
    } else if allow_file {
        path.parent().filter(|parent| parent.is_dir()).ok_or("找不到所在目录")?
    } else {
        return Err("找不到原窗口的目录".into());
    };
    if let Some(terminal) = terminal_alias() {
        if Command::new(terminal).arg("-d").arg(directory).spawn().is_ok() {
            return Ok(());
        }
    }
    let powershell = system().ok_or("找不到 Windows 系统目录")?
        .join("WindowsPowerShell/v1.0/powershell.exe");
    Command::new(powershell).current_dir(directory).spawn()
        .map(|_| ()).map_err(|error| format!("无法打开终端：{error}"))
}

pub fn sleep_system() -> Result<(), String> {
    let powershell = system().ok_or("找不到 Windows 系统目录")?
        .join("WindowsPowerShell/v1.0/powershell.exe");
    let status = Command::new(powershell)
        .args([
            "-NoProfile", "-NonInteractive", "-Command",
            "Add-Type -AssemblyName System.Windows.Forms; if (-not [System.Windows.Forms.Application]::SetSuspendState('Suspend', $false, $false)) { exit 1 }",
        ])
        .creation_flags(0x08000000)
        .status()
        .map_err(|error| format!("无法让系统进入睡眠：{error}"))?;
    if status.success() { Ok(()) } else { Err("系统未能进入睡眠".into()) }
}

pub fn lock_workstation() -> Result<(), String> {
    if unsafe { windows_sys::Win32::System::Shutdown::LockWorkStation() } != 0 {
        Ok(())
    } else {
        Err(format!("无法锁定 Windows 会话：{}", std::io::Error::last_os_error()))
    }
}

pub(crate) fn has_foreground_or_modal(owner: HWND) -> bool {
    unsafe {
        if IsWindowEnabled(owner) == 0 {
            return true;
        }
        let mut window = GetForegroundWindow();
        while !window.is_null() {
            if window == owner {
                return true;
            }
            window = GetWindow(window, GW_OWNER);
        }
    }
    false
}

pub fn confirm_system_action(owner: usize, title: &str, question: &str) -> bool {
    let title = wide(title);
    let question = wide(question);
    let choice = unsafe {
        MessageBoxW(owner as _, question.as_ptr(), title.as_ptr(), MB_OKCANCEL | MB_ICONWARNING | MB_DEFBUTTON2)
    };
    choice == IDOK
}

pub fn can_run_as_admin(target: &str) -> bool {
    if shell::is_app_target(target) {
        return shell::can_elevate(target);
    }
    let path = Path::new(target);
    let Some(ext) = path.extension().filter(|_| path.is_absolute()) else { return false };
    if ext.eq_ignore_ascii_case("lnk") {
        let link = shell::Catalog::new().and_then(|shell| shell.describe_path(target));
        return link.is_some_and(|link| {
            let is_executable = link.link_target.as_deref().is_some_and(|target| {
                let path = Path::new(target);
                path.is_absolute() && path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("exe"))
            });
            let is_settings = link.id.as_deref().is_some_and(|id| {
                id.to_ascii_lowercase().starts_with("windows.immersivecontrolpanel_")
            });
            is_executable && !is_settings
        }) || shell::can_elevate(target);
    }
    ext.eq_ignore_ascii_case("exe") || ext.eq_ignore_ascii_case("msc")
}

fn shell_link_target(target: &str) -> Option<String> {
    let info = shell::Catalog::new()?.describe_path(target)?;
    info.link_target.filter(|path| Path::new(path).is_absolute())
}

pub fn has_file_location(target: &str) -> bool {
    Path::new(target).is_absolute()
        || (shell::is_app_target(target) && shell_link_target(target).is_some())
}

pub fn show_file_location(target: &str) -> Result<(), String> {
    let path = Path::new(target);
    let linked = if shell::is_app_target(target)
        || path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("lnk"))
    {
        shell_link_target(target).filter(|path| Path::new(path).exists())
    } else {
        None
    };
    let location = linked.as_deref().or_else(|| path.is_absolute().then_some(target))
        .ok_or("该应用没有可打开的文件位置")?;
    shell::show_in_explorer(location)
}

pub fn run_as_admin(target: &str) -> Result<(), String> {
    if target.contains('\0') {
        return Err("目标包含无效字符".into());
    }
    if shell::is_app_target(target) {
        return shell::run_elevated(target, None);
    }
    if !can_run_as_admin(target) {
        return Err("这项应用不支持以管理员身份运行".into());
    }
    if Path::new(target).extension().is_some_and(|ext| ext.eq_ignore_ascii_case("msc")) {
        let mmc = system().ok_or("找不到 Windows 系统目录")?.join("mmc.exe");
        return shell::run_elevated(&mmc.to_string_lossy(), Some(&format!("\"{target}\"")));
    }
    shell::run_elevated(target, None)
}

pub fn edit_tools(path: &Path) -> Result<(), String> {
    let notepad = system()
        .ok_or("找不到 Windows 系统目录")?
        .join("notepad.exe");
    Command::new(notepad)
        .arg(path)
        .creation_flags(0x08000000)
        .spawn()
        .map_err(|e| format!("无法打开记事本：{e}"))?;
    Ok(())
}

pub fn is_foreground_fullscreen() -> bool {
    unsafe {
        let hwnd = GetForegroundWindow();
        if hwnd.is_null() || hwnd == GetDesktopWindow() || hwnd == GetShellWindow() {
            return false;
        }
        let mut window_rect: RECT = std::mem::zeroed();
        if GetWindowRect(hwnd, &mut window_rect) == 0 {
            return false;
        }
        let monitor = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
        if monitor.is_null() {
            return false;
        }
        let mut monitor_info: MONITORINFO = std::mem::zeroed();
        monitor_info.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
        if GetMonitorInfoW(monitor, &mut monitor_info) == 0 {
            return false;
        }
        let rc = monitor_info.rcMonitor;
        window_rect.left <= rc.left
            && window_rect.top <= rc.top
            && window_rect.right >= rc.right
            && window_rect.bottom >= rc.bottom
    }
}

pub fn atomic_write(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT_WRITE: AtomicU64 = AtomicU64::new(0);
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    // Different plugin databases can write into the same directory in one clock tick.
    let serial = NEXT_WRITE.fetch_add(1, Ordering::Relaxed);
    let tmp = path.with_file_name(format!(".wtools-{}-{stamp}-{serial}.tmp", std::process::id()));
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&tmp)?;
    let saved = file.write_all(bytes).and_then(|_| file.sync_all());
    drop(file);
    let result = saved.and_then(|_| fs::rename(&tmp, path));
    if result.is_err() {
        let _ = fs::remove_file(tmp);
    }
    result
}
