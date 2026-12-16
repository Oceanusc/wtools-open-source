use crate::platform::shell;
use base64::{engine::general_purpose::STANDARD, Engine};
use serde::Serialize;
use std::{
    collections::HashMap,
    mem::size_of,
    path::Path,
    ptr::null_mut,
    sync::{Arc, LazyLock, Mutex, OnceLock},
};
use windows::Win32::UI::{
    Controls::IImageList,
    Shell::{SHGetImageList, SHIL_EXTRALARGE, SHIL_JUMBO},
};
use windows_sys::Win32::{
    Graphics::Gdi::*,
    Storage::FileSystem::GetDriveTypeW,
    System::Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED},
    UI::{
        Controls::{ImageList_GetIcon, ImageList_GetIconSize, HIMAGELIST, ILD_TRANSPARENT},
        Shell::{SHGetFileInfoW, SHFILEINFOW, SHGFI_PIDL, SHGFI_SYSICONINDEX},
        WindowsAndMessaging::{DestroyIcon, DrawIconEx, DI_NORMAL, HICON},
    },
};

#[derive(Clone, Serialize)]
pub struct IconSource {
    width: i32,
    url: String,
}

type SharedIcon = Arc<OnceLock<Option<Vec<IconSource>>>>;

#[derive(Default)]
struct CacheEntry {
    icon: SharedIcon,
    used: u64,
    bytes: Option<usize>,
    retry_at: Option<std::time::Instant>,
}

#[derive(Default)]
struct IconCache {
    entries: HashMap<String, CacheEntry>,
    clock: u64,
    bytes: usize,
}

impl IconCache {
    fn acquire(&mut self, path: &str) -> SharedIcon {
        self.clock += 1;
        if let Some(entry) = self.entries.get_mut(path) {
            if !entry.retry_at.is_some_and(|deadline| std::time::Instant::now() >= deadline) {
                entry.used = self.clock;
                return entry.icon.clone();
            }
            self.bytes -= entry.bytes.unwrap_or(0);
        }
        let entry = CacheEntry { used: self.clock, ..Default::default() };
        let icon = entry.icon.clone();
        self.entries.insert(path.to_owned(), entry);
        icon
    }

    fn finish(&mut self, path: &str, icon: &SharedIcon, bytes: usize) {
        let Some(entry) = self.entries.get_mut(path) else { return };
        // A sleep or eviction may have replaced this request.
        if !Arc::ptr_eq(&entry.icon, icon) || entry.bytes.is_some() { return; }
        entry.bytes = Some(bytes);
        if matches!(icon.get(), Some(None)) {
            entry.retry_at = Some(std::time::Instant::now() + std::time::Duration::from_secs(30));
        }
        self.bytes += bytes;
        while self.entries.len() > 512 || self.bytes > 16 * 1024 * 1024 {
            let oldest = self.entries.iter()
                .filter(|(_, item)| item.bytes.is_some())
                .min_by_key(|(_, item)| item.used)
                .map(|(key, _)| key.clone());
            let Some(key) = oldest else { break };
            self.bytes -= self.entries.remove(&key).unwrap().bytes.unwrap();
        }
    }
}

static CACHE: LazyLock<Mutex<IconCache>> = LazyLock::new(Default::default);

#[test]
fn failed_icons_can_be_retried_after_the_deadline() {
    let mut cache = IconCache::default();
    let first = cache.acquire("missing");
    first.set(None).ok().unwrap();
    cache.finish("missing", &first, 7);
    assert!(Arc::ptr_eq(&first, &cache.acquire("missing")));
    cache.entries.get_mut("missing").unwrap().retry_at = Some(std::time::Instant::now());
    let next = cache.acquire("missing");
    assert!(!Arc::ptr_eq(&first, &next));
    assert_eq!(cache.bytes, 0);
}

