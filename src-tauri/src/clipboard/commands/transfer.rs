use super::encode_rgba_png;
use crate::{launcher::catalog::Payload, clipboard::history::Record, platform};
use arboard::ImageData;
use std::{
    collections::HashSet,
    fs,
    mem::size_of,
    os::windows::ffi::OsStrExt,
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use windows::Win32::{
    Foundation::{GlobalFree, HWND},
    Graphics::Gdi::{BITMAPV5HEADER, BI_BITFIELDS, LCS_GM_IMAGES},
    System::{
        Com::{IDataObject, DVASPECT_CONTENT, FORMATETC, STGMEDIUM, STGMEDIUM_0, TYMED_HGLOBAL},
        Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE},
        Ole::{
            OleFlushClipboard, OleInitialize, OleSetClipboard, OleUninitialize, ReleaseStgMedium,
            CLIPBOARD_FORMAT, CF_DIBV5, CF_HDROP, CF_UNICODETEXT, DROPEFFECT_COPY, IDropSource,
        },
    },
    UI::Shell::{SHCreateDataObject, SHDoDragDrop, DROPFILES},
};
use windows_sys::Win32::{
    System::DataExchange::RegisterClipboardFormatW,
    UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON},
};

const MAX_IMAGE_BYTES: usize = 64 * 1024 * 1024;
const DRAG_IMAGE_LIFETIME: Duration = Duration::from_secs(60 * 60);

#[derive(Default)]
pub(super) struct Transfer {
    text: Vec<Arc<str>>,
    files: Vec<PathBuf>,
    images: Vec<Arc<ImageData<'static>>>,
}

impl Transfer {
    pub(super) fn from_records(records: Vec<Record>) -> Result<Self, String> {
        let mut transfer = Self::default();
        let mut seen = HashSet::new();
        for record in records {
            match record.payload.load()? {
                Payload::Text(text) => transfer.text.push(text),
                Payload::Files(paths) => transfer.files.extend(
                    paths.iter().filter(|path| seen.insert((*path).clone())).cloned(),
                ),
                Payload::Image(image) => transfer.images.push(image),
            }
        }
        Ok(transfer)
    }

    pub(super) fn write(&self) -> Result<(), String> {
        let image = self.merged_image()?;
        let text = || self.text.iter().map(AsRef::as_ref).collect::<Vec<_>>().join("\r\n");
        match (self.text.is_empty(), self.files.is_empty(), image) {
            (false, true, None) => Payload::Text(text().into()).write(),
            (true, false, None) => Payload::Files(self.files.clone().into()).write(),
            (true, true, Some(image)) => Payload::Image(image).write(),
            (no_text, no_files, image) => {
                let _ole = OleSession::open()?;
                let data = new_data_object()?;
                if !no_text {
                    let bytes: Vec<_> = text().encode_utf16().chain([0])
                        .flat_map(u16::to_le_bytes).collect();
                    add_format(&data, CF_UNICODETEXT, &bytes)?;
                }
                if !no_files {
                    add_format(&data, CF_HDROP, &file_list(&self.files))?;
                }
                if let Some(image) = image {
                    add_format(&data, CF_DIBV5, &bitmap(&image))?;
                    add_format(&data, png_format()?, &png(&image)?)?;
                }
                unsafe { OleSetClipboard(&data).and_then(|()| OleFlushClipboard()) }
                    .map_err(|error| format!("无法写入剪贴板：{error}"))
            }
        }
    }

