mod installed;

use crate::platform;
use everything_ipc::{
    wm::{IpcError, RequestFlags, Sort},
    IpcWindow,
};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::{Cursor, Read},
    os::windows::io::AsRawHandle,
    path::{Component, Path, PathBuf, Prefix},
    process::{Child, Command},
    sync::{atomic::{AtomicBool, AtomicUsize, Ordering}, Mutex},
    thread,
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Foundation::{WAIT_OBJECT_0, WAIT_TIMEOUT},
    Storage::FileSystem::{GetDriveTypeW, GetLogicalDrives, GetVolumeInformationW, FILE_ATTRIBUTE_DIRECTORY},
    System::Threading::WaitForSingleObject,
    UI::{
        Shell::{
            FOLDERID_Desktop, FOLDERID_Documents, FOLDERID_Downloads, FOLDERID_Music,
            FOLDERID_Pictures, FOLDERID_Videos,
        },
        WindowsAndMessaging::{
            AllowSetForegroundWindow, GetWindowThreadProcessId, PostMessageW, SendMessageTimeoutW,
            SMTO_ABORTIFHUNG, WM_COMMAND, WM_NULL, WM_USER,
        },
    },
};

const PORTABLE_VERSION: &str = "1.4.1.1032";
const PORTABLE: &[u8] = include_bytes!("../../resources/Everything-1.4.1.1032.x64.zip");
const LICENSE: &[u8] = include_bytes!("../../../licenses/Everything-LICENSE.txt");
const PAGE_SIZE: u32 = 60;
const QUERY_TIMEOUT: Duration = Duration::from_millis(1500);
const START_TIMEOUT: Duration = Duration::from_secs(8);
static WINDOW_OPEN: AtomicBool = AtomicBool::new(false);
static WINDOW_SESSION: AtomicUsize = AtomicUsize::new(0);
static LAST_RECOVERY: Mutex<Option<Instant>> = Mutex::new(None);
static OWNED_ENGINE: Mutex<Option<OwnedEngine>> = Mutex::new(None);
// Track only the startup of a desktop installation. Never stop it or change its settings.
static INSTALLED_START: Mutex<Option<(Child, Instant)>> = Mutex::new(None);
const DRIVE_REMOVABLE: u32 = 2;
const DRIVE_FIXED: u32 = 3;
const EVERYTHING_IPC_EXIT: usize = 4;
const EVERYTHING_IPC_IS_NTFS_DRIVE_INDEXED: usize = 400;
const EVERYTHING_IPC_IS_DB_LOADED: usize = 401;
const EVERYTHING_TRAY_OPTIONS: usize = 40005;

struct OwnedEngine {
    child: Child,
    starting: Option<Instant>,
    ntfs: bool,
}

impl OwnedEngine {
    fn owns(&self, engine: &IpcWindow) -> bool {
        let mut pid = 0;
        unsafe { GetWindowThreadProcessId(engine.hwnd().0, &mut pid) };
        pid == self.child.id() && unsafe { WaitForSingleObject(self.child.as_raw_handle(), 0) } == WAIT_TIMEOUT
    }

    fn stop(&self, engine: &IpcWindow) -> Result<(), String> {
        if !self.owns(engine) {
            return Err("正在使用外部 Everything，请在该程序的索引设置中添加磁盘".into());
        }
        // Ask Everything to flush its index and settings before exiting.
        if unsafe { PostMessageW(engine.hwnd().0, WM_USER, EVERYTHING_IPC_EXIT, 0) } == 0
            || unsafe { WaitForSingleObject(self.child.as_raw_handle(), 15_000) } != WAIT_OBJECT_0
        {
            return Err("内置 Everything 未能及时退出，请稍后重试".into());
        }
        Ok(())
    }
}

pub(super) fn window_opening() {
    WINDOW_OPEN.store(true, Ordering::Release);
    WINDOW_SESSION.fetch_add(1, Ordering::AcqRel);
}

fn ensure_open() -> Result<(), String> {
    if WINDOW_OPEN.load(Ordering::Acquire) { Ok(()) } else { Err("本地搜索窗口已关闭".into()) }
}