#[test]
fn icon_cache_shares_requests_and_evicts_cold_entries() {
    let mut cache = IconCache::default();
    let a = cache.acquire("a");
    assert!(Arc::ptr_eq(&a, &cache.acquire("a")));
    cache.finish("a", &a, 1);
    cache.finish("a", &a, 1);
    for i in 0..511 {
        let key = i.to_string();
        let icon = cache.acquire(&key);
        cache.finish(&key, &icon, 1);
    }
    cache.acquire("a");
    let b = cache.acquire("b");
    cache.finish("b", &b, 1);
    assert_eq!(cache.bytes, 512);
    assert!(!cache.entries.contains_key("0"));
    assert!(cache.entries.contains_key("a"));
    let large = cache.acquire("large");
    cache.finish("large", &large, 16 * 1024 * 1024);
    assert_eq!(cache.entries.len(), 1);
    cache.acquire("a");
    cache.finish("a", &a, 42);
    assert_eq!(cache.bytes, 16 * 1024 * 1024);
}

pub(crate) fn invalidate(path: &str) {
    let mut cache = CACHE.lock().unwrap();
    if let Some(entry) = cache.entries.remove(path) {
        cache.bytes -= entry.bytes.unwrap_or(0);
    }
}

pub(crate) fn release_cache() {
    let cached = std::mem::take(&mut *CACHE.lock().unwrap());
    drop(cached);
}

pub fn file_icon(path: &str) -> Option<String> {
    let sources = sources(path)?;
    sources.iter().find(|source| source.width >= 48)
        .or_else(|| sources.last()).map(|source| source.url.clone())
}

pub fn sources(path: &str) -> Option<Vec<IconSource>> {
    let slot = CACHE.lock().unwrap().acquire(path);
    if let Some(icon) = slot.get() { return icon.clone(); }
    let icon = slot.get_or_init(|| extract_icon(path));
    let bytes = path.len() + icon.iter().flatten().map(|s| s.url.len()).sum::<usize>();
    CACHE.lock().unwrap().finish(path, &slot, bytes);
    icon.clone()
}

fn extract_icon(path: &str) -> Option<Vec<IconSource>> {
    if path.starts_with("shell:") {
        shell::with_id_list(path, |id| unsafe {
            shell_icon(id.cast(), SHGFI_PIDL)
        })
        .ok()
        .flatten()
    } else {
        local_file_icon(path)
    }
}

fn local_file_icon(path: &str) -> Option<Vec<IconSource>> {
    use std::path::{Component, Prefix};
    let p = Path::new(path);
    let Some(Component::Prefix(prefix)) = p.components().next() else {
        return None;
    };
    let Prefix::Disk(letter) = prefix.kind() else {
        return None;
    };
    if !p.is_absolute()
        || path.contains('\0')
        || p.extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("url"))
    {
        return None;
    }
    let drive = [u16::from(letter), b':' as u16, b'\\' as u16, 0];
    // Files on a mapped share should not delay the launcher's icon lookup.
    if unsafe { GetDriveTypeW(drive.as_ptr()) } != 3 {
        return None;
    }

    let name: Vec<u16> = path.encode_utf16().chain([0]).collect();
    unsafe {
        let apartment = CoInitializeEx(null_mut(), COINIT_APARTMENTTHREADED as u32);
        let icon = shell_icon(name.as_ptr(), 0);
        if apartment >= 0 {
            CoUninitialize();
        }
        icon
    }
}

unsafe fn shell_icon(source: *const u16, flags: u32) -> Option<Vec<IconSource>> {
    let mut info: SHFILEINFOW = std::mem::zeroed();
    let result = SHGetFileInfoW(
        source,
        0,
        &mut info,
        size_of::<SHFILEINFOW>() as u32,
        flags | SHGFI_SYSICONINDEX,
    ) as HIMAGELIST;
    if result == 0 {
        return None;
    }

    // Keep each native size so the launcher can pick one for its current monitor.
    let mut sources = Vec::with_capacity(3);
    let (mut width, mut height) = (0, 0);
    if ImageList_GetIconSize(result, &mut width, &mut height) != 0 {
        let icon = ImageList_GetIcon(result, info.iIcon, ILD_TRANSPARENT);
        if let Some(url) = encode_icon(icon, width, height, false) {
            sources.push(IconSource { width, url });
        }
    }
    for size in [SHIL_EXTRALARGE, SHIL_JUMBO] {
        let Ok(list) = SHGetImageList::<IImageList>(size as i32) else {
            continue;
        };
        let (mut width, mut height) = (0, 0);
        if list.GetIconSize(&mut width, &mut height).is_err()
            || sources.iter().any(|source| source.width == width)
        {
            continue;
        }
        if let Ok(icon) = list.GetIcon(info.iIcon, ILD_TRANSPARENT) {
            if let Some(url) = encode_icon(icon.0, width, height, size == SHIL_JUMBO) {
                sources.push(IconSource { width, url });
            }
        }
    }
    sources.sort_unstable_by_key(|source| source.width);
    (!sources.is_empty()).then_some(sources)
}

