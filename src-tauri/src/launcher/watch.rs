use crate::{launcher::catalog, platform, app::session::Session};
use std::{
    os::windows::ffi::OsStrExt,
    path::PathBuf,
    sync::{atomic::{AtomicBool, Ordering}, Arc, Mutex},
    thread,
    time::{Duration, Instant},
};
use tauri::{AppHandle, Emitter, Manager};
use windows::{
    ApplicationModel::{PackageCatalog, PackageInstallingEventArgs, PackageUninstallingEventArgs, PackageUpdatingEventArgs},
    Foundation::TypedEventHandler,
    Win32::System::WinRT::{RoInitialize, RoUninitialize, RO_INIT_MULTITHREADED},
};
use windows_sys::Win32::{
    Foundation::{HANDLE, INVALID_HANDLE_VALUE, WAIT_FAILED, WAIT_OBJECT_0},
    Storage::FileSystem::{
        FindCloseChangeNotification, FindFirstChangeNotificationW, FindNextChangeNotification,
        FILE_NOTIFY_CHANGE_DIR_NAME, FILE_NOTIFY_CHANGE_FILE_NAME, FILE_NOTIFY_CHANGE_LAST_WRITE,
    },
    System::Threading::WaitForMultipleObjects,
};

const WAIT_MS: u32 = 500;
const QUIET: Duration = Duration::from_secs(1);
const MAX_DELAY: Duration = Duration::from_secs(4);

struct FolderChanges {
    handles: Vec<HANDLE>,
    roots: Vec<PathBuf>,
}

impl FolderChanges {
    fn open() -> Self {
        let flags = FILE_NOTIFY_CHANGE_FILE_NAME | FILE_NOTIFY_CHANGE_DIR_NAME | FILE_NOTIFY_CHANGE_LAST_WRITE;
        let mut watcher = Self { handles: Vec::new(), roots: Vec::new() };
        for root in platform::start_folders() {
            let path: Vec<u16> = root.as_os_str().encode_wide().chain([0]).collect();
            let handle = unsafe { FindFirstChangeNotificationW(path.as_ptr(), 1, flags) };
            if handle != INVALID_HANDLE_VALUE {
                watcher.handles.push(handle);
                watcher.roots.push(root);
            }
        }
        watcher
    }

    fn wait(&mut self) -> Option<PathBuf> {
        if self.handles.is_empty() {
            thread::sleep(Duration::from_millis(u64::from(WAIT_MS)));
            return None;
        }
        let event = unsafe { WaitForMultipleObjects(self.handles.len() as u32, self.handles.as_ptr(), 0, WAIT_MS) };
        if event == WAIT_FAILED {
            self.close();
            return None;
        }
        let index = event.saturating_sub(WAIT_OBJECT_0) as usize;
        let Some(&handle) = self.handles.get(index) else { return None };
        let root = self.roots[index].clone();
        if unsafe { FindNextChangeNotification(handle) } == 0 {
            self.handles.swap_remove(index);
            self.roots.swap_remove(index);
            unsafe { FindCloseChangeNotification(handle) };
        }
        Some(root)
    }

    fn close(&mut self) {
        self.roots.clear();
        for handle in self.handles.drain(..) {
            unsafe { FindCloseChangeNotification(handle) };
        }
    }
}

impl Drop for FolderChanges {
    fn drop(&mut self) {
        self.close();
    }
}

struct PackageChanges {
    catalog: Option<PackageCatalog>,
    installing: Option<i64>,
    updating: Option<i64>,
    uninstalling: Option<i64>,
}

