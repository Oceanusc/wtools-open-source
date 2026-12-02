use super::{api_error::ApiError, runtime, Invocation, Registry};
use serde_json::{json, Value};
use std::{collections::HashMap, mem::size_of, ptr::{null, null_mut}, sync::{atomic::{AtomicU32, Ordering}, LazyLock, Mutex}};
use tauri::{AppHandle, Manager};
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, WPARAM},
    System::LibraryLoader::GetModuleHandleW,
    UI::{Shell::*, WindowsAndMessaging::*},
};

pub(super) const ROUTE: &str = "/_wtools/notification";
const CALLBACK: u32 = WM_APP + 71;
struct Entry { app: AppHandle, plugin: String, code: Option<String> }
static ENTRIES: LazyLock<Mutex<HashMap<u32, Entry>>> = LazyLock::new(|| Mutex::new(HashMap::new()));
static WINDOW: LazyLock<Mutex<Option<Result<usize, String>>>> = LazyLock::new(|| Mutex::new(None));
static NEXT: AtomicU32 = AtomicU32::new(1);

fn wide(value: &str) -> Vec<u16> { value.encode_utf16().chain(Some(0)).collect() }
fn text<const N: usize>(buffer: &mut [u16; N], value: &str) {
    let mut length=0;
    for (target, value) in buffer.iter_mut().take(N - 1).zip(value.encode_utf16()) { *target = value; length+=1; }
    if length>0 && (0xD800..=0xDBFF).contains(&buffer[length-1]) {buffer[length-1]=0;}
}

unsafe fn dismiss(hwnd: HWND, id: u32, clicked: bool) {
    let mut data: NOTIFYICONDATAW = std::mem::zeroed();
    data.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
    data.hWnd = hwnd;
    data.uID = id;
    Shell_NotifyIconW(NIM_DELETE, &data);
    KillTimer(hwnd, id as usize);
    let entry = ENTRIES.lock().unwrap().remove(&id);
    if let Some(entry) = entry.filter(|_| clicked) {
        let enter = {
            let state = entry.app.state::<Mutex<Registry>>();
            let registry = state.lock().unwrap();
            registry.installed.iter().find(|plugin| plugin.id == entry.plugin && plugin.available())
                .and_then(|plugin| {
                    entry.code.as_deref().map_or_else(|| Some(plugin.manifest.default_enter()), |code| plugin.manifest.feature_enter(code))
                })
        };
        if let Some(enter) = enter {
            tauri::async_runtime::spawn(async move {
                let _ = super::commands::launch(entry.app, Invocation { id: entry.plugin, enter, shortcut_key: None }).await;
            });
        }
    }
}

pub(super) fn cancel(plugin: &str) {
    let ids: Vec<_> = ENTRIES.lock().unwrap().iter().filter(|(_, entry)| entry.plugin == plugin).map(|(id,_)| *id).collect();
    let hwnd = WINDOW.lock().unwrap().as_ref().and_then(|value| value.as_ref().ok()).copied();
    if let Some(hwnd) = hwnd { for id in ids { unsafe { PostMessageW(hwnd as HWND, WM_TIMER, id as usize, 0); } } }
}

unsafe extern "system" fn procedure(hwnd: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if message == CALLBACK {
        let kind = lparam as u32;
        if matches!(kind, NIN_BALLOONUSERCLICK | NIN_BALLOONHIDE | NIN_BALLOONTIMEOUT) {
            dismiss(hwnd, wparam as u32, kind == NIN_BALLOONUSERCLICK);
        }
        return 0;
    }
    if message == WM_TIMER { dismiss(hwnd, wparam as u32, false); return 0; }
    DefWindowProcW(hwnd, message, wparam, lparam)
}

