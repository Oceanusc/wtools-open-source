use super::folder;
use crate::platform::shell;
mod selection_copy;
pub use selection_copy::{capture_text, restored_clipboard_sequence, selection_clipboard_busy};

use std::{
    ffi::OsString,
    os::windows::ffi::OsStringExt,
    path::{Path, PathBuf},
    thread,
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Foundation::{CloseHandle, HWND, RECT},
    System::{
        DataExchange::GetClipboardSequenceNumber,
        Threading::{
            OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32,
            PROCESS_QUERY_LIMITED_INFORMATION,
        },
    },
    UI::{
        Input::KeyboardAndMouse::{
            GetAsyncKeyState, SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT,
            KEYEVENTF_KEYUP, KEYEVENTF_UNICODE, VK_CONTROL, VK_LWIN, VK_MENU, VK_RWIN, VK_SHIFT, VK_V,
        },
        Shell::FOLDERID_Desktop,
        WindowsAndMessaging::{
            GetClassNameW, GetForegroundWindow, GetWindowRect, GetWindowTextW,
            GetWindowThreadProcessId, IsIconic, IsWindowVisible, SetForegroundWindow,
        },
    },
};

#[derive(Clone, Copy)]
pub struct ForegroundWindow {
    handle: usize,
    process: u32,
    thread: u32,
}

#[derive(Clone, serde::Serialize)]
#[cfg_attr(test, derive(serde::Deserialize))]
#[serde(rename_all = "camelCase")]
pub struct WindowInfo {
    pub app: String,
    pub title: String,
    pub class_name: String,
    pid: u32,
    hwnd: usize,
    #[serde(skip)]
    pub directory: Option<PathBuf>,
    #[serde(skip)]
    executable_path: Option<PathBuf>,
    #[serde(skip)]
    bounds: Option<RECT>,
}

impl WindowInfo {
    pub fn center(&self) -> Option<(f64, f64)> {
        let bounds = self.bounds?;
        Some((
            (f64::from(bounds.left) + f64::from(bounds.right)) / 2.0,
            (f64::from(bounds.top) + f64::from(bounds.bottom)) / 2.0,
        ))
    }

    pub fn is_desktop(&self) -> bool {
        matches!(self.class_name.as_str(), "Progman" | "WorkerW")
    }

    pub fn supports_directory(&self) -> bool {
        self.app.eq_ignore_ascii_case("explorer.exe")
            && (self.is_desktop()
                || matches!(self.class_name.as_str(), "CabinetWClass" | "ExploreWClass"))
    }

    pub fn description(&self) -> String {
        let title = if self.title.is_empty() {
            "未知"
        } else {
            &self.title
        };
        let app = if self.app.is_empty() {
            "未知"
        } else {
            &self.app
        };
        let executable = self.executable_path.as_deref().map(Path::to_string_lossy);
        let mut details = format!(
            "窗口标题  {title}\n应用  {app}\n应用位置  {}\n进程 ID  {}\n窗口类名  {}\n窗口句柄  0x{:X}",
            executable.as_deref().unwrap_or("未知"), self.pid, self.class_name, self.hwnd,
        );
        if let Some(bounds) = self.bounds {
            let width = bounds.right - bounds.left;
            let height = bounds.bottom - bounds.top;
            details.push_str(&format!(
                "\n窗口坐标  {}, {}\n窗口大小  {width} × {height}",
                bounds.left, bounds.top,
            ));
        }
        if let Some(path) = &self.directory {
            details.push_str(&format!("\n当前目录  {}", path.display()));
        }
        details
    }
}

impl ForegroundWindow {
    pub fn capture() -> Option<Self> {
        let handle = unsafe { GetForegroundWindow() };
        if handle.is_null() {
            return None;
        }
        let mut class = [0; 32];
        let length = unsafe { GetClassNameW(handle, class.as_mut_ptr(), class.len() as i32) };
        if length <= 0 {
            return None;
        }
        let class = String::from_utf16_lossy(&class[..length as usize]);
        if matches!(class.as_str(), "Shell_TrayWnd" | "Shell_SecondaryTrayWnd") {
            return None;
        }
        let mut process = 0;
        let thread = unsafe { GetWindowThreadProcessId(handle, &mut process) };
        (thread != 0 && process != 0 && process != std::process::id()).then_some(Self {
            handle: handle as usize,
            process,
            thread,
        })
    }

