use super::{is_path, valid_tool_target, Entry};
use crate::{platform::shell, launcher::local_commands, platform, platform::windows_settings};
use std::{
    collections::HashSet,
    fs,
    io::Read,
    os::windows::fs::MetadataExt,
    path::{Path, PathBuf},
};
use windows::core::PCWSTR;
use windows_sys::Win32::{Foundation::LocalFree, UI::Shell::CommandLineToArgvW};

fn launch_identity(target: &str, arguments: &str) -> String {
    format!(
        "{}\0{}",
        target.replace('/', "\\").to_lowercase(),
        arguments
    )
}

fn browser_arguments(arguments: &str) -> Option<String> {
    // CommandLineToArgvW treats the first token as the executable name.
    let command: Vec<_> = format!("browser {arguments}").encode_utf16().chain([0]).collect();
    let mut count = 0;
    let argv = unsafe { CommandLineToArgvW(command.as_ptr(), &mut count) };
    if argv.is_null() {
        return None;
    }
    let args: Result<Vec<_>, _> = unsafe { std::slice::from_raw_parts(argv, count as usize) }
        .iter()
        .skip(1)
        .map(|arg| unsafe { PCWSTR(*arg).to_string() })
        .collect();
    unsafe { LocalFree(argv.cast()) };
    let mut identity = String::new();
    for arg in args.ok()?.iter().filter(|arg| !arg.starts_with("--source-shortcut-location=")) {
        identity.push_str(arg);
        identity.push('\0');
    }
    Some(identity)
}

fn app_launch_identity(target: &str, args: &str) -> Option<String> {
    let target = target.trim();
    if is_path(target) || target.starts_with("::{") {
        let executable = Path::new(target).file_name()?.to_str()?.to_ascii_lowercase();
        let args = args.trim();
        let normalized;
        let args = match executable.as_str() {
            "chrome.exe" | "msedge.exe" if !args.is_empty() => {
                normalized = browser_arguments(args);
                normalized.as_deref().unwrap_or(args)
            }
            "mumunxmain.exe" if args == "--from-shortcut" => "",
            _ => args,
        };
        return Some(launch_identity(target, args));
    }
    let (scheme, rest) = target.split_once(':')?;
    if scheme.len() < 2 || rest.is_empty()
        || !scheme.as_bytes()[0].is_ascii_alphabetic()
        || !scheme.bytes().all(|byte| byte.is_ascii_alphanumeric() || b"+.-".contains(&byte))
    {
        return None;
    }
    // URI paths, query parameters, and fragments may be case-sensitive.
    Some(format!("{}:{rest}\0{}", scheme.to_ascii_lowercase(), args.trim()))
}

fn internet_shortcut_identity(path: &Path) -> Option<String> {
    const MAX_SHORTCUT_BYTES: u64 = 16 * 1024;
    let mut bytes = Vec::new();
    fs::File::open(path).ok()?.take(MAX_SHORTCUT_BYTES + 1).read_to_end(&mut bytes).ok()?;
    if bytes.len() > MAX_SHORTCUT_BYTES as usize {
        return None;
    }
    let text = if let Some(bytes) = bytes.strip_prefix(&[0xff, 0xfe]) {
        let wide: Vec<_> = bytes.chunks_exact(2)
            .map(|pair| u16::from_le_bytes([pair[0], pair[1]])).collect();
        String::from_utf16(&wide).ok()?
    } else {
        String::from_utf8(bytes).ok()?
    };
    let url = text.lines().find_map(|line| {
        let (name, value) = line.trim_start_matches('\u{feff}').split_once('=')?;
        name.trim().eq_ignore_ascii_case("URL").then_some(value.trim())
    })?;
    app_launch_identity(url, "")
}

fn app_aliases(info: &shell::AppInfo) -> Vec<String> {
    let mut aliases = Vec::new();
    if let Some(id) = &info.id {
        aliases.push(id.split('!').next().unwrap_or(id).to_owned());
    }
    if let Some(stem) = info
        .link_target
        .as_deref()
        .and_then(|target| Path::new(target).file_stem())
        .and_then(|stem| stem.to_str())
    {
        aliases.push(stem.to_owned());
    }
    aliases
}

// Keep the individual launch targets for pins, aliases and command settings.
// Only search-result deduplication shares an identity with the System32 shim.
fn builtin_executable(id: &str) -> Option<&'static str> {
    match id {
        "microsoft.windowsnotepad_8wekyb3d8bbwe!app" => Some("notepad.exe"),
        "microsoft.windowscalculator_8wekyb3d8bbwe!app" => Some("calc.exe"),
        "microsoft.paint_8wekyb3d8bbwe!app" => Some("mspaint.exe"),
        _ => None,
    }
}

