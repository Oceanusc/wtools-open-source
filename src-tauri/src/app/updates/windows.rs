use crate::platform;
use base64::{engine::general_purpose::STANDARD, Engine};
use std::{
    ffi::OsString,
    fs::{self, File, OpenOptions},
    io,
    os::windows::{ffi::OsStringExt, process::CommandExt},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    ptr::null_mut,
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use windows_sys::Win32::{
    Foundation::{ERROR_FILE_NOT_FOUND, ERROR_PATH_NOT_FOUND, ERROR_SUCCESS},
    System::{
        Registry::{
            RegGetValueW, HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ,
            RRF_SUBKEY_WOW6432KEY,
        },
        Threading::CREATE_NO_WINDOW,
    },
};

const UNINSTALL_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\WTools";
const UPDATE_SCRIPT: &str = include_str!("apply.ps1");

// The first main-window search confirms that WebView2 and the command bridge are live.
pub(crate) fn confirm_startup() {
    use windows_sys::Win32::{
        Foundation::CloseHandle,
        System::Threading::{OpenEventW, SetEvent, EVENT_MODIFY_STATE},
    };
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        let Ok(token) = std::env::var("WTOOLS_UPDATE_TOKEN") else { return };
        if token.len() != 32 || !token.bytes().all(|b| b.is_ascii_hexdigit()) { return; }
        let name: Vec<_> = format!("Local\\WTools-Started-{token}").encode_utf16().chain([0]).collect();
        unsafe {
            let event = OpenEventW(EVENT_MODIFY_STATE, 0, name.as_ptr());
            if !event.is_null() {
                SetEvent(event);
                CloseHandle(event);
            }
        }
    });
}

pub(super) struct Target {
    exe: PathBuf,
    install_scope: Option<&'static str>,
}

impl Target {
    pub(super) fn current() -> Result<Self, String> {
        let exe = std::env::current_exe().map_err(|error| format!("找不到当前 WTools：{error}"))?;
        let canonical = exe
            .canonicalize()
            .map_err(|error| format!("无法确认 WTools 的安装路径：{error}"))?;
        for (hive, scope) in [
            (HKEY_CURRENT_USER, "CurrentUser"),
            (HKEY_LOCAL_MACHINE, "AllUsers"),
        ] {
            for view in [0, RRF_SUBKEY_WOW6432KEY] {
                let installed = install_location(hive, view)
                    .map_err(|error| format!("无法读取 WTools 的安装信息：{error}"))?;
                if installed
                    .and_then(|dir| dir.join("wtools.exe").canonicalize().ok())
                    .as_ref()
                    == Some(&canonical)
                {
                    return Ok(Self {
                        exe,
                        install_scope: Some(scope),
                    });
                }
            }
        }
        Ok(Self {
            exe,
            install_scope: None,
        })
    }

    pub(super) fn is_installed(&self) -> bool {
        self.install_scope.is_some()
    }

    pub(super) fn start_update(
        &self,
        filename: &str,
        version: &str,
        prepare: impl FnOnce(&mut File, &Path) -> Result<String, String>,
    ) -> Result<(), String> {
        let root = if self.is_installed() {
            platform::config_dir()
                .map_err(|error| error.to_string())?
                .join("updates")
        } else {
            self.exe.parent().ok_or("找不到便携版所在目录")?.to_owned()
        };
        let timestamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let stage = root.join(format!(".wtools-update-{}-{timestamp}", std::process::id()));
        fs::create_dir_all(&root)
            .and_then(|_| fs::create_dir(&stage))
            .map_err(|error| format!("无法在更新目录中写入文件：{error}"))?;

        let package = stage.join(filename);
        let ready = stage.join("ready");
        let archive = stage.join("download.zip");
        let result = (|| -> Result<(), String> {
            let mut file = OpenOptions::new().write(true).create_new(true).open(&package)
                .map_err(|error| format!("无法创建更新文件：{error}"))?;
            let digest = prepare(&mut file, &archive)?;
            file.sync_all().map_err(|error| format!("无法保存更新文件：{error}"))?;
            drop(file);
            if archive.exists() {
                fs::remove_file(&archive).map_err(|error| format!("无法清理更新压缩包：{error}"))?;
            }
            self.launch_worker(&package, &ready, &digest, version)
                .map_err(|error| format!("无法启动更新：{error}"))
        })();
        if let Err(error) = result {
            let _ = fs::remove_file(&archive);
            let _ = fs::remove_file(&ready);
            let _ = fs::remove_file(&package);
            let _ = fs::remove_dir(&stage);
            return Err(error);
        }
        Ok(())
    }

