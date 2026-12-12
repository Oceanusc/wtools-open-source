use super::{
    config::{Button, Trigger},
    open, Panel,
};
use crate::platform;
use std::{
    ptr::null_mut,
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        Mutex, OnceLock,
    },
    time::{Duration, Instant},
};
use tauri::{AppHandle, Manager, PhysicalPosition};
use windows_sys::Win32::{
    Foundation::{LPARAM, LRESULT, POINT, WPARAM},
    System::LibraryLoader::GetModuleHandleW,
    UI::WindowsAndMessaging::*,
};

static APP: OnceLock<AppHandle> = OnceLock::new();
static MOUSE_DOWN: Mutex<[Option<MousePress>; 4]> = Mutex::new([None; 4]);
static LISTENER_STARTED: AtomicBool = AtomicBool::new(false);
static CONFIG_GENERATION: AtomicU64 = AtomicU64::new(0);

#[derive(Clone, Copy)]
enum MousePress {
    Held { at: Instant, generation: u64 },
    Consumed,
}

pub(super) fn attach(app: &AppHandle) {
    let _ = APP.set(app.clone());
}

pub(super) fn configuration_changed() {
    CONFIG_GENERATION.fetch_add(1, Ordering::Relaxed);
}

pub(super) fn start() -> Result<(), String> {
    if LISTENER_STARTED.swap(true, Ordering::AcqRel) {
        return Ok(());
    }
    let (sender, receiver) = std::sync::mpsc::sync_channel(1);
    std::thread::spawn(move || unsafe {
        let hook = SetWindowsHookExW(
            WH_MOUSE_LL,
            Some(mouse_event),
            GetModuleHandleW(std::ptr::null()),
            0,
        );
        if hook.is_null() {
            LISTENER_STARTED.store(false, Ordering::Release);
            let _ = sender.send(false);
            return;
        }
        let _ = sender.send(true);
        let mut message: MSG = std::mem::zeroed();
        while GetMessageW(&mut message, null_mut(), 0, 0) > 0 {
            TranslateMessage(&message);
            DispatchMessageW(&message);
        }
        UnhookWindowsHookEx(hook);
        LISTENER_STARTED.store(false, Ordering::Release);
    });
    if receiver.recv_timeout(Duration::from_secs(2)) != Ok(true) {
        return Err("无法启动超级面板鼠标监听".into());
    }
    Ok(())
}

unsafe extern "system" fn mouse_event(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 && lparam != 0 {
        let event = unsafe { &*(lparam as *const MSLLHOOKSTRUCT) };
        let message = wparam as u32;
        let button = match message {
            WM_MBUTTONDOWN | WM_MBUTTONUP => Some(Button::Middle),
            WM_RBUTTONDOWN | WM_RBUTTONUP => Some(Button::Right),
            WM_XBUTTONDOWN | WM_XBUTTONUP => {
                Some(if event.mouseData >> 16 == u32::from(XBUTTON1) {
                    Button::Back
                } else {
                    Button::Forward
                })
            }
            _ => None,
        };
        if let (0, Some(button), Some(app)) = (event.flags & LLMHF_INJECTED, button, APP.get()) {
            let pressed = matches!(message, WM_MBUTTONDOWN | WM_RBUTTONDOWN | WM_XBUTTONDOWN);
            let (trigger, consume) = mouse_trigger(app, button, pressed, event.pt);
            if trigger {
                let request = app.state::<Panel>().next_open_request();
                let app = app.clone();
                let point = PhysicalPosition::new(event.pt.x, event.pt.y);
                let foreground = platform::ForegroundWindow::capture();
                tauri::async_runtime::spawn_blocking(move || {
                    if let Err(error) = open(&app, point, true, foreground, request) {
                        eprintln!("{error}");
                    }
                });
            }
            if consume {
                return 1;
            }
        }
    }
    unsafe { CallNextHookEx(null_mut(), code, wparam, lparam) }
}

fn mouse_trigger(app: &AppHandle, button: Button, pressed: bool, point: POINT) -> (bool, bool) {
    let Ok(mut buttons) = MOUSE_DOWN.try_lock() else {
        return (false, false);
    };
    let gesture = &mut buttons[button as usize];
    let previous = gesture.take();
    // Match a consumed press with its release even if the setting has changed.
    if matches!(previous, Some(MousePress::Consumed)) {
        if pressed {
            *gesture = previous;
        }
        return (false, true);
    }
    let panel = app.state::<Panel>();
    let Ok(config) = panel.config.try_lock() else {
        return (false, false);
    };
    if !config.enabled || config.mouse_button != button {
        return (false, false);
    }
    let revision = CONFIG_GENERATION.load(Ordering::Relaxed);
    match (config.trigger, pressed) {
        (Trigger::Press, true) => {
            let target = unsafe { WindowFromPoint(point) };
            let root = unsafe { GetAncestor(target, GA_ROOT) };
            let mut process = 0;
            if !root.is_null() {
                unsafe { GetWindowThreadProcessId(root, &mut process) };
            }
            if process == std::process::id() || config.foreground_blocked() {
                return (false, false);
            }
            *gesture = Some(MousePress::Consumed);
            (true, true)
        }
        (Trigger::LongPress, true) => {
            *gesture = Some(MousePress::Held {
                at: Instant::now(),
                generation: revision,
            });
            (false, false)
        }
        (Trigger::LongPress, false) => {
            let held = matches!(previous, Some(MousePress::Held { at, generation })
                if generation == revision && at.elapsed() >= Duration::from_millis(config.long_press_ms));
            (held && !config.foreground_blocked(), false)
        }
        (Trigger::Press, false) => (false, false),
    }
}