    fn merged_image(&self) -> Result<Option<Arc<ImageData<'static>>>, String> {
        let [first, ..] = self.images.as_slice() else { return Ok(None) };
        if self.images.len() == 1 {
            return Ok(Some(first.clone()));
        }
        let width = self.images.iter().map(|image| image.width).max().unwrap_or(0);
        let height: usize = self.images.iter().map(|image| image.height).sum();
        let bytes = width.checked_mul(height).and_then(|pixels| pixels.checked_mul(4))
            .filter(|bytes| *bytes <= MAX_IMAGE_BYTES)
            .ok_or("合并后的图片超过 64 MiB，请减少所选图片")?;
        let stride = width * 4;
        let mut pixels = vec![0; bytes];
        let mut start = 0;
        for image in &self.images {
            let source_stride = image.width * 4;
            for row in image.bytes.chunks_exact(source_stride) {
                pixels[start..start + source_stride].copy_from_slice(row);
                start += stride;
            }
        }
        Ok(Some(Arc::new(ImageData { width, height, bytes: pixels.into() })))
    }

    pub(super) fn prepare_drag(mut self) -> Result<DragData, String> {
        if let Some(path) = self.files.iter().find(|path| !path.exists()) {
            return Err(format!("找不到要拖出的项目：{}", path.display()));
        }
        let image = self.merged_image()?;
        let png = image.as_deref().map(png).transpose()?;
        let mut temporary = None;
        if let Some(bytes) = &png {
            let directory = drag_directory()?;
            fs::create_dir_all(&directory).map_err(|error| error.to_string())?;
            let stamp = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_nanos();
            let path = directory.join(format!("clipboard-{stamp}.png"));
            platform::atomic_write(&path, bytes).map_err(|error| format!("无法准备拖拽图片：{error}"))?;
            self.files.push(path.clone());
            temporary = Some(path);
        }
        if self.files.is_empty() {
            return Err("请选择要拖出的图片或文件".into());
        }
        Ok(DragData {
            files: file_list(&self.files),
            bitmap: image.as_deref().map(bitmap),
            png,
            temporary,
        })
    }
}

pub(super) struct DragData {
    files: Vec<u8>,
    bitmap: Option<Vec<u8>>,
    png: Option<Vec<u8>>,
    temporary: Option<PathBuf>,
}

impl DragData {
    pub(super) fn start(mut self, window: usize) -> Result<(), String> {
        if unsafe { GetAsyncKeyState(i32::from(VK_LBUTTON)) } >= 0 {
            return Ok(());
        }
        let _ole = OleSession::open()?;
        let data = new_data_object()?;
        add_format(&data, CF_HDROP, &self.files)?;
        if let Some(bitmap) = &self.bitmap {
            add_format(&data, CF_DIBV5, bitmap)?;
        }
        if let Some(png) = &self.png {
            add_format(&data, png_format()?, png)?;
        }
        let effect = unsafe {
            SHDoDragDrop(Some(HWND(window as _)), &data, None::<&IDropSource>, DROPEFFECT_COPY)
        }.map_err(|error| format!("无法拖出剪贴板内容：{error}"))?;
        if effect == DROPEFFECT_COPY {
            // Explorer and other targets may read the dropped file after the drag loop returns.
            self.temporary = None;
        }
        Ok(())
    }
}

impl Drop for DragData {
    fn drop(&mut self) {
        if let Some(path) = self.temporary.take() {
            let _ = fs::remove_file(path);
        }
    }
}

fn drag_directory() -> Result<PathBuf, String> {
    platform::config_dir().map(|dir| dir.join("clipboard-drag")).map_err(|error| error.to_string())
}

pub(crate) fn clean_drag_images() {
    let Ok(directory) = drag_directory() else { return };
    let Ok(entries) = fs::read_dir(directory) else { return };
    for entry in entries.flatten() {
        let path = entry.path();
        let is_drag_image = path.file_stem().and_then(|stem| stem.to_str())
            .and_then(|stem| stem.strip_prefix("clipboard-"))
            .is_some_and(|stamp| stamp.parse::<u128>().is_ok())
            && path.extension().is_some_and(|extension| extension == "png");
        if is_drag_image && entry.metadata().and_then(|meta| meta.modified())
            .ok().and_then(|time| time.elapsed().ok())
            .is_some_and(|age| age >= DRAG_IMAGE_LIFETIME)
        {
            let _ = fs::remove_file(path);
        }
    }
}

struct OleSession;

impl OleSession {
    fn open() -> Result<Self, String> {
        unsafe { OleInitialize(None) }.map(|()| Self)
            .map_err(|error| format!("无法初始化 Windows 数据传输：{error}"))
    }
}

