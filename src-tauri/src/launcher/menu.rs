use crate::{launcher::catalog::Action, platform::menu_icons::MenuIcon, desktop::panel, platform, plugins, app::session::Session};
use crate::settings::preferences::{validate_pin, PIN_LIMIT};
use std::sync::Mutex;
use tauri::{
    menu::{IconMenuItem, Menu, MenuEvent},
    Emitter, Manager, State, Window,
};

#[tauri::command]
pub(crate) fn toggle_pin(
    revision: u32,
    index: usize,
    state: State<'_, Mutex<Session>>,
) -> Result<bool, String> {
    let mut s = state.lock().unwrap();
    let row = s.search.row(revision, index)?;
    if row.recommendation_key.is_some() {
        return Err("请使用匹配推荐的右键菜单置顶".into());
    }
    let key = row.key.clone().ok_or("这项结果不能固定")?;
    let position = s.prefs.pins.iter().position(|item| item == &key);
    if position.is_none() {
        validate_pin(&key)?;
        if s.prefs.pins.len() >= PIN_LIMIT {
            return Err(format!("最多可固定 {PIN_LIMIT} 项"));
        }
    }
    s.prefs
        .update(|prefs| {
            if let Some(position) = position {
                prefs.pins.remove(position);
            } else {
                prefs.pins.insert(0, key);
            }
        })
        .map_err(|error| format!("无法保存固定项：{error}"))?;
    Ok(position.is_none())
}

fn remove_recent(s: &mut Session, revision: u32, index: usize) -> Result<(), String> {
    let key = s
        .search
        .row(revision, index)?
        .key
        .as_ref()
        .ok_or("找不到最近使用记录")?;
    let Some(position) = s.prefs.recent.iter().position(|item| item == key) else {
        return Ok(());
    };
    s.prefs
        .update(|prefs| {
            prefs.recent.remove(position);
        })
        .map_err(|error| format!("无法保存最近使用记录：{error}"))
}

fn change_recommendation_pin(
    s: &mut Session,
    revision: u32,
    index: usize,
    action: &str,
) -> Result<(), String> {
    let key = s
        .search
        .row(revision, index)?
        .recommendation_key
        .clone()
        .ok_or("找不到这条匹配推荐")?;
    let position = s
        .prefs
        .recommendation_pins
        .iter()
        .position(|pin| pin == &key);
    match (action, position) {
        ("pin", None) if s.prefs.recommendation_pins.len() < 80 => {
            s.prefs.update(|prefs| prefs.recommendation_pins.push(key))
        }
        ("pin", None) => return Err("最多可置顶 80 条推荐".into()),
        ("unpin", Some(position)) => s.prefs.update(|prefs| {
            prefs.recommendation_pins.remove(position);
        }),
        ("front", Some(position)) if position > 0 => s.prefs.update(|prefs| {
            let pin = prefs.recommendation_pins.remove(position);
            prefs.recommendation_pins.insert(0, pin);
        }),
        _ => return Ok(()),
    }
    .map_err(|error| format!("无法保存匹配推荐的置顶顺序：{error}"))
}