pub(crate) fn window_closed() {
    let session = WINDOW_SESSION.load(Ordering::Acquire);
    WINDOW_OPEN.store(false, Ordering::Release);
    tauri::async_runtime::spawn_blocking(move || stop_if_closed(Some(session)));
}

pub(crate) fn shutdown() {
    WINDOW_OPEN.store(false, Ordering::Release);
    // The runtime may stop background tasks as soon as the exit callback returns.
    stop_if_closed(None);
}

fn stop_if_closed(session: Option<usize>) {
    // Closing immediately after launch can precede creation of the IPC window.
    let deadline = Instant::now() + START_TIMEOUT;
    let scan_deadline = Instant::now() + Duration::from_secs(30 * 60);
    let cancelled = || WINDOW_OPEN.load(Ordering::Acquire)
        || session.is_some_and(|id| id != WINDOW_SESSION.load(Ordering::Acquire));
    while !cancelled() {
        let mut owned = OWNED_ENGINE.lock().unwrap();
        let Some(process) = owned.as_ref() else { return };
        if let Some(engine) = IpcWindow::with_instance(None).filter(|window| process.owns(window)) {
            // Only defer a window close. App shutdown must request a save immediately.
            if session.is_some() && Instant::now() < scan_deadline
                && matches!(engine_message(&engine, WM_USER, EVERYTHING_IPC_IS_DB_LOADED), Ok(0) | Err(_))
            {
                drop(owned);
                thread::sleep(Duration::from_secs(3));
                continue;
            }
            if cancelled() { return; }
            match process.stop(&engine) {
                Ok(()) => *owned = None,
                Err(error) => eprintln!("{error}"),
            }
            return;
        }
        if unsafe { WaitForSingleObject(process.child.as_raw_handle(), 50) } == WAIT_OBJECT_0 {
            *owned = None;
            return;
        }
        if Instant::now() >= deadline {
            eprintln!("内置 Everything 未就绪，无法发送退出请求");
            return;
        }
    }
}

pub(crate) fn drives() -> Vec<char> {
    let mask = unsafe { GetLogicalDrives() };
    (0..26)
        .filter(|index| mask & (1u32 << *index) != 0)
        .map(|index| char::from(b'A' + index))
        .collect()
}

fn drive_root(letter: char) -> Result<String, String> {
    if !letter.is_ascii_alphabetic() {
        return Err("磁盘盘符无效".into());
    }
    Ok(format!("{}:\\", letter.to_ascii_uppercase()))
}

fn drive_type(root: &str) -> u32 {
    let root: Vec<_> = root.encode_utf16().chain([0]).collect();
    unsafe { GetDriveTypeW(root.as_ptr()) }
}

fn is_fixed_ntfs(root: &str) -> bool {
    if drive_type(root) != DRIVE_FIXED { return false; }
    let root: Vec<_> = root.encode_utf16().chain([0]).collect();
    let mut name = [0u16; 32];
    let ok = unsafe {
        GetVolumeInformationW(
            root.as_ptr(), std::ptr::null_mut(), 0, std::ptr::null_mut(), std::ptr::null_mut(),
            std::ptr::null_mut(), name.as_mut_ptr(), name.len() as u32,
        )
    };
    ok != 0 && name.iter().copied().take_while(|&c| c != 0).eq("NTFS".encode_utf16())
}

fn folder_value(path: &str) -> String {
    format!("\"{}\"", path.replace('\\', "\\\\"))
}

