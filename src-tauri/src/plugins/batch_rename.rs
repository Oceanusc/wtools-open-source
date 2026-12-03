use super::{api_error::ApiError, files, permissions, runtime};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, HashMap},
    fs::{self, OpenOptions},
    io,
    os::windows::{ffi::OsStrExt, fs::OpenOptionsExt, io::AsRawHandle},
    path::{Path, PathBuf},
    sync::{
        LazyLock, Mutex,
        atomic::{AtomicU64, Ordering},
    },
    time::{SystemTime, UNIX_EPOCH},
};
use tauri::{AppHandle, Manager};
use tauri_plugin_dialog::{DialogExt, MessageDialogButtons};
use windows_sys::Win32::{
    Foundation::HANDLE,
    Storage::FileSystem::{
        BY_HANDLE_FILE_INFORMATION, DELETE, FILE_FLAG_BACKUP_SEMANTICS,
        FILE_FLAG_OPEN_REPARSE_POINT, FILE_SHARE_READ, FILE_SHARE_WRITE, FILE_TRAVERSE,
        FileRenameInfo, GetFileInformationByHandle, GetFinalPathNameByHandleW,
        SetFileInformationByHandle,
    },
};

const LIMIT: usize = 256;
type Grants = HashMap<String, HashMap<String, PathBuf>>;
static GRANTS: LazyLock<Mutex<Grants>> = LazyLock::new(|| Mutex::new(HashMap::new()));
static OPERATIONS: Mutex<()> = Mutex::new(());
static BATCH_NUMBER: AtomicU64 = AtomicU64::new(0);

pub(super) fn drop_paths(app: &AppHandle, label: &str, paths: &[PathBuf]) {
    if !permissions::allows(app, label, "filesystem") {
        return;
    }
    let Some(id) = runtime::data_id(app, label) else {
        return;
    };
    let Some(window) = app.get_webview_window(label) else {
        return;
    };
    authorize(&id, paths.iter().map(PathBuf::as_path));
    let paths: Vec<_> = paths
        .iter()
        .take(LIMIT)
        .filter_map(|path| path.to_str())
        .collect();
    let _ = window.eval(format!(
        "window.dispatchEvent(new CustomEvent('wtools-rename-drop', {{ detail: {} }}));",
        json!(paths)
    ));
}

pub(super) fn cleanup(id: &str) {
    if let Ok(mut grants) = GRANTS.lock() {
        grants.remove(id);
    }
}

