use std::{mem::size_of, ptr::null_mut};
use windows_sys::Win32::{
    Graphics::Gdi::{
        BitBlt, CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, GdiFlush,
        GetDC, ReleaseDC, SelectObject, BITMAPINFO, BITMAPINFOHEADER, BI_RGB,
        CAPTUREBLT, DIB_RGB_COLORS, SRCCOPY,
    },
    UI::WindowsAndMessaging::{
        GetSystemMetrics, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN,
        SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN,
    },
};

#[derive(Clone, Copy, serde::Serialize, serde::Deserialize)]
pub(crate) struct Bounds {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

pub(crate) fn capture() -> Result<(Bounds, Vec<u8>), String> {
    let image = capture_pixels()?;
    let png = crate::clipboard::commands::encode_rgba_png(image.bounds.width, image.bounds.height, &image.rgba)
        .map_err(|error| error.to_string())?;
    Ok((image.bounds, png))
}

pub(crate) struct DesktopImage {
    pub bounds: Bounds,
    pub rgba: Vec<u8>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn desktop_pixels_support_negative_origins_and_reject_outside_regions() {
        let image = DesktopImage { bounds: Bounds { x:-2, y:-1, width:2, height:1 },
            rgba:vec![10, 20, 30, 255, 40, 50, 60, 255] };
        assert_eq!(image.color(-2, -1), Some([10, 20, 30]));
        assert_eq!(image.color(-1, -1), Some([40, 50, 60]));
        assert_eq!(image.color(0, -1), None);
        assert!(image.crop(Bounds { x:-3, y:-1, width:1, height:1 }).is_err());
        assert!(image.crop(Bounds { x:-1, y:-1, width:2, height:1 }).is_err());
        let png = image.crop(Bounds { x:-1, y:-1, width:1, height:1 }).unwrap();
        let mut reader = png::Decoder::new(std::io::Cursor::new(png)).read_info().unwrap();
        let mut pixels = vec![0; reader.output_buffer_size()];
        let frame = reader.next_frame(&mut pixels).unwrap();
        assert_eq!((frame.width, frame.height), (1, 1));
        assert_eq!(&pixels[..frame.buffer_size()], &[40, 50, 60, 255]);
    }
}

impl DesktopImage {
    pub fn crop(&self, bounds: Bounds) -> Result<Vec<u8>, String> {
        let x = i64::from(bounds.x) - i64::from(self.bounds.x);
        let y = i64::from(bounds.y) - i64::from(self.bounds.y);
        if x < 0 || y < 0 || bounds.width == 0 || bounds.height == 0
            || x + i64::from(bounds.width) > i64::from(self.bounds.width)
            || y + i64::from(bounds.height) > i64::from(self.bounds.height) {
            return Err("截图区域超出桌面范围".into());
        }
        let stride = self.bounds.width as usize * 4;
        let width = bounds.width as usize * 4;
        let mut pixels = Vec::with_capacity(width * bounds.height as usize);
        for row in y as usize..y as usize + bounds.height as usize {
            let offset = row * stride + x as usize * 4;
            pixels.extend_from_slice(&self.rgba[offset..offset + width]);
        }
        crate::clipboard::commands::encode_rgba_png(bounds.width, bounds.height, &pixels).map_err(|error| error.to_string())
    }

    pub fn color(&self, x: i32, y: i32) -> Option<[u8; 3]> {
        let x = i64::from(x) - i64::from(self.bounds.x);
        let y = i64::from(y) - i64::from(self.bounds.y);
        if x < 0 || y < 0 || x >= i64::from(self.bounds.width) || y >= i64::from(self.bounds.height) { return None; }
        let offset = (y as usize * self.bounds.width as usize + x as usize) * 4;
        Some([self.rgba[offset], self.rgba[offset + 1], self.rgba[offset + 2]])
    }
}

pub(crate) fn capture_pixels() -> Result<DesktopImage, String> {
    // Tauri's per-monitor DPI awareness keeps GDI and window coordinates physical.
    unsafe {
        let bounds = Bounds {
            x: GetSystemMetrics(SM_XVIRTUALSCREEN),
            y: GetSystemMetrics(SM_YVIRTUALSCREEN),
            width: GetSystemMetrics(SM_CXVIRTUALSCREEN).max(0) as u32,
            height: GetSystemMetrics(SM_CYVIRTUALSCREEN).max(0) as u32,
        };
        if bounds.width == 0 || bounds.height == 0
            || u64::from(bounds.width) * u64::from(bounds.height) > 40_000_000
        {
            return Err("桌面尺寸无效或超过 4000 万像素，请减少显示器范围后重试".into());
        }
        let screen = GetDC(null_mut());
        if screen.is_null() { return Err("无法访问桌面图像".into()); }
        let dc = CreateCompatibleDC(screen);
        if dc.is_null() {
            ReleaseDC(null_mut(), screen);
            return Err("无法创建截图绘图上下文".into());
        }
        let mut info: BITMAPINFO = std::mem::zeroed();
        info.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
        info.bmiHeader.biWidth = bounds.width as i32;
        info.bmiHeader.biHeight = -(bounds.height as i32);
        info.bmiHeader.biPlanes = 1;
        info.bmiHeader.biBitCount = 32;
        info.bmiHeader.biCompression = BI_RGB;
        let mut pixels = null_mut();
        let bitmap = CreateDIBSection(screen, &info, DIB_RGB_COLORS, &mut pixels, null_mut(), 0);
        if bitmap.is_null() || pixels.is_null() {
            if !bitmap.is_null() { DeleteObject(bitmap); }
            DeleteDC(dc);
            ReleaseDC(null_mut(), screen);
            return Err("无法创建截图位图".into());
        }
        let previous = SelectObject(dc, bitmap);
        let result = if previous.is_null() || previous as isize == -1 {
            Err("无法选择截图位图".into())
        } else if BitBlt(dc, 0, 0, bounds.width as i32, bounds.height as i32,
            screen, bounds.x, bounds.y, SRCCOPY | CAPTUREBLT) == 0
        {
            Err("无法抓取桌面，请确认当前不是锁屏或安全桌面".into())
        } else {
            GdiFlush();
            let length = bounds.width as usize * bounds.height as usize * 4;
            let mut rgba = std::slice::from_raw_parts(pixels.cast::<u8>(), length).to_vec();
            for pixel in rgba.chunks_exact_mut(4) {
                pixel.swap(0, 2);
                pixel[3] = 255;
            }
            Ok(DesktopImage { bounds, rgba })
        };
        if !previous.is_null() && previous as isize != -1 { SelectObject(dc, previous); }
        DeleteObject(bitmap);
        DeleteDC(dc);
        ReleaseDC(null_mut(), screen);
        result
    }
}