fn default_config(ntfs: bool) -> String {
    let folders: Vec<_> = [
        FOLDERID_Desktop,
        FOLDERID_Documents,
        FOLDERID_Downloads,
        FOLDERID_Pictures,
        FOLDERID_Music,
        FOLDERID_Videos,
    ]
    .iter()
    .filter(|_| !ntfs)
    .filter_map(platform::folder)
    .filter(|path| {
        let Some(Component::Prefix(prefix)) = path.components().next() else {
            return false;
        };
        let (Prefix::Disk(letter) | Prefix::VerbatimDisk(letter)) = prefix.kind() else {
            return false;
        };
        let root = format!("{}:\\", char::from(letter));
        // The portable engine uses recursive folder scans without the Everything service.
        path.has_root() && path.parent().is_some() && drive_type(&root) == DRIVE_FIXED && path.is_dir()
    })
    .map(|folder| folder_value(&folder.to_string_lossy()))
    .collect();
    format!(
        concat!(
            "\u{feff}[Everything]\r\napp_data=0\r\nrun_as_admin=0\r\nrun_in_background=1\r\ncheck_for_updates_on_startup=0\r\n",
            "show_tray_icon=0\r\n",
            "auto_include_fixed_volumes={}\r\nauto_include_removable_volumes=0\r\n",
            "auto_include_fixed_refs_volumes=0\r\nauto_include_removable_refs_volumes=0\r\n",
            "exclude_list_enabled=1\r\n",
            "exclude_folders=*\\AppData\\Local\\Packages\\*\\LocalState\\rootfs;*\\AppData\\Local\\Docker\\wsl;\\\\wsl.localhost;\\\\wsl$\r\n",
            "folders={}\r\nfolder_monitor_changes={}\r\nfolder_update_rescan_asap=0\r\n"
        ),
        u8::from(ntfs),
        folders.join(","),
        vec!["1"; folders.len()].join(","),
    )
}

fn prepare_runtime(ntfs: bool) -> Result<(PathBuf, PathBuf), String> {
    let directory = platform::config_dir()
        .map_err(|error| error.to_string())?
        .join("everything");
    let runtime = directory.join("runtime").join(PORTABLE_VERSION);
    fs::create_dir_all(&runtime).map_err(|error| error.to_string())?;
    let executable = runtime.join("Everything.exe");
    let language = runtime.join("Everything.lng");
    if !executable.is_file() || !language.is_file() {
        let mut archive =
            zip::ZipArchive::new(Cursor::new(PORTABLE)).map_err(|error| error.to_string())?;
        for (name, destination) in [
            ("everything.exe", &executable),
            ("Everything.lng", &language),
        ] {
            if destination.is_file() {
                continue;
            }
            let mut bytes = Vec::new();
            archive
                .by_name(name)
                .map_err(|error| error.to_string())?
                .read_to_end(&mut bytes)
                .map_err(|error| error.to_string())?;
            platform::atomic_write(destination, &bytes).map_err(|error| error.to_string())?;
        }
    }
    let license = runtime.join("LICENSE.txt");
    if !license.is_file() {
        platform::atomic_write(&license, LICENSE).map_err(|error| error.to_string())?;
    }
    // Keep folder scans and NTFS indexing separate. Older profiles may contain entire
    // drives as folders; carrying them across would scan those drives twice.
    let directory = if ntfs { directory.join("ntfs") } else { directory };
    fs::create_dir_all(&directory).map_err(|error| error.to_string())?;
    let config = directory.join("Everything.ini");
    if !config.is_file() {
        platform::atomic_write(&config, default_config(ntfs).as_bytes())
            .map_err(|error| error.to_string())?;
    }
    Ok((executable, directory))
}

fn hide_tray_icon(config: &str) -> Result<String, String> {
    let mut updated = String::with_capacity(config.len() + 24);
    let mut in_section = false;
    let mut insert_at = None;
    let mut found = false;
    for line in config.split_inclusive('\n') {
        let setting = line.trim_end_matches(['\r', '\n']);
        let key = setting.trim_start_matches('\u{feff}').trim();
        if key.starts_with('[') {
            in_section = key.eq_ignore_ascii_case("[Everything]");
            if in_section { insert_at = Some(updated.len() + line.len()); }
        }
        if in_section && key.split_once('=').is_some_and(|(name, _)| name.trim().eq_ignore_ascii_case("show_tray_icon")) {
            updated.push_str("show_tray_icon=0");
            updated.push_str(&line[setting.len()..]);
            found = true;
        } else {
            updated.push_str(line);
        }
    }
    if !found {
        let offset = insert_at.ok_or("找不到内置 Everything 的配置段")?;
        let newline = if config.contains("\r\n") { "\r\n" } else { "\n" };
        let prefix = if config[..offset].ends_with('\n') { "" } else { newline };
        updated.insert_str(offset, &format!("{prefix}show_tray_icon=0{newline}"));
    }
    Ok(updated)
}

