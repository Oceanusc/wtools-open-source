use crate::{input::double_tap::{self, Modifier}, launcher::execution::run_bound_command, launcher::window::show_from_shortcut, plugins, app::session::Session};
use std::{
    collections::{BTreeMap, HashMap},
    sync::{atomic::{AtomicBool, Ordering}, Mutex},
};
use tauri::{AppHandle, Emitter, Manager, State, WebviewWindow};
use tauri_plugin_global_shortcut::{GlobalShortcutExt, Shortcut, ShortcutState};
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, WPARAM},
    UI::{
        Input::KeyboardAndMouse::VK_SPACE,
        Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass},
        WindowsAndMessaging::{GetForegroundWindow, SC_KEYMENU, WM_NCDESTROY, WM_SYSCOMMAND, WM_SYSCHAR},
    },
};

const DEFAULTS: [&str; 3] = ["Alt+Space", "Ctrl+Alt+Space", "Ctrl+Alt+J"];
const TRAY_ONLY: &str = "通过系统托盘呼出";
const CAPTURE_EVENT: &str = "launcher-shortcut-captured";

#[derive(Clone, Eq, Hash, PartialEq)]
enum Target {
    Launcher,
    Command(String),
}

#[derive(Default)]
pub struct Shortcuts(Mutex<ActiveBindings>, AtomicBool);

type ActiveBindings = HashMap<Target, (Binding, String)>;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Binding {
    Combination(Shortcut),
    DoubleTap(Modifier),
}

impl Binding {
    fn parse(value: &str) -> Option<Self> {
        if let Some(modifier) = Modifier::parse(value) {
            return Some(Self::DoubleTap(modifier));
        }
        let normalized = value.split('+').map(|part| {
            if ["win", "windows", "meta"].iter().any(|name| part.trim().eq_ignore_ascii_case(name)) {
                "Super"
            } else {
                part
            }
        }).collect::<Vec<_>>().join("+");
        normalized.parse::<Shortcut>().ok().map(Self::Combination)
    }

    fn label(self, original: &str) -> String {
        match self {
            Self::Combination(_) => original.to_owned(),
            Self::DoubleTap(modifier) => modifier.label().to_owned(),
        }
    }

    fn unregister(self, app: &AppHandle) -> Result<(), String> {
        match self {
            Self::Combination(shortcut) => app.global_shortcut().unregister(shortcut).map_err(|error| error.to_string()),
            Self::DoubleTap(_) => Ok(()),
        }
    }
}

fn sync_double_taps(active: &ActiveBindings) {
    let mask = active.values().fold(0, |mask, (binding, _)| match binding {
        Binding::DoubleTap(modifier) => mask | (*modifier as u8),
        Binding::Combination(_) => mask,
    });
    double_tap::set_active(mask);
}

pub fn dispatch_double_tap(app: &AppHandle, modifier: Modifier) {
    if capture_shortcut(app, modifier.label()) {
        return;
    }
    let bindings = app.state::<Shortcuts>();
    let Ok(active) = bindings.0.try_lock() else { return };
    let target = active.iter().find_map(|(target, (binding, _))| {
        (*binding == Binding::DoubleTap(modifier)).then(|| target.clone())
    });
    drop(active);
    if let Some(target) = target {
        target.execute(app);
    }
}

#[tauri::command]
pub fn set_shortcut_capture(bindings: State<'_, Shortcuts>, recording: bool) {
    bindings.1.store(recording, Ordering::Release);
}

pub fn install_capture_window(window: &WebviewWindow) -> Result<(), String> {
    let hwnd = window.hwnd().map_err(|error| error.to_string())?.0;
    let app = Box::into_raw(Box::new(window.app_handle().clone()));
    if unsafe { SetWindowSubclass(hwnd, Some(shortcut_window_proc), 0, app as usize) } == 0 {
        unsafe { drop(Box::from_raw(app)) };
        return Err("无法初始化窗口快捷键录制".into());
    }
    Ok(())
}

unsafe extern "system" fn shortcut_window_proc(
    hwnd: HWND, message: u32, wparam: WPARAM, lparam: LPARAM, subclass: usize, data: usize,
) -> LRESULT {
    // Windows translates Alt+Space into a system-menu request before the WebView can record it.
    let alt_space = match message {
        WM_SYSCHAR => wparam == usize::from(VK_SPACE),
        WM_SYSCOMMAND => wparam & 0xfff0 == SC_KEYMENU as usize && lparam as u16 == VK_SPACE,
        _ => false,
    };
    if alt_space && unsafe { GetForegroundWindow() } == hwnd {
        let app = unsafe { &*(data as *const AppHandle) };
        if app.state::<Shortcuts>().1.load(Ordering::Acquire) {
            let _ = app.emit_to("main", CAPTURE_EVENT, "Alt+Space");
            return 0;
        }
    }
    if message == WM_NCDESTROY {
        unsafe {
            RemoveWindowSubclass(hwnd, Some(shortcut_window_proc), subclass);
            drop(Box::from_raw(data as *mut AppHandle));
        }
    }
    unsafe { DefSubclassProc(hwnd, message, wparam, lparam) }
}

