use super::{external_link_access, is_running, Running};
use crate::plugins::{
    archive::safe_path, attachments, external_links, file_access, hosts, main_push, memo_transfer,
    memos, network, processes, screenshot, todo, web_launcher, database, database_sync, files, image_clipboard, features, input, notifications, schedules, file_clipboard, screen, redirect, tools,
};
use percent_encoding::percent_decode_str;
use tauri::{
    http::{header, Method, Request, Response, StatusCode},
    Manager, UriSchemeContext, UriSchemeResponder, Wry,
};

const CSP: &str =
    "default-src 'none'; script-src 'self' 'unsafe-inline' 'wasm-unsafe-eval'; style-src 'self' 'unsafe-inline'; \
    img-src 'self' data: blob:; media-src 'self' data: blob:; font-src 'self' data:; \
    connect-src 'self'; worker-src 'self' blob:; object-src 'none'; frame-src 'none'; \
    frame-ancestors 'none'; form-action 'none'; base-uri 'self'";

pub(in crate::plugins) fn mime(path: &str) -> &'static str {
    match path
        .rsplit('.')
        .next()
        .unwrap_or("")
        .to_ascii_lowercase()
        .as_str()
    {
        "html" | "htm" => "text/html; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "js" | "mjs" => "text/javascript; charset=utf-8",
        "json" | "map" => "application/json",
        "wasm" => "application/wasm",
        "txt" | "md" => "text/plain; charset=utf-8",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "ico" => "image/x-icon",
        "woff" => "font/woff",
        "woff2" => "font/woff2",
        "ttf" => "font/ttf",
        "mp4" => "video/mp4",
        "mp3" => "audio/mpeg",
        "wav" => "audio/wav",
        _ => "application/octet-stream",
    }
}

fn native_operation(path: &str) -> Option<&str> {
    path.strip_prefix("/_wtools/")
}