#[test]
fn hide_tray_icon_preserves_existing_index_settings() {
    let old = "\u{feff}[Everything]\r\nfolders=\"D:\\\\资料\"\r\nshow_tray_icon=1\r\n[Other]\r\nshow_tray_icon=1";
    let hidden = hide_tray_icon(old).unwrap();
    assert_eq!(hidden, old.replacen("show_tray_icon=1", "show_tray_icon=0", 1));
    assert_eq!(hide_tray_icon(&hidden).unwrap(), hidden);
}

#[test]
fn hide_tray_icon_adds_missing_key_only_in_everything_section() {
    let old = "; comment\n[Everything]\nfolders=\n[Other]\nshow_tray_icon=1\n";
    assert_eq!(hide_tray_icon(old).unwrap(), old.replace("folders=", "show_tray_icon=0\nfolders="));
    assert!(hide_tray_icon("[Other]\nshow_tray_icon=1").is_err());
}

fn spawn(executable: &Path, directory: &Path, ntfs: bool) -> Result<OwnedEngine, String> {
    let path = directory.join("Everything.ini");
    let config = fs::read_to_string(&path).map_err(|error| format!("无法读取索引设置：{error}"))?;
    let hidden = hide_tray_icon(&config)?;
    if hidden != config {
        platform::atomic_write(&path, hidden.as_bytes()).map_err(|error| format!("无法隐藏内置 Everything 托盘图标：{error}"))?;
    }
    ensure_open()?;
    let child = Command::new(executable)
        .arg("-config")
        .arg(path)
        .arg("-db")
        .arg(directory.join("Everything.db"))
        .args(["-first-instance", "-startup"])
        .current_dir(directory)
        .spawn()
        .map_err(|error| format!("无法启动 Everything：{error}"))?;
    Ok(OwnedEngine { child, starting: Some(Instant::now()), ntfs })
}

pub(crate) fn open_setup() -> Result<(), String> {
    let mut engine = connect()?;
    for _ in 0..12 {
        if engine.is_some() {
            break;
        }
        thread::sleep(Duration::from_millis(100));
        engine = connect()?;
    }
    let engine = engine.ok_or("Everything 正在启动，请稍后再打开索引设置")?;
    ensure_open()?;
    engine_message(&engine, WM_NULL, 0)?;
    let hwnd = engine.hwnd().0;
    let mut pid = 0;
    // Ask the tray window for its Options dialog without creating an unfiltered search window.
    unsafe {
        GetWindowThreadProcessId(hwnd, &mut pid);
        if pid != 0 {
            AllowSetForegroundWindow(pid);
        }
        if PostMessageW(hwnd, WM_COMMAND, EVERYTHING_TRAY_OPTIONS, 0) == 0 {
            return Err("无法打开索引设置，请稍后重试".into());
        }
    }
    Ok(())
}

fn engine_message(engine: &IpcWindow, message: u32, command: usize) -> Result<usize, String> {
    engine_request(engine, message, command, 0)
}

fn engine_request(engine: &IpcWindow, message: u32, command: usize, argument: isize) -> Result<usize, String> {
    let mut result = 0;
    let delivered = unsafe {
        SendMessageTimeoutW(
            engine.hwnd().0, message, command, argument, SMTO_ABORTIFHUNG,
            QUERY_TIMEOUT.as_millis() as u32, &mut result,
        )
    };
    if delivered == 0 {
        return Err("Everything 暂无响应，请稍后重试".into());
    }
    Ok(result)
}

