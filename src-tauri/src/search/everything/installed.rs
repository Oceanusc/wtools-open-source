use crate::platform;
use std::{
    ffi::OsString,
    os::windows::ffi::OsStringExt,
    path::{Component, PathBuf, Prefix},
    process::{Child, Command},
    ptr::{null, null_mut},
};
use windows_sys::Win32::{
    Foundation::ERROR_SUCCESS,
    System::{
        Registry::{
            RegGetValueW, HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ,
            RRF_SUBKEY_WOW6432KEY,
        },
        Services::{
            CloseServiceHandle, OpenSCManagerW, OpenServiceW, QueryServiceStatus, SC_MANAGER_CONNECT,
            SERVICE_QUERY_STATUS, SERVICE_RUNNING, SERVICE_STATUS,
        },
    },
    UI::Shell::{IsUserAnAdmin, FOLDERID_ProgramFiles, FOLDERID_ProgramFilesX86},
};

fn registered_path(hive: HKEY, view: u32, key: &str, value: &str) -> Option<PathBuf> {
    let key: Vec<_> = key.encode_utf16().chain([0]).collect();
    let value_name: Vec<_> = value.encode_utf16().chain([0]).collect();
    let mut buffer = vec![0u16; 32_768];
    let mut size = (buffer.len() * 2) as u32;
    let status = unsafe {
        RegGetValueW(
            hive, key.as_ptr(), value_name.as_ptr(), RRF_RT_REG_SZ | view, null_mut(),
            buffer.as_mut_ptr().cast(), &mut size,
        )
    };
    if status != ERROR_SUCCESS { return None; }
    let path = &buffer[..buffer.iter().position(|&c| c == 0)?];
    let quote = [u16::from(b'"')];
    let path = path.strip_prefix(&quote).and_then(|s| s.strip_suffix(&quote)).unwrap_or(path);
    let mut path = PathBuf::from(OsString::from_wide(path));
    let Some(Component::Prefix(prefix)) = path.components().next() else { return None };
    if !path.has_root() || !matches!(prefix.kind(), Prefix::Disk(_)) { return None; }
    if value == "InstallLocation" {
        path.push("Everything.exe");
        if !path.is_file() { path.set_file_name("Everything64.exe"); }
    }
    let name = path.file_name()?.to_str()?;
    let valid = name.eq_ignore_ascii_case("Everything.exe") || name.eq_ignore_ascii_case("Everything64.exe");
    (valid && path.is_file()).then_some(path)
}

fn executable() -> Option<PathBuf> {
    for hive in [HKEY_LOCAL_MACHINE, HKEY_CURRENT_USER] {
        // Never launch a per-user registration with an elevated WTools token.
        if hive == HKEY_CURRENT_USER && unsafe { IsUserAnAdmin() } != 0 { continue; }
        for view in [0, RRF_SUBKEY_WOW6432KEY] {
            for (key, value) in [
                (r"Software\Microsoft\Windows\CurrentVersion\App Paths\Everything.exe", ""),
                (r"Software\Microsoft\Windows\CurrentVersion\App Paths\Everything64.exe", ""),
                (r"Software\Microsoft\Windows\CurrentVersion\Uninstall\Everything", "InstallLocation"),
                (r"Software\Microsoft\Windows\CurrentVersion\Uninstall\Everything 1.5a", "InstallLocation"),
                (r"Software\voidtools\Everything", "InstallLocation"),
            ] {
                if let Some(path) = registered_path(hive, view, key, value) {
                    return Some(path);
                }
            }
        }
    }
    [FOLDERID_ProgramFiles, FOLDERID_ProgramFilesX86]
        .iter()
        .filter_map(platform::folder)
        .flat_map(|dir| [dir.join(r"Everything\Everything.exe"), dir.join(r"Everything 1.5a\Everything64.exe")])
        .find(|path| path.is_file())
}

pub(super) fn start() -> Option<Child> {
    let path = executable()?;
    // Use the installed client's own configuration, database and tray preferences.
    Command::new(&path)
        .current_dir(path.parent()?)
        .args(["-first-instance", "-startup"])
        .spawn()
        .ok()
}

pub(super) fn service_running() -> bool {
    let name: Vec<_> = "Everything".encode_utf16().chain([0]).collect();
    unsafe {
        let manager = OpenSCManagerW(null(), null(), SC_MANAGER_CONNECT);
        if manager.is_null() { return false; }
        let service = OpenServiceW(manager, name.as_ptr(), SERVICE_QUERY_STATUS);
        CloseServiceHandle(manager);
        if service.is_null() { return false; }
        let mut status: SERVICE_STATUS = std::mem::zeroed();
        let queried = QueryServiceStatus(service, &mut status);
        CloseServiceHandle(service);
        queried != 0 && status.dwCurrentState == SERVICE_RUNNING
    }
}