#[tauri::command]
pub(crate) fn show_pin_menu(
    window: tauri::WebviewWindow,
    revision: u32,
    index: usize,
    state: State<'_, Mutex<Session>>,
) -> Result<(), String> {
    let clipboard_paste = {
        let s = state.lock().unwrap();
        matches!(&s.search.row(revision, index)?.action, Action::History(_)).then(|| {
            s.window
                .paste_target()
                .is_some_and(platform::ForegroundWindow::is_available)
        })
    };
    if let Some(can_paste) = clipboard_paste {
        let paste = IconMenuItem::with_id(
            &window,
            format!("clipboard-paste:{revision}:{index}"),
            "粘贴到原窗口",
            can_paste,
            MenuIcon::Paste.image(),
            None::<&str>,
        )
        .map_err(|error| error.to_string())?;
        let copy = IconMenuItem::with_id(
            &window,
            format!("clipboard-copy:{revision}:{index}"),
            "复制回剪贴板",
            true,
            MenuIcon::Copy.image(),
            None::<&str>,
        )
        .map_err(|error| error.to_string())?;
        let remove = IconMenuItem::with_id(
            &window,
            format!("clipboard-remove:{revision}:{index}"),
            "删除所选记录",
            true,
            MenuIcon::Delete.image(),
            None::<&str>,
        )
        .map_err(|error| error.to_string())?;
        let menu = Menu::with_items(&window, &[&paste, &copy, &remove])
            .map_err(|error| error.to_string())?;
        return window.popup_menu(&menu).map_err(|error| error.to_string());
    }
    let recommendation = {
        let s = state.lock().unwrap();
        s.search
            .row(revision, index)?
            .recommendation_key
            .as_ref()
            .map(|key| {
                s.prefs
                    .recommendation_pins
                    .iter()
                    .position(|pin| pin == key)
            })
    };
    if let Some(position) = recommendation {
        let menu = Menu::new(&window).map_err(|error| error.to_string())?;
        for (available, enabled, operation, label, icon) in [
            (position.is_none(), true, "pin", "置顶", MenuIcon::Pin),
            (position.is_some(), true, "unpin", "取消置顶", MenuIcon::Unpin),
            (
                position.is_some(),
                position.is_some_and(|index| index > 0),
                "front",
                "排到最前",
                MenuIcon::Front,
            ),
        ] {
            if !available {
                continue;
            }
            let item = IconMenuItem::with_id(
                &window,
                format!("recommendation-{operation}:{revision}:{index}"),
                label,
                enabled,
                icon.image(),
                None::<&str>,
            )
            .map_err(|error| error.to_string())?;
            menu.append(&item).map_err(|error| error.to_string())?;
        }
        return window.popup_menu(&menu).map_err(|error| error.to_string());
    }
    let (recent, pinned, panel_pinned, target, shortcut, plugin_detail) = {
        let s = state.lock().unwrap();
        let row = s.search.row(revision, index)?;
        let key = row.key.as_ref().ok_or("这项结果不能固定")?;
        (
            s.prefs.recent.contains(key),
            s.prefs.pins.contains(key),
            s.prefs.panel_pins.contains(key),
            row.app_target().map(str::to_owned),
            row.shortcut_key().is_some(),
            matches!(&row.action, Action::Plugin(_)),
        )
    };
    let pin_label = if pinned {
        "从搜索框取消固定"
    } else {
        "固定到搜索框"
    };
    let panel_label = if panel_pinned {
        "从超级面板取消固定"
    } else {
        "固定到超级面板"
    };
    let menu = Menu::new(&window).map_err(|error| error.to_string())?;
    for (available, operation, label, icon) in [
        (
            recent,
            "remove-recent",
            "从最近使用中移除",
            MenuIcon::RecentRemove,
        ),
        (
            true,
            "pin",
            pin_label,
            if pinned { MenuIcon::Unpin } else { MenuIcon::Pin },
        ),
        (
            true,
            "panel-pin",
            panel_label,
            if panel_pinned { MenuIcon::Unpin } else { MenuIcon::Panel },
        ),
        (
            target.as_deref().is_some_and(platform::has_file_location),
            "file-location",
            "打开文件位置",
            MenuIcon::Folder,
        ),
        (
            target.as_deref().is_some_and(platform::can_run_as_admin),
            "run-as-admin",
            "以管理员身份运行",
            MenuIcon::Shield,
        ),
        (plugin_detail, "plugin-detail", "查看插件详情", MenuIcon::Info),
        (shortcut, "set-shortcut", "设置全局快捷键", MenuIcon::Keyboard),
    ] {
        if !available {
            continue;
        }
        let item = IconMenuItem::with_id(
            &window,
            format!("{operation}:{revision}:{index}"),
            label,
            true,
            icon.image(),
            None::<&str>,
        )
        .map_err(|error| error.to_string())?;
        menu.append(&item).map_err(|error| error.to_string())?;
    }
    window.popup_menu(&menu).map_err(|error| error.to_string())
}

