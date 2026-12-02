use crate::platform;
use everything_ipc::{
    wm::{RequestFlags, Sort},
    IpcWindow,
};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::{Cursor, Read},
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
    path::{Component, Path, PathBuf, Prefix},
    process::{Child, Command},
    sync::Mutex,
    thread,
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Foundation::WAIT_OBJECT_0,
    Storage::FileSystem::{GetDriveTypeW, GetLogicalDrives, FILE_ATTRIBUTE_DIRECTORY},
    System::Threading::{
        OpenProcess, QueryFullProcessImageNameW, WaitForSingleObject,
        PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE,
    },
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
static ENGINE_START: Mutex<Option<EngineStart>> = Mutex::new(None);
const DRIVE_REMOVABLE: u32 = 2;
const DRIVE_FIXED: u32 = 3;
const EVERYTHING_IPC_EXIT: usize = 4;
const EVERYTHING_IPC_IS_DB_LOADED: usize = 401;
const EVERYTHING_TRAY_OPTIONS: usize = 40005;

struct EngineStart {
    child: Child,
    started: Instant,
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

fn folder_value(path: &str) -> String {
    format!("\"{}\"", path.replace('\\', "\\\\"))
}

fn default_config() -> String {
    let folders: Vec<_> = [
        FOLDERID_Desktop,
        FOLDERID_Documents,
        FOLDERID_Downloads,
        FOLDERID_Pictures,
        FOLDERID_Music,
        FOLDERID_Videos,
    ]
    .iter()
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
            "auto_include_fixed_volumes=0\r\nauto_include_removable_volumes=0\r\n",
            "auto_include_fixed_refs_volumes=0\r\nauto_include_removable_refs_volumes=0\r\n",
            "exclude_list_enabled=1\r\n",
            "exclude_folders=*\\AppData\\Local\\Packages\\*\\LocalState\\rootfs;*\\AppData\\Local\\Docker\\wsl;\\\\wsl.localhost;\\\\wsl$\r\n",
            "folders={}\r\nfolder_monitor_changes={}\r\nfolder_update_rescan_asap=0\r\n"
        ),
        folders.join(","),
        vec!["1"; folders.len()].join(","),
    )
}

fn prepare_runtime() -> Result<(PathBuf, PathBuf), String> {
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
    let config = directory.join("Everything.ini");
    if !config.is_file() {
        platform::atomic_write(&config, default_config().as_bytes())
            .map_err(|error| error.to_string())?;
    }
    Ok((executable, directory))
}

fn spawn(executable: &Path, directory: &Path) -> Result<EngineStart, String> {
    let child = Command::new(executable)
        .arg("-config")
        .arg(directory.join("Everything.ini"))
        .arg("-db")
        .arg(directory.join("Everything.db"))
        .args(["-first-instance", "-startup"])
        .current_dir(directory)
        .spawn()
        .map_err(|error| format!("无法启动 Everything：{error}"))?;
    Ok(EngineStart { child, started: Instant::now() })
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
            return Err("无法打开索引设置，请从 Everything 的系统托盘菜单打开「选项」".into());
        }
    }
    Ok(())
}