fn capture_shortcut(app: &AppHandle, label: &str) -> bool {
    if !app.state::<Shortcuts>().1.load(Ordering::Acquire) {
        return false;
    }
    let Some(window) = app.get_webview_window("main") else { return false };
    if !window.is_focused().unwrap_or(false) {
        return false;
    }
    let _ = window.emit_to("main", CAPTURE_EVENT, label);
    true
}

impl Target {
    fn execute(&self, app: &AppHandle) {
        match self {
            Target::Launcher => {
                if let Some(window) = app.get_webview_window("main") {
                    if window.is_visible().unwrap_or(false) {
                        let _ = window.hide();
                    } else {
                        show_from_shortcut(app);
                    }
                }
            }
            Target::Command(key) => run_bound_command(app.clone(), key.clone()),
        }
    }

    fn register(&self, app: &AppHandle, binding: Binding, label: &str) -> Result<(), String> {
        let Binding::Combination(shortcut) = binding else { return double_tap::start(app) };
        let target = self.clone();
        let label = label.to_owned();
        app.global_shortcut().on_shortcut(shortcut, move |app, _, event| {
            if event.state != ShortcutState::Pressed {
                return;
            }
            if !capture_shortcut(app, &label) {
                target.execute(app);
            }
        }).map_err(|error| format!("无法注册快捷键：{error}"))
    }

    fn register_first(
        &self,
        app: &AppHandle,
        candidates: impl IntoIterator<Item = impl AsRef<str>>,
        previous: Option<Binding>,
        active: &ActiveBindings,
    ) -> Result<(Binding, String), String> {
        let mut error = "找不到可用的快捷键".to_owned();
        for input in candidates {
            let input = input.as_ref();
            let binding = Binding::parse(input).ok_or_else(|| {
                "请输入有效组合键或连按快捷键，例如 Ctrl+Alt+K 或 Ctrl+Ctrl".to_owned()
            })?;
            if Some(binding) == previous {
                return Ok((binding, binding.label(input)));
            }
            if active.values().any(|(registered, _)| *registered == binding) {
                error = "快捷键已被 WTools 中的其他操作占用".into();
                continue;
            }
            let label = binding.label(input);
            match self.register(app, binding, &label) {
                Ok(()) => return Ok((binding, label)),
                Err(reason) => error = reason,
            }
        }
        Err(error)
    }
}

pub fn initialize(app: &AppHandle) -> String {
    let state = app.state::<Mutex<Session>>();
    let mut session = state.lock().unwrap();
    let bindings = app.state::<Shortcuts>();
    let mut active = bindings.0.lock().unwrap();
    let launcher = session.prefs.launcher_hotkey.as_deref()
        .and_then(|value| Target::Launcher.register_first(app, [value], None, &active).ok())
        .or_else(|| Target::Launcher.register_first(app, DEFAULTS, None, &active).ok());
    if let Some(binding) = launcher {
        active.insert(Target::Launcher, binding);
    }
    for (key, combo) in &session.prefs.command_hotkeys {
        if plugins::is_plugin_shortcut(key) || !session.prefs.command_enabled(key) {
            continue;
        }
        let target = Target::Command(key.clone());
        if let Ok(binding) = target.register_first(app, [combo], None, &active) {
            active.insert(target, binding);
        }
    }
    sync_double_taps(&active);
    session.hotkey = active.get(&Target::Launcher).map(|binding| binding.1.as_str())
        .unwrap_or(TRAY_ONLY).to_owned();
    session.hotkey.clone()
}

pub fn refresh_command_bindings(app: &AppHandle) {
    let state = app.state::<Mutex<Session>>();
    let session = state.lock().unwrap();
    let available: BTreeMap<_, _> = {
        let state = app.state::<Mutex<plugins::Registry>>();
        let registry = state.lock().unwrap();
        session.prefs.command_hotkeys.iter().filter(|(key, _)| {
            session.prefs.command_enabled(key)
                && (!plugins::is_plugin_shortcut(key) || registry.shortcut_available(key))
        }).map(|(key, combo)| (key.as_str(), combo.as_str())).collect()
    };

    let bindings = app.state::<Shortcuts>();
    let mut active = bindings.0.lock().unwrap();
    active.retain(|target, binding| match target {
        Target::Command(key) if !available.contains_key(key.as_str()) => {
            binding.0.unregister(app).is_err()
        }
        _ => true,
    });
    for (key, combo) in available {
        let target = Target::Command(key.to_owned());
        if !active.contains_key(&target) {
            if let Ok(binding) = target.register_first(app, [combo], None, &active) {
                active.insert(target, binding);
            }
        }
    }
    sync_double_taps(&active);
}

