use crate::platform;
use reqwest::{blocking::Client, redirect::Policy, StatusCode};
use semver::Version;
use serde::Deserialize;
use std::{io::Read, time::Duration};

const LATEST_RELEASE_API: &str =
    "https://api.github.com/repos/Oceanusc/wtools-open-source/releases/latest";
const RELEASES_PAGE: &str = "https://github.com/Oceanusc/wtools-open-source/releases";
const MAX_RELEASE_BYTES: u64 = 512 * 1024;
const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    draft: bool,
    prerelease: bool,
}

impl Release {
    fn newer_version(&self, current: &Version) -> Result<Option<String>, String> {
        if self.draft || self.prerelease {
            return Ok(None);
        }
        let tag = self.tag_name.strip_prefix('v').unwrap_or(&self.tag_name);
        let version = Version::parse(tag).map_err(|_| "无法识别发布版本号".to_owned())?;
        Ok((version.pre.is_empty() && version.cmp_precedence(current).is_gt())
            .then(|| version.to_string()))
    }
}

fn fetch_update() -> Result<Option<String>, String> {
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
        return Err(format!("暂时无法获取 WTools 发布信息（HTTP {}）", response.status().as_u16()));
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
    release.newer_version(&current)
}

#[tauri::command]
pub(crate) async fn check_app_update() -> Result<Option<String>, String> {
    tauri::async_runtime::spawn_blocking(fetch_update)
        .await
        .map_err(|_| "更新检查未能完成".to_owned())?
}

#[tauri::command]
pub(crate) fn open_app_update_page() -> Result<(), String> {
    platform::open(RELEASES_PAGE)
}