unsafe fn encode_icon(icon: HICON, width: i32, height: i32, jumbo: bool) -> Option<String> {
    if icon.is_null() {
        return None;
    }
    let pixels = render(icon, width, height);
    DestroyIcon(icon);
    let rgba = pixels?;
    if jumbo && !has_jumbo_artwork(&rgba, width as usize, height as usize) {
        return None;
    }
    let mut png = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut png, width as u32, height as u32);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().ok()?;
        writer.write_image_data(&rgba).ok()?;
        writer.finish().ok()?;
    }
    Some(format!("data:image/png;base64,{}", STANDARD.encode(png)))
}

fn has_jumbo_artwork(rgba: &[u8], width: usize, height: usize) -> bool {
    // Some icons have only a small image in a transparent 256px tile.
    let (mut left, mut top, mut right, mut bottom) = (width, height, 0, 0);
    for (index, pixel) in rgba.chunks_exact(4).enumerate() {
        if pixel[3] > 32 {
            let (x, y) = (index % width, index / width);
            left = left.min(x);
            top = top.min(y);
            right = right.max(x + 1);
            bottom = bottom.max(y + 1);
        }
    }
    right.saturating_sub(left) >= width / 2 || bottom.saturating_sub(top) >= height / 2
}

unsafe fn render(icon: HICON, width: i32, height: i32) -> Option<Vec<u8>> {
    if !(1..=256).contains(&width) || !(1..=256).contains(&height) {
        return None;
    }
    let dc = CreateCompatibleDC(null_mut());
    if dc.is_null() {
        return None;
    }
    let mut format: BITMAPINFO = std::mem::zeroed();
    let header = &mut format.bmiHeader;
    header.biSize = size_of::<BITMAPINFOHEADER>() as u32;
    header.biWidth = width;
    header.biHeight = -height;
    header.biPlanes = 1;
    header.biBitCount = 32;
    header.biCompression = BI_RGB;
    let mut pixels = null_mut();
    let bitmap = CreateDIBSection(dc, &format, DIB_RGB_COLORS, &mut pixels, null_mut(), 0);
    if bitmap.is_null() || pixels.is_null() {
        if !bitmap.is_null() {
            DeleteObject(bitmap);
        }
        DeleteDC(dc);
        return None;
    }

    let old = SelectObject(dc, bitmap);
    if old.is_null() {
        DeleteObject(bitmap);
        DeleteDC(dc);
        return None;
    }
    let image = (|| {
        let raw = pixels.cast::<u8>();
        let len = width as usize * height as usize * 4;
        // Compositing on black and white recovers transparency for legacy mask icons too.
        let draw = |background: u8| {
            std::ptr::write_bytes(raw, background, len);
            if DrawIconEx(
                dc,
                0,
                0,
                icon,
                width,
                height,
                0,
                null_mut(),
                DI_NORMAL,
            ) == 0
            {
                return None;
            }
            GdiFlush();
            Some(std::slice::from_raw_parts(raw, len).to_vec())
        };
        let black = draw(0)?;
        let white = draw(255)?;
        let mut rgba = Vec::with_capacity(len);
        for (black, white) in black.chunks_exact(4).zip(white.chunks_exact(4)) {
            let background = (0..3)
                .map(|c| white[c].saturating_sub(black[c]))
                .max()
                .unwrap();
            let alpha = 255 - u16::from(background);
            for c in [2, 1, 0] {
                rgba.push(
                    (u16::from(black[c]) * 255)
                        .checked_div(alpha)
                        .unwrap_or(0)
                        .min(255) as u8,
                );
            }
            rgba.push(alpha as u8);
        }
        Some(rgba)
    })();
    SelectObject(dc, old);
    DeleteObject(bitmap);
    DeleteDC(dc);
    image
}