fn canonical(path: &Path) -> Result<PathBuf, ApiError> {
    if !path.is_absolute() || path.file_name().is_none() {
        return Err("请选择本地绝对文件或文件夹路径".into());
    }
    files::checked_path(path)?;
    let resolved = fs::canonicalize(path).map_err(ApiError::io)?;
    if resolved
        .to_str()
        .and_then(|text| text.strip_prefix(r"\\?\"))
        .is_none()
    {
        return Err("请选择本地磁盘路径".into());
    }
    Ok(resolved)
}

pub(super) fn authorize<'a>(id: &str, paths: impl IntoIterator<Item = &'a Path>) {
    let selected: Vec<_> = paths
        .into_iter()
        .take(LIMIT)
        .filter_map(|path| Some((path.to_str()?.to_owned(), canonical(path).ok()?)))
        .collect();
    if selected.is_empty() {
        return;
    }
    let Ok(mut grants) = GRANTS.lock() else {
        return;
    };
    let current = grants.entry(id.to_owned()).or_default();
    for (input, path) in selected {
        if current.len() < LIMIT * 16 {
            current.insert(input, path.clone());
            current.insert(display(&path).to_owned(), path);
        }
    }
}

pub(super) fn authorize_enter(id: &str, packet: &Value) {
    if packet["type"] == "files" {
        if let Some(payload) = packet["payload"].as_array() {
            authorize(
                id,
                payload
                    .iter()
                    .filter_map(|file| file["path"].as_str())
                    .map(Path::new),
            );
        }
    }
}

fn resolve(id: &str, input: &str) -> Result<PathBuf, ApiError> {
    let path = canonical(Path::new(input))?;
    let allowed = GRANTS
        .lock()
        .ok()
        .and_then(|grants| {
            let paths = grants.get(id)?;
            // Renaming rebuilds grant keys from canonical paths; accept equivalent input aliases.
            paths.get(input).or_else(|| paths.get(display(&path))).cloned()
        })
        .ok_or_else(|| ApiError::denied("请先选择该文件，或从启动器、文件拖放和剪贴板导入"))?;
    if path != allowed {
        return Err(ApiError::denied("选定路径已变化，请重新添加"));
    }
    Ok(path)
}

fn display(path: &Path) -> &str {
    let text = path
        .to_str()
        .expect("rename paths come from Unicode local disk paths");
    text.strip_prefix(r"\\?\").unwrap_or(text)
}

fn key(path: &Path) -> String {
    display(path).to_lowercase()
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct Entry {
    path: String,
    id: String,
    name: String,
    parent: String,
    identity: String,
    directory: bool,
    size: Option<u64>,
    created_at: Option<u64>,
    modified_at: Option<u64>,
}

fn open_entry(path: &Path) -> Result<fs::File, ApiError> {
    OpenOptions::new()
        .access_mode(0)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)
        .map_err(ApiError::io)
}

fn identity(file: &fs::File) -> Result<String, ApiError> {
    let mut info = std::mem::MaybeUninit::<BY_HANDLE_FILE_INFORMATION>::uninit();
    // The Win32 call initializes the structure when it succeeds.
    let info = unsafe {
        if GetFileInformationByHandle(file.as_raw_handle() as _, info.as_mut_ptr()) == 0 {
            return Err(ApiError::io(io::Error::last_os_error()));
        }
        info.assume_init()
    };
    if info.dwFileAttributes & 0x400 != 0 {
        return Err("不允许重命名重解析点".into());
    }
    Ok(format!(
        "{:08x}:{:08x}{:08x}:{:08x}{:08x}",
        info.dwVolumeSerialNumber,
        info.nFileIndexHigh,
        info.nFileIndexLow,
        info.ftCreationTime.dwHighDateTime,
        info.ftCreationTime.dwLowDateTime
    ))
}

fn read_entry(path: &Path) -> Result<Entry, ApiError> {
    let file = open_entry(path)?;
    let identity = identity(&file)?;
    let meta = file.metadata().map_err(ApiError::io)?;
    if !meta.is_file() && !meta.is_dir() {
        return Err("请选择普通文件或文件夹".into());
    }
    let millis = |time: io::Result<std::time::SystemTime>| {
        time.ok()
            .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
            .map(|span| span.as_millis() as u64)
    };
    Ok(Entry {
        path: display(path).to_owned(),
        id: key(path),
        name: path
            .file_name()
            .and_then(|name| name.to_str())
            .ok_or("文件名无法表示为 Unicode")?
            .to_owned(),
        parent: display(path.parent().ok_or("找不到父目录")?).to_owned(),
        identity,
        directory: meta.is_dir(),
        size: meta.is_file().then_some(meta.len()),
        created_at: millis(meta.created()),
        modified_at: millis(meta.modified()),
    })
}

fn inspect(id: &str, paths: &[String]) -> Value {
    let mut entries = Vec::new();
    let mut errors = Vec::new();
    for input in paths {
        let result = resolve(id, input).and_then(|path| read_entry(&path));
        match result {
            Ok(entry) => entries.push(entry),
            Err(error) => errors.push(json!({ "path": input, "message": error.message })),
        }
    }
    json!({ "entries": entries, "errors": errors })
}

fn valid_name(name: &str) -> bool {
    let stem = name
        .split('.')
        .next()
        .unwrap_or("")
        .trim_end_matches(' ')
        .to_ascii_uppercase();
    let port = stem
        .strip_prefix("COM")
        .or_else(|| stem.strip_prefix("LPT"));
    !name.is_empty()
        && name.encode_utf16().count() <= 255
        && !name.ends_with(['.', ' '])
        && !name
            .chars()
            .any(|c| c.is_control() || r#"<>:"/\|?*"#.contains(c))
        && !matches!(
            stem.as_str(),
            "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
        )
        && !port.is_some_and(|digit| {
            matches!(
                digit,
                "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
            )
        })
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Change {
    id: String,
    path: String,
    identity: String,
    name: String,
}

struct Move {
    id: String,
    from: PathBuf,
    to: PathBuf,
    directory: bool,
    identity: String,
}

fn prepare(id: &str, changes: &[Change]) -> (Vec<Move>, BTreeMap<String, String>) {
    let mut moves = Vec::new();
    let mut issues = BTreeMap::<String, String>::new();
    let mut sources = HashMap::<String, usize>::new();
    let mut targets = HashMap::<String, usize>::new();
    for change in changes {
        let result: Result<Move, ApiError> = (|| {
            if !valid_name(&change.name) {
                return Err("目标名称包含 Windows 禁用字符、保留名称或长度无效".into());
            }
            let from = resolve(id, &change.path)?;
            let entry = read_entry(&from)?;
            if entry.identity != change.identity || entry.path != change.path {
                return Err("源文件已变化，请重新添加".into());
            }
            let to = from.with_file_name(&change.name);
            Ok(Move {
                id: change.id.clone(),
                from,
                to,
                directory: entry.directory,
                identity: entry.identity,
            })
        })();
        match result {
            Ok(movement) if movement.from != movement.to => {
                for (paths, path, message) in [
                    (&mut sources, &movement.from, "重复选择了相同的源路径"),
                    (&mut targets, &movement.to, "同一目录中有重复的目标名称"),
                ] {
                    if let Some(index) = paths.insert(key(path), moves.len()) {
                        let previous: &Move = &moves[index];
                        issues.insert(previous.id.clone(), message.into());
                        issues.insert(movement.id.clone(), message.into());
                    }
                }
                moves.push(movement);
            }
            Ok(_) => {}
            Err(error) => {
                issues.insert(change.id.clone(), error.message);
            }
        }
    }
    for movement in &moves {
        for parent in movement.from.ancestors().skip(1) {
            if let Some(index) = sources.get(&key(parent)) {
                let message = "请分批重命名父目录和其中的项目";
                issues.insert(moves[*index].id.clone(), message.into());
                issues.insert(movement.id.clone(), message.into());
            }
        }
        let problem = match fs::symlink_metadata(&movement.to) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => None,
            Err(error) => Some(error.to_string()),
            Ok(_) => {
                let source = sources
                    .get(&key(&movement.to))
                    .map(|index| &moves[*index].from);
                let occupant = canonical(Path::new(display(&movement.to))).ok();
                (source.is_none() || source != occupant.as_ref()).then(|| "目标名称已被占用".into())
            }
        };
        if let Some(problem) = problem {
            issues.entry(movement.id.clone()).or_insert(problem);
        }
    }
    (moves, issues)
}

fn verify_handle(file: &fs::File, path: &Path) -> Result<(), ApiError> {
    let mut actual = vec![0; 32_768];
    let length = unsafe {
        GetFinalPathNameByHandleW(
            file.as_raw_handle() as _,
            actual.as_mut_ptr(),
            actual.len() as u32,
            0,
        )
    } as usize;
    if length == 0
        || length >= actual.len()
        || !actual[..length]
            .iter()
            .copied()
            .eq(path.as_os_str().encode_wide())
    {
        return Err("路径在操作期间已变化".into());
    }
    Ok(())
}

#[repr(C)]
struct RenameInfo {
    replace: u32,
    parent: HANDLE,
    name_bytes: u32,
    name: [u16; 32_768],
}

fn move_without_replace(from: &Path, to: &Path, expected: &str) -> Result<(), ApiError> {
    let parent_path = to.parent().ok_or("找不到目标目录")?;
    if from.parent() != Some(parent_path) {
        return Err("只能在原目录中重命名".into());
    }
    files::checked_path(Path::new(display(parent_path)))?;
    let flags = FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT;
    let shares = FILE_SHARE_READ | FILE_SHARE_WRITE;
    let parent = OpenOptions::new()
        .access_mode(FILE_TRAVERSE)
        .share_mode(shares)
        .custom_flags(flags)
        .open(parent_path)
        .map_err(ApiError::io)?;
    identity(&parent)?;
    verify_handle(&parent, parent_path)?;
    let file = OpenOptions::new()
        .access_mode(DELETE)
        .share_mode(shares)
        .custom_flags(flags)
        .open(from)
        .map_err(ApiError::io)?;
    if identity(&file)? != expected {
        return Err("源路径已变化".into());
    }
    verify_handle(&file, from)?;
    let name: Vec<_> = to.as_os_str().encode_wide().collect();
    if name.len() >= 32_768 {
        return Err("目标路径过长".into());
    }
    let mut info = RenameInfo {
        replace: 0,
        parent: std::ptr::null_mut(),
        name_bytes: (name.len() * 2) as u32,
        name: [0; 32_768],
    };
    info.name[..name.len()].copy_from_slice(&name);
    let bytes = std::mem::offset_of!(RenameInfo, name) + (name.len() + 1) * 2;
    // The verified parent handle remains open without delete sharing, and replacement is disabled.
    if unsafe {
        SetFileInformationByHandle(
            file.as_raw_handle() as _,
            FileRenameInfo,
            (&raw const info).cast(),
            bytes as u32,
        )
    } != 0
    {
        return Ok(());
    }
    Err(ApiError::io(io::Error::last_os_error()))
}

fn transaction(moves: &[Move]) -> (Vec<PathBuf>, Result<(), ApiError>) {
    let batch = BATCH_NUMBER.fetch_add(1, Ordering::Relaxed);
    let clock = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let process = std::process::id();
    let temporary: Vec<_> = moves
        .iter()
        .enumerate()
        .map(|(index, movement)| {
            movement.from.with_file_name(format!(
                ".wtools-rename-{process:x}-{clock:x}-{batch:x}-{index}"
            ))
        })
        .collect();
    let mut current: Vec<_> = moves.iter().map(|movement| movement.from.clone()).collect();
    let result = (|| {
        for (index, movement) in moves.iter().enumerate() {
            move_without_replace(&current[index], &temporary[index], &movement.identity)?;
            current[index] = temporary[index].clone();
        }
        for (index, movement) in moves.iter().enumerate() {
            move_without_replace(&current[index], &movement.to, &movement.identity)?;
            current[index] = movement.to.clone();
        }
        Ok(())
    })();
    if result.is_err() {
        for (index, movement) in moves.iter().enumerate() {
            if current[index] == movement.to
                && move_without_replace(&current[index], &temporary[index], &movement.identity)
                    .is_ok()
            {
                current[index] = temporary[index].clone();
            }
        }
        for (index, movement) in moves.iter().enumerate() {
            if current[index] == temporary[index]
                && move_without_replace(&current[index], &movement.from, &movement.identity).is_ok()
            {
                current[index] = movement.from.clone();
            }
        }
    }
    (current, result)
}

fn update_grants(id: &str, moves: &[Move], current: &[PathBuf]) {
    if let Ok(mut grants) = GRANTS.lock() {
        if let Some(paths) = grants.get_mut(id) {
            *paths = paths
                .drain()
                .map(|(input, path)| {
                    moves
                        .iter()
                        .zip(current)
                        .find_map(|(movement, current)| {
                            let relative = path.strip_prefix(&movement.from).ok()?;
                            if relative.as_os_str().is_empty() {
                                Some(current.clone())
                            } else if movement.directory {
                                Some(current.join(relative))
                            } else {
                                None
                            }
                        })
                        .map(|updated| (display(&updated).to_owned(), updated))
                        .unwrap_or((input, path))
                })
                .collect();
        }
    }
}

fn require_focus(app: &AppHandle, label: &str) -> Result<(), ApiError> {
    if !permissions::allows(app, label, "filesystem") || !runtime::interactive(app, label) {
        return Err(ApiError::denied("需要文件权限及处于前台的插件窗口"));
    }
    Ok(())
}

fn confirm(app: &AppHandle, label: &str, moves: &[Move]) -> Result<bool, ApiError> {
    let window = app.get_webview_window(label).ok_or_else(ApiError::closed)?;
    let mut message = format!("在原目录中重命名 {} 项。\n", moves.len());
    for movement in moves.iter().take(6) {
        use std::fmt::Write;
        let from = crate::launcher::catalog::shorten(display(&movement.from), 140);
        let to = crate::launcher::catalog::shorten(
            &movement
                .to
                .file_name()
                .unwrap_or_default()
                .to_string_lossy(),
            90,
        );
        let _ = write!(message, "\n{from}\n→ {to}\n");
    }
    if moves.len() > 6 {
        message.push_str("\n其他名称可在插件预览中查看。");
    }
    Ok(app
        .dialog()
        .message(message)
        .title("确认批量重命名")
        .parent(&window)
        .buttons(MessageDialogButtons::OkCancelCustom(
            "确认重命名".into(),
            "取消".into(),
        ))
        .blocking_show())
}

pub(super) fn perform(
    app: &AppHandle,
    label: &str,
    id: &str,
    op: &str,
    request: &Value,
) -> Result<Value, ApiError> {
    if op == "renameInspect" {
        let paths: Vec<String> =
            serde_json::from_value(request["paths"].clone()).map_err(|_| "路径列表无效")?;
        if paths.len() > LIMIT {
            return Err(ApiError::limit("单批最多 256 项"));
        }
        return Ok(inspect(id, &paths));
    }
    let changes: Vec<Change> =
        serde_json::from_value(request["changes"].clone()).map_err(|_| "重命名计划无效")?;
    if changes.len() > LIMIT {
        return Err(ApiError::limit("单批最多 256 项"));
    }
    let (moves, issues) = prepare(id, &changes);
    if op == "renameCheck" {
        return Ok(json!(issues));
    }
    require_focus(app, label)?;
    if !issues.is_empty() {
        return Ok(json!({"ok": false, "issues": issues}));
    }
    if moves.is_empty() {
        return Ok(json!({"ok": true, "moved": [], "entries": [], "errors": []}));
    }
    if !confirm(app, label, &moves)? {
        return Ok(json!({"cancelled": true}));
    }
    let _guard = OPERATIONS.lock().map_err(|_| "重命名锁不可用")?;
    require_focus(app, label)?;
    let (moves, issues) = prepare(id, &changes);
    if !issues.is_empty() {
        return Ok(json!({"ok": false, "issues": issues}));
    }
    let (current, result) = transaction(&moves);
    update_grants(id, &moves, &current);
    if let Err(error) = result {
        let remaining: Vec<_> = moves.iter().zip(&current).filter(|(movement, current)| movement.from != **current)
            .map(|(movement, current)| json!({"original": display(&movement.from), "current": display(current)})).collect();
        return Ok(json!({"ok": false, "error": error.message, "remaining": remaining}));
    }
    let mut result = inspect(
        id,
        &current
            .iter()
            .map(|path| display(path).to_owned())
            .collect::<Vec<_>>(),
    );
    result["ok"] = json!(true);
    result["moved"] = json!(moves.iter().map(|movement| json!({
        "id": movement.id, "from": display(&movement.from), "to": display(&movement.to), "directory": movement.directory
    })).collect::<Vec<_>>());
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Scratch(PathBuf);

    impl Scratch {
        fn new() -> Self {
            let number = BATCH_NUMBER.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!(
                "wtools-rename-test-{}-{number}",
                std::process::id()
            ));
            fs::create_dir(&path).unwrap();
            Self(path)
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn change(path: &Path, target: &str) -> Change {
        let entry = read_entry(&canonical(path).unwrap()).unwrap();
        Change {
            id: entry.id,
            path: entry.path,
            identity: entry.identity,
            name: target.into(),
        }
    }

    #[test]
    fn swap_case_and_undo_use_exact_grants() {
        let root = Scratch::new();
        let a = root.0.join("截图_A.txt");
        let b = root.0.join("截图_B.txt");
        let folder = root.0.join("文件夹");
        let child = folder.join("内部.txt");
        fs::write(&a, "A").unwrap();
        fs::write(&b, "B").unwrap();
        fs::create_dir(&folder).unwrap();
        fs::write(&child, "child").unwrap();
        let id = "swap";
        let changes = [
            change(&a, "截图_B.txt"),
            change(&b, "截图_a.txt"),
            change(&folder, "新文件夹"),
        ];
        assert!(!prepare(id, &changes).1.is_empty());
        authorize(
            id,
            [&a, &b, &folder, &child].into_iter().map(PathBuf::as_path),
        );
        let (moves, conflicts) = prepare(id, &changes);
        assert!(conflicts.is_empty(), "{conflicts:?}");
        let (current, result) = transaction(&moves);
        result.unwrap();
        update_grants(id, &moves, &current);
        let new_a = root.0.join("截图_a.txt");
        let new_folder = root.0.join("新文件夹");
        let new_child = new_folder.join("内部.txt");
        assert_eq!(fs::read_to_string(&new_a).unwrap(), "B");
        assert_eq!(fs::read_to_string(&b).unwrap(), "A");
        assert_eq!(fs::read_to_string(&new_child).unwrap(), "child");
        assert!(resolve(id, new_child.to_str().unwrap()).is_ok());
        let undo = [
            change(&b, "截图_A.txt"),
            change(&new_a, "截图_B.txt"),
            change(&new_folder, "文件夹"),
        ];
        let (moves, conflicts) = prepare(id, &undo);
        assert!(conflicts.is_empty(), "{conflicts:?}");
        transaction(&moves).1.unwrap();
        assert_eq!(fs::read_to_string(&a).unwrap(), "A");
        assert_eq!(fs::read_to_string(&b).unwrap(), "B");
        cleanup(id);
    }

    #[test]
    fn renamed_directory_keeps_path_aliases_and_exact_child_grants() {
        let root = Scratch::new();
        let folder = root.0.join("Folder");
        let child = folder.join("Selected.txt");
        let sibling = folder.join("Private.txt");
        fs::create_dir(&folder).unwrap();
        fs::write(&child, "selected").unwrap();
        fs::write(&sibling, "private").unwrap();
        let id = "path-aliases";
        authorize(id, [&folder, &child].into_iter().map(PathBuf::as_path));

        let (moves, issues) = prepare(id, &[change(&folder, "RenamedFolder")]);
        assert!(issues.is_empty(), "{issues:?}");
        let (current, result) = transaction(&moves);
        result.unwrap();
        update_grants(id, &moves, &current);

        let renamed = root.0.join("RenamedFolder");
        let alias = root.0.join("renamedfolder").join("SELECTED.txt");
        assert_eq!(
            resolve(id, alias.to_str().unwrap()).unwrap(),
            canonical(&renamed.join("Selected.txt")).unwrap()
        );
        assert_eq!(
            resolve(id, renamed.join("Private.txt").to_str().unwrap())
                .unwrap_err()
                .code,
            "ERR_PERMISSION_DENIED"
        );
        assert_eq!(
            resolve("other-plugin", alias.to_str().unwrap()).unwrap_err().code,
            "ERR_PERMISSION_DENIED"
        );

        let (moves, issues) = prepare(id, &[change(&renamed, "Folder")]);
        assert!(issues.is_empty(), "{issues:?}");
        let (current, result) = transaction(&moves);
        result.unwrap();
        update_grants(id, &moves, &current);
        let restored_alias = root.0.join("folder").join("SELECTED.txt");
        assert_eq!(
            resolve(id, restored_alias.to_str().unwrap()).unwrap(),
            canonical(&child).unwrap()
        );
        assert_eq!(fs::read_to_string(&sibling).unwrap(), "private");
        cleanup(id);
    }

    #[test]
    fn rollback_preserves_destination_created_after_preview() {
        let root = Scratch::new();
        let deep = root.0.join("x".repeat(110)).join("y".repeat(110));
        fs::create_dir_all(&deep).unwrap();
        let a = deep.join("a.txt");
        let b = deep.join("b.txt");
        let taken = deep.join("taken.txt");
        fs::write(&a, "A").unwrap();
        fs::write(&b, "B").unwrap();
        let id = "rollback";
        authorize(id, [&a, &b].into_iter().map(PathBuf::as_path));
        let changes = [change(&a, "first.txt"), change(&b, "taken.txt")];
        let (moves, issues) = prepare(id, &changes);
        assert!(issues.is_empty(), "{issues:?}");
        fs::write(&taken, "preserve").unwrap();
        assert!(!prepare(id, &changes).1.is_empty());
        let (paths, result) = transaction(&moves);
        assert!(result.is_err());
        assert_eq!(paths, [canonical(&a).unwrap(), canonical(&b).unwrap()]);
        assert_eq!(fs::read_to_string(&taken).unwrap(), "preserve");
        assert!(!deep.join("first.txt").exists());
        assert_eq!(fs::read_to_string(&a).unwrap(), "A");
        assert_eq!(fs::read_to_string(&b).unwrap(), "B");
        let (moves, issues) = prepare(id, &[change(&a, "long-renamed.txt")]);
        assert!(issues.is_empty(), "{issues:?}");
        transaction(&moves).1.unwrap();
        assert_eq!(
            fs::read_to_string(deep.join("long-renamed.txt")).unwrap(),
            "A"
        );
        cleanup(id);
    }
}