fn app_identity(info: &shell::AppInfo) -> Option<String> {
    let id = info.id.as_deref().map(str::to_lowercase);
    if let Some(package) = id.as_deref().filter(|id| builtin_executable(id).is_some()) {
        let args = info.arguments.trim();
        if !args.is_empty() {
            return Some(launch_identity(info.link_target.as_deref().unwrap_or(package), args));
        }
        return id;
    }
    if id.as_deref().is_some_and(|id| {
        id == "microsoft.windows.controlpanel"
            || id == "microsoft.windows.explorer"
            || id.starts_with("windows.immersivecontrolpanel_")
    }) {
        return id;
    }
    info.link_target
        .as_deref()
        .and_then(|target| app_launch_identity(target, &info.arguments))
        .or(id)
}

fn add_system_tool(entries: &mut Vec<Entry>, name: &str, target: PathBuf, aliases: &[&str]) {
    if !target.is_file() {
        return;
    }
    let mut names: Vec<String> = aliases.iter().map(|alias| (*alias).to_owned()).collect();
    if let Some(file) = target.file_name().and_then(|name| name.to_str()) {
        names.push(file.to_owned());
    }
    let target = target.to_string_lossy().into_owned();
    let identity = match name {
        "控制面板" => "microsoft.windows.controlpanel".to_owned(),
        "文件资源管理器" => "microsoft.windows.explorer".to_owned(),
        _ => launch_identity(&target, ""),
    };
    let mut entry = Entry::new(name.to_owned(), target, "app", names);
    entry.app_identity = Some(identity);
    entries.push(entry);
}

pub(super) fn add_windows_settings(entries: &mut Vec<Entry>) {
    for (setting, launch) in windows_settings::settings() {
        let identity = launch_identity(
            &launch.target,
            launch.arguments.as_deref().unwrap_or_default(),
        );
        if entries.iter().any(|entry| {
            entry.name == setting.name && entry.app_identity.as_ref() == Some(&identity)
        }) {
            continue;
        }
        let mut aliases = Vec::new();
        if launch.operation.is_none() {
            aliases.push(setting.target.clone());
            if windows_settings::is_settings_uri(&setting.target) {
                if let Some((_, page)) = setting.target.split_once(':') {
                    aliases.push(page.replace('-', ""));
                }
            } else if let Some(stem) = Path::new(&setting.target)
                .file_stem()
                .and_then(|stem| stem.to_str())
            {
                aliases.push(stem.to_owned());
            }
        }
        let id = setting.key.unwrap_or_else(|| {
            format!(
                "windows-setting:{}:{}",
                setting.target.to_ascii_lowercase(),
                setting.name
            )
        });
        let mut entry = Entry::new(setting.name, id, "system-setting", aliases);
        // Windows exposes separate search names for these two entries even though they share an EXE.
        if launch.operation.is_none() && entry.name != "编辑系统环境变量" {
            entry.app_identity = Some(identity);
        }
        entry.system_launch = Some(launch);
        entry.category = Some(setting.category);
        entries.push(entry);
    }
}