impl PackageChanges {
    fn open(changed: &Arc<AtomicBool>) -> Option<Self> {
        unsafe { RoInitialize(RO_INIT_MULTITHREADED) }.ok()?;
        let mut watcher = Self { catalog: None, installing: None, updating: None, uninstalling: None };
        let catalog = PackageCatalog::OpenForCurrentUser().ok()?;
        let flag = Arc::clone(changed);
        watcher.installing = catalog.PackageInstalling(&TypedEventHandler::<PackageCatalog, PackageInstallingEventArgs>::new(move |_, args| {
            if args.as_ref().is_some_and(|args| args.IsComplete().unwrap_or(false)) {
                flag.store(true, Ordering::Relaxed);
            }
            Ok(())
        })).ok();
        let flag = Arc::clone(changed);
        watcher.updating = catalog.PackageUpdating(&TypedEventHandler::<PackageCatalog, PackageUpdatingEventArgs>::new(move |_, args| {
            if args.as_ref().is_some_and(|args| args.IsComplete().unwrap_or(false)) {
                flag.store(true, Ordering::Relaxed);
            }
            Ok(())
        })).ok();
        let flag = Arc::clone(changed);
        watcher.uninstalling = catalog.PackageUninstalling(&TypedEventHandler::<PackageCatalog, PackageUninstallingEventArgs>::new(move |_, args| {
            if args.as_ref().is_some_and(|args| args.IsComplete().unwrap_or(false)) {
                flag.store(true, Ordering::Relaxed);
            }
            Ok(())
        })).ok();
        watcher.catalog = Some(catalog);
        Some(watcher)
    }
}

impl Drop for PackageChanges {
    fn drop(&mut self) {
        if let Some(catalog) = self.catalog.take() {
            if let Some(token) = self.installing { let _ = catalog.RemovePackageInstalling(token); }
            if let Some(token) = self.updating { let _ = catalog.RemovePackageUpdating(token); }
            if let Some(token) = self.uninstalling { let _ = catalog.RemovePackageUninstalling(token); }
        }
        unsafe { RoUninitialize() };
    }
}

pub fn start(app: AppHandle) {
    crate::app::supervise("应用目录监听", move || {
        let changed = Arc::new(AtomicBool::new(false));
        let _packages = PackageChanges::open(&changed);
        let mut folders = FolderChanges::open();
        let now = Instant::now();
        // Rescan once after subscribing to cover changes during startup.
        let mut pending = Some((now, now));
        let mut packages_changed = false;
        let mut dirty = platform::start_folders();
        while app.get_webview_window("main").is_some() {
            let folder_changed = folders.wait();
            let package_changed = changed.swap(false, Ordering::Relaxed);
            let now = Instant::now();
            packages_changed |= package_changed;
            if folder_changed.is_some() || package_changed {
                if let Some(root) = folder_changed {
                    if !dirty.contains(&root) { dirty.push(root); }
                }
                let (first, last) = pending.get_or_insert((now, now));
                *last = now;
                if now.duration_since(*first) < MAX_DELAY {
                    continue;
                }
            }
            if pending.is_some_and(|(first, last)| now.duration_since(last) >= QUIET || now.duration_since(first) >= MAX_DELAY) {
                pending = None;
                let reason = if std::mem::take(&mut packages_changed) {
                    dirty.clear();
                    CatalogRefresh::Packages
                } else { CatalogRefresh::Folders(std::mem::take(&mut dirty)) };
                refresh_catalog(&app, reason);
            }
        }
    });
}

#[derive(Default)]
pub(crate) struct CatalogState {
    entries: Arc<[catalog::Entry]>,
    loading: bool,
    refreshing: bool,
    refresh_pending: Option<CatalogRefresh>,
    shortcuts: Option<catalog::ShortcutIndex>,
    refreshed_at: Option<Instant>,
    note: Option<String>,
}

impl CatalogState {
    pub(crate) fn snapshot(&self) -> Arc<[catalog::Entry]> {
        Arc::clone(&self.entries)
    }

    pub(crate) fn entries(&self) -> &[catalog::Entry] {
        &self.entries
    }

    pub(super) fn take_shortcuts(&mut self) -> Option<catalog::ShortcutIndex> {
        self.shortcuts.take()
    }

    pub(crate) fn is_loading(&self) -> bool {
        self.loading
    }

    pub(crate) fn note(&self) -> Option<&str> {
        self.note.as_deref()
    }
}

const CATALOG_REFRESH_INTERVAL: Duration = Duration::from_secs(60);

// Coalescing must never downgrade a requested rebuild to a folder check.
#[derive(PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum CatalogRefresh {
    Folders(Vec<PathBuf>),
    Periodic,
    Changed,
    Packages,
    Manual,
}

impl CatalogRefresh {
    fn merge(self, incoming: Self) -> Self {
        match (self, incoming) {
            (Self::Folders(mut roots), Self::Folders(more)) => {
                for root in more {
                    if !roots.contains(&root) { roots.push(root); }
                }
                Self::Folders(roots)
            }
            (current, next) => current.max(next),
        }
    }
}