fn include_drive(config: &str, root: &str) -> Result<Option<String>, String> {
    let folders = config.lines()
        .find_map(|line| line.strip_prefix("folders="))
        .ok_or("找不到内置 Everything 的文件夹索引设置")?;
    if folders.split(',').any(|folder| {
        folder.trim().trim_matches('"').trim_end_matches('\\')
            .eq_ignore_ascii_case(root.trim_end_matches('\\'))
    }) {
        return Ok(None);
    }

    let mut updated = String::with_capacity(config.len() + 64);
    for line in config.split_inclusive('\n') {
        let setting = line.trim_end_matches(['\r', '\n']);
        updated.push_str(setting);
        if let Some((name, value)) = setting.split_once('=') {
            let append = match name {
                "folders" => folder_value(root),
                "folder_monitor_changes" if !value.is_empty() => "1".into(),
                "folder_buffer_size_list" if !value.is_empty() => "65536".into(),
                "folder_rescan_if_full_list" | "folder_update_days" if !value.is_empty() => "0".into(),
                "folder_update_types" if !value.is_empty() => "2".into(),
                "folder_update_ats" if !value.is_empty() => "3".into(),
                "folder_update_intervals" if !value.is_empty() => "6".into(),
                "folder_update_interval_types" if !value.is_empty() => "1".into(),
                _ => String::new(),
            };
            if !append.is_empty() {
                if !value.is_empty() {
                    updated.push(',');
                }
                updated.push_str(&append);
            }
        }
        updated.push_str(&line[setting.len()..]);
    }
    Ok(Some(updated))
}

pub(crate) fn index_drive(letter: char) -> Result<bool, String> {
    let root = drive_root(letter)?;
    if !matches!(drive_type(&root), DRIVE_FIXED | DRIVE_REMOVABLE) {
        return Err("此盘符不是可用的本地磁盘，请在「索引设置」中配置".into());
    }
    let mut owned = OWNED_ENGINE.lock().unwrap();
    ensure_open()?;
    let engine = IpcWindow::new();
    if let Some(window) = &engine {
        if !owned.as_ref().is_some_and(|process| process.owns(window)) {
            return Err("正在使用外部 Everything，请在该程序的索引设置中添加磁盘".into());
        }
        let drive_index = letter.to_ascii_uppercase() as isize - 'A' as isize;
        if engine_request(window, WM_USER, EVERYTHING_IPC_IS_NTFS_DRIVE_INDEXED, drive_index)? != 0 {
            return Err(format!("{letter}: 盘已启用 NTFS 索引，无需再按文件夹扫描。"));
        }
    } else {
        return Err("Everything 尚未就绪，请重新搜索后再添加磁盘".into());
    }
    let ntfs = owned.as_ref().is_some_and(|process| process.ntfs);
    let (executable, directory) = prepare_runtime(ntfs)?;
    let config_path = directory.join("Everything.ini");
    let read = || fs::read_to_string(&config_path).map_err(|error| format!("无法读取索引设置：{error}"));
    if include_drive(&read()?, &root)?.is_none() {
        return Ok(false);
    }
    if let (Some(engine), Some(process)) = (engine, owned.as_ref()) {
        process.stop(&engine)?;
        *owned = None;
    }
    let update = (|| {
        let Some(config) = include_drive(&read()?, &root)? else {
            return Ok(false);
        };
        platform::atomic_write(&config_path, config.as_bytes())
            .map_err(|error| format!("无法保存索引设置：{error}"))?;
        Ok::<_, String>(true)
    })();
    if !WINDOW_OPEN.load(Ordering::Acquire) { return update; }
    let restart = spawn(&executable, &directory, ntfs).map(|process| *owned = Some(process));
    update.and_then(|updated| restart.map(|()| updated))
}

fn connect() -> Result<Option<IpcWindow>, String> {
    connect_with(start_engine)
}

