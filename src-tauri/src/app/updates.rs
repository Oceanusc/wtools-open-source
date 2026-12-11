mod windows;

use crate::platform;
use reqwest::{blocking::Client, redirect::Policy, StatusCode};
use semver::Version;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{
    fmt::Write,
    io::{Cursor, Read},
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};
use tauri::AppHandle;
use zip::ZipArchive;

const LATEST_RELEASE_API: &str =
    "https://api.github.com/repos/Oceanusc/wtools-open-source/releases/latest";
const RELEASES_PAGE: &str = "https://github.com/Oceanusc/wtools-open-source/releases";
const MAX_RELEASE_BYTES: u64 = 512 * 1024;
const MAX_PACKAGE_BYTES: u64 = 128 * 1024 * 1024;
const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");
static INSTALLING: AtomicBool = AtomicBool::new(false);

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    draft: bool,
    prerelease: bool,
    assets: Vec<ReleaseAsset>,
}

#[derive(Deserialize)]
struct ReleaseAsset {
    name: String,
    size: u64,
    digest: Option<String>,
    state: String,
}

impl Release {
    fn newer_version(&self, current: &Version) -> Result<Option<Version>, String> {
        if self.draft || self.prerelease {
            return Ok(None);
        }
        let tag = self.tag_name.strip_prefix('v').unwrap_or(&self.tag_name);
        let version = Version::parse(tag).map_err(|_| "无法识别发布版本号".to_owned())?;
        Ok((version.pre.is_empty() && version.cmp_precedence(current).is_gt()).then_some(version))
    }
}

fn fetch_update() -> Result<Option<(Release, Version)>, String> {
    let current = Version::parse(CURRENT_VERSION).map_err(|_| "无法识别当前版本号".to_owned())?;
    let client = Client::builder()
        .timeout(Duration::from_secs(8))
        .https_only(true)
        .redirect(Policy::none())
        .user_agent(concat!("WTools/", env!("CARGO_PKG_VERSION")))
        .build()
        .map_err(|_| "无法初始化更新检查".to_owned())?;
    let response = client
        .get(LATEST_RELEASE_API)
        .header("Accept", "application/vnd.github+json")
        .send()
        .map_err(|_| "无法连接 GitHub 检查更新".to_owned())?;
    if response.status() == StatusCode::NOT_FOUND {
        return Ok(None);
    }
    if !response.status().is_success() {
        return Err(format!(
            "暂时无法获取 WTools 发布信息（HTTP {}）",
            response.status().as_u16()
        ));
    }

    let mut body = Vec::new();
    response
        .take(MAX_RELEASE_BYTES + 1)
        .read_to_end(&mut body)
        .map_err(|_| "无法读取 WTools 发布信息".to_owned())?;
    if body.len() as u64 > MAX_RELEASE_BYTES {
        return Err("WTools 发布信息超过大小限制".into());
    }
    let release: Release =
        serde_json::from_slice(&body).map_err(|_| "无法识别 WTools 发布信息".to_owned())?;
    Ok(release
        .newer_version(&current)?
        .map(|version| (release, version)))
}