pub fn load() -> (Vec<Entry>, Option<String>) {
    let mut entries = Vec::new();
    let mut seen = HashSet::new();
    let shell = shell::Catalog::new();
    let mut known_app_ids = HashSet::new();
    for root in platform::start_folders() {
        let mut pending = vec![root];
        while let Some(dir) = pending.pop() {
            let Ok(children) = fs::read_dir(dir) else {
                continue;
            };
            for child in children.flatten() {
                let Ok(ty) = child.file_type() else { continue };
                let path = child.path();
                if ty.is_dir() {
                    // Directory junctions can loop back to an already scanned folder.
                    if child
                        .metadata()
                        .is_ok_and(|m| m.file_attributes() & 0x400 == 0)
                    {
                        pending.push(path);
                    }
                    continue;
                }
                let ext = path
                    .extension()
                    .and_then(|s| s.to_str())
                    .unwrap_or("")
                    .to_ascii_lowercase();
                if !matches!(ext.as_str(), "lnk" | "url" | "appref-ms") {
                    continue;
                }
                let Some(name) = path.file_stem().and_then(|s| s.to_str()) else {
                    continue;
                };
                let target = path.to_string_lossy().into_owned();
                if seen.insert(target.to_lowercase()) {
                    let info = shell
                        .as_ref()
                        .filter(|_| ext == "lnk")
                        .and_then(|shell| shell.describe_path(&target));
                    let entry = if let Some(info) = info {
                        if let Some(id) = &info.id {
                            known_app_ids.insert(id.to_lowercase());
                        }
                        let identity = app_identity(&info);
                        let mut aliases = app_aliases(&info);
                        aliases.push(name.to_owned());
                        let mut entry = Entry::new(info.name, target, "app", aliases);
                        entry.app_identity = identity;
                        entry
                    } else {
                        let mut entry = Entry::new(name.into(), target, "app", vec![]);
                        if ext == "url" {
                            entry.app_identity = internet_shortcut_identity(&path);
                        }
                        entry
                    };
                    entries.push(entry);
                }
            }
        }
    }

    let system = platform::system();
    if let Some(system) = &system {
        for (name, exe, alias) in [
            ("记事本", "notepad.exe", "notepad"),
            ("计算器", "calc.exe", "calculator"),
            ("画图", "mspaint.exe", "paint"),
        ] {
            add_system_tool(&mut entries, name, system.join(exe), &[alias]);
        }

        // Windows utilities may have no Start Menu shortcut.
        for (name, file, aliases) in [
            (
                "任务管理器",
                "taskmgr.exe",
                &["taskmgr", "task manager"][..],
            ),
            ("控制面板", "control.exe", &["control", "control panel"][..]),
            (
                "设备管理器",
                "devmgmt.msc",
                &["devmgmt", "device manager"][..],
            ),
            (
                "磁盘管理",
                "diskmgmt.msc",
                &["diskmgmt", "disk management"][..],
            ),
            ("服务", "services.msc", &["services", "service manager"][..]),
            (
                "事件查看器",
                "eventvwr.msc",
                &["eventvwr", "event viewer"][..],
            ),
            (
                "系统信息",
                "msinfo32.exe",
                &["msinfo32", "system information"][..],
            ),
            (
                "资源监视器",
                "resmon.exe",
                &["resmon", "resource monitor"][..],
            ),
            (
                "远程桌面连接",
                "mstsc.exe",
                &["远程桌面", "rdp", "mstsc", "remote desktop"][..],
            ),
            (
                "命令提示符",
                "cmd.exe",
                &["cmd", "命令行", "command prompt"][..],
            ),
            (
                "Windows PowerShell",
                "WindowsPowerShell/v1.0/powershell.exe",
                &["powershell", "ps"][..],
            ),
            (
                "计算机管理",
                "compmgmt.msc",
                &["compmgmt", "computer management"][..],
            ),
            (
                "任务计划程序",
                "taskschd.msc",
                &["taskschd", "task scheduler"][..],
            ),
            ("网络连接", "ncpa.cpl", &["ncpa", "network connections"][..]),
            (
                "系统属性",
                "SystemPropertiesAdvanced.exe",
                &["sysdm", "system properties"][..],
            ),
            (
                "性能监视器",
                "perfmon.msc",
                &["perfmon", "performance monitor"][..],
            ),
        ] {
            add_system_tool(&mut entries, name, system.join(file), aliases);
        }
    }
    if let Some(windows) = platform::windows() {
        add_system_tool(
            &mut entries,
            "文件资源管理器",
            windows.join("explorer.exe"),
            &["资源管理器", "文件管理器", "explorer", "file explorer"],
        );
    }
    let mut settings = Entry::new(
        "Windows 设置".into(),
        "ms-settings:".into(),
        "app",
        vec!["settings".into(), "设置".into(), "she zhi".into()],
    );
    settings.app_identity = shell::SETTINGS_TARGET
        .split_once('\\')
        .map(|(_, id)| id.to_lowercase());
    entries.push(settings);

    if let Some(shell) = shell {
        let mut known_identities: HashSet<_> = entries
            .iter()
            .filter_map(|entry| entry.app_identity.clone())
            .collect();
        for (target, info) in shell.apps() {
            if !seen.insert(target.to_lowercase())
                || info
                    .id
                    .as_ref()
                    .is_some_and(|id| known_app_ids.contains(&id.to_lowercase()))
            {
                continue;
            }
            let identity = app_identity(&info);
            if identity
                .as_ref()
                .is_some_and(|id| !known_identities.insert(id.clone()))
            {
                continue;
            }
            let aliases = app_aliases(&info);
            let mut entry = Entry::new(info.name, target, "app", aliases);
            entry.app_identity = identity;
            entries.push(entry);
        }
    }

    // Normalize after enumeration so the packaged target remains selectable
    // when the user disables the EXE or searches by its package name.
    if let Some(system) = &system {
        normalize_builtin_apps(&mut entries, system);
    }
    add_windows_settings(&mut entries);

    let mut warning = None;
    match local_commands::load() {
        Ok(tools) => {
            for tool in tools {
                let target = tool.target.trim();
                if tool.name.trim().is_empty() || !valid_tool_target(target) {
                    warning = Some("部分自定义命令的名称或目标无效".into());
                    continue;
                }
                let available = tool.enabled();
                let mut entry = Entry::new(
                    tool.name.trim().into(),
                    target.into(),
                    "tool",
                    tool.keywords,
                );
                entry.available = available;
                entries.push(entry);
            }
        }
        Err(e) => warning = Some(e),
    }
    entries.sort_by(|a, b| (&a.target, &a.name).cmp(&(&b.target, &b.name)));
    (entries, warning)
}

