use super::screenshot::{Bounds, DesktopImage};
use std::{mem::size_of, ptr::{null, null_mut}, sync::OnceLock, time::{Duration, Instant}};
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM},
    Graphics::Gdi::{BeginPaint, CreatePen, DeleteObject, EndPaint, GetStockObject, Rectangle,
        InvalidateRect, SelectObject, SetBkColor, SetTextColor, StretchDIBits, TextOutW, BITMAPINFO,
        BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, HOLLOW_BRUSH, PAINTSTRUCT, PS_SOLID, SRCCOPY},
    System::LibraryLoader::GetModuleHandleW,
    UI::{Input::KeyboardAndMouse::{ReleaseCapture, SetCapture}, WindowsAndMessaging::*},
};

pub(crate) enum Selection { Region(Bounds), Color { x: i32, y: i32, rgb: [u8; 3] } }
pub(crate) struct Picked { pub selection: Option<Selection>, pub restore_focus: bool }

struct Picker<'a> {
    image: &'a DesktopImage,
    bgra: Vec<u8>,
    color: bool,
    start: Option<POINT>,
    cursor: POINT,
    selection: Option<Selection>,
    done: bool,
    restore_focus: bool,
    failure: Option<String>,
    permitted: &'a dyn Fn() -> bool,
    deadline: Instant,
}

fn wide(text: &str) -> Vec<u16> { text.encode_utf16().chain(Some(0)).collect() }

impl Picker<'_> {
    fn region(&self) -> Bounds {
        let bounds = self.image.bounds;
        let Some(start) = self.start else { return bounds; };
        Bounds { x: start.x.min(self.cursor.x), y: start.y.min(self.cursor.y),
            width: start.x.abs_diff(self.cursor.x) + 1, height: start.y.abs_diff(self.cursor.y) + 1 }
    }

    unsafe fn update_cursor(&mut self) {
        let mut point = POINT { x: 0, y: 0 };
        if GetCursorPos(&mut point) != 0 {
            let bounds = self.image.bounds;
            self.cursor = POINT { x: point.x.clamp(bounds.x, bounds.x + bounds.width as i32 - 1),
                y: point.y.clamp(bounds.y, bounds.y + bounds.height as i32 - 1) };
        }
    }

    fn accept(&mut self) {
        self.selection = if self.color {
            self.image.color(self.cursor.x, self.cursor.y).map(|rgb| Selection::Color { x: self.cursor.x, y: self.cursor.y, rgb })
        } else {
            let bounds = self.region();
            (bounds.width > 0 && bounds.height > 0).then_some(Selection::Region(bounds))
        };
        self.done = true;
        self.restore_focus = true;
    }

    unsafe fn paint(&self, hwnd: HWND) {
        let mut paint: PAINTSTRUCT = std::mem::zeroed();
        let dc = BeginPaint(hwnd, &mut paint);
        let bounds = self.image.bounds;
        let mut info: BITMAPINFO = std::mem::zeroed();
        info.bmiHeader = BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: bounds.width as i32, biHeight: -(bounds.height as i32), biPlanes: 1, biBitCount: 32,
            biCompression: BI_RGB, ..std::mem::zeroed() };
        StretchDIBits(dc, 0, 0, bounds.width as i32, bounds.height as i32, 0, 0,
            bounds.width as i32, bounds.height as i32, self.bgra.as_ptr().cast(), &info, DIB_RGB_COLORS, SRCCOPY);
        if self.start.is_some() && !self.color {
            let region = self.region();
            let pen = CreatePen(PS_SOLID, 2, 0x00ff8800);
            if !pen.is_null() {
                let old_pen = SelectObject(dc, pen);
                let old_brush = SelectObject(dc, GetStockObject(HOLLOW_BRUSH));
                Rectangle(dc, region.x - bounds.x, region.y - bounds.y,
                    region.x - bounds.x + region.width as i32, region.y - bounds.y + region.height as i32);
                SelectObject(dc, old_brush);
                SelectObject(dc, old_pen);
                DeleteObject(pen);
            }
        }
        let message = if self.color {
            let rgb = self.image.color(self.cursor.x, self.cursor.y).unwrap_or([0; 3]);
            format!("#{:02X}{:02X}{:02X}  ({}, {})   单击或 Enter 取色，Esc / 右键取消", rgb[0], rgb[1], rgb[2], self.cursor.x, self.cursor.y)
        } else { "拖动框选，松开确认；Enter 确认选区或整个桌面；Esc / 右键取消".into() };
        // Place instructions beside the cursor so they remain visible across monitor gaps.
        let x = (self.cursor.x - bounds.x + 16).clamp(0, (bounds.width as i32 - 600).max(0));
        let y = (self.cursor.y - bounds.y + 20).clamp(0, (bounds.height as i32 - 30).max(0));
        let text = wide(&message);
        SetBkColor(dc, 0x00202020);
        SetTextColor(dc, 0x00ffffff);
        TextOutW(dc, x, y, text.as_ptr(), text.len() as i32 - 1);
        EndPaint(hwnd, &paint);
    }
}