    pub fn is_available(self) -> bool {
        let handle = self.handle as HWND;
        let mut process = 0;
        let thread = unsafe { GetWindowThreadProcessId(handle, &mut process) };
        thread == self.thread
            && process == self.process
            && unsafe { IsWindowVisible(handle) != 0 && IsIconic(handle) == 0 }
    }

    pub fn executable(self) -> Option<String> {
        self.executable_path()?
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
    }

    fn executable_path(self) -> Option<PathBuf> {
        if !self.is_available() {
            return None;
        }
        let process = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, self.process) };
        if process.is_null() {
            return None;
        }
        let mut path = vec![0u16; 32_768];
        let mut length = path.len() as u32;
        let success = unsafe {
            QueryFullProcessImageNameW(process, PROCESS_NAME_WIN32, path.as_mut_ptr(), &mut length)
        };
        unsafe { CloseHandle(process) };
        if success == 0 {
            return None;
        }
        Some(PathBuf::from(OsString::from_wide(&path[..length as usize])))
    }

    pub fn info(self) -> Option<WindowInfo> {
        if !self.is_available() {
            return None;
        }
        let window = self.handle as HWND;
        let mut title = [0u16; 4096];
        let mut class = [0u16; 256];
        let title_len = unsafe { GetWindowTextW(window, title.as_mut_ptr(), title.len() as i32) }
            .max(0) as usize;
        let class_len = unsafe { GetClassNameW(window, class.as_mut_ptr(), class.len() as i32) }
            .max(0) as usize;
        let executable_path = self.executable_path();
        let app = executable_path
            .as_ref()
            .and_then(|path| path.file_name())
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        let mut bounds = RECT {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
        };
        let bounds = (unsafe { GetWindowRect(window, &mut bounds) } != 0).then_some(bounds);
        if !self.is_available() || (app.is_empty() && title_len == 0) {
            return None;
        }
        Some(WindowInfo {
            app,
            title: String::from_utf16_lossy(&title[..title_len]),
            class_name: String::from_utf16_lossy(&class[..class_len]),
            pid: self.process,
            hwnd: self.handle,
            directory: None,
            executable_path,
            bounds,
        })
    }

    pub fn read_directory(self, window: &mut WindowInfo) {
        if !window.supports_directory() || !self.is_available() {
            return;
        }
        let result = if window.is_desktop() {
            folder(&FOLDERID_Desktop)
        } else {
            shell::explorer_directory(self.handle)
        };
        if self.is_available() {
            window.directory = result;
        }
    }

    pub fn paste_from(
        self,
        source: usize,
        write_clipboard: impl FnOnce() -> Result<(), String>,
    ) -> Result<(), String> {
        let source = source as HWND;
        if unsafe { GetForegroundWindow() } != source {
            return Err("WTools 已失去焦点，请重新选择这条记录".into());
        }
        if !self.is_available() {
            return Err("原窗口已不可用，请使用「复制回剪贴板」".into());
        }

        write_clipboard()?;
        let sequence = unsafe { GetClipboardSequenceNumber() };
        self.send_paste(source, sequence).map_err(|error| {
            if sequence != 0 && unsafe { GetClipboardSequenceNumber() } == sequence {
                format!("{error}。这条记录仍在剪贴板中")
            } else {
                error.to_owned()
            }
        })
    }

    pub fn type_from(self, source: usize, text: &str, permitted: impl Fn() -> bool) -> Result<(), String> {
        let source = source as HWND;
        let target = self.handle as HWND;
        if !permitted() || unsafe { GetForegroundWindow() } != source || !self.is_available()
            || unsafe { SetForegroundWindow(target) } == 0 {
            return Err("无法切换回原窗口，未发送文字".into());
        }
        let deadline = Instant::now() + Duration::from_millis(300);
        loop {
            if !permitted() || !self.is_available() || unsafe { GetForegroundWindow() } != target {
                return Err("原窗口或权限已变化，已停止输入".into());
            }
            if [VK_CONTROL, VK_SHIFT, VK_MENU, VK_LWIN, VK_RWIN].into_iter()
                .all(|key| unsafe { GetAsyncKeyState(i32::from(key)) } >= 0) { break; }
            if Instant::now() >= deadline { return Err("请松开修饰键后重新输入".into()); }
            thread::sleep(Duration::from_millis(10));
        }
        let normalized = text.replace("\r\n", "\n").replace('\n', "\r");
        for character in normalized.chars() {
            if !permitted() || !self.is_available() || unsafe { GetForegroundWindow() } != target {
                return Err("前台窗口或权限已变化，已停止输入；之前的文字可能已经输入".into());
            }
            let mut units = [0u16; 2];
            let mut inputs = Vec::with_capacity(4);
            for &unit in character.encode_utf16(&mut units).iter() {
                for flags in [KEYEVENTF_UNICODE, KEYEVENTF_UNICODE | KEYEVENTF_KEYUP] {
                    inputs.push(INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 {
                        ki: KEYBDINPUT { wVk: 0, wScan: unit, dwFlags: flags, time: 0, dwExtraInfo: 0 },
                    }});
                }
            }
            let sent = unsafe { SendInput(inputs.len() as u32, inputs.as_ptr(), std::mem::size_of::<INPUT>() as i32) };
            if sent != inputs.len() as u32 {
                if sent % 2 == 1 {
                    unsafe { SendInput(1, &inputs[sent as usize], std::mem::size_of::<INPUT>() as i32); }
                }
                return Err("Windows 未能完成模拟输入；之前的文字可能已经输入".into());
            }
        }
        Ok(())
    }

    fn send_paste(self, source: HWND, sequence: u32) -> Result<(), &'static str> {
        let target = self.handle as HWND;
        if sequence == 0 {
            return Err("无法确认剪贴板内容，未发送粘贴快捷键");
        }
        if unsafe { GetForegroundWindow() } != source
            || !self.is_available()
            || unsafe { SetForegroundWindow(target) } == 0
        {
            return Err("无法切换回原窗口");
        }

        let deadline = Instant::now() + Duration::from_millis(250);
        loop {
            let foreground = unsafe { GetForegroundWindow() };
            let ready = foreground == target
                && [VK_CONTROL, VK_SHIFT, VK_MENU, VK_LWIN, VK_RWIN, VK_V]
                    .into_iter()
                    .all(|key| unsafe { GetAsyncKeyState(i32::from(key)) } >= 0);
            if ready {
                break;
            }
            let switched = foreground != target && foreground != source && !foreground.is_null();
            if switched || Instant::now() >= deadline {
                return Err("原窗口未就绪，未发送粘贴快捷键");
            }
            thread::sleep(Duration::from_millis(15));
        }

        if unsafe { GetClipboardSequenceNumber() } != sequence {
            return Err("剪贴板内容已变化，未发送粘贴快捷键");
        }
        if !self.is_available() || unsafe { GetForegroundWindow() } != target {
            return Err("前台窗口已变化，未发送粘贴快捷键");
        }
        if !send_control_key(VK_V) {
            return Err("Windows 未能发送完整的粘贴快捷键");
        }
        Ok(())
    }
}

fn send_control_key(code: u16) -> bool {
    let key = |code, flags| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: code,
                wScan: 0,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: 0,
            },
        },
    };
    let keys = [
        key(VK_CONTROL, 0),
        key(code, 0),
        key(code, KEYEVENTF_KEYUP),
        key(VK_CONTROL, KEYEVENTF_KEYUP),
    ];
    let size = std::mem::size_of::<INPUT>() as i32;
    let sent = unsafe { SendInput(keys.len() as u32, keys.as_ptr(), size) };
    if sent == 1 || sent == 2 || sent == 3 {
        let release = if sent == 2 { &keys[2..] } else { &keys[3..] };
        unsafe { SendInput(release.len() as u32, release.as_ptr(), size) };
    }
    sent == keys.len() as u32
}