    fn launch_worker(
        &self,
        package: &Path,
        ready: &Path,
        digest: &str,
        version: &str,
    ) -> io::Result<()> {
        let powershell = platform::system()
            .ok_or_else(|| io::Error::other("找不到 Windows 系统目录"))?
            .join("WindowsPowerShell/v1.0/powershell.exe");
        let script = STANDARD.encode(
            UPDATE_SCRIPT
                .encode_utf16()
                .flat_map(u16::to_le_bytes)
                .collect::<Vec<_>>(),
        );
        let mut worker = Command::new(powershell)
            .args([
                "-NoProfile",
                "-NonInteractive",
                "-STA",
                "-EncodedCommand",
                &script,
            ])
            .env("WTOOLS_UPDATE_APP", &self.exe)
            .env("WTOOLS_UPDATE_PACKAGE", package)
            .env("WTOOLS_UPDATE_READY", ready)
            .env("WTOOLS_UPDATE_PARENT", std::process::id().to_string())
            .env(
                "WTOOLS_UPDATE_SCOPE",
                self.install_scope.unwrap_or_default(),
            )
            .env("WTOOLS_UPDATE_SHA256", digest)
            .env("WTOOLS_UPDATE_VERSION", version)
            .creation_flags(CREATE_NO_WINDOW)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()?;

        // Keep WTools open until the worker has validated the package and can wait for this process.
        let deadline = Instant::now() + Duration::from_secs(15);
        loop {
            if ready.is_file() {
                return Ok(());
            }
            match worker.try_wait() {
                Ok(Some(status)) => {
                    return Err(io::Error::other(format!("更新进程提前退出（{status}）")))
                }
                Ok(None) if Instant::now() < deadline => thread::sleep(Duration::from_millis(50)),
                _ => {
                    let _ = worker.kill();
                    let _ = worker.wait();
                    return Err(io::Error::other("更新进程未能就绪"));
                }
            }
        }
    }
}

fn install_location(hive: HKEY, view: u32) -> io::Result<Option<PathBuf>> {
    let key: Vec<u16> = UNINSTALL_KEY.encode_utf16().chain(Some(0)).collect();
    let name: Vec<u16> = "InstallLocation".encode_utf16().chain(Some(0)).collect();
    let mut buffer = vec![0u16; 32_768];
    let mut size = (buffer.len() * std::mem::size_of::<u16>()) as u32;
    let status = unsafe {
        RegGetValueW(
            hive,
            key.as_ptr(),
            name.as_ptr(),
            RRF_RT_REG_SZ | view,
            null_mut(),
            buffer.as_mut_ptr().cast(),
            &mut size,
        )
    };
    match status {
        ERROR_FILE_NOT_FOUND | ERROR_PATH_NOT_FOUND => Ok(None),
        ERROR_SUCCESS => {
            let len = buffer
                .iter()
                .position(|&unit| unit == 0)
                .unwrap_or(buffer.len());
            let path = &buffer[..len];
            let quote = [u16::from(b'"')];
            let path = path
                .strip_prefix(&quote)
                .and_then(|path| path.strip_suffix(&quote))
                .unwrap_or(path);
            Ok((!path.is_empty()).then(|| PathBuf::from(OsString::from_wide(path))))
        }
        code => Err(io::Error::from_raw_os_error(code as i32)),
    }
}
