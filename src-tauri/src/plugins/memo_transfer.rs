use crate::{launcher::catalog::Payload, platform};
use base64::{engine::general_purpose::STANDARD, Engine};
use serde::Deserialize;
use serde_json::json;
use std::{borrow::Cow, io::Cursor};
use tauri::{http::{header, Response, StatusCode}, AppHandle, Manager};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Request { op: String, r#type: String, value: String }

fn payload(request: &Request) -> Result<Payload, String> {
    match request.r#type.as_str() {
        "text" if !request.value.trim().is_empty() && request.value.len() <= 2 * 1024 * 1024 =>
            Ok(Payload::Text(request.value.clone().into())),
        "image" => {
            let encoded = request.value.strip_prefix("data:image/png;base64,").ok_or("只支持 PNG 图片")?;
            if encoded.len() > 11_184_812 { return Err("图片超过 8 MiB".into()); }
            let bytes = STANDARD.decode(encoded).map_err(|_| "图片编码无效")?;
            if bytes.len() > 8 * 1024 * 1024 { return Err("图片超过 8 MiB".into()); }
            let mut decoder = png::Decoder::new(Cursor::new(bytes));
            decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
            decoder.set_limits(png::Limits { bytes: 64 * 1024 * 1024 });
            let mut reader = decoder.read_info().map_err(|_| "PNG 图片无效")?;
            let info = reader.info();
            if u64::from(info.width) * u64::from(info.height) > 16_000_000 { return Err("图片最多 1600 万像素".into()); }
            let mut buffer = vec![0; reader.output_buffer_size()];
            let frame = reader.next_frame(&mut buffer).map_err(|_| "无法解码图片")?;
            let input = &buffer[..frame.buffer_size()];
            let pixels = match frame.color_type {
                png::ColorType::Rgba => input.to_vec(),
                png::ColorType::Rgb => input.chunks_exact(3).flat_map(|p| [p[0],p[1],p[2],255]).collect(),
                png::ColorType::Grayscale => input.iter().flat_map(|&p| [p,p,p,255]).collect(),
                png::ColorType::GrayscaleAlpha => input.chunks_exact(2).flat_map(|p| [p[0],p[0],p[0],p[1]]).collect(),
                _ => return Err("不支持的 PNG 格式".into()),
            };
            Ok(Payload::Image(std::sync::Arc::new(arboard::ImageData { width: frame.width as usize, height: frame.height as usize, bytes: Cow::Owned(pixels) })))
        }
        _ => Err("收藏内容为空、过长或类型无效".into()),
    }
}

pub(super) fn serve(app: &AppHandle, label: &str, access: Option<Option<platform::ForegroundWindow>>, body: &[u8]) -> Response<Vec<u8>> {
    let result = (|| -> Result<(), String> {
        if access.is_none() { return Err("备忘快贴访问受限".into()); }
        if body.len() > 12 * 1024 * 1024 { return Err("收藏内容太长".into()); }
        let request: Request = serde_json::from_slice(body).map_err(|_| "无效的粘贴请求")?;
        if !matches!(request.op.as_str(), "copy" | "paste") { return Err("无效的操作".into()); }
        let data = payload(&request)?;
        let window = app.get_webview_window(label).ok_or("插件窗口已关闭")?;
        if !window.is_focused().unwrap_or(false) { return Err("插件已失去焦点，请重新选择收藏".into()); }
        if request.op == "copy" { return data.write(); }
        let target: platform::ForegroundWindow = access.flatten().ok_or("没有可粘贴的原窗口，请使用复制")?;
        let source = window.hwnd().map_err(|e| e.to_string())?.0 as usize;
        target.paste_from(source, || data.write())?;
        let _ = window.hide();
        Ok(())
    })();
    let (status, body) = match result { Ok(()) => (StatusCode::OK, json!({"ok":true})), Err(error) => (if access.is_some() {StatusCode::BAD_REQUEST} else {StatusCode::FORBIDDEN}, json!({"error":error})) };
    Response::builder().status(status).header(header::CONTENT_TYPE,"application/json; charset=utf-8").header(header::CACHE_CONTROL,"no-store").body(body.to_string().into_bytes()).unwrap()
}
