use super::{permissions, runtime::screenshot as windows};
use base64::{engine::general_purpose::STANDARD, Engine};
use serde::Deserialize;
use serde_json::{json, Value};
use std::{borrow::Cow, io::Cursor, time::Duration};
use tauri::{http::{header, Response, StatusCode}, AppHandle, Manager};
use tauri_plugin_dialog::DialogExt;

const CONTROL: &str = "/_wtools/screenshot";
const CLIPBOARD: &str = "/_wtools/screenshot-clipboard";
const SAVE: &str = "/_wtools/screenshot-save";
const PNG_LIMIT: usize = 24 * 1024 * 1024;
const PIXEL_LIMIT: u64 = 40_000_000;

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct Request {
    op: String,
    #[serde(default)]
    data: String,
    #[serde(default)]
    delay: u64,
    #[serde(default)]
    scale: f64,
}

pub(crate) fn is_route(path: &str) -> bool { matches!(path, CONTROL | CLIPBOARD | SAVE) }

fn image(data: &str) -> Result<(Vec<u8>, arboard::ImageData<'static>), String> {
    let encoded = data.strip_prefix("data:image/png;base64,").ok_or("请提供 PNG 图片")?;
    if encoded.len() > PNG_LIMIT.div_ceil(3) * 4 { return Err("PNG 图片不能超过 24 MiB".into()); }
    let png = STANDARD.decode(encoded).map_err(|_| "图片编码无效")?;
    if png.len() > PNG_LIMIT { return Err("PNG 图片不能超过 24 MiB".into()); }
    let mut decoder = png::Decoder::new(Cursor::new(&png));
    decoder.set_limits(png::Limits { bytes: PIXEL_LIMIT as usize * 4 + 1024 * 1024 });
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = decoder.read_info().map_err(|_| "PNG 图片无效")?;
    let info = reader.info();
    if info.width == 0 || info.height == 0 || u64::from(info.width) * u64::from(info.height) > PIXEL_LIMIT {
        return Err("图片尺寸无效或超过 4000 万像素".into());
    }
    let mut buffer = vec![0; reader.output_buffer_size()];
    let frame = reader.next_frame(&mut buffer).map_err(|_| "无法解码 PNG")?;
    let input = &buffer[..frame.buffer_size()];
    let rgba = match frame.color_type {
        png::ColorType::Rgba => input.to_vec(),
        png::ColorType::Rgb => input.chunks_exact(3).flat_map(|p| [p[0], p[1], p[2], 255]).collect(),
        png::ColorType::Grayscale => input.iter().flat_map(|&p| [p, p, p, 255]).collect(),
        png::ColorType::GrayscaleAlpha => input.chunks_exact(2).flat_map(|p| [p[0], p[0], p[0], p[1]]).collect(),
        _ => return Err("不支持的 PNG 格式".into()),
    };
    let result = arboard::ImageData { width: frame.width as usize, height: frame.height as usize, bytes: Cow::Owned(rgba) };
    drop(reader);
    Ok((png, result))
}

fn focused(app: &AppHandle, label: &str) -> Result<tauri::WebviewWindow, String> {
    let window = app.get_webview_window(label).ok_or("截图窗口已关闭")?;
    if !window.is_visible().unwrap_or(false) || !window.is_focused().unwrap_or(false) {
        return Err("请先激活截图工具窗口再操作".into());
    }
    Ok(window)
}

