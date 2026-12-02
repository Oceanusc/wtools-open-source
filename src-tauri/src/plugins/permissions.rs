use crate::app::session::Session;
use std::{collections::BTreeMap, sync::Mutex};
use tauri::{
    http::{header, Response, StatusCode},
    AppHandle, Manager,
};

pub(crate) const CAPABILITIES: [&str; 4] = ["clipboard", "filesystem", "network", "shell"];

fn permitted(config: &BTreeMap<String, Vec<String>>, name: &str, capability: &str) -> bool {
    config
        .get(name)
        .is_none_or(|values| values.iter().any(|value| value == capability))
}

pub(super) fn plugin_allows(app: &AppHandle, name: &str, capability: &str) -> bool {
    let state = app.state::<Mutex<Session>>();
    let session = state.lock().unwrap();
    permitted(&session.prefs.modules.plugin_permissions, name, capability)
}

pub(super) fn allows(app: &AppHandle, label: &str, capability: &str) -> bool {
    let Some(name) = super::runtime::permission_name(app, label) else {
        return false;
    };
    let state = app.state::<Mutex<Session>>();
    let session = state.lock().unwrap();
    permitted(&session.prefs.modules.plugin_permissions, &name, capability)
}

pub(super) fn entry_allowed(app: &AppHandle, name: &str, kind: &str) -> bool {
    let state = app.state::<Mutex<Session>>();
    let session = state.lock().unwrap();
    entry_permitted(&session.prefs.modules.plugin_permissions, name, kind)
}

fn entry_permitted(config: &BTreeMap<String, Vec<String>>, name: &str, kind: &str) -> bool {
    match kind {
        "files" => permitted(config, name, "clipboard") && permitted(config, name, "filesystem"),
        "over" | "regex" | "img" | "image" => permitted(config, name, "clipboard"),
        _ => true,
    }
}

pub(crate) fn changed(app: &AppHandle) {
    for label in app.state::<super::runtime::Running>().labels() {
        if !allows(app, &label, "network") {
            super::network::cancel_all(app, &label);
        }
        if !allows(app, &label, "filesystem") {
            if let Some(id) = super::runtime::data_id(app, &label) { super::files::cleanup(&id); }
        }
        if !allows(app, &label, "shell") {
            super::runtime::windows::cleanup(app, &label);
            super::schedules::cancel(&label);
            super::tools::cancel(&label);
            if let Some(id) = super::runtime::data_id(app, &label) { super::notifications::cancel(&id); }
        }
    }
}

pub(super) fn denied() -> Response<Vec<u8>> {
    Response::builder()
        .status(StatusCode::FORBIDDEN)
        .header(header::CONTENT_TYPE, "application/json; charset=utf-8")
        .header(header::CACHE_CONTROL, "no-store")
        .body(br#"{"error":"Plugin permission denied","name":"NotAllowedError","code":"ERR_PERMISSION_DENIED"}"#.to_vec())
        .unwrap()
}

pub(super) fn route_capabilities(route: &str) -> &'static [&'static str] {
    match route {
        "/_wtools/clipboard" | "/_wtools/memo-transfer" => &["clipboard"],
        "/_wtools/image-clipboard" => &["clipboard"],
        "/_wtools/file-clipboard" => &["clipboard", "filesystem"],
        "/_wtools/database-sync" => &["filesystem", "network"],
        "/_wtools/screen" | "/_wtools/redirect" => &["shell"],
        "/_wtools/paste" => &["clipboard", "shell"],
        "/_wtools/features" => &[],
        "/_wtools/notification" => &["shell"],
        "/_wtools/plugin-schedules" => &[],
        "/_wtools/network-stream/start" | "/_wtools/network-stream/read" | "/_wtools/network-stream/cancel" => &["network"],
        "/_wtools/files" => &["filesystem"],
        "/_wtools/window" => &["shell"],
        "/_wtools/screenshot-clipboard" => &["clipboard"],
        "/_wtools/screenshot-save" => &["filesystem"],
        "/_wtools/screenshot" => &["shell"],
        "/_wtools/file-icon" | "/_wtools/attachments" | "/_wtools/memos" | "/_wtools/todo" => {
            &["filesystem"]
        }
        "/_wtools/show-item-in-folder" => &["filesystem", "shell"],
        "/_wtools/network-request" => &["network"],
        "/_wtools/open-external" | "/_wtools/processes" => &["shell"],
        "/_wtools/hosts" | "/_wtools/web-launcher" => &["filesystem", "shell"],
        _ => &[],
    }
}

