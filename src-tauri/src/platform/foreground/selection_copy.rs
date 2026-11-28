use super::{send_control_key, ForegroundWindow};
use crate::{launcher::catalog::Payload, clipboard::history};
use std::{
    sync::atomic::{AtomicBool, AtomicU32, Ordering},
    thread,
    time::{Duration, Instant},
};
use windows::Win32::{
    System::{
        Com::{
            CoTaskMemFree, IDataObject, DATADIR_GET, DVASPECT_CONTENT, FORMATETC, TYMED_ENHMF,
            TYMED_GDI, TYMED_HGLOBAL, TYMED_MFPICT,
        },
        Ole::{
            OleFlushClipboard, OleGetClipboard, OleInitialize, OleSetClipboard, OleUninitialize,
            ReleaseStgMedium,
        },
    },
    UI::Shell::SHCreateDataObject,
};
use windows_sys::Win32::{
    Foundation::HWND,
    System::DataExchange::{CountClipboardFormats, GetClipboardOwner, GetClipboardSequenceNumber},
    UI::{
        Input::KeyboardAndMouse::{
            GetAsyncKeyState, VK_C, VK_CONTROL, VK_LWIN, VK_MENU, VK_RWIN, VK_SHIFT,
        },
        WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId},
    },
};

static CAPTURING: AtomicBool = AtomicBool::new(false);
static RESTORED: AtomicU32 = AtomicU32::new(0);

struct Capture;

impl Drop for Capture {
    fn drop(&mut self) {
        CAPTURING.store(false, Ordering::Release);
    }
}

struct Ole;

impl Drop for Ole {
    fn drop(&mut self) {
        unsafe { OleUninitialize() };
    }
}

pub fn selection_clipboard_busy() -> bool {
    CAPTURING.load(Ordering::Acquire)
}

pub fn restored_clipboard_sequence(sequence: u32) -> bool {
    sequence != 0 && RESTORED.load(Ordering::Acquire) == sequence
}

fn owns_clipboard(target: ForegroundWindow) -> bool {
    let owner = unsafe { GetClipboardOwner() };
    if owner.is_null() {
        return false;
    }
    let mut process = 0;
    unsafe { GetWindowThreadProcessId(owner, &mut process) };
    process == target.process
}

fn clipboard_snapshot() -> Option<Option<IDataObject>> {
    let source = unsafe { OleGetClipboard() }.ok()?;
    let formats = unsafe { source.EnumFormatEtc(DATADIR_GET.0 as u32) }.ok()?;
    let mut format = FORMATETC::default();
    let mut fetched = 0;
    unsafe { formats.Next(std::slice::from_mut(&mut format), Some(&mut fetched)) }
        .ok()
        .ok()?;
    if fetched == 0 {
        return (unsafe { CountClipboardFormats() } == 0).then_some(None);
    }

    // Materialize the formats before Ctrl+C replaces data owned by the source application.
    let snapshot: IDataObject =
        match unsafe { SHCreateDataObject(None, None, None::<&IDataObject>) } {
            Ok(snapshot) => snapshot,
            Err(_) => {
                unsafe { CoTaskMemFree(Some(format.ptd.cast())) };
                return None;
            }
        };
    let media = (TYMED_HGLOBAL.0 | TYMED_GDI.0 | TYMED_MFPICT.0 | TYMED_ENHMF.0) as u32;
    loop {
        let specialized =
            !format.ptd.is_null() || format.dwAspect != DVASPECT_CONTENT.0 || format.lindex != -1;
        if specialized || format.tymed & media == 0 {
            unsafe { CoTaskMemFree(Some(format.ptd.cast())) };
            return None;
        }
        format.tymed &= media;
        let mut medium = unsafe { source.GetData(&format) }.ok()?;
        format.tymed = medium.tymed;
        let transfer = medium.pUnkForRelease.is_none();
        let saved = unsafe { snapshot.SetData(&format, &medium, transfer) };
        if !transfer || saved.is_err() {
            unsafe { ReleaseStgMedium(&mut medium) };
        }
        saved.ok()?;

        format = FORMATETC::default();
        fetched = 0;
        unsafe { formats.Next(std::slice::from_mut(&mut format), Some(&mut fetched)) }
            .ok()
            .ok()?;
        if fetched == 0 {
            return Some(Some(snapshot));
        }
    }
}

pub fn capture_text(target: ForegroundWindow) -> Result<Option<Payload>, String> {
    if CAPTURING.swap(true, Ordering::AcqRel) {
        return Ok(None);
    }
    let _capture = Capture;
    let is_front =
        || target.is_available() && unsafe { GetForegroundWindow() } == target.handle as HWND;
    let release = Instant::now() + Duration::from_millis(900);
    loop {
        if !is_front() || Instant::now() >= release {
            return Ok(None);
        }
        if [VK_CONTROL, VK_SHIFT, VK_MENU, VK_LWIN, VK_RWIN, VK_C]
            .into_iter()
            .all(|key| unsafe { GetAsyncKeyState(i32::from(key)) } >= 0)
        {
            break;
        }
        thread::sleep(Duration::from_millis(15));
    }
    let original_sequence = unsafe { GetClipboardSequenceNumber() };
    if original_sequence == 0
        || history::excluded()
        || unsafe { OleInitialize(None) }.is_err()
    {
        return Ok(None);
    }
    let _ole = Ole;
    let Some(previous) = clipboard_snapshot() else {
        return Ok(None);
    };
    if !is_front()
        || unsafe { GetClipboardSequenceNumber() } != original_sequence
        || !send_control_key(VK_C)
    {
        return Ok(None);
    }

    let deadline = Instant::now() + Duration::from_millis(500);
    let mut observation = None;
    let sequence = loop {
        let sequence = unsafe { GetClipboardSequenceNumber() };
        let now = Instant::now();
        if sequence != original_sequence {
            if !owns_clipboard(target) {
                return Ok(None);
            }
            if observation.is_some_and(|(prior, seen)| {
                prior == sequence && now.duration_since(seen) >= Duration::from_millis(32)
            }) || now >= deadline
            {
                break sequence;
            }
            if observation.is_none_or(|(prior, _)| prior != sequence) {
                observation = Some((sequence, now));
            }
        } else if now >= deadline || !is_front() {
            return Ok(None);
        }
        thread::sleep(Duration::from_millis(12));
    };

    let text = (is_front() && !history::excluded())
        .then(|| {
            arboard::Clipboard::new()
                .and_then(|mut clipboard| clipboard.get_text())
                .ok()
        })
        .flatten()
        .filter(|text| !text.trim().is_empty() && text.len() <= 64 * 1024);
    if unsafe { GetClipboardSequenceNumber() } != sequence || !owns_clipboard(target) {
        return Ok(None);
    }
    unsafe { OleSetClipboard(previous.as_ref()) }
        .map_err(|error| format!("无法恢复原剪贴板：{error}"))?;
    if previous.is_some() {
        unsafe { OleFlushClipboard() }
            .map_err(|error| format!("无法保留恢复的剪贴板数据：{error}"))?;
    }
    RESTORED.store(unsafe { GetClipboardSequenceNumber() }, Ordering::Release);
    Ok(text.map(|text| Payload::Text(text.into())))
}
