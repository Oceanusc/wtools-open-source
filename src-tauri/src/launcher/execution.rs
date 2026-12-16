use crate::{
    launcher::catalog::{self, Action, ResultRow},
    launcher::watch::{refresh_catalog, CatalogRefresh},
    clipboard::history, clipboard::commands,
    launcher::window::show,
    launcher::local_commands::edit_tools,
    platform, plugins, input::wake, platform::windows_settings, app::session::Session,
};
use serde::Serialize;
use std::sync::Mutex;
use tauri::{AppHandle, Emitter, Manager};
use tauri_plugin_dialog::DialogExt;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Outcome {
    #[serde(skip)]
    pub(crate) cancelled: bool,
    pub(crate) hide: bool,
    history: bool,
    pub(crate) open_clipboard_history: bool,
    refresh: bool,
    message: Option<&'static str>,
}

#[tauri::command]
pub(crate) async fn execute(
    revision: u32,
    index: usize,
    elevated: Option<bool>,
    app: AppHandle,
) -> Result<Outcome, String> {
    let state = app.state::<Mutex<Session>>();
    let mut row = state.lock().unwrap().search.row(revision, index)?.clone();
    if elevated.unwrap_or(false) {
        let target = row.app_target().ok_or("这项结果不支持以管理员身份运行")?;
        row.action = Action::RunAsAdmin(target.to_owned());
    }
    execute_row(row, app).await
}

pub(crate) fn run_bound_command(app: AppHandle, key: String) {
    let is_window_command = plugins::is_window_shortcut(&key);
    let is_content_command = plugins::is_content_shortcut(&key);
    let foreground = (is_window_command || is_content_command)
        .then(platform::ForegroundWindow::capture)
        .flatten();
    let clipboard_sequence = is_content_command
        .then(history::shortcut_sequence)
        .flatten();
    tauri::async_runtime::spawn(async move {
        let copy_selection = {
            let state = app.state::<Mutex<Session>>();
            let session = state.lock().unwrap();
            if !session.prefs.command_enabled(&key) {
                return;
            }
            session.prefs.selection_shortcuts.contains(&key)
        };
        let row = if is_window_command {
            let Some(target) = foreground else { return };
            let Ok(Some(info)) = tauri::async_runtime::spawn_blocking(move || {
                let mut info = target.info()?;
                target.read_directory(&mut info);
                Some(info)
            })
            .await
            else {
                return;
            };
            let row = app
                .state::<Mutex<plugins::Registry>>()
                .lock()
                .unwrap()
                .window_shortcut_row(&key, &info);
            let Some(row) = row else { return };
            Some(row)
        } else if is_content_command {
            if copy_selection
                && !app
                    .state::<Mutex<plugins::Registry>>()
                    .lock()
                    .unwrap()
                    .text_selection_shortcut(&key)
            {
                return;
            }
            let captured = tauri::async_runtime::spawn_blocking(move || {
                if copy_selection {
                    return foreground.map_or(Ok(None), platform::capture_text);
                }
                Ok(clipboard_sequence.and_then(history::read_for_shortcut))
            })
            .await;
            let context = match captured {
                Ok(Ok(Some(context))) => context,
                Ok(Err(error)) => {
                    show(&app);
                    let _ = app.emit("launcher-menu-error", error);
                    return;
                }
                _ => return,
            };
            let row = app
                .state::<Mutex<plugins::Registry>>()
                .lock()
                .unwrap()
                .content_shortcut_row(&key, &context);
            let Some(row) = row else { return };
            Some(row)
        } else if plugins::is_plugin_shortcut(&key) {
            app.state::<Mutex<plugins::Registry>>()
                .lock()
                .unwrap()
                .shortcut_row(&key)
        } else {
            let state = app.state::<Mutex<Session>>();
            let entries = {
                let session = state.lock().unwrap();
                (!session.catalog.is_loading()).then(|| session.catalog.snapshot())
            };
            match entries {
                Some(entries) => catalog::row_by_key(&entries, &key),
                None => tauri::async_runtime::spawn_blocking(move ||
                    catalog::row_by_key(&catalog::load().0, &key)).await.ok().flatten(),
            }
        };
        let result = match row {
            Some(row) => execute_row(row, app.clone()).await,
            None => Err("找不到快捷键绑定的应用或命令".into()),
        };
        match result {
            Ok(outcome) => {
                if outcome.hide {
                    if let Some(window) = app.get_webview_window("main") {
                        let _ = window.hide();
                    }
                }
                let _ = app.emit("catalog-loaded", ());
            }
            Err(error) => {
                show(&app);
                let _ = app.emit("launcher-menu-error", error);
            }
        }
    });
}