pub(super) fn clipboard(access: bool, body: &[u8]) -> Response<Vec<u8>> {
    if !access {
        return denied();
    }
    let result = if body.len() > 2 * 1024 * 1024 {
        Err("剪贴板文本超过 2 MiB 上限".to_owned())
    } else {
        serde_json::from_slice::<String>(body)
            .map_err(|_| "无效的剪贴板文本".to_owned())
            .and_then(|text| {
                arboard::Clipboard::new()
                    .and_then(|mut clipboard| clipboard.set_text(text))
                    .map_err(|error| error.to_string())
            })
    };
    let (status, value) = match result {
        Ok(()) => (StatusCode::OK, serde_json::json!({"copied": true})),
        Err(error) => (StatusCode::BAD_REQUEST, serde_json::json!({"error": error})),
    };
    Response::builder()
        .status(status)
        .header(header::CONTENT_TYPE, "application/json")
        .body(value.to_string().into_bytes())
        .unwrap()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_configuration_preserves_access_and_empty_configuration_denies_it() {
        let mut config = BTreeMap::new();
        assert!(permitted(&config, "example", "network"));
        config.insert("example".into(), vec!["filesystem".into()]);
        assert!(!permitted(&config, "example", "network"));
        assert!(permitted(&config, "example", "filesystem"));
        config.insert("example".into(), Vec::new());
        for capability in CAPABILITIES {
            assert!(!permitted(&config, "example", capability));
        }
        assert_eq!(
            clipboard(false, b"\"do not write\"").status(),
            StatusCode::FORBIDDEN
        );
    }

    #[test]
    fn all_host_routes_have_their_required_capabilities() {
        use super::super::{attachments, external_links, file_access, network};
        assert_eq!(route_capabilities(file_access::ICON_ROUTE), &["filesystem"]);
        assert_eq!(
            route_capabilities(file_access::REVEAL_ROUTE),
            &["filesystem", "shell"]
        );
        assert_eq!(route_capabilities(attachments::ROUTE), &["filesystem"]);
        assert_eq!(route_capabilities(external_links::ROUTE), &["shell"]);
        assert_eq!(route_capabilities(network::REQUEST_ROUTE), &["network"]);
        for route in ["memos", "todo"] {
            assert_eq!(
                route_capabilities(&format!("/_wtools/{route}")),
                &["filesystem"]
            );
        }
        for route in ["hosts", "web-launcher"] {
            assert_eq!(
                route_capabilities(&format!("/_wtools/{route}")),
                &["filesystem", "shell"]
            );
        }
        assert_eq!(route_capabilities("/_wtools/processes"), &["shell"]);
        assert_eq!(route_capabilities("/_wtools/clipboard"), &["clipboard"]);
        assert_eq!(route_capabilities("/_wtools/memo-transfer"), &["clipboard"]);
        assert!(route_capabilities(network::CANCEL_ROUTE).is_empty());
    }

    #[test]
    fn input_permissions_follow_saved_changes_without_restarting_the_plugin() {
        let mut config = BTreeMap::new();
        assert!(entry_permitted(&config, "demo", "files"));
        config.insert("demo".into(), vec!["clipboard".into()]);
        assert!(!entry_permitted(&config, "demo", "files"));
        assert!(entry_permitted(&config, "demo", "over"));
        config.insert("demo".into(), vec![]);
        assert!(!entry_permitted(&config, "demo", "over"));
        assert!(entry_permitted(&config, "demo", "text"));
    }
}
