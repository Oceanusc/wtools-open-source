use crate::plugins::api_error::ApiError;
use super::{permissions, runtime};
use base64::{engine::general_purpose::STANDARD, Engine};
use serde_json::{json, Value};
use std::{borrow::Cow, io::Cursor};
use tauri::AppHandle;

pub(super) const ROUTE: &str = "/_wtools/image-clipboard";
const PNG_LIMIT: usize = 24 * 1024 * 1024;
const PIXEL_LIMIT: u64 = 40_000_000;

pub(super) fn decode(data: &str) -> Result<arboard::ImageData<'static>, ApiError> {
    let data = data.strip_prefix("data:image/png;base64,").ok_or("请提供 PNG Data URL")?;
    if data.len() > PNG_LIMIT.div_ceil(3) * 4 { return Err(ApiError::limit("PNG 图片超过 24 MiB")); }
    let data = STANDARD.decode(data).map_err(|_| "无效的图片编码")?;
    if data.len() > PNG_LIMIT { return Err(ApiError::limit("PNG 图片超过 24 MiB")); }
    let mut decoder = png::Decoder::new(Cursor::new(data));
    decoder.set_limits(png::Limits { bytes: PIXEL_LIMIT as usize * 4 + 1024 * 1024 });
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = decoder.read_info().map_err(|_| "无效的 PNG 图片")?;
    let info = reader.info();
    if info.width == 0 || info.height == 0 || u64::from(info.width) * u64::from(info.height) > PIXEL_LIMIT {
        return Err(ApiError::limit("图片尺寸无效或超过 4000 万像素"));
    }
    let mut buffer = vec![0; reader.output_buffer_size()];
    let frame = reader.next_frame(&mut buffer).map_err(|_| "无法解码 PNG 图片")?;
    let input = &buffer[..frame.buffer_size()];
    let rgba = match frame.color_type {
        png::ColorType::Rgba => input.to_vec(),
        png::ColorType::Rgb => input.chunks_exact(3).flat_map(|p| [p[0], p[1], p[2], 255]).collect(),
        png::ColorType::Grayscale => input.iter().flat_map(|&p| [p, p, p, 255]).collect(),
        png::ColorType::GrayscaleAlpha => input.chunks_exact(2).flat_map(|p| [p[0], p[0], p[0], p[1]]).collect(),
        _ => return Err("不支持的 PNG 格式".into()),
    };
    Ok(arboard::ImageData { width: frame.width as usize, height: frame.height as usize, bytes: Cow::Owned(rgba) })
}

pub(super) fn perform(app: &AppHandle, label: &str, body: &[u8]) -> Result<Value, ApiError> {
    if !runtime::interactive(app, label) || !permissions::allows(app, label, "clipboard") {
        return Err("请激活已获得剪贴板权限的插件窗口".into());
    }
    if body.len() > PNG_LIMIT.div_ceil(3) * 4 + 1024 { return Err("图片请求过大".into()); }
    let request: Value = serde_json::from_slice(body).map_err(|_| "无效的图片剪贴板请求")?;
    let mut clipboard = arboard::Clipboard::new().map_err(ApiError::operation)?;
    match request["op"].as_str() {
        Some("write") => {
            let image = decode(request["data"].as_str().ok_or("缺少图片数据")?)?;
            clipboard.set_image(image).map_err(ApiError::operation)?;
            Ok(json!(true))
        }
        Some("read") => {
            let image = match clipboard.get_image() {
                Ok(image) => image,
                Err(arboard::Error::ContentNotAvailable) => return Ok(Value::Null),
                Err(e) => return Err(ApiError::operation(e)),
            };
            if image.width == 0 || image.height == 0 || image.width as u64 * image.height as u64 > PIXEL_LIMIT {
                return Err(ApiError::limit("剪贴板图片超过 4000 万像素"));
            }
            let png = crate::clipboard::commands::encode_rgba_png(image.width as u32, image.height as u32, &image.bytes).map_err(ApiError::operation)?;
            if png.len() > PNG_LIMIT { return Err(ApiError::limit("PNG 图片超过 24 MiB")); }
            Ok(json!(format!("data:image/png;base64,{}", STANDARD.encode(png))))
        }
        _ => Err("不支持的图片剪贴板操作".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn invalid_images_are_rejected_before_clipboard_access() {
        assert!(decode("data:image/jpeg;base64,AA==").is_err());
        assert!(decode("data:image/png;base64,invalid!").is_err());
        assert!(decode("data:image/png;base64,AA==").is_err());
    }

    #[test]
    fn rgba_png_decodes_without_changing_pixels() {
        let pixels = [12, 34, 56, 255];
        let png = crate::clipboard::commands::encode_rgba_png(1, 1, &pixels).unwrap();
        let image = decode(&format!("data:image/png;base64,{}", STANDARD.encode(png))).unwrap();
        assert_eq!((image.width, image.height), (1, 1));
        assert_eq!(image.bytes.as_ref(), pixels);
    }
}