fn download_asset(release: &Release, name: &str) -> Result<Vec<u8>, String> {
    let asset = release
        .assets
        .iter()
        .find(|asset| asset.name == name && asset.state == "uploaded")
        .ok_or("此版本没有对应的更新包，请打开发布页查看下载")?;
    let digest = asset
        .digest
        .as_deref()
        .and_then(|value| value.strip_prefix("sha256:"))
        .filter(|value| value.len() == 64 && value.bytes().all(|byte| byte.is_ascii_hexdigit()))
        .ok_or("此更新包缺少有效的 SHA-256，请打开发布页查看下载")?;
    if asset.size == 0 || asset.size > MAX_PACKAGE_BYTES {
        return Err("更新包大小无效".into());
    }

    let client = Client::builder()
        .connect_timeout(Duration::from_secs(8))
        .timeout(Duration::from_secs(300))
        .https_only(true)
        .redirect(Policy::custom(|attempt| {
            let url = attempt.url();
            if attempt.previous().len() >= 5
                || url.scheme() != "https"
                || url.port_or_known_default() != Some(443)
                || !url.username().is_empty()
                || url.password().is_some()
                || !matches!(
                    url.host_str(),
                    Some(
                        "github.com"
                            | "release-assets.githubusercontent.com"
                            | "objects.githubusercontent.com"
                    )
                )
            {
                return attempt.error("无效的更新下载地址");
            }
            attempt.follow()
        }))
        .user_agent(concat!("WTools/", env!("CARGO_PKG_VERSION")))
        .build()
        .map_err(|_| "无法初始化更新下载".to_owned())?;
    let url = format!("{RELEASES_PAGE}/download/{}/{name}", release.tag_name);
    let response = client
        .get(url)
        .send()
        .and_then(|response| response.error_for_status())
        .map_err(|error| format!("无法下载更新包：{}", error.without_url()))?;
    let mut bytes = Vec::new();
    response
        .take(asset.size + 1)
        .read_to_end(&mut bytes)
        .map_err(|error| format!("无法读取更新包：{error}"))?;
    if bytes.len() as u64 != asset.size || !sha256(&bytes).eq_ignore_ascii_case(digest) {
        return Err("更新包校验失败，请重试".into());
    }
    Ok(bytes)
}

fn sha256(bytes: &[u8]) -> String {
    let mut hash = String::with_capacity(64);
    for byte in Sha256::digest(bytes) {
        write!(hash, "{byte:02x}").unwrap();
    }
    hash
}

fn portable_exe(bytes: Vec<u8>) -> Result<Vec<u8>, String> {
    let mut zip = ZipArchive::new(Cursor::new(bytes)).map_err(|_| "无法打开便携更新包")?;
    let entry = zip
        .by_name("wtools.exe")
        .map_err(|_| "便携更新包缺少 wtools.exe")?;
    if !entry.is_file() || entry.size() == 0 || entry.size() > MAX_PACKAGE_BYTES {
        return Err("便携更新包中的 EXE 无效".into());
    }
    let size = entry.size();
    let mut exe = Vec::new();
    entry
        .take(size + 1)
        .read_to_end(&mut exe)
        .map_err(|_| "无法解压便携更新包")?;
    if exe.len() as u64 != size || !exe.starts_with(b"MZ") {
        return Err("便携更新包中的 EXE 无效".into());
    }
    Ok(exe)
}

fn prepare_install(version: &str) -> Result<(), String> {
    let (release, latest) = fetch_update()?.ok_or("已没有可安装的更新")?;
    if latest.to_string() != version {
        return Err("可用版本已变更，请重新检查更新".into());
    }

    let target = windows::Target::current()?;
    let (filename, bytes) = if target.is_installed() {
        let name = format!("WTools-{latest}-win-x64-setup.exe");
        let bytes = download_asset(&release, &name)?;
        (name, bytes)
    } else {
        let zip = download_asset(&release, "WTools-Everything-windows-x64.zip")?;
        ("wtools.exe".into(), portable_exe(zip)?)
    };
    target.start_update(&filename, &bytes, &sha256(&bytes), version)
}

#[tauri::command]
pub(crate) async fn check_app_update() -> Result<Option<String>, String> {
    tauri::async_runtime::spawn_blocking(fetch_update)
        .await
        .map_err(|_| "更新检查未能完成".to_owned())?
        .map(|update| update.map(|(_, version)| version.to_string()))
}

#[tauri::command]
pub(crate) async fn install_app_update(app: AppHandle, version: String) -> Result<(), String> {
    if INSTALLING.swap(true, Ordering::AcqRel) {
        return Err("正在安装更新".into());
    }
    let result = tauri::async_runtime::spawn_blocking(move || prepare_install(&version))
        .await
        .map_err(|_| "无法准备更新".to_owned())
        .and_then(|result| result);
    match result {
        Ok(()) => {
            crate::launcher::window::quit_launcher(app);
            Ok(())
        }
        Err(error) => {
            INSTALLING.store(false, Ordering::Release);
            Err(error)
        }
    }
}

#[tauri::command]
pub(crate) fn open_app_update_page() -> Result<(), String> {
    platform::open(RELEASES_PAGE)
}