fn window() -> Result<HWND, ApiError> {
    let mut cached = WINDOW.lock().unwrap();
    if cached.is_none() {
        let (send, receive) = std::sync::mpsc::sync_channel(1);
        std::thread::spawn(move || unsafe {
            let class_name = wide("WToolsPluginNotifications");
            let module = GetModuleHandleW(null());
            let mut class: WNDCLASSW = std::mem::zeroed();
            class.lpfnWndProc = Some(procedure);
            class.hInstance = module;
            class.lpszClassName = class_name.as_ptr();
            if RegisterClassW(&class) == 0 { let _ = send.send(Err("无法注册通知窗口".to_owned())); return; }
            let hwnd = CreateWindowExW(0, class_name.as_ptr(), class_name.as_ptr(), 0, 0, 0, 0, 0, HWND_MESSAGE, null_mut(), module, null());
            if hwnd.is_null() { let _ = send.send(Err("无法创建通知窗口".to_owned())); return; }
            let _ = send.send(Ok(hwnd as usize));
            let mut message: MSG = std::mem::zeroed();
            while GetMessageW(&mut message, null_mut(), 0, 0) > 0 { TranslateMessage(&message); DispatchMessageW(&message); }
        });
        *cached = Some(receive.recv_timeout(std::time::Duration::from_secs(3)).unwrap_or_else(|_| Err("通知窗口初始化超时".into())));
    }
    cached.as_ref().unwrap().clone().map(|hwnd| hwnd as HWND).map_err(ApiError::operation)
}

pub(super) fn perform(app: &AppHandle, label: &str, body: &[u8]) -> Result<Value, ApiError> {
    let id = runtime::data_id(app, label).ok_or_else(ApiError::closed)?;
    if body.len() > 4096 { return Err(ApiError::limit("通知请求超过 4 KiB")); }
    let request: Value = serde_json::from_slice(body).map_err(|_| "无效的通知请求")?;
    let content = request["body"].as_str().filter(|body| !body.trim().is_empty() && !body.contains('\0') && body.encode_utf16().count() <= 255).ok_or("通知正文须为 1–255 个 UTF-16 代码单元且不能包含 NUL")?;
    let code = request["featureCode"].as_str().map(str::to_owned);
    let title = {
        let state = app.state::<Mutex<Registry>>();
        let registry = state.lock().unwrap();
        let plugin = registry.installed.iter().find(|plugin| plugin.id == id && plugin.available()).ok_or_else(ApiError::closed)?;
        if code.as_deref().is_some_and(|code| plugin.manifest.feature_enter(code).is_none()) { return Err("通知功能 code 不存在".into()); }
        plugin.manifest.title().to_owned()
    };
    let hwnd = window()?;
    if !runtime::is_running(app,label) || !super::permissions::allows(app,label,"shell") { return Err(ApiError::denied("插件已关闭或通知权限已撤销")); }
    let notification = NEXT.fetch_add(1, Ordering::Relaxed);
    {
        let mut entries = ENTRIES.lock().unwrap();
        if entries.len() >= 32 || entries.values().filter(|entry| entry.plugin == id).count() >= 3 { return Err(ApiError::limit("通知过多，请等待已有通知结束")); }
        entries.insert(notification, Entry { app: app.clone(), plugin: id, code });
    }
    unsafe {
        let mut data: NOTIFYICONDATAW = std::mem::zeroed();
        data.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
        data.hWnd = hwnd;
        data.uID = notification;
        data.uFlags = NIF_INFO | NIF_ICON | NIF_MESSAGE | NIF_TIP;
        data.uCallbackMessage = CALLBACK;
        data.hIcon = LoadIconW(null_mut(), IDI_INFORMATION);
        data.dwInfoFlags = NIIF_INFO;
        text(&mut data.szTip, "WTools 插件通知");
        text(&mut data.szInfoTitle, &title);
        text(&mut data.szInfo, content);
        if Shell_NotifyIconW(NIM_ADD, &data) == 0 {
            ENTRIES.lock().unwrap().remove(&notification);
            return Err(ApiError::operation("Windows 未接受通知请求"));
        }
        SetTimer(hwnd, notification as usize, 60_000, None);
    }
    Ok(json!(true))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn truncated_notification_titles_keep_valid_utf16() {
        let mut buffer=[0u16;3];
        text(&mut buffer,"A🙂");
        assert_eq!(String::from_utf16(&buffer[..buffer.iter().position(|unit|*unit==0).unwrap()]).unwrap(),"A");
    }
}
