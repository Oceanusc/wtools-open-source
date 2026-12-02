use super::{
    archive::Package, installation::read_installed_archive, manifest::Manifest, memos, runtime,
    InstalledSummary, Invocation, Registry,
};
use serde::Serialize;
use std::sync::{Arc, Mutex};
use tauri::{AppHandle, Emitter, Manager, State};

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginList {
    installed: Vec<InstalledSummary>,
    note: Option<String>,
}

#[tauri::command]
pub fn plugin_list(registry: State<'_, Mutex<Registry>>) -> PluginList {
    let registry = registry.lock().unwrap();
    PluginList {
        installed: registry.installed(),
        note: registry.note.clone(),
    }
}

pub(super) fn notify(app: &AppHandle) {
    app.state::<memos::Memos>().wake_scheduler();
    let handle = app.clone();
    let _ =
        app.run_on_main_thread(move || crate::input::shortcuts::refresh_command_bindings(&handle));
    let _ = app.emit("plugins-changed", ());
}

pub(super) fn close(app: &AppHandle, id: &str) {
    super::notifications::cancel(id);
    runtime::windows::cleanup(app, &runtime::label(id));
    super::files::cleanup(id);
    runtime::screenshot::cleanup(app, &runtime::label(id));
    if let Some(window) = app.get_webview_window(&runtime::todo_sticky_label(&runtime::label(id))) {
        let _ = window.destroy();
    }
    if let Some(window) = app.get_webview_window(&runtime::label(id)) {
        runtime::events::lifecycle(app, window.label(), "close");
        let _ = window.destroy();
    }
}

pub fn stop_all(app: &AppHandle) -> Result<(), String> {
    let state = app.state::<runtime::Running>();
    let mut result = Ok(());
    for label in state.labels() {
        if let Some(window) = app.get_webview_window(&label) {
            runtime::events::lifecycle(app, &label, "close");
            if let Err(error) = window.destroy() {
                result = Err(format!("无法关闭插件窗口：{error}"));
            }
        }
    }
    result
}

#[tauri::command]
pub fn plugin_set_enabled(app: AppHandle, id: String, enabled: bool) -> Result<(), String> {
    let state = app.state::<Mutex<Registry>>();
    let mut s = state.lock().unwrap();
    s.update(|next| {
        let plugin = next
            .iter_mut()
            .find(|p| p.id == id && !p.is_legacy_bundled())
            .ok_or("插件未安装")?;
        if enabled {
            if let Some(reason) = plugin.manifest.runtime_unavailable() {
                return Err(reason.into());
            }
        }
        plugin.enabled = enabled;
        Ok(())
    })?;
    drop(s);
    if !enabled {
        close(&app, &id);
    }
    notify(&app);
    Ok(())
}

#[derive(Serialize)]
pub struct MainPushSetting {
    supported: bool,
    enabled: bool,
}

#[tauri::command]
pub async fn plugin_main_push(
    app: AppHandle,
    id: String,
    enabled: Option<bool>,
) -> Result<MainPushSetting, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<Mutex<Registry>>();
        let current = state
            .lock()
            .unwrap()
            .installed
            .iter()
            .find(|plugin| plugin.id == id && !plugin.is_legacy_bundled())
            .cloned()
            .ok_or("插件未安装")?;
        if current.manifest.runtime_unavailable().is_some() {
            return Ok(MainPushSetting {
                supported: false,
                enabled: false,
            });
        }
        let manifest = if current.main_push_scanned {
            current.manifest
        } else {
            // Older registries omitted mainPush from the saved manifest.
            Manifest::parse(&Package::parse(&read_installed_archive(&current)?)?)?
        };
        let supported = manifest.supports_main_push();
        let mut registry = state.lock().unwrap();
        let plugin = registry
            .installed
            .iter()
            .find(|plugin| plugin.id == id && plugin.blob == current.blob)
            .ok_or("插件已变更，请重新打开详情")?;
        if enabled == Some(true) && (!supported || !plugin.enabled) {
            return Err("请先启用声明了搜索栏推送功能的插件".into());
        }
        let enabled_before = plugin.main_push_enabled;
        let enabled = supported && enabled.unwrap_or(enabled_before);
        let setting = MainPushSetting { supported, enabled };
        if !plugin.main_push_scanned || enabled != enabled_before {
            registry.update(|next| {
                let plugin = next.iter_mut().find(|plugin| plugin.id == id).unwrap();
                plugin.manifest = manifest;
                plugin.main_push_enabled = enabled;
                plugin.main_push_scanned = true;
                Ok(())
            })?;
        }
        drop(registry);
        if enabled != enabled_before {
            if !enabled {
                runtime::close_background(&app, &id);
            }
            let _ = app.emit("plugins-changed", ());
        }
        Ok(setting)
    })
    .await
    .map_err(|error| error.to_string())?
}

#[tauri::command]
pub async fn plugin_open(app: AppHandle, id: String) -> Result<(), String> {
    let state = app.state::<Mutex<Registry>>();
    let enter = state
        .lock()
        .unwrap()
        .installed
        .iter()
        .find(|p| p.id == id && p.enabled && !p.is_legacy_bundled())
        .map(|p| p.manifest.default_enter())
        .ok_or("插件未安装或已停用")?;
    launch(
        app,
        Invocation {
            id,
            enter,
            shortcut_key: None,
        },
    )
    .await
}

pub async fn launch(
    app: AppHandle,
    Invocation { id, enter, .. }: Invocation,
) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<Mutex<Registry>>();
        let installed = state
            .lock()
            .unwrap()
            .installed
            .iter()
            .find(|p| p.id == id && p.enabled && !p.is_legacy_bundled())
            .cloned()
            .ok_or("插件未安装或已停用")?;
        if let Some(reason) = installed.manifest.runtime_unavailable() {
            return Err(reason.into());
        }
        let bytes = read_installed_archive(&installed)?;
        let package = Arc::new(Package::parse(&bytes)?);
        runtime::open(&app, installed, package, enter)
    })
    .await
    .map_err(|e| e.to_string())?
}
