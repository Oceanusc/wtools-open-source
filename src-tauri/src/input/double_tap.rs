use std::{
    ptr::{null, null_mut},
    sync::{
        atomic::{AtomicBool, AtomicU32, Ordering},
        mpsc, Mutex, OnceLock,
    },
    thread,
    time::Duration,
};
use tauri::AppHandle;
use windows_sys::Win32::{
    Foundation::{LPARAM, LRESULT, WPARAM},
    System::LibraryLoader::GetModuleHandleW,
    UI::{Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
};

#[derive(Clone, Copy, Eq, PartialEq)]
#[repr(u8)]
pub enum Modifier {
    Ctrl = 1,
    Alt = 2,
    Shift = 4,
    Win = 8,
}

impl Modifier {
    pub fn parse(input: &str) -> Option<Self> {
        fn key(value: &str) -> Option<Modifier> {
            match value.trim().to_ascii_lowercase().as_str() {
                "ctrl" | "control" => Some(Modifier::Ctrl),
                "alt" | "option" => Some(Modifier::Alt),
                "shift" => Some(Modifier::Shift),
                "win" | "windows" | "meta" | "super" | "command" | "cmd" => Some(Modifier::Win),
                _ => None,
            }
        }
        let (first, second) = input.split_once('+')?;
        let modifier = key(first)?;
        (key(second) == Some(modifier)).then_some(modifier)
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Ctrl => "Ctrl+Ctrl",
            Self::Alt => "Alt+Alt",
            Self::Shift => "Shift+Shift",
            Self::Win => "Win+Win",
        }
    }
}

static APP: OnceLock<AppHandle> = OnceLock::new();
static LISTENING: AtomicBool = AtomicBool::new(false);
static CONFIG: AtomicU32 = AtomicU32::new(0);
static GESTURE: Mutex<Gesture> = Mutex::new(Gesture::new(0));

pub fn set_active(mask: u8) {
    let _ = CONFIG.fetch_update(Ordering::AcqRel, Ordering::Relaxed, |previous| {
        (previous as u8 & 15 != mask).then(|| (previous.wrapping_add(16) & !15) | u32::from(mask))
    });
}

pub fn start(app: &AppHandle) -> Result<(), String> {
    let _ = APP.set(app.clone());
    if LISTENING.swap(true, Ordering::AcqRel) {
        return Ok(());
    }
    let (sender, receiver) = mpsc::sync_channel(1);
    thread::spawn(move || unsafe {
        let hook = SetWindowsHookExW(WH_KEYBOARD_LL, Some(key_event), GetModuleHandleW(null()), 0);
        if hook.is_null() {
            LISTENING.store(false, Ordering::Release);
            let _ = sender.send(false);
            return;
        }
        if sender.send(true).is_ok() {
            let mut message: MSG = std::mem::zeroed();
            while GetMessageW(&mut message, null_mut(), 0, 0) > 0 {
                TranslateMessage(&message);
                DispatchMessageW(&message);
            }
        }
        UnhookWindowsHookEx(hook);
        LISTENING.store(false, Ordering::Release);
    });
    if receiver.recv_timeout(Duration::from_secs(2)) != Ok(true) {
        return Err("无法启动 Windows 修饰键连按监听".into());
    }
    Ok(())
}

struct Gesture {
    config: u32,
    held: u8,
    down: Option<(u8, u32)>,
    last_tap: Option<(u8, u32)>,
}

impl Gesture {
    const fn new(config: u32) -> Self {
        Self { config, held: 0, down: None, last_tap: None }
    }

    fn update(&mut self, config: u32, key: u16, pressed: bool, now: u32) -> Option<Modifier> {
        if self.config != config {
            *self = Self::new(config);
        }
        let (bit, modifier) = match key {
            VK_LCONTROL => (1, Modifier::Ctrl),
            VK_RCONTROL => (2, Modifier::Ctrl),
            VK_LMENU => (4, Modifier::Alt),
            VK_RMENU => (8, Modifier::Alt),
            VK_LSHIFT => (16, Modifier::Shift),
            VK_RSHIFT => (32, Modifier::Shift),
            VK_LWIN => (64, Modifier::Win),
            VK_RWIN => (128, Modifier::Win),
            _ => {
                if pressed {
                    self.down = None;
                    self.last_tap = None;
                }
                return None;
            }
        };
        if pressed {
            if self.held & bit != 0 { return None; }
            if self.held == 0 && config & u32::from(modifier as u8) != 0 {
                self.down = Some((bit, now));
            } else {
                self.down = None;
                self.last_tap = None;
            }
            self.held |= bit;
            return None;
        }
        self.held &= !bit;
        let Some((down, start)) = self.down.take() else { return None };
        if down != bit || self.held != 0 || !(10..=300).contains(&now.wrapping_sub(start)) {
            self.last_tap = None;
            return None;
        }
        let previous = self.last_tap.replace((bit, now));
        if previous.is_some_and(|(key, time)| key == bit && (50..400).contains(&now.wrapping_sub(time))) {
            self.last_tap = None;
            return Some(modifier);
        }
        None
    }
}

unsafe extern "system" fn key_event(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let config = CONFIG.load(Ordering::Acquire);
    if config & 15 != 0 && code == HC_ACTION as i32 && lparam != 0 {
        let event = unsafe { &*(lparam as *const KBDLLHOOKSTRUCT) };
        let message = wparam as u32;
        if event.flags & LLKHF_INJECTED == 0 && matches!(message, WM_KEYDOWN | WM_KEYUP | WM_SYSKEYDOWN | WM_SYSKEYUP) {
            let pressed = matches!(message, WM_KEYDOWN | WM_SYSKEYDOWN);
            let extended = event.flags & LLKHF_EXTENDED != 0;
            let key = match event.vkCode as u16 {
                VK_CONTROL => if extended { VK_RCONTROL } else { VK_LCONTROL },
                VK_MENU => if extended { VK_RMENU } else { VK_LMENU },
                VK_SHIFT => unsafe { MapVirtualKeyW(event.scanCode, MAPVK_VSC_TO_VK_EX) as u16 },
                key => key,
            };
            let hit = GESTURE.lock().ok().and_then(|mut gesture| gesture.update(config, key, pressed, event.time));
            if let (Some(modifier), Some(app)) = (hit, APP.get()) {
                let handle = app.clone();
                let _ = app.run_on_main_thread(move || {
                    if CONFIG.load(Ordering::Acquire) == config {
                        crate::input::shortcuts::dispatch_double_tap(&handle, modifier);
                    }
                });
            }
        }
    }
    unsafe { CallNextHookEx(null_mut(), code, wparam, lparam) }
}