fn perform(app: &AppHandle, label: &str, route: &str, request: Request, pin: bool) -> Result<Value, String> {
    if route == CONTROL {
        match request.op.as_str() {
            "status" => return Ok(json!({"native": true, "pin": pin})),
            "restore" if !pin => { windows::restore(app, label)?; return Ok(json!({"ok": true})); }
            "closePin" if pin => {
                app.get_webview_window(label).ok_or("贴图已关闭")?.destroy().map_err(|error| error.to_string())?;
                return Ok(json!({"ok": true}));
            }
            _ => {}
        }
    }
    for capability in permissions::route_capabilities(route) {
        if !permissions::allows(app, label, capability) { return Err("插件未获得此操作所需权限".into()); }
    }
    if route == CONTROL {
        match request.op.as_str() {
            "capture" if !pin => {
                focused(app, label)?;
                if request.delay > 5000 { return Err("截图延时最多为 5 秒".into()); }
                windows::begin(app, label)?;
                std::thread::sleep(Duration::from_millis(request.delay.max(200)));
                let result = (|| {
                    if windows::access(app, label) != Some(false) || !permissions::allows(app, label, "shell") {
                        return Err("截图窗口已关闭或权限已撤销".into());
                    }
                    let (bounds, png) = crate::platform::screenshot::capture()?;
                    windows::set_bounds(label, bounds)?;
                    Ok(json!({"bounds": bounds, "data": format!("data:image/png;base64,{}", STANDARD.encode(png))}))
                })();
                if result.is_err() { let _ = windows::restore(app, label); }
                result
            }
            "overlay" if !pin => { windows::overlay(app, label)?; Ok(json!({"ok": true})) }
            "pin" if !pin => {
                focused(app, label)?;
                let (_, decoded) = image(&request.data)?;
                windows::open_pin(app, label, request.data, decoded.width as u32, decoded.height as u32)
            }
            "ready" if pin => {
                let window = app.get_webview_window(label).ok_or("贴图已关闭")?;
                window.show().map_err(|error| error.to_string())?;
                Ok(json!({"ok": true}))
            }
            "drag" if pin => {
                focused(app, label)?.start_dragging().map_err(|error| error.to_string())?;
                Ok(json!({"ok": true}))
            }
            "resizePin" if pin => {
                if !request.scale.is_finite() || !(0.1..=4.0).contains(&request.scale) {
                    return Err("缩放比例须为 10%–400%".into());
                }
                let window = focused(app, label)?;
                let size = window.inner_size().map_err(|error| error.to_string())?;
                window.set_size(tauri::PhysicalSize::new(
                    (size.width as f64 * request.scale).clamp(120.0, 4096.0) as u32,
                    (size.height as f64 * request.scale).clamp(80.0, 2160.0) as u32,
                )).map_err(|error| error.to_string())?;
                Ok(json!({"ok": true}))
            }
            _ => Err("不支持的截图操作".into()),
        }
    } else if !pin && route == CLIPBOARD {
        focused(app, label)?;
        let mut clipboard = arboard::Clipboard::new().map_err(|error| error.to_string())?;
        match request.op.as_str() {
            "read" => {
                let data = clipboard.get_image().map_err(|_| "剪贴板中没有图片，请先截图或复制图片")?;
                if data.width as u64 * data.height as u64 > PIXEL_LIMIT { return Err("剪贴板图片超过 4000 万像素".into()); }
                let png = crate::clipboard::commands::encode_rgba_png(data.width as u32, data.height as u32, &data.bytes)
                    .map_err(|error| error.to_string())?;
                Ok(json!({"data": format!("data:image/png;base64,{}", STANDARD.encode(png))}))
            }
            "write" => {
                let (_, decoded) = image(&request.data)?;
                clipboard.set_image(decoded).map_err(|error| error.to_string())?;
                Ok(json!({"copied": true}))
            }
            _ => Err("无效的剪贴板操作".into()),
        }
    } else if !pin && route == SAVE && request.op == "save" {
        let window = focused(app, label)?;
        let (png, _) = image(&request.data)?;
        let chosen = app.dialog().file().set_parent(&window).set_title("保存美化截图")
            .add_filter("PNG 图片", &["png"]).set_file_name("截图.png").blocking_save_file();
        let Some(chosen) = chosen else { return Ok(json!({"saved": false})); };
        if windows::access(app, label) != Some(false) || !permissions::allows(app, label, "filesystem") {
            return Err("截图工具已关闭或文件权限已撤销".into());
        }
        let mut path = chosen.into_path().map_err(|error| error.to_string())?;
        match path.extension() {
            None => { path.set_extension("png"); }
            Some(extension) if extension.eq_ignore_ascii_case("png") => {}
            _ => return Err("请使用 .png 扩展名保存截图".into()),
        }
        crate::platform::atomic_write(&path, &png).map_err(|error| format!("保存失败：{error}"))?;
        Ok(json!({"saved": true, "path": path.to_string_lossy()}))
    } else {
        Err("不支持的截图操作".into())
    }
}

pub(crate) fn serve(app: &AppHandle, label: &str, route: &str, body: &[u8]) -> Response<Vec<u8>> {
    let access = windows::access(app, label);
    let result = (|| {
        let pin = access.ok_or("截图原生能力仅供已授权的官方截图插件使用")?;
        if body.len() > PNG_LIMIT.div_ceil(3) * 4 + 1024 { return Err("图片请求过大".into()); }
        let request = serde_json::from_slice::<Request>(body).map_err(|_| "无效的截图请求")?;
        perform(app, label, route, request, pin)
    })();
    let (status, value) = match result {
        Ok(value) => (StatusCode::OK, value),
        Err(error) => (if access.is_none() { StatusCode::FORBIDDEN } else { StatusCode::BAD_REQUEST }, json!({"error": error})),
    };
    Response::builder().status(status).header(header::CONTENT_TYPE, "application/json; charset=utf-8")
        .header(header::CACHE_CONTROL, "no-store").body(value.to_string().into_bytes()).unwrap()
}