unsafe extern "system" fn procedure(hwnd: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if message == WM_NCCREATE {
        let create = &*(lparam as *const CREATESTRUCTW);
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, create.lpCreateParams as isize);
    }
    let pointer = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut Picker<'_>;
    if pointer.is_null() { return DefWindowProcW(hwnd, message, wparam, lparam); }
    let state = &mut *pointer;
    match message {
        WM_ERASEBKGND => return 1,
        WM_PAINT => { state.paint(hwnd); return 0; }
        WM_MOUSEMOVE => { state.update_cursor(); InvalidateRect(hwnd, null(), 0); }
        WM_LBUTTONDOWN => {
            state.update_cursor();
            if state.color { state.accept(); }
            else { state.start = Some(state.cursor); SetCapture(hwnd); }
        }
        WM_LBUTTONUP if state.start.is_some() && !state.color => {
            state.update_cursor();
            if state.region().width > 0 && state.region().height > 0 { state.accept(); }
            ReleaseCapture();
        }
        WM_KEYDOWN if wparam == 13 => state.accept(),
        WM_KEYDOWN if wparam == 27 => { state.done = true; state.restore_focus = true; }
        WM_RBUTTONDOWN | WM_CLOSE => { state.done = true; state.restore_focus = true; }
        WM_KILLFOCUS => { state.done = true; state.restore_focus = false; }
        WM_TIMER => {
            if !(state.permitted)() { state.failure = Some("插件窗口、页面或屏幕权限已变化".into()); state.done = true; }
            else if Instant::now() >= state.deadline { state.failure = Some("屏幕选择超过 60 秒，已取消".into()); state.done = true; }
        }
        WM_NCDESTROY => { SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0); }
        _ => return DefWindowProcW(hwnd, message, wparam, lparam),
    }
    0
}

pub(crate) fn pick(image: &DesktopImage, color: bool, permitted: &dyn Fn() -> bool) -> Result<Picked, String> {
    static REGISTERED: OnceLock<Result<(), String>> = OnceLock::new();
    let class_name = wide("WToolsPublicScreenPicker");
    unsafe {
        let module = GetModuleHandleW(null());
        REGISTERED.get_or_init(|| {
            let class = WNDCLASSW { lpfnWndProc: Some(procedure), hInstance: module,
                lpszClassName: class_name.as_ptr(), hCursor: LoadCursorW(null_mut(), IDC_CROSS), ..std::mem::zeroed() };
            if RegisterClassW(&class) == 0 { Err("无法注册屏幕选择窗口".into()) } else { Ok(()) }
        }).clone()?;
        let mut bgra = image.rgba.clone();
        for pixel in bgra.chunks_exact_mut(4) { pixel.swap(0, 2); }
        let mut state = Picker { image, bgra, color, start: None,
            cursor: POINT { x: image.bounds.x, y: image.bounds.y }, selection: None,
            done: false, restore_focus: false, failure: None, permitted, deadline: Instant::now() + Duration::from_secs(60) };
        state.update_cursor();
        let bounds = image.bounds;
        let hwnd = CreateWindowExW(WS_EX_TOPMOST | WS_EX_TOOLWINDOW, class_name.as_ptr(), class_name.as_ptr(),
            WS_POPUP, bounds.x, bounds.y, bounds.width as i32, bounds.height as i32,
            null_mut(), null_mut(), module, (&mut state as *mut Picker<'_>).cast());
        if hwnd.is_null() { return Err("无法创建屏幕选择窗口".into()); }
        ShowWindow(hwnd, SW_SHOW);
        SetForegroundWindow(hwnd);
        if GetForegroundWindow() != hwnd {
            DestroyWindow(hwnd);
            return Err("无法聚焦屏幕选择窗口".into());
        }
        if SetTimer(hwnd, 1, 100, None) == 0 {
            DestroyWindow(hwnd);
            return Err("无法启动屏幕选择超时保护".into());
        }
        let mut message: MSG = std::mem::zeroed();
        while !state.done {
            if GetMessageW(&mut message, null_mut(), 0, 0) <= 0 { break; }
            TranslateMessage(&message);
            DispatchMessageW(&message);
        }
        KillTimer(hwnd, 1);
        ReleaseCapture();
        DestroyWindow(hwnd);
        if let Some(error) = state.failure { return Err(error); }
        Ok(Picked { selection: state.selection, restore_focus: state.restore_focus })
    }
}