fn engine_message(engine: &IpcWindow, message: u32, command: usize) -> Result<usize, String> {
    let mut result = 0;
    let delivered = unsafe {
        SendMessageTimeoutW(
            engine.hwnd().0, message, command, 0, SMTO_ABORTIFHUNG,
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

fn bundled_process(engine: &IpcWindow, executable: &Path) -> Result<OwnedHandle, String> {
    let hwnd = engine.hwnd().0;
    let mut pid = 0;
    unsafe { GetWindowThreadProcessId(hwnd, &mut pid) };
    let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE, 0, pid) };
    if handle.is_null() {
        return Err("无法识别当前 Everything，请在「索引设置」中配置磁盘".into());
    }
    let process = unsafe { OwnedHandle::from_raw_handle(handle) };
    let mut path = vec![0u16; 32768];
    let mut len = path.len() as u32;
    if unsafe { QueryFullProcessImageNameW(process.as_raw_handle(), 0, path.as_mut_ptr(), &mut len) } == 0
        || !String::from_utf16_lossy(&path[..len as usize]).eq_ignore_ascii_case(&executable.to_string_lossy())
    {
        return Err("正在使用外部 Everything，请在该程序的索引设置中添加磁盘".into());
    }
    Ok(process)
}

pub(crate) fn index_drive(letter: char) -> Result<bool, String> {
    let root = drive_root(letter)?;
    if !matches!(drive_type(&root), DRIVE_FIXED | DRIVE_REMOVABLE) {
        return Err("此盘符不是可用的本地磁盘，请在「索引设置」中配置".into());
    }
    let mut startup = ENGINE_START.lock().unwrap();
    let (executable, directory) = prepare_runtime()?;
    let engine = IpcWindow::new();
    if engine.is_none() {
        if let Some(start) = startup.as_mut() {
            if start.child.try_wait().map_err(|error| error.to_string())?.is_none() {
                return Err("Everything 正在启动，请稍后再添加磁盘".into());
            }
        }
    }
    let process = engine.as_ref().map(|engine| bundled_process(engine, &executable)).transpose()?;
    let config_path = directory.join("Everything.ini");
    let read = || fs::read_to_string(&config_path).map_err(|error| format!("无法读取索引设置：{error}"));
    if include_drive(&read()?, &root)?.is_none() {
        return Ok(false);
    }
    if let (Some(engine), Some(process)) = (engine, process) {
        if unsafe { PostMessageW(engine.hwnd().0, WM_USER, EVERYTHING_IPC_EXIT, 0) } == 0
            || unsafe { WaitForSingleObject(process.as_raw_handle(), 15_000) } != WAIT_OBJECT_0
        {
            return Err("内置 Everything 未能及时退出，请稍后重试".into());
        }
    }
    let update = (|| {
        let Some(config) = include_drive(&read()?, &root)? else {
            return Ok(false);
        };
        platform::atomic_write(&config_path, config.as_bytes())
            .map_err(|error| format!("无法保存索引设置：{error}"))?;
        Ok::<_, String>(true)
    })();
    let restart = spawn(&executable, &directory).map(|start| *startup = Some(start));
    update.and_then(|updated| restart.map(|()| updated))
}

fn connect() -> Result<Option<IpcWindow>, String> {
    let mut startup = ENGINE_START.lock().unwrap();
    if let Some(engine) = IpcWindow::new() {
        *startup = None;
        return Ok(Some(engine));
    }
    if let Some(start) = startup.as_mut() {
        if let Some(status) = start.child.try_wait().map_err(|error| format!("无法读取 Everything 启动状态：{error}"))? {
            *startup = None;
            return Err(format!("内置 Everything 在启动时退出（{status}），请点击「搜索」重试"));
        }
        if start.started.elapsed() >= START_TIMEOUT {
            return Err("内置 Everything 启动超时，请退出系统托盘中的 Everything 后重试".into());
        }
    } else {
        let (executable, directory) =
            prepare_runtime().map_err(|error| format!("无法准备内置 Everything：{error}"))?;
        *startup = Some(spawn(&executable, &directory)?);
    }
    Ok(None)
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
}

impl FilePage {
    fn pending(status: FilePageStatus) -> Self {
        Self { rows: Vec::new(), total: 0, page_size: PAGE_SIZE, status, drive_empty: false }
    }
}

pub(crate) fn search(
    text: &str,
    drive: Option<char>,
    category: Category,
    order: Order,
    page: u32,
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
    if engine_message(&engine, WM_USER, EVERYTHING_IPC_IS_DB_LOADED)? == 0 {
        return Ok(FilePage::pending(FilePageStatus::Indexing));
    }
    let client = engine.wm_client().map_err(|error| format!("无法连接 Everything：{error}"))?;
    let entries = client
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
        .map_err(|_| "Everything 暂未返回结果，请检查它是否正在运行和建立索引".to_owned())?;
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
    let drive_empty = total == 0
        && !drive_filter.is_empty()
        && (search == drive_filter
            || client
                .query_wait(&drive_filter)
                .request_flags(RequestFlags::FullPathAndFileName)
                .max_results(1)
                .timeout(QUERY_TIMEOUT)
                .call()
                .is_ok_and(|entries| entries.total_len() == 0));
    Ok(FilePage {
        rows,
        total,
        page_size: PAGE_SIZE,
        status: FilePageStatus::Ready,
        drive_empty,
    })
}