impl Drop for OleSession {
    fn drop(&mut self) {
        unsafe { OleUninitialize() }
    }
}

fn new_data_object() -> Result<IDataObject, String> {
    unsafe { SHCreateDataObject(None, None, None::<&IDataObject>) }
        .map_err(|error| format!("无法创建 Windows 数据对象：{error}"))
}

fn add_format(data: &IDataObject, format: CLIPBOARD_FORMAT, bytes: &[u8]) -> Result<(), String> {
    let tymed = TYMED_HGLOBAL.0 as u32;
    let format = FORMATETC {
        cfFormat: format.0, dwAspect: DVASPECT_CONTENT.0, lindex: -1, tymed,
        ..Default::default()
    };
    unsafe {
        let memory = GlobalAlloc(GMEM_MOVEABLE, bytes.len())
            .map_err(|error| format!("无法分配传输数据：{error}"))?;
        let destination = GlobalLock(memory).cast::<u8>();
        if destination.is_null() {
            let error = windows::core::Error::from_thread();
            let _ = GlobalFree(Some(memory));
            return Err(format!("无法写入传输数据：{error}"));
        }
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), destination, bytes.len());
        let _ = GlobalUnlock(memory);
        let mut medium = STGMEDIUM { tymed, u: STGMEDIUM_0 { hGlobal: memory }, ..Default::default() };
        if let Err(error) = data.SetData(&format, &medium, true) {
            ReleaseStgMedium(&mut medium);
            return Err(format!("无法设置传输格式：{error}"));
        }
    }
    Ok(())
}

fn file_list(paths: &[PathBuf]) -> Vec<u8> {
    let header_size = size_of::<DROPFILES>();
    let mut bytes = vec![0; header_size];
    bytes[..4].copy_from_slice(&(header_size as u32).to_le_bytes());
    bytes[header_size - 4..].copy_from_slice(&1u32.to_le_bytes()); // fWide
    for path in paths.iter().map(PathBuf::as_path).map(Path::as_os_str) {
        bytes.extend(path.encode_wide().chain([0]).flat_map(u16::to_le_bytes));
    }
    bytes.extend([0, 0]);
    bytes
}

fn bitmap(image: &ImageData<'_>) -> Vec<u8> {
    let header = BITMAPV5HEADER {
        bV5Size: size_of::<BITMAPV5HEADER>() as u32,
        bV5Width: image.width as i32,
        bV5Height: -(image.height as i32),
        bV5Planes: 1,
        bV5BitCount: 32,
        bV5Compression: BI_BITFIELDS,
        bV5SizeImage: image.bytes.len() as u32,
        bV5RedMask: 0x00ff0000,
        bV5GreenMask: 0x0000ff00,
        bV5BlueMask: 0x000000ff,
        bV5AlphaMask: 0xff000000,
        bV5CSType: u32::from_be_bytes(*b"sRGB"),
        bV5Intent: LCS_GM_IMAGES as u32,
        ..Default::default()
    };
    let mut bytes = Vec::with_capacity(size_of::<BITMAPV5HEADER>() + image.bytes.len());
    // BITMAPV5HEADER consists entirely of initialized fields with no padding.
    bytes.extend_from_slice(unsafe {
        std::slice::from_raw_parts(std::ptr::from_ref(&header).cast(), size_of::<BITMAPV5HEADER>())
    });
    bytes.extend(image.bytes.chunks_exact(4).flat_map(|rgba| [rgba[2], rgba[1], rgba[0], rgba[3]]));
    bytes
}

fn png(image: &ImageData<'_>) -> Result<Vec<u8>, String> {
    encode_rgba_png(image.width as u32, image.height as u32, &image.bytes)
        .map_err(|error| format!("无法编码剪贴板图片：{error}"))
}

fn png_format() -> Result<CLIPBOARD_FORMAT, String> {
    let format = unsafe { RegisterClipboardFormatW(windows::core::w!("PNG").as_ptr()) };
    if format == 0 {
        return Err("无法注册 PNG 传输格式".into());
    }
    Ok(CLIPBOARD_FORMAT(format as u16))
}