pub(crate) async fn execute_row(row: ResultRow, app: AppHandle) -> Result<Outcome, String> {
    let state = app.state::<Mutex<Session>>();
    if row
        .command_id()
        .is_some_and(|id| !state.lock().unwrap().prefs.command_enabled(id))
    {
        return Err("这条指令已停用".into());
    }
    let mut response = Outcome {
        cancelled: false,
        hide: false,
        history: false,
        open_clipboard_history: false,
        refresh: false,
        message: None,
    };
    match row.action {
        Action::OpenClipboardHistory => response.open_clipboard_history = true,
        Action::Open(path) => {
            platform::open(&path)?;
            response.hide = true;
        }
        Action::OpenSystem(launch) => {
            if let Some(question) = launch.confirm.as_deref() {
                let owner = ["super-panel", "main"]
                    .into_iter()
                    .filter_map(|label| app.get_webview_window(label))
                    .find(|window| window.is_visible().unwrap_or(false))
                    .and_then(|window| window.hwnd().ok())
                    .map_or(0, |handle| handle.0 as usize);
                let title = row.title.clone();
                let question = question.to_owned();
                let confirmed = tauri::async_runtime::spawn_blocking(move || {
                    platform::confirm_system_action(owner, &title, &question)
                })
                .await
                .map_err(|error| error.to_string())?;
                if !confirmed {
                    response.cancelled = true;
                    return Ok(response);
                }
            }
            tauri::async_runtime::spawn_blocking(move || launch.open())
                .await
                .map_err(|error| error.to_string())??;
            response.hide = true;
        }
        Action::System(command) => match command {
            windows_settings::Command::LocalSearch => {
                crate::search::local::open_local_search(app.clone()).await?;
                response.hide = true;
            }
            windows_settings::Command::ClearRecent => {
                let mut session = state.lock().unwrap();
                session
                    .prefs
                    .update(|prefs| prefs.recent.clear())
                    .map_err(|error| format!("无法保存使用记录：{error}"))?;
                response.refresh = true;
                response.message = Some("已清除使用记录");
            }
            windows_settings::Command::StopPlugins => {
                plugins::stop_all(&app)?;
                response.message = Some("已停止运行中的插件");
            }
            windows_settings::Command::Lock => {
                platform::lock_workstation()?;
                response.hide = true;
            }
            windows_settings::Command::Sleep => {
                tauri::async_runtime::spawn_blocking(platform::sleep_system)
                    .await
                    .map_err(|error| error.to_string())??;
                response.hide = true;
            }
            windows_settings::Command::ScreenCapture => {
                if let Some(window) = app.get_webview_window("main") {
                    window.hide().map_err(|error| error.to_string())?;
                }
                if let Err(error) = platform::open("ms-screenclip:") {
                    show(&app);
                    return Err(error);
                }
                response.hide = true;
            }
            windows_settings::Command::WindowInfo => {
                let description = state
                    .lock()
                    .unwrap()
                    .window
                    .foreground()
                    .map(platform::WindowInfo::description)
                    .ok_or("未捕获到可查看的原窗口")?;
                let mut dialog = app.dialog().message(description).title("窗口信息");
                if let Some(window) = app.get_webview_window("main") {
                    dialog = dialog.parent(&window);
                }
                tauri::async_runtime::spawn_blocking(move || dialog.blocking_show())
                    .await
                    .map_err(|error| error.to_string())?;
            }
            windows_settings::Command::BlockWakeupApp => {
                wake::block_current_window(&mut state.lock().unwrap())?;
                response.message = Some("已加入唤醒黑名单");
            }
            windows_settings::Command::OpenTerminal { path, allow_file } => {
                tauri::async_runtime::spawn_blocking(move || {
                    platform::open_terminal(&path, allow_file)
                })
                .await
                .map_err(|error| error.to_string())??;
                response.hide = true;
            }
        },
        Action::RunAsAdmin(path) => {
            tauri::async_runtime::spawn_blocking(move || platform::run_as_admin(&path))
                .await
                .map_err(|error| error.to_string())??;
            response.hide = true;
        }
        Action::Copy(text) => {
            arboard::Clipboard::new()
                .and_then(|mut clip| clip.set_text(text))
                .map_err(|e| format!("无法写入剪贴板：{e}"))?;
            response.message = Some("已复制到剪贴板");
        }
        Action::SaveImage(image) => {
            let dialog = app
                .dialog()
                .file()
                .add_filter("PNG 图片", &["png"])
                .set_file_name("剪贴板图片.png");
            let dialog = match app.get_webview_window("main") {
                Some(parent) => dialog.set_parent(&parent),
                None => dialog,
            };
            let saved = tauri::async_runtime::spawn_blocking(move || -> Result<bool, String> {
                let Some(file) = dialog.blocking_save_file() else {
                    return Ok(false);
                };
                let mut path = file.into_path().map_err(|e| e.to_string())?;
                if path.extension().is_none() {
                    path.set_extension("png");
                }
                let bytes = commands::encode_rgba_png(
                    image.width as u32,
                    image.height as u32,
                    &image.bytes,
                )
                .map_err(|error| error.to_string())?;
                platform::atomic_write(&path, &bytes).map_err(|e| format!("无法保存图片：{e}"))?;
                Ok(true)
            })
            .await
            .map_err(|e| e.to_string())??;
            if saved {
                response.message = Some("PNG 已保存");
            }
        }
        Action::History(record) => {
            if !app
                .state::<history::History>()
                .contains(&record.id)
            {
                return Err("这条剪贴板记录已更新或清理，请重新选择".into());
            }
            let payload = tauri::async_runtime::spawn_blocking(move || record.payload.load())
                .await.map_err(|error| error.to_string())??;
            let mut session = state.lock().unwrap();
            session.clipboard.set(payload);
            response.history = true;
        }
        Action::Plugin(invocation) => {
            plugins::launch(app.clone(), invocation).await?;
            response.hide = true;
        }
        Action::EditTools => edit_tools()?,
        Action::Reload => {
            refresh_catalog(&app, CatalogRefresh::Manual);
            response.message = Some("正在刷新应用索引");
        }
    }
    if response.hide {
        if let Some(key) = row.key {
            let mut session = state.lock().unwrap();
            if session.prefs.record_recent(key).is_err() {
                response.message = Some("目标已打开，但未保存最近使用记录");
            }
        }
    }
    Ok(response)
}
