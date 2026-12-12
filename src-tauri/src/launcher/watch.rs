use crate::{launcher::catalog, platform, app::session::Session};
use std::{
    os::windows::ffi::OsStrExt,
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

struct FolderChanges(Vec<HANDLE>);

impl FolderChanges {
    fn open() -> Self {
        let flags = FILE_NOTIFY_CHANGE_FILE_NAME | FILE_NOTIFY_CHANGE_DIR_NAME | FILE_NOTIFY_CHANGE_LAST_WRITE;
        let handles = platform::start_folders().into_iter().filter_map(|path| {
            let path: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
            let handle = unsafe { FindFirstChangeNotificationW(path.as_ptr(), 1, flags) };
            (handle != INVALID_HANDLE_VALUE).then_some(handle)
        }).collect();
        Self(handles)
    }

    fn wait(&mut self) -> bool {
        if self.0.is_empty() {
            thread::sleep(Duration::from_millis(u64::from(WAIT_MS)));
            return false;
        }
        let event = unsafe { WaitForMultipleObjects(self.0.len() as u32, self.0.as_ptr(), 0, WAIT_MS) };
        if event == WAIT_FAILED {
            self.close();
            return false;
        }
        let index = event.saturating_sub(WAIT_OBJECT_0) as usize;
        let Some(&handle) = self.0.get(index) else { return false };
        if unsafe { FindNextChangeNotification(handle) } == 0 {
            self.0.swap_remove(index);
            unsafe { FindCloseChangeNotification(handle) };
        }
        true
    }

    fn close(&mut self) {
        for handle in self.0.drain(..) {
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
    thread::spawn(move || {
        let changed = Arc::new(AtomicBool::new(false));
        let _packages = PackageChanges::open(&changed);
        let mut folders = FolderChanges::open();
        let now = Instant::now();
        // Rescan once after subscribing to cover changes during startup.
        let mut pending = Some((now, now));
        while app.get_webview_window("main").is_some() {
            let folder_changed = folders.wait();
            let package_changed = changed.swap(false, Ordering::Relaxed);
            let now = Instant::now();
            if folder_changed || package_changed {
                let (first, last) = pending.get_or_insert((now, now));
                *last = now;
                if now.duration_since(*first) < MAX_DELAY {
                    continue;
                }
            }
            if pending.is_some_and(|(first, last)| now.duration_since(last) >= QUIET || now.duration_since(first) >= MAX_DELAY) {
                pending = None;
                refresh_catalog(&app, CatalogRefresh::Changed);
            }
        }
    });
}

#[derive(Default)]
pub(crate) struct CatalogState {
    entries: Arc<[catalog::Entry]>,
    loading: bool,
    refreshing: bool,
    refresh_pending: bool,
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

    pub(crate) fn is_loading(&self) -> bool {
        self.loading
    }

    pub(crate) fn note(&self) -> Option<&str> {
        self.note.as_deref()
    }
}

const CATALOG_REFRESH_INTERVAL: Duration = Duration::from_secs(60);

pub(crate) enum CatalogRefresh {
    Periodic,
    Manual,
    Changed,
}

pub(crate) fn refresh_catalog(app: &AppHandle, reason: CatalogRefresh) {
    let state = app.state::<Mutex<Session>>();
    {
        let mut session = state.lock().unwrap();
        let index = &mut session.catalog;
        if index.refreshing {
            index.refresh_pending |= !matches!(reason, CatalogRefresh::Periodic);
            return;
        }
        if matches!(reason, CatalogRefresh::Periodic)
            && index.refreshed_at.is_some_and(|last| last.elapsed() < CATALOG_REFRESH_INTERVAL)
        {
            return;
        }
        index.refreshing = true;
        index.loading = matches!(reason, CatalogRefresh::Manual) || index.refreshed_at.is_none();
    }
    let app = app.clone();
    tauri::async_runtime::spawn_blocking(move || loop {
        let (entries, note) = catalog::load();
        let (notify, pending) = {
            let state = app.state::<Mutex<Session>>();
            let mut session = state.lock().unwrap();
            let index = &mut session.catalog;
            let changed = index.entries.as_ref() != entries.as_slice();
            let notify = index.loading || changed || index.note != note;
            if changed {
                index.entries = entries.into();
            }
            index.note = note;
            index.loading = false;
            let pending = std::mem::take(&mut index.refresh_pending);
            index.refreshing = pending;
            index.refreshed_at = Some(Instant::now());
            (notify, pending)
        };
        if notify {
            let _ = app.emit("catalog-loaded", ());
        }
        if !pending {
            break;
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