pub fn dispatch(ctx: UriSchemeContext<'_, Wry>, request: Request<Vec<u8>>, responder: UriSchemeResponder) {
    if *request.method() == Method::POST && matches!(request.uri().path(), database::ROUTE | files::ROUTE | image_clipboard::ROUTE | super::windows::ROUTE | super::events::ROUTE | features::ROUTE | input::ROUTE | notifications::ROUTE | schedules::ROUTE | file_clipboard::ROUTE | screen::ROUTE | redirect::ROUTE | database_sync::ROUTE | tools::ROUTE) {
        let app = ctx.app_handle().clone();
        let label = ctx.webview_label().to_owned();
        tauri::async_runtime::spawn_blocking(move || {
            let route = request.uri().path();
            if route == database::ROUTE {
                responder.respond(database::serve(&app, &label, request.body()));
                return;
            }
            if !crate::plugins::permissions::route_capabilities(route).iter()
                .all(|capability| crate::plugins::permissions::allows(&app, &label, capability)) {
                responder.respond(crate::plugins::permissions::denied());
                return;
            }
            let result = match route {
                files::ROUTE => files::perform(&app, &label, request.body()),
                image_clipboard::ROUTE => image_clipboard::perform(&app, &label, request.body()),
                file_clipboard::ROUTE => file_clipboard::perform(&app, &label, request.body()),
                screen::ROUTE => screen::perform(&app, &label, request.body()),
                redirect::ROUTE => redirect::perform(&app, &label, request.body()),
                database_sync::ROUTE => database_sync::perform(&app, &label, request.body()),
                tools::ROUTE => tools::perform(&app, &label, request.body()),
                super::events::ROUTE => super::events::perform(&app, &label, request.body()),
                features::ROUTE => features::perform(&app, &label, request.body()),
                input::ROUTE => input::perform(&app, &label, request.body()),
                notifications::ROUTE => notifications::perform(&app, &label, request.body()),
                schedules::ROUTE => schedules::perform(&app, &label, request.body()),
                _ => super::windows::perform(&app, &label, request.body()),
            };
            responder.respond(crate::plugins::api_error::response(result));
        });
        return;
    }
    if *request.method() == Method::POST && matches!(request.uri().path(), network::stream::START | network::stream::READ | network::stream::CANCEL) {
        let app = ctx.app_handle().clone();
        let label = ctx.webview_label().to_owned();
        tauri::async_runtime::spawn_blocking(move || responder.respond(network::stream::perform(&app, &label, request)));
        return;
    }
    if *request.method() == Method::POST && screenshot::is_route(request.uri().path()) {
        let app = ctx.app_handle().clone();
        let label = ctx.webview_label().to_owned();
        tauri::async_runtime::spawn_blocking(move || {
            responder.respond(screenshot::serve(&app, &label, request.uri().path(), request.body()));
        });
        return;
    }
    if *request.method() == Method::POST {
        if !crate::plugins::permissions::route_capabilities(request.uri().path()).iter()
            .all(|capability| crate::plugins::permissions::allows(ctx.app_handle(), ctx.webview_label(), capability)) {
            responder.respond(crate::plugins::permissions::denied());
            return;
        }
        if request.uri().path() == "/_wtools/clipboard" {
            let app = ctx.app_handle().clone();
            let label = ctx.webview_label().to_owned();
            tauri::async_runtime::spawn_blocking(move || {
                responder.respond(crate::plugins::permissions::clipboard(
                    crate::plugins::permissions::allows(&app, &label, "clipboard"), request.body()));
            });
            return;
        }
    }
    if *request.method() == Method::POST
        && matches!(request.uri().path(), file_access::ICON_ROUTE | file_access::REVEAL_ROUTE)
    {
        let access = if request.uri().path() == file_access::REVEAL_ROUTE {
            external_link_access(ctx.app_handle(), ctx.webview_label())
        } else {
            is_running(ctx.app_handle(), ctx.webview_label())
        };
        tauri::async_runtime::spawn_blocking(move || {
            responder.respond(file_access::serve(request.uri().path(), access, request.body()));
        });
        return;
    }
    if *request.method() == Method::POST
        && matches!(request.uri().path(), network::REQUEST_ROUTE | network::CANCEL_ROUTE)
    {
        let access = is_running(ctx.app_handle(), ctx.webview_label());
        network::dispatch(ctx.app_handle().clone(), ctx.webview_label().to_owned(), access, request, responder);
        return;
    }
    if *request.method() == Method::POST && request.uri().path() == external_links::ROUTE {
        let access = external_link_access(ctx.app_handle(), ctx.webview_label());
        tauri::async_runtime::spawn_blocking(move || {
            responder.respond(external_links::serve(access, request.body()));
        });
        return;
    }
    let operation = if *request.method() == Method::POST {
        native_operation(request.uri().path())
    } else {
        None
    };
    if operation == Some(web_launcher::OPERATION) {
        let access = ctx.app_handle().state::<Running>().0.lock().unwrap()
            .get(ctx.webview_label())
            .is_some_and(|plugin| plugin.web_launcher_access && !plugin.closing && !plugin.background);
        tauri::async_runtime::spawn_blocking(move || {
            responder.respond(web_launcher::serve(access, request.body()));
        });
        return;
    }
    if operation == Some(todo::OPERATION) {
        let app = ctx.app_handle().clone();
        let label = ctx.webview_label().to_owned();
        let access = app.state::<Running>().0.lock().unwrap().get(&label)
            .filter(|plugin| plugin.todo_access && !plugin.closing && !plugin.background)
            .map(|plugin| (plugin.development, plugin.sticky));
        tauri::async_runtime::spawn_blocking(move || {
            responder.respond(todo::serve(&app, &label, access, request.body()));
        });
        return;
    }
    if operation == Some(hosts::OPERATION) {
        let access = ctx.app_handle().state::<Running>().0.lock().unwrap()
            .get(ctx.webview_label())
            .filter(|plugin| plugin.hosts_access && !plugin.closing && !plugin.background)
            .map(|plugin| plugin.development);
        tauri::async_runtime::spawn_blocking(move || {
            responder.respond(hosts::serve(access, request.body()));
        });
        return;
    }
    if operation == Some("memo-transfer") {
        let app = ctx.app_handle().clone();
        let label = ctx.webview_label().to_owned();
        let access = app.state::<Running>().0.lock().unwrap().get(&label)
            .filter(|plugin| plugin.memo_access && !plugin.closing && !plugin.background)
            .map(|plugin| plugin.memo_paste_target);
        tauri::async_runtime::spawn_blocking(move || {
            responder.respond(memo_transfer::serve(&app, &label, access, request.body()));
        });
        return;
    }
    if operation == Some(memos::OPERATION) {
        let app = ctx.app_handle().clone();
        let label = ctx.webview_label().to_owned();
        let access = app.state::<Running>().0.lock().unwrap()
            .get(&label)
            .is_some_and(|plugin| plugin.memo_access && !plugin.closing && !plugin.background);
        tauri::async_runtime::spawn_blocking(move || {
            responder.respond(memos::serve(&app, &label, access, request.body()));
        });
        return;
    }
    if operation != Some(processes::OPERATION) {
        responder.respond(serve(ctx, request));
        return;
    }
    let access = ctx.app_handle().state::<Running>().0.lock().unwrap()
        .get(ctx.webview_label())
        .filter(|plugin| plugin.process_access && !plugin.closing)
        .map(|plugin| plugin.background);
    if let Some(background) = access {
        tauri::async_runtime::spawn_blocking(move || {
            responder.respond(processes::serve(request.body(), background));
        });
    } else {
        responder.respond(Response::builder()
            .status(StatusCode::FORBIDDEN)
            .header(header::CONTENT_TYPE, "application/json; charset=utf-8")
            .body(br#"{"error":"Process access denied"}"#.to_vec()).unwrap());
    }
}

fn serve(ctx: UriSchemeContext<'_, Wry>, request: Request<Vec<u8>>) -> Response<Vec<u8>> {
    let response = |status: StatusCode, mime: &str, body: Vec<u8>| {
        Response::builder()
            .status(status)
            .header(header::CONTENT_TYPE, mime)
            .header(header::CONTENT_SECURITY_POLICY, CSP)
            .header(header::X_CONTENT_TYPE_OPTIONS, "nosniff")
            .header(header::CACHE_CONTROL, "no-store")
            .header(
                "Permissions-Policy",
                "clipboard-read=(), camera=(), microphone=(), geolocation=(), display-capture=()",
            )
            .body(body)
            .unwrap()
    };
    if *request.method() == Method::POST {
        if request.uri().path() == attachments::ROUTE {
            let Some(id) = super::data_id(ctx.app_handle(), ctx.webview_label()) else {
                return response(StatusCode::FORBIDDEN, "text/plain", Vec::new());
            };
            let (status, body) = attachments::serve(&id, request.body());
            return response(status, "application/json; charset=utf-8", body);
        }
        let status = main_push::receive_reply(
            ctx.app_handle(), ctx.webview_label(), request.uri().path(), request.body(),
        );
        return response(status, "text/plain", Vec::new());
    }
    if !matches!(*request.method(), Method::GET | Method::HEAD) {
        return response(StatusCode::METHOD_NOT_ALLOWED, "text/plain", Vec::new());
    }
    let raw = request.uri().path().trim_start_matches('/');
    let Ok(decoded) = percent_decode_str(raw).decode_utf8() else {
        return response(StatusCode::BAD_REQUEST, "text/plain", Vec::new());
    };
    let Some(path) = safe_path(&decoded) else {
        return response(StatusCode::NOT_FOUND, "text/plain", Vec::new());
    };
    let state = ctx.app_handle().state::<Running>();
    // Resolve exclusively against the package assigned to the requesting webview.
    let running = state.0.lock().unwrap();
    if let Some(bytes) = running
        .get(ctx.webview_label())
        .and_then(|plugin| plugin.package.get(&path))
    {
        let body = if *request.method() == Method::HEAD {
            Vec::new()
        } else {
            bytes.to_vec()
        };
        return response(StatusCode::OK, mime(&path), body);
    }
    response(StatusCode::NOT_FOUND, "text/plain", Vec::new())
}