fn connect_with(
    start: impl FnOnce() -> Result<Option<OwnedEngine>, String>,
) -> Result<Option<IpcWindow>, String> {
    let mut owned = OWNED_ENGINE.lock().unwrap();
    ensure_open()?;
    if let Some(engine) = IpcWindow::new() {
        *INSTALLED_START.lock().unwrap() = None;
        if let Some(process) = owned.as_mut().filter(|process| process.owns(&engine)) {
            process.starting = None;
        }
        return Ok(Some(engine));
    }
    if let Some(process) = owned.as_mut() {
        if let Some(status) = process.child.try_wait().map_err(|error| format!("无法读取 Everything 启动状态：{error}"))? {
            let starting = process.starting.is_some();
            *owned = None;
            let mut recovery = LAST_RECOVERY.lock().unwrap();
            if recovery.is_some_and(|at| at.elapsed() < Duration::from_secs(15)) {
                return Err(format!("内置 Everything 反复退出（{status}），请稍后点击「搜索」重试"));
            }
            *recovery = Some(Instant::now());
            crate::settings::debug::push_debug_log(if starting { "内置 Everything 启动中断，正在重试" } else { "Everything 已退出，正在重新连接" });
        } else if process.starting.is_some_and(|started| started.elapsed() >= START_TIMEOUT) {
            return Err("内置 Everything 启动超时，请关闭本地搜索窗口后重试".into());
        } else {
            return Ok(None);
        }
    }
    *owned = start()?;
    Ok(None)
}

