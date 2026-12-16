#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod clipboard;
mod desktop;
mod input;
mod launcher;
mod platform;
mod plugins;
mod search;
mod settings;
mod sync;

use app::session::Session;
use launcher::watch::{refresh_catalog, CatalogRefresh};
use launcher::window::{quit_launcher, show};
use std::sync::Mutex;
use tauri::{Manager, RunEvent, WindowEvent};

fn main() {
    if let Some(code) = plugins::hosts::writer_entry() {
        std::process::exit(code);
    }
    let start_hidden = std::env::args_os().skip(1).any(|arg| arg == app::startup::BACKGROUND_ARG);
    let session = Session::load();
    if session.prefs.general.disable_gpu {
        unsafe { std::env::set_var("WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS", "--disable-gpu") };
    }
    let show_once = std::sync::atomic::AtomicBool::new(!start_hidden);
    tauri::Builder::default()
        .on_page_load(move |webview, page| {
            if webview.label() == "main" && matches!(page.event(), tauri::webview::PageLoadEvent::Finished)
                && show_once.swap(false, std::sync::atomic::Ordering::AcqRel) {
                show(webview.app_handle());
            }
        })
        .manage(sync::SyncManager::load())
        .manage(settings::tasks::Scheduler::default())
        .manage(desktop::panel::Panel::load())
        .manage(clipboard::history::History::default())
        .manage(input::shortcuts::Shortcuts::default())
        .manage(Mutex::new(plugins::Registry::load()))
        .manage(plugins::market::Market::default())
        .manage(plugins::memos::Memos::load())
        .manage(plugins::runtime::Running::default())
        .manage(plugins::network::Requests::default())
        .manage(plugins::main_push::Replies::default())
        .register_asynchronous_uri_scheme_protocol(plugins::SCHEME, plugins::runtime::dispatch)
        .manage(Mutex::new(session))
        .plugin(tauri_plugin_single_instance::init(|app, args, _| {
            if !args.iter().skip(1).any(|arg| arg == app::startup::BACKGROUND_ARG) {
                show(app);
            }
        }))
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_global_shortcut::Builder::new().build())
        .on_window_event(|window, event| {
            if matches!(event, WindowEvent::ScaleFactorChanged { .. }) {
                let moved = window.clone();
                let _ = window.run_on_main_thread(move || input::wake::fit_work_area(&moved));
            }
        })
        .setup(move |app| {
            let main = app.get_webview_window("main").ok_or("找不到主窗口")?;
            if let Err(error) = input::shortcuts::install_capture_window(&main) {
                eprintln!("{error}");
            }
            main.on_menu_event(launcher::menu::handle_menu_event);
            let handle = app.handle().clone();
            let position_window = main.clone();
            main.on_window_event(move |event| {
                match event {
                    WindowEvent::CloseRequested { api, .. } => {
                        api.prevent_close();
                        quit_launcher(handle.clone());
                    }
                    WindowEvent::Moved(position) => input::wake::remember_position(&position_window, *position),
                    _ => {}
                }
            });
            let hotkey = input::shortcuts::initialize(app.handle());
            input::shortcuts::refresh_command_bindings(app.handle());
            app::tray::install(app, &hotkey)?;
            desktop::panel::init(app.handle());
            desktop::floating_ball::init(app.handle());
            clipboard::history::start(&main);
            plugins::memos::start(app.handle().clone());
            launcher::watch::start(app.handle().clone());
            launcher::watch::refresh_while_visible(app.handle().clone());
            sync::automatic::start_background(app.handle().clone());
            settings::tasks::start(app.handle().clone());
            let http_cfg = app.state::<Mutex<Session>>().lock().unwrap().prefs.modules.http_service.clone();
            settings::http_service::init_http_service(app.handle(), &http_cfg);
            refresh_catalog(app.handle(), CatalogRefresh::Periodic);
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            launcher::search::search,
            search::local::open_local_search,
            search::local::local_search_drives,
            search::local::local_search_query,
            search::local::local_search_index_settings,
            search::local::local_search_index_drive,
            search::local::local_search_action,
            search::local::local_search_preview,
            launcher::search::history_preview,
            launcher::search::row_icons,
            launcher::window::resize_launcher,
            desktop::floating_ball::show_from_floating_ball,
            desktop::floating_ball::show_floating_ball_menu,
            launcher::menu::reorder_pins,
            clipboard::commands::paste,
            clipboard::commands::clear_context,
            clipboard::commands::clear_history,
            clipboard::commands::clipboard_retention,
            clipboard::commands::clipboard_item,
            launcher::menu::toggle_pin,
            launcher::menu::show_pin_menu,
            input::shortcuts::set_shortcut,
            input::shortcuts::set_shortcut_capture,
            launcher::execution::execute,
            launcher::window::hide,
            launcher::window::launcher_sleep,
            launcher::window::quit_launcher,
            launcher::watch::reload,
            launcher::local_commands::edit_tools,
            launcher::local_commands::local_command_settings,
            launcher::local_commands::pick_local_command_target,
            launcher::command_manager::command_catalog,
            launcher::command_manager::set_command_options,
            app::startup::startup_at_login,
            app::updates::check_app_update,
            app::updates::install_app_update,
            app::updates::open_app_update_page,
            input::wake::launcher_wake_config,
            input::wake::launcher_wake_block_last,
            settings::appearance::launcher_appearance_config,
            settings::appearance::pick_search_wallpaper,
            settings::appearance::pick_search_avatar,
            settings::general::launcher_general_settings,
            settings::shortcuts::settings_shortcuts_snapshot,
            settings::integrations::settings_providers_config,
            settings::integrations::settings_mcp_config,
            settings::tasks::commands::settings_scheduled_tasks,
            settings::integrations::settings_permissions_config,
            settings::data::settings_data_summary,
            settings::data::settings_restore_backup,
            settings::data::settings_clear_plugin_cache,
            settings::debug::settings_debug_logs,
            settings::http_service::settings_http_service,
            plugins::commands::plugin_list,
            plugins::market::plugin_market_list,
            plugins::market::plugin_market_install,
            plugins::installation::plugin_install_example,
            plugins::installation::plugin_import,
            plugins::installation::plugin_development_register,
            plugins::installation::plugin_development_reload,
            plugins::installation::plugin_export,
            plugins::commands::plugin_set_enabled,
            plugins::commands::plugin_main_push,
            plugins::main_push::main_push_search,
            plugins::main_push::main_push_execute,
            plugins::installation::plugin_uninstall,
            plugins::commands::plugin_open,
            sync::sync_private_status,
            sync::sync_private_login,
            sync::sync_private_logout,
            sync::sync_appearance,
            sync::automatic::sync_auto,
            sync::sync_now,
            sync::attachment_sync::sync_plugin_attachments,
            desktop::panel::config::super_panel_config,
            desktop::panel::config::super_panel_save,
            desktop::panel::super_panel_open,
            desktop::panel::super_panel_ready,
            desktop::panel::super_panel_snapshot,
            desktop::panel::super_panel_execute,
            desktop::panel::super_panel_close,
            desktop::panel::super_panel_show_main,
            desktop::panel::super_panel_unpin,
            desktop::panel::super_panel_reorder,
        ])
        .build(tauri::generate_context!())
        .expect("无法启动 WTools")
        .run(|_, event| match event {
            RunEvent::WindowEvent { label, event: WindowEvent::Destroyed, .. }
                if label == search::local::LABEL => search::everything::window_closed(),
            RunEvent::Exit => search::everything::shutdown(),
            _ => {}
        });
}