#[tauri::command]
pub fn set_shortcut(
    app: AppHandle,
    state: State<'_, Mutex<Session>>,
    bindings: State<'_, Shortcuts>,
    revision: Option<u32>,
    index: Option<usize>,
    command_id: Option<String>,
    copy_selection: Option<bool>,
    combination: String,
) -> Result<String, String> {
    let combination = combination.trim().replace("空格", "Space");
    if combination.len() > 100 {
        return Err("快捷键过长".into());
    }
    let value = (!combination.is_empty()).then_some(combination);
    let mut session = state.lock().unwrap();
    let target = match (revision, index, command_id) {
        (Some(revision), Some(index), None) => {
            let row = session.search.row(revision, index)?;
            Target::Command(row.shortcut_key().ok_or("该命令不支持设置全局快捷键")?.to_owned())
        }
        (None, None, Some(id)) => {
            let registry = app.state::<Mutex<plugins::Registry>>();
            let command = crate::launcher::command_manager::find(&session, &registry.lock().unwrap(), &id)
                .filter(|command| command.shortcut_supported).ok_or("找不到支持快捷键的指令")?;
            if value.is_some() && !command.available {
                return Err("请先启用该指令的来源".into());
            }
            Target::Command(id)
        }
        (None, None, None) => Target::Launcher,
        _ => return Err("快捷键目标无效".into()),
    };
    if let Target::Command(key) = &target {
        if value.is_some() && (!session.prefs.command_enabled(key)
            || (plugins::is_plugin_shortcut(key)
                && !app.state::<Mutex<plugins::Registry>>().lock().unwrap().shortcut_available(key)))
        {
            return Err("该指令已停用或变更，请重新加载".into());
        }
        if value.is_some() && copy_selection == Some(true)
            && !app.state::<Mutex<plugins::Registry>>().lock().unwrap().text_selection_shortcut(key)
        {
            return Err("只有文本匹配指令支持复制前台选中文本".into());
        }
    }
    let mut active = bindings.0.lock().unwrap();
    let old = active.get(&target).cloned();
    let previous = old.as_ref().map(|binding| binding.0);
    let next = if let Some(value) = value.as_deref() {
        Some(target.register_first(&app, [value], previous, &active)?)
    } else if target == Target::Launcher {
        Some(target.register_first(&app, DEFAULTS, previous, &active)?)
    } else {
        None
    };
    let current = next.as_ref().map(|binding| binding.0);
    if let Some(previous) = previous.filter(|previous| Some(*previous) != current) {
        if let Err(error) = previous.unregister(&app) {
            if let Some(current) = current {
                let _ = current.unregister(&app);
            }
            return Err(format!("无法更新快捷键：{error}"));
        }
    }
    let save_result = session.prefs.update(|prefs| {
        if let Some(current) = current {
            // Assigning an inactive shortcut to another command moves its binding.
            let options = &prefs.command_overrides;
            prefs.command_hotkeys.retain(|key, combo| {
                let disabled = options.get(key).is_some_and(|options| !options.enabled);
                let dormant = (plugins::is_plugin_shortcut(key) || disabled)
                    && !active.contains_key(&Target::Command(key.clone()));
                !dormant || Binding::parse(combo) != Some(current)
            });
        }
        match &target {
            Target::Launcher => prefs.launcher_hotkey = value,
            Target::Command(key) => {
                if value.is_none() || copy_selection == Some(false) {
                    prefs.selection_shortcuts.remove(key);
                } else if copy_selection == Some(true) {
                    prefs.selection_shortcuts.insert(key.clone());
                }
                if let Some(value) = value {
                    prefs.command_hotkeys.insert(key.clone(), value);
                } else {
                    prefs.command_hotkeys.remove(key);
                }
            }
        }
    });
    if let Err(error) = save_result {
        if previous != current {
            if let Some(current) = current {
                let _ = current.unregister(&app);
            }
            if let Some((previous, label)) = old.as_ref() {
                if target.register(&app, *previous, label).is_err() {
                    active.remove(&target);
                    sync_double_taps(&active);
                    if target == Target::Launcher {
                        session.hotkey = TRAY_ONLY.to_owned();
                    }
                    return Err(format!("无法保存设置，旧快捷键也未能恢复：{error}"));
                }
            }
        }
        return Err(format!("无法保存快捷键：{error}"));
    }
    match next {
        Some(next) => { active.insert(target.clone(), next); }
        None => { active.remove(&target); }
    }
    sync_double_taps(&active);
    if target == Target::Launcher {
        session.hotkey = active.get(&target).map(|binding| binding.1.as_str())
            .unwrap_or(TRAY_ONLY).to_owned();
        if let Some(tray) = app.tray_by_id("main") {
            let _ = tray.set_tooltip(Some(format!("WTools · {}", session.hotkey)));
        }
    }
    Ok(session.hotkey.clone())
}