pub(crate) fn refresh_catalog(app: &AppHandle, mut reason: CatalogRefresh) {
    let state = app.state::<Mutex<Session>>();
    let shortcuts = {
        let mut session = state.lock().unwrap();
        let index = &mut session.catalog;
        if index.refreshing {
            if reason != CatalogRefresh::Periodic {
                index.refresh_pending = Some(match index.refresh_pending.take() {
                    Some(pending) => pending.merge(reason),
                    None => reason,
                });
            }
            return;
        }
        if reason == CatalogRefresh::Periodic
            && index.refreshed_at.is_some_and(|last| last.elapsed() < CATALOG_REFRESH_INTERVAL)
        {
            return;
        }
        index.refreshing = true;
        index.loading = reason == CatalogRefresh::Manual || index.refreshed_at.is_none();
        // A cache loaded from disk must be reconciled against ALL roots before
        // a scoped update is safe, including the first refresh after sleep.
        if index.shortcuts.is_none() { reason = reason.max(CatalogRefresh::Periodic); }
        index.take_shortcuts()
    };
    let app = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let cold = shortcuts.is_none();
        let mut shortcuts = shortcuts.unwrap_or_else(catalog::ShortcutIndex::read);
        if cold && reason == CatalogRefresh::Periodic {
            if let Some((entries, note)) = catalog::restore(&mut shortcuts) {
                let state = app.state::<Mutex<Session>>();
                let mut session = state.lock().unwrap();
                if session.catalog.entries.is_empty() {
                    session.catalog.entries = entries.into();
                    session.catalog.note = note;
                    drop(session);
                    let _ = app.emit("catalog-loaded", ());
                }
            }
        }
        loop {
            let force = matches!(reason, CatalogRefresh::Manual | CatalogRefresh::Packages);
            if force { platform::icons::release_cache(); }
            let roots = match &reason {
                CatalogRefresh::Folders(roots) => Some(roots.as_slice()),
                _ => None,
            };
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(||
                catalog::refresh(&mut shortcuts, roots, force)));
            let Ok(result) = result else {
                let state = app.state::<Mutex<Session>>();
                let mut session = state.lock().unwrap();
                let index = &mut session.catalog;
                index.loading = false;
                index.refreshing = false;
                index.note = Some("应用索引更新中断，请手动刷新".into());
                let pending = index.refresh_pending.take();
                drop(session);
                let _ = app.emit("catalog-loaded", ());
                if let Some(reason) = pending { refresh_catalog(&app, reason); }
                return;
            };
            let state = app.state::<Mutex<Session>>();
            let mut session = state.lock().unwrap();
            let sleeping = session.window.low_memory;
            let index = &mut session.catalog;
            let mut notify = force;
            if let Some((entries, note)) = result {
                let changed = index.entries.as_ref() != entries.as_slice();
                notify |= index.loading || changed || index.note != note || roots.is_some();
                if changed { index.entries = entries.into(); }
                index.note = note;
                index.refreshed_at = Some(Instant::now());
            }
            index.loading = false;
            if let Some(pending) = index.refresh_pending.take() {
                reason = pending;
            } else {
                index.refreshing = false;
                if !sleeping { index.shortcuts = Some(shortcuts); }
                drop(session);
                if notify { let _ = app.emit("catalog-loaded", ()); }
                break;
            }
            drop(session);
            if notify { let _ = app.emit("catalog-loaded", ()); }
        }
    });
}

#[tauri::command]
pub(crate) fn reload(app: AppHandle) {
    refresh_catalog(&app, CatalogRefresh::Manual);
}

pub(crate) fn refresh_while_visible(app: AppHandle) {
    std::thread::spawn(move || loop {
        std::thread::sleep(Duration::from_secs(15));
        let Some(window) = app.get_webview_window("main") else { break };
        if window.is_visible().unwrap_or(false) {
            refresh_catalog(&app, CatalogRefresh::Periodic);
        }
    });
}

#[test]
fn queued_changes_keep_all_roots_and_explicit_rebuilds() {
    use CatalogRefresh::*;
    let first = PathBuf::from("first");
    let second = PathBuf::from("second");
    let changes = Folders(vec![first.clone()]).merge(Folders(vec![first.clone(), second.clone()]));
    assert!(changes == Folders(vec![first, second]));
    assert!(changes.merge(Packages) == Packages);
    assert!(Manual.merge(Folders(vec![])) == Manual);
}