fn start_engine() -> Result<Option<OwnedEngine>, String> {
    let mut pending = INSTALLED_START.lock().unwrap();
    if let Some((child, started)) = pending.as_mut() {
        if matches!(child.try_wait(), Ok(None)) {
            if started.elapsed() < START_TIMEOUT { return Ok(None); }
            return Err("已安装的 Everything 仍未就绪，请检查其启动提示或稍后重试".into());
        }
        // The registered program exited before creating an IPC window.
        *pending = None;
    } else if let Some(child) = installed::start() {
        *pending = Some((child, Instant::now()));
        return Ok(None);
    }
    let ntfs = installed::service_running();
    let (executable, directory) = prepare_runtime(ntfs)
        .map_err(|error| format!("无法准备内置 Everything：{error}"))?;
    spawn(&executable, &directory, ntfs).map(Some)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum Category {
    All,
    Folders,
    Files,
    Excel,
    Word,
    Presentation,
    Pdf,
    Image,
    Video,
    Audio,
    Archive,
    Dll,
}

impl Category {
    fn filter(self) -> &'static str {
        match self {
            Self::All => "",
            Self::Folders => "folder:",
            Self::Files => "file:",
            Self::Excel => "file: ext:xls;xlsx;xlsm;xlsb;csv;ods",
            Self::Word => "file: ext:doc;docx;docm;rtf;odt",
            Self::Presentation => "file: ext:ppt;pptx;pptm;pps;ppsx;odp",
            Self::Pdf => "file: ext:pdf",
            Self::Image => "file: ext:jpg;jpeg;png;gif;webp;avif;bmp;ico;tif;tiff;heic;svg",
            Self::Video => "file: ext:mp4;mkv;avi;mov;wmv;webm;flv;m4v;mpeg;mpg",
            Self::Audio => "file: ext:mp3;flac;wav;aac;m4a;ogg;opus;wma",
            Self::Archive => "file: ext:zip;rar;7z;tar;gz;bz2;xz;cab",
            Self::Dll => "file: ext:dll",
        }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum Order {
    ModifiedNewest,
    ModifiedOldest,
    NameAscending,
    NameDescending,
    SizeLargest,
    SizeSmallest,
}

impl From<Order> for Sort {
    fn from(order: Order) -> Self {
        match order {
            Order::ModifiedNewest => Self::DateModifiedDescending,
            Order::ModifiedOldest => Self::DateModifiedAscending,
            Order::NameAscending => Self::NameAscending,
            Order::NameDescending => Self::NameDescending,
            Order::SizeLargest => Self::SizeDescending,
            Order::SizeSmallest => Self::SizeAscending,
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct FileMatch {
    name: String,
    path: String,
    directory: bool,
    size: Option<u64>,
    modified_at: Option<i64>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
enum FilePageStatus {
    Starting,
    Indexing,
    Unresponsive,
    Indexed,
    QueryTimeout,
    Ready,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct FilePage {
    rows: Vec<FileMatch>,
    total: usize,
    page_size: u32,
    status: FilePageStatus,
    drive_empty: bool,
    suggest_ntfs: bool,
    can_index_drive: bool,
}

impl FilePage {
    fn pending(status: FilePageStatus) -> Self {
        Self {
            rows: Vec::new(), total: 0, page_size: PAGE_SIZE, status,
            drive_empty: false, suggest_ntfs: false, can_index_drive: false,
        }
    }
}

pub(crate) fn search(
    text: &str,
    drive: Option<char>,
    category: Category,
    order: Order,
    page: u32,
    index_only: bool,
) -> Result<FilePage, String> {
    let text = text.trim();
    if text.len() > 1024 || text.contains('\0') {
        return Err("文件搜索词过长或包含无效字符".into());
    }
    let drive_filter = drive.map(drive_root).transpose()?.unwrap_or_default();
    let filter = [drive_filter.as_str(), category.filter()]
        .into_iter()
        .filter(|value| !value.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    let search = if filter.is_empty() {
        text.to_owned()
    } else if text.is_empty() {
        filter
    } else {
        format!("{filter} <{text}>")
    };
    let Some(engine) = connect()? else {
        return Ok(FilePage::pending(FilePageStatus::Starting));
    };
    let result = query(&engine, search, drive_filter, order, page, index_only);
    // Retry only a lost IPC window. A slow but live instance must not be restarted.
    if (result.is_err() || matches!(&result, Ok(page) if matches!(page.status,
        FilePageStatus::Unresponsive | FilePageStatus::QueryTimeout)))
        && IpcWindow::new().is_none() {
        ensure_open()?;
        connect()?;
        return Ok(FilePage::pending(FilePageStatus::Starting));
    }
    result
}

fn query(engine: &IpcWindow, search: String, drive_filter: String, order: Order, page: u32, index_only: bool)
    -> Result<FilePage, String> {
    match engine_message(engine, WM_USER, EVERYTHING_IPC_IS_DB_LOADED) {
        Err(_) => return Ok(FilePage::pending(FilePageStatus::Unresponsive)),
        Ok(0) => return Ok(FilePage::pending(FilePageStatus::Indexing)),
        Ok(_) if index_only => return Ok(FilePage::pending(FilePageStatus::Indexed)),
        Ok(_) => {}
    }
    let client = engine.wm_client().map_err(|error| format!("无法连接 Everything：{error}"))?;
    let entries = match client
        .query_wait(&search)
        .request_flags(
            RequestFlags::FullPathAndFileName
                | RequestFlags::Attributes
                | RequestFlags::Size
                | RequestFlags::DateModified,
        )
        .max_results(PAGE_SIZE)
        .offset(page.saturating_mul(PAGE_SIZE))
        .sort(order.into())
        .timeout(QUERY_TIMEOUT)
        .call()
    {
        Ok(entries) => entries,
        Err(IpcError::Timeout) if page == 0 => return Ok(FilePage::pending(FilePageStatus::QueryTimeout)),
        Err(error) => return Err(format!("Everything 查询失败：{error}")),
    };
    let rows = entries
        .iter()
        .filter_map(|item| {
            let target = item.get_string(RequestFlags::FullPathAndFileName)?;
            let path = Path::new(&target);
            if !path.is_absolute() {
                return None;
            }
            let name = path.file_name().map_or_else(
                || target.clone(),
                |name| name.to_string_lossy().into_owned(),
            );
            let directory = item
                .get_u32(RequestFlags::Attributes)
                .filter(|value| *value != u32::MAX)
                .map_or_else(
                    || path.is_dir(),
                    |attributes| attributes & FILE_ATTRIBUTE_DIRECTORY != 0,
                );
            let modified_at = item.get_time(RequestFlags::DateModified).and_then(|time| {
                let ticks = (u64::from(time.dwHighDateTime) << 32) | u64::from(time.dwLowDateTime);
                (ticks != 0).then_some((ticks / 10_000) as i64 - 11_644_473_600_000)
            });
            let size = if directory {
                None
            } else {
                item.get_size(RequestFlags::Size)
                    .filter(|value| *value != u64::MAX)
            };
            Some(FileMatch {
                name,
                path: target,
                directory,
                size,
                modified_at,
            })
        })
        .collect();
    let total = entries.total_len();
    let drive_empty = if total != 0 || drive_filter.is_empty() {
        false
    } else if search == drive_filter {
        true
    } else {
        match client
            .query_wait(&drive_filter)
            .request_flags(RequestFlags::FullPathAndFileName)
            .max_results(1)
            .timeout(QUERY_TIMEOUT)
            .call()
        {
            Ok(entries) => entries.total_len() == 0,
            Err(IpcError::Timeout) if page == 0 => return Ok(FilePage::pending(FilePageStatus::QueryTimeout)),
            Err(error) => return Err(format!("Everything 检查磁盘索引失败：{error}")),
        }
    };
    let suggest_ntfs = drive_empty && is_fixed_ntfs(&drive_filter);
    let can_index_drive = drive_empty && OWNED_ENGINE.lock().unwrap().as_ref()
        .is_some_and(|process| process.owns(engine) && !(process.ntfs && suggest_ntfs));
    Ok(FilePage {
        rows,
        total,
        page_size: PAGE_SIZE,
        status: FilePageStatus::Ready,
        drive_empty,
        suggest_ntfs,
        can_index_drive,
    })
}

#[test]
#[ignore = "requires an idle Everything IPC slot and an isolated portable profile"]
fn isolated_engine_recovery() {
    let name = format!("WToolsTest{}", std::process::id());
    let root = std::env::temp_dir().join(format!("{name}-{}", chrono::Utc::now().timestamp_millis()));
    let files = root.join("files");
    fs::create_dir_all(&files).unwrap();
    fs::write(files.join("wtools-recovery.txt"), "fixture").unwrap();
    let mut archive = zip::ZipArchive::new(Cursor::new(PORTABLE)).unwrap();
    let mut exe = Vec::new();
    archive.by_name("everything.exe").unwrap().read_to_end(&mut exe).unwrap();
    let executable = root.join("Everything.exe");
    fs::write(&executable, exe).unwrap();
    let ini = root.join("Everything.ini");
    fs::write(&ini, format!(concat!(
        "\u{feff}[Everything]\r\napp_data=0\r\nrun_as_admin=0\r\nshow_tray_icon=0\r\n",
        "check_for_updates_on_startup=0\r\nauto_include_fixed_volumes=0\r\n",
        "auto_include_removable_volumes=0\r\nfolders={}\r\nfolder_monitor_changes=0\r\n"
    ), folder_value(&files.to_string_lossy()))).unwrap();
    // 1.4 uses a different named IPC class from the crate. Use the same default
    // slot as production, refusing to interact with any existing desktop instance.
    assert!(IpcWindow::new().is_none(), "Everything is already open");
    struct Shutdown;
    impl Drop for Shutdown {
        fn drop(&mut self) { shutdown(); }
    }
    let _cleanup = Shutdown;
    let start = || {
        let child = Command::new(&executable).arg("-config").arg(&ini)
            .arg("-db").arg(root.join("Everything.db")).args(["-first-instance", "-startup"])
            .current_dir(&root).spawn().map_err(|e| e.to_string())?;
        Ok(Some(OwnedEngine { child, starting: Some(Instant::now()), ntfs: false }))
    };
    window_opening();
    let mut runs = 0;
    for _ in 0..2 {
        let deadline = Instant::now() + Duration::from_secs(15);
        while Instant::now() < deadline {
            thread::sleep(Duration::from_millis(100));
            let Some(engine) = connect_with(start).unwrap() else { continue };
            let ours = OWNED_ENGINE.lock().unwrap().as_ref().is_some_and(|process| process.owns(&engine));
            assert!(ours, "another engine took the IPC slot");
            let result = query(&engine, "wtools-recovery.txt".into(), String::new(), Order::NameAscending, 0, false);
            if result.is_ok_and(|page| page.rows.iter().any(|row| row.name == "wtools-recovery.txt")) {
                runs += 1;
                break;
            }
        }
        // The controller retains the process handle as it would after an external exit.
        if let Some(engine) = IpcWindow::new() {
            let stopped = OWNED_ENGINE.lock().unwrap().as_ref().unwrap().stop(&engine);
            stopped.unwrap();
        }
    }
    assert!(connect_with(start).is_err(), "rapid repeated exits must stop automatic retries");
    WINDOW_OPEN.store(false, Ordering::Release);
    assert_eq!(runs, 2);
}