#[tauri::command]
pub(crate) fn reorder_pins(
    revision: u32,
    indices: Vec<usize>,
    state: State<'_, Mutex<Session>>,
) -> Result<(), String> {
    let mut s = state.lock().unwrap();
    if indices.len() > s.prefs.pins.len() {
        return Err("固定项列表已刷新，请重试".into());
    }
    let keys = indices
        .into_iter()
        .map(|index| {
            s.search
                .row(revision, index)?
                .key
                .clone()
                .ok_or_else(|| "找不到固定项".to_string())
        })
        .collect::<Result<Vec<_>, _>>()?;
    let requested: std::collections::HashSet<_> = keys.iter().collect();
    if requested.len() != keys.len() || requested.iter().any(|key| !s.prefs.pins.contains(key)) {
        return Err("固定项列表已刷新，请重试".into());
    }
    s.prefs
        .update(|prefs| {
            let mut ordered = keys.iter();
            for pin in &mut prefs.pins {
                if requested.contains(pin) {
                    *pin = ordered.next().unwrap().clone();
                }
            }
        })
        .map_err(|error| format!("无法保存固定顺序：{error}"))
}

pub(crate) fn handle_menu_event(window: &Window, event: MenuEvent) {
    let Some((operation, target)) = event.id().as_ref().split_once(':') else {
        return;
    };
    let Some((revision, index)) = target.split_once(':') else {
        return;
    };
    let (Ok(revision), Ok(index)) = (revision.parse::<u32>(), index.parse::<usize>()) else {
        return;
    };
    if operation == "pin" {
        let _ = window.emit("launcher-pin", (revision, index));
    } else if operation == "run-as-admin" {
        let _ = window.emit("launcher-run-as-admin", (revision, index));
    } else if operation == "set-shortcut" {
        let _ = window.emit("launcher-set-shortcut", (revision, index));
    } else if let Some(action) = operation.strip_prefix("clipboard-") {
        let _ = window.emit("launcher-clipboard-item", (revision, index, action));
    } else if let Some(action) = operation.strip_prefix("recommendation-") {
        let state = window.state::<Mutex<Session>>();
        let result = change_recommendation_pin(&mut state.lock().unwrap(), revision, index, action);
        if let Err(error) = result {
            let _ = window.emit("launcher-menu-error", error);
        } else {
            let _ = window.emit("launcher-recommendations-changed", ());
        }
    } else if operation == "plugin-detail" {
        let invocation = {
            let state = window.state::<Mutex<Session>>();
            let state = state.lock().unwrap();
            state.search.row(revision, index).ok().and_then(|row| {
                if let Action::Plugin(invocation) = &row.action {
                    Some(invocation.clone())
                } else {
                    None
                }
            })
        };
        let plugins = window.state::<Mutex<plugins::Registry>>();
        let name = invocation
            .as_ref()
            .and_then(|call| plugins.lock().unwrap().plugin_name(call));
        if let Some(name) = name {
            let _ = window.emit("launcher-plugin-detail", name);
        } else {
            let _ = window.emit("launcher-menu-error", "找不到该插件");
        }
    } else if operation == "remove-recent" {
        let state = window.state::<Mutex<Session>>();
        let error = remove_recent(&mut state.lock().unwrap(), revision, index).err();
        let _ = window.emit("launcher-recent-removed", error);
    } else if operation == "file-location" {
        let target = {
            let state = window.state::<Mutex<Session>>();
            let state = state.lock().unwrap();
            state.search.row(revision, index).and_then(|row| {
                row.app_target()
                    .map(str::to_owned)
                    .ok_or("该应用没有可打开的文件位置".into())
            })
        };
        let window = window.clone();
        tauri::async_runtime::spawn_blocking(move || {
            match target.and_then(|target| platform::show_file_location(&target)) {
                Ok(()) => {
                    let _ = window.hide();
                }
                Err(error) => {
                    let _ = window.emit("launcher-menu-error", error);
                }
            }
        });
    } else if operation == "panel-pin" {
        let state = window.state::<Mutex<Session>>();
        let mut state = state.lock().unwrap();
        let outcome = state
            .search
            .row(revision, index)
            .and_then(|row| row.key.clone().ok_or("找不到固定项".into()))
            .and_then(|key| panel::toggle_pin(&mut state.prefs, &key));
        let message = outcome.map_or_else(
            |error| (error, true),
            |_| ("超级面板固定项已更新".into(), false),
        );
        let _ = window.emit("panel-pin-result", message);
    }
}
