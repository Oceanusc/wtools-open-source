use std::{io, os::windows::ffi::OsStrExt, ptr::{null, null_mut}};
use windows_sys::Win32::{
    Foundation::{ERROR_FILE_NOT_FOUND, ERROR_MORE_DATA, ERROR_PATH_NOT_FOUND, ERROR_SUCCESS, ERROR_UNSUPPORTED_TYPE},
    Globalization::{CompareStringOrdinal, CSTR_EQUAL},
    System::Registry::{
        RegCloseKey, RegCreateKeyExW, RegDeleteKeyValueW, RegGetValueW, RegSetValueExW,
        HKEY_CURRENT_USER, KEY_SET_VALUE, REG_OPTION_NON_VOLATILE, REG_SZ, RRF_RT_REG_SZ,
    },
};

pub const BACKGROUND_ARG: &str = "--background";
const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const VALUE: &str = "WTools";

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(Some(0)).collect()
}

fn command_suffix() -> Vec<u16> {
    wide(&format!("\" {BACKGROUND_ARG}"))
}

fn command() -> io::Result<Vec<u16>> {
    let path = std::env::current_exe()?;
    let mut command = vec![u16::from(b'"')];
    command.extend(path.as_os_str().encode_wide());
    command.extend(command_suffix());
    Ok(command)
}

fn matches_command(entry: &[u16], expected: &[u16]) -> bool {
    let suffix = command_suffix();
    let (Some(entry_path), Some(expected_path)) = (
        entry.strip_suffix(suffix.as_slice()),
        expected.strip_suffix(suffix.as_slice()),
    ) else {
        return false;
    };

    unsafe {
        CompareStringOrdinal(
            entry_path.as_ptr(),
            entry_path.len() as i32,
            expected_path.as_ptr(),
            expected_path.len() as i32,
            1,
        ) == CSTR_EQUAL
    }
}

#[tauri::command]
pub fn startup_at_login(enabled: Option<bool>) -> Result<bool, String> {
    let key = wide(RUN_KEY);
    let name = wide(VALUE);
    let error = |code| format!("无法访问登录启动设置：{}", io::Error::from_raw_os_error(code as i32));
    if enabled == Some(false) {
        let result = unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, key.as_ptr(), name.as_ptr()) };
        return match result {
            ERROR_SUCCESS | ERROR_FILE_NOT_FOUND | ERROR_PATH_NOT_FOUND => Ok(false),
            code => Err(error(code)),
        };
    }

    let command = command().map_err(|problem| format!("无法确定 WTools 的路径：{problem}"))?;
    let mut size = (command.len() * std::mem::size_of::<u16>()) as u32;
    if enabled == Some(true) {
        if command.len() > 261 {
            return Err("程序路径太长，无法写入 Windows 登录启动项".into());
        }
        let mut run_key = null_mut();
        let opened = unsafe { RegCreateKeyExW(HKEY_CURRENT_USER, key.as_ptr(), 0, null(),
            REG_OPTION_NON_VOLATILE, KEY_SET_VALUE, null(), &mut run_key, null_mut()) };
        if opened != ERROR_SUCCESS {
            return Err(error(opened));
        }
        let result = unsafe { RegSetValueExW(run_key, name.as_ptr(), 0, REG_SZ, command.as_ptr().cast(), size) };
        unsafe { RegCloseKey(run_key) };
        return if result == ERROR_SUCCESS { Ok(true) } else { Err(error(result)) };
    }

    let mut entry = vec![0u16; command.len()];
    let result = unsafe { RegGetValueW(HKEY_CURRENT_USER, key.as_ptr(), name.as_ptr(),
        RRF_RT_REG_SZ, null_mut(), entry.as_mut_ptr().cast(), &mut size) };
    match result {
        ERROR_SUCCESS => Ok(matches_command(&entry, &command)),
        ERROR_FILE_NOT_FOUND | ERROR_PATH_NOT_FOUND | ERROR_MORE_DATA | ERROR_UNSUPPORTED_TYPE => Ok(false),
        code => Err(error(code)),
    }
}