fn normalize_builtin_apps(entries: &mut [Entry], system: &Path) {
    // Windows Start Menu shortcuts for these consoles add /s. Match only
    // their exact System32 launchers, never third-party files or other flags.
    let consoles = ["compmgmt.msc", "eventvwr.msc", "perfmon.msc", "taskschd.msc"]
        .map(|file| launch_identity(&system.join(file).to_string_lossy(), ""));
    for entry in entries {
        let Some(identity) = entry.app_identity.as_deref() else { continue };
        if let Some(exe) = builtin_executable(identity) {
            entry.app_identity = Some(launch_identity(&system.join(exe).to_string_lossy(), ""));
        } else if let Some(base) = identity.strip_suffix("/s").or_else(|| identity.strip_suffix("/S")) {
            if consoles.iter().any(|console| console == base) {
                entry.app_identity = Some(base.to_owned());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{launcher::catalog::search, settings::preferences::Preferences};

    #[test]
    fn console_shortcuts_only_merge_known_system_paths_and_flags() {
        let system = Path::new(r"C:\Windows\System32");
        let mut entries = Vec::new();
        for (path, args) in [
            (r"C:\Windows\System32\compmgmt.msc", ""),
            (r"c:\WINDOWS\system32\compmgmt.msc", "/s"),
            (r"C:\Windows\System32\compmgmt.msc", "/s /computer:host"),
            (r"D:\Other\compmgmt.msc", "/s"),
        ] {
            let mut entry = Entry::new("计算机管理".into(), path.into(), "app", vec![]);
            entry.app_identity = app_launch_identity(path, args);
            entries.push(entry);
        }
        normalize_builtin_apps(&mut entries, system);
        assert_eq!(entries[0].app_identity, entries[1].app_identity);
        assert_ne!(entries[0].app_identity, entries[2].app_identity);
        assert_eq!(entries[3].app_identity, app_launch_identity(r"D:\Other\compmgmt.msc", "/s"));
    }

    #[test]
    fn builtin_results_preserve_pins_aliases_and_distinct_shortcuts() {
        let system = Path::new(r"C:\Windows\System32");
        for (name, query, exe, id) in [
            ("记事本", "jsb", "notepad.exe", "Microsoft.WindowsNotepad_8wekyb3d8bbwe!App"),
            ("计算器", "jsq", "calc.exe", "Microsoft.WindowsCalculator_8wekyb3d8bbwe!App"),
            ("画图", "ht", "mspaint.exe", "Microsoft.Paint_8wekyb3d8bbwe!App"),
        ] {
            let path = system.join(exe).to_string_lossy().into_owned();
            let target = format!("shell:AppsFolder\\{id}");
            let mut native = Entry::new(name.into(), path.clone(), "app", vec![]);
            native.app_identity = Some(launch_identity(&path, ""));
            let info = shell::AppInfo {
                name: name.into(), id: Some(id.into()), link_target: None, arguments: String::new(),
            };
            let mut package = Entry::new(name.into(), target.clone(), "app", app_aliases(&info));
            package.app_identity = app_identity(&info);
            let with_args = shell::AppInfo { arguments: "notes.txt".into(), ..info };
            assert_ne!(package.app_identity, app_identity(&with_args));
            let mut entries = vec![native, package];
            normalize_builtin_apps(&mut entries, system);
            let mut prefs = Preferences::default();
            let results = |entries: &[Entry], prefs: &Preferences, q: &str| {
                search(entries, prefs, q, None).into_iter()
                    .filter(|row| row.kind == "app").map(|row| row.key.unwrap()).collect::<Vec<_>>()
            };
            assert_eq!(results(&entries, &prefs, query).len(), 1);
            assert_eq!(results(&entries, &prefs, "8wekyb3d8bbwe"), [target.clone()]);
            prefs.pins.push(target.clone());
            assert_eq!(results(&entries, &prefs, name), [target]);
            for (file, args) in [(path.clone(), "notes.txt"), (format!(r"D:\Other\{exe}"), "")] {
                let mut other = Entry::new(name.into(), file.clone(), "app", vec![]);
                other.app_identity = app_launch_identity(&file, args);
                entries.push(other);
            }
            assert_eq!(results(&entries, &prefs, query).len(), 3);
        }
    }
}
