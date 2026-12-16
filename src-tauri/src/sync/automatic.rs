use super::{
    binding, protocol::hex, sync_settings, PrivateSession, Provider, SyncManager, SyncResult,
};
use crate::app::session::Session;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    sync::Mutex,
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use tauri::{AppHandle, Emitter, Manager};

const AUTO_INTERVAL: Duration = Duration::from_secs(60);

#[derive(Clone, Deserialize, Serialize, PartialEq, Eq)]
pub struct AutoBinding {
    pub(super) provider: Provider,
    pub(super) key: String,
}

impl AutoBinding {
    fn is_private(&self) -> bool {
        self.provider == Provider::Private
    }

    pub(super) fn for_session(profile: &PrivateSession) -> Self {
        let digest = Sha256::digest(
            format!("{}\n{}", profile.server, profile.session.profile.username).as_bytes(),
        );
        Self {
            provider: Provider::Private,
            key: hex(&digest[..16]),
        }
    }
}

#[derive(Default)]
pub(super) struct AutoState {
    binding: Option<AutoBinding>,
    run_soon: bool,
    running: bool,
    conflict: Option<String>,
    error: Option<String>,
    last_success_at: Option<u64>,
}

#[derive(Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct AutoView {
    enabled: bool,
    awaiting_account: bool,
    running: bool,
    conflict: Option<String>,
    error: Option<String>,
    last_success_at: Option<u64>,
}

#[tauri::command]
pub fn sync_auto(
    app: AppHandle,
    enabled: Option<bool>,
) -> Result<AutoView, String> {
    let session = app.state::<Mutex<Session>>();
    let manager = app.state::<SyncManager>();
    if let Some(enabled) = enabled {
        let replacement = if enabled {
            Some(AutoBinding::for_session(&binding(&app)?))
        } else {
            None
        };
        let mut session = session.lock().unwrap();
        if enabled && session.prefs.sync_appearance.is_none() {
            return Err("外观设置尚未初始化".into());
        }
        if (enabled
            || session
                .prefs
                .auto_sync
                .as_ref()
                .is_some_and(AutoBinding::is_private))
            && session.prefs.auto_sync != replacement
        {
            session
                .prefs
                .update(|prefs| {
                    prefs.auto_sync = replacement;
                    prefs.auto_sync_conflict = None;
                })
                .map_err(|error| format!("无法保存自动同步设置：{error}"))?;
            *manager.automatic.lock().unwrap() = AutoState {
                run_soon: enabled,
                ..AutoState::default()
            };
            manager.wake.notify_one();
            drop(session);
            let _ = app.emit_to("main", "sync-auto-changed", ());
        }
    }

    let (configured, conflict) = {
        let session = session.lock().unwrap();
        (
            session.prefs.auto_sync.clone(),
            session.prefs.auto_sync_conflict.clone(),
        )
    };
    let Some(account) = configured.filter(AutoBinding::is_private) else {
        return Ok(AutoView::default());
    };
    let active = binding(&app)
        .is_ok_and(|profile| AutoBinding::for_session(&profile) == account);
    let mut view = AutoView {
        enabled: active,
        awaiting_account: !active,
        ..AutoView::default()
    };
    if view.enabled {
        view.conflict = conflict;
        let status = manager.automatic.lock().unwrap();
        if status.binding.as_ref() == Some(&account) {
            view.running = status.running;
            view.conflict = status.conflict.clone().or(view.conflict);
            view.error = status.error.clone();
            view.last_success_at = status.last_success_at;
        }
    }
    Ok(view)
}

pub fn start_background(app: AppHandle) {
    crate::app::supervise("自动同步", move || loop {
        sync_automatically(&app);
        let manager = app.state::<SyncManager>();
        let state = manager.automatic.lock().unwrap();
        let (mut state, _) = manager
            .wake
            .wait_timeout_while(state, AUTO_INTERVAL, |state| !state.run_soon)
            .unwrap();
        state.run_soon = false;
    });
}

fn sync_automatically(app: &AppHandle) {
    let account = {
        let session = app.state::<Mutex<Session>>();
        let session = session.lock().unwrap();
        if session.prefs.sync_appearance.is_none() || session.prefs.auto_sync_conflict.is_some() {
            return;
        }
        session.prefs.auto_sync.clone()
    };
    let Some(account) = account.filter(AutoBinding::is_private) else { return };
    let manager = app.state::<SyncManager>();
    let Ok(_running) = manager.running.try_lock() else {
        return;
    };
    {
        let status = manager.automatic.lock().unwrap();
        if status.binding.as_ref() == Some(&account) && status.conflict.is_some() {
            return;
        }
    }
    let Ok(profile) = binding(app) else {
        return;
    };
    if AutoBinding::for_session(&profile) != account {
        return;
    }
    if !record_status(app, &account, |status| {
        status.running = true;
    }) {
        return;
    }
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(||
        sync_settings(app, &profile, &account, None, true)))
        .unwrap_or_else(|_| Err("自动同步异常中止，请检查同步状态后重试".into()));
    record_result(app, &account, &result);
}

fn record_status(
    app: &AppHandle,
    account: &AutoBinding,
    update: impl FnOnce(&mut AutoState),
) -> bool {
    let session = app.state::<Mutex<Session>>();
    let mut state = session.lock().unwrap();
    if state.prefs.auto_sync.as_ref() != Some(account) {
        return false;
    }
    let manager = app.state::<SyncManager>();
    let mut status = manager.automatic.lock().unwrap();
    if status.binding.as_ref() != Some(account) {
        status.binding = Some(account.clone());
        status.running = false;
        status.conflict = state.prefs.auto_sync_conflict.clone();
        status.error = None;
        status.last_success_at = None;
    }
    update(&mut status);
    if state.prefs.auto_sync_conflict != status.conflict {
        if let Err(error) = state.prefs.update(|prefs| {
            prefs.auto_sync_conflict = status.conflict.clone();
        }) {
            status.error = Some(format!("无法保存同步冲突状态：{error}"));
        }
    }
    drop(status);
    drop(state);
    let _ = app.emit_to("main", "sync-auto-changed", ());
    true
}

pub(super) fn record_result(
    app: &AppHandle,
    account: &AutoBinding,
    result: &Result<SyncResult, String>,
) {
    record_status(app, account, |status| {
        status.running = false;
        match result {
            Ok(SyncResult::Conflict { revision }) => {
                status.conflict = Some(revision.clone());
                status.error = None;
            }
            Ok(_) => {
                status.conflict = None;
                status.error = None;
                status.last_success_at = Some(
                    SystemTime::now()
                        .duration_since(UNIX_EPOCH)
                        .unwrap_or_default()
                        .as_millis() as u64,
                );
            }
            Err(error) => {
                status.error = Some(error.clone());
            }
        }
    });
}
