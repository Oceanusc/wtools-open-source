use super::{
    archive::{self, limited_read, Package, DOWNLOAD_LIMIT},
    bundled, digest, hex_hash, id,
    installation::{self, MARKET_SOURCE},
    manifest::{self, Manifest},
    runtime, Installed, InstalledSummary, Registry,
};
use base64::{engine::general_purpose::STANDARD, Engine};
use reqwest::{blocking::Client, redirect::Policy, Url};
use semver::Version;
use serde::{Deserialize, Serialize};
use std::{collections::HashSet, fs, path::PathBuf, sync::Mutex, time::Duration};
use tauri::{AppHandle, Emitter, Manager};

const OFFICIAL_CATALOG_URL: &str = "https://oceanusc.github.io/wtools-plugins/catalog.json";
const CATALOG_LIMIT: usize = 512 * 1024;
const ICON_LIMIT: usize = 64 * 1024;
const ICON_DATA_URL_LIMIT: usize = 96 * 1024;

#[derive(Clone, Copy, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
enum Category {
    Text,
    Productivity,
    System,
    Network,
    Development,
    Media,
    Other,
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct PluginInfo {
    name: String,
    title: String,
    description: String,
    author: String,
    category: Category,
    version: String,
    min_wtools_version: Option<String>,
    #[serde(default)]
    published_at: u64,
    #[serde(default)]
    featured: bool,
}

impl PluginInfo {
    fn bundled(manifest: &Manifest, category: Category, featured: bool) -> Self {
        Self {
            name: manifest.name.clone(),
            title: manifest.title().into(),
            description: manifest.description.clone(),
            author: manifest.author.clone(),
            category,
            version: manifest.version.clone(),
            min_wtools_version: None,
            published_at: 0,
            featured,
        }
    }

    fn compatible(&self) -> bool {
        self.min_wtools_version.as_deref().is_none_or(|minimum| {
            let current = Version::parse(env!("CARGO_PKG_VERSION")).unwrap();
            Version::parse(minimum).is_ok_and(|version| !current.cmp_precedence(&version).is_lt())
        })
    }
}

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Release {
    #[serde(flatten)]
    info: PluginInfo,
    package: String,
    sha256: String,
    size: usize,
    #[serde(default)]
    logo: Option<String>,
}

impl Release {
    fn valid(&self) -> bool {
        let info = &self.info;
        manifest::valid_name(&info.name)
            && !info.name.to_ascii_lowercase().starts_with("dev/")
            && !info.name.eq_ignore_ascii_case(bundled::EXAMPLE_NAME)
            && !info.title.trim().is_empty()
            && info.title.len() <= 300
            && info.description.len() <= 4096
            && info.author.len() <= 240
            && info.version.len() <= 64
            && Version::parse(&info.version).is_ok()
            && info
                .min_wtools_version
                .as_deref()
                .is_some_and(|minimum| minimum.len() <= 64 && Version::parse(minimum).is_ok())
            && info.published_at <= 8_640_000_000_000_000
            && self.package.len() <= 180
            && self.package.ends_with(".zip")
            && self
                .package
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c))
            && hex_hash(&self.sha256)
            && (1..=DOWNLOAD_LIMIT).contains(&self.size)
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Catalog {
    schema_version: u32,
    plugins: Vec<Release>,
}

#[derive(Default)]
pub(crate) struct Market(Mutex<CatalogCache>);

#[derive(Default)]
struct CatalogCache {
    releases: Vec<Release>,
    note: Option<String>,
    icon_job: u64,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct MarketIconUpdate {
    name: String,
    version: String,
    logo: String,
}

#[derive(Clone, Copy, Serialize)]
#[serde(rename_all = "lowercase")]
enum Source {
    Example,
    Market,
}

#[derive(Serialize)]
#[serde(rename_all = "lowercase")]
enum MarketAction {
    Install,
    Update,
    Open,
    Manage,
    Unavailable,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct MarketEntry {
    #[serde(flatten)]
    info: PluginInfo,
    source: Source,
    action: MarketAction,
    installed_id: Option<String>,
    installed_name: Option<String>,
    installed_version: Option<String>,
    logo: Option<String>,
    reason: Option<String>,
}

impl MarketEntry {
    fn new(
        info: PluginInfo,
        source: Source,
        installed: Option<&Installed>,
        cached_icon: Option<String>,
    ) -> Self {
        let mut reason = None;
        let compatible = info.compatible();
        if !compatible {
            if let Some(minimum) = &info.min_wtools_version {
                reason = Some(format!("此版本需要 WTools {minimum} 或更高版本"));
            }
        }

        let action = match installed {
            Some(plugin) if matches!(source, Source::Market) && plugin.source != MARKET_SOURCE => {
                reason = Some("已安装来自其他来源的同名插件".into());
                MarketAction::Manage
            }
            Some(plugin)
                if matches!(source, Source::Market)
                    && compatible
                    && Version::parse(&info.version).is_ok_and(|release| {
                        Version::parse(&plugin.manifest.version)
                            .is_ok_and(|current| release.cmp_precedence(&current).is_gt())
                    }) =>
            {
                MarketAction::Update
            }
            Some(plugin) if plugin.available() => MarketAction::Open,
            Some(_) => MarketAction::Manage,
            None if compatible => MarketAction::Install,
            None => MarketAction::Unavailable,
        };
        Self {
            info,
            source,
            action,
            installed_id: installed.map(|plugin| plugin.id.clone()),
            installed_name: installed.map(|plugin| plugin.manifest.name.clone()),
            installed_version: installed.map(|plugin| plugin.manifest.version.clone()),
            logo: installed
                .and_then(Installed::display_icon)
                .or_else(|| matches!(source, Source::Example).then(bundled::example_icon))
                .or(cached_icon),
            reason,
        }
    }
}

#[derive(Serialize)]
pub(crate) struct MarketList {
    entries: Vec<MarketEntry>,
    note: Option<String>,
}

fn catalog_url() -> Result<Url, String> {
    let configured = option_env!("WTOOLS_PLUGIN_MARKET_URL")
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .unwrap_or(OFFICIAL_CATALOG_URL);
    let url = Url::parse(configured).map_err(|_| "官方插件目录地址无效")?;
    if url.scheme() != "https"
        || url.host_str().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
        || url.path().ends_with('/')
    {
        return Err("官方插件目录必须使用无凭据的 HTTPS 文件地址".into());
    }
    Ok(url)
}

fn download(url: Url, limit: usize, seconds: u64, label: &str) -> Result<Vec<u8>, String> {
    let response = Client::builder()
        .https_only(true)
        .redirect(Policy::none())
        .connect_timeout(Duration::from_secs(5))
        .timeout(Duration::from_secs(seconds))
        .user_agent(concat!("WTools/", env!("CARGO_PKG_VERSION")))
        .build()
        .map_err(|_| "无法初始化插件市场连接")?
        .get(url)
        .send()
        .map_err(|_| format!("无法连接服务器读取{label}"))?;
    if !response.status().is_success() {
        return Err(format!(
            "无法读取{label}（HTTP {}）",
            response.status().as_u16()
        ));
    }
    limited_read(response, limit).map_err(|error| format!("无法读取{label}：{error}"))
}

fn fetch_catalog() -> Result<Vec<Release>, String> {
    let url = catalog_url()?;
    let bytes = download(url, CATALOG_LIMIT, 8, "官方插件目录")?;
    let catalog: Catalog = serde_json::from_slice(&bytes).map_err(|_| "官方插件目录格式无效")?;
    let mut names = HashSet::new();
    if catalog.schema_version != 1
        || catalog.plugins.len() > 256
        || catalog
            .plugins
            .iter()
            .any(|plugin| !plugin.valid() || !names.insert(plugin.info.name.to_ascii_lowercase()))
    {
        return Err("官方插件目录的版本或插件条目无效".into());
    }
    Ok(catalog.plugins)
}

fn valid_inline_logo(value: &str) -> Option<String> {
    let trimmed = value.trim();
    (trimmed.len() <= ICON_DATA_URL_LIMIT
        && trimmed.starts_with("data:image/")
        && trimmed.contains(";base64,")
        && !trimmed.bytes().any(|b| b.is_ascii_control() || b.is_ascii_whitespace()))
    .then(|| trimmed.to_owned())
}

fn icon_cache_dir() -> Option<PathBuf> {
    crate::platform::config_dir()
        .ok()
        .map(|dir| dir.join("plugins").join("market-icons"))
}

fn read_cached_icon(sha256: &str) -> Option<Option<String>> {
    if !hex_hash(sha256) {
        return None;
    }
    let content = fs::read_to_string(icon_cache_dir()?.join(sha256)).ok()?;
    let trimmed = content.trim();
    if trimmed.is_empty() {
        Some(None)
    } else {
        Some(valid_inline_logo(trimmed))
    }
}

fn write_cached_icon(sha256: &str, icon: Option<&str>) {
    if !hex_hash(sha256) {
        return;
    }
    let Some(dir) = icon_cache_dir() else { return };
    if fs::create_dir_all(&dir).is_ok() {
        let _ = fs::write(dir.join(sha256), icon.unwrap_or(""));
    }
}

fn fetch_release_icon(release: &Release, base_url: &Url) -> Option<Option<String>> {
    if let Some(logo) = release.logo.as_deref() {
        if let Some(inline) = valid_inline_logo(logo) {
            return Some(Some(inline));
        }
        let Some(path) = archive::safe_path(logo) else {
            return Some(None);
        };
        let mime = runtime::mime(&path);
        if !mime.starts_with("image/") {
            return Some(None);
        }
        let icon_url = base_url.join(&path).ok()?;
        let bytes = download(icon_url, ICON_LIMIT, 8, "插件图标").ok()?;
        return Some(Some(format!("data:{mime};base64,{}", STANDARD.encode(bytes))));
    }

    let package_url = base_url.join(&release.package).ok()?;
    let bytes = download(package_url, release.size, 30, "插件包").ok()?;
    if bytes.len() != release.size || digest(&bytes) != release.sha256 {
        return Some(None);
    }
    let Ok(package) = Package::parse(&bytes) else {
        return Some(None);
    };
    let Ok(manifest) = Manifest::parse(&package) else {
        return Some(None);
    };
    Some(installation::package_icon(&manifest, &package))
}

fn list(app: &AppHandle, refresh: bool) -> Result<MarketList, String> {
    let market = app.state::<Market>();
    let (releases, note) = {
        let mut cache = market.0.lock().unwrap();
        if refresh {
            match fetch_catalog() {
                Ok(releases) => {
                    cache.releases = releases;
                    cache.note = None;
                }
                Err(error) => cache.note = Some(error),
            }
        }
        (cache.releases.clone(), cache.note.clone())
    };
    let registry = app.state::<Mutex<Registry>>();
    let registry = registry.lock().unwrap();
    let installed = |name: &str| {
        let target = id(name);
        registry.installed.iter().find(|plugin| plugin.id == target && !plugin.is_legacy_bundled())
    };

    let example: Manifest =
        serde_json::from_str(include_str!("../../../examples/text-workbench/plugin.json"))
            .map_err(|_| "无法读取文本工坊示例")?;
    let mut entries = vec![MarketEntry::new(
        PluginInfo::bundled(&example, Category::Text, true),
        Source::Example,
        installed(&example.name),
        None,
    )];
    let mut pending = Vec::new();
    for release in releases {
        let installed_plugin = installed(&release.info.name);
        let inline_logo = release.logo.as_deref().and_then(valid_inline_logo);
        let cached_icon = if installed_plugin.and_then(Installed::display_icon).is_some() {
            None
        } else if inline_logo.is_some() {
            inline_logo
        } else {
            match read_cached_icon(&release.sha256) {
                Some(icon) => icon,
                None => {
                    pending.push(release.clone());
                    None
                }
            }
        };
        entries.push(MarketEntry::new(
            release.info,
            Source::Market,
            installed_plugin,
            cached_icon,
        ));
    }
    let registry_note = registry.note.clone();
    drop(registry);

    if !pending.is_empty() {
        let job_id = {
            let mut cache = market.0.lock().unwrap();
            cache.icon_job = cache.icon_job.wrapping_add(1);
            cache.icon_job
        };
        let app_handle = app.clone();
        std::thread::spawn(move || {
            let Ok(base_url) = catalog_url() else { return };
            for release in pending {
                if app_handle.state::<Market>().0.lock().unwrap().icon_job != job_id {
                    break;
                }
                if let Some(maybe_icon) = fetch_release_icon(&release, &base_url) {
                    write_cached_icon(&release.sha256, maybe_icon.as_deref());
                    if let Some(logo) = maybe_icon {
                        let _ = app_handle.emit(
                            "plugin-market-icon",
                            MarketIconUpdate {
                                name: release.info.name,
                                version: release.info.version,
                                logo,
                            },
                        );
                    }
                }
            }
        });
    }

    Ok(MarketList {
        entries,
        note: note.or(registry_note),
    })
}

#[tauri::command]
pub(crate) async fn plugin_market_list(
    app: AppHandle,
    refresh: bool,
) -> Result<MarketList, String> {
    tauri::async_runtime::spawn_blocking(move || list(&app, refresh))
        .await
        .map_err(|error| error.to_string())?
}

#[tauri::command]
pub(crate) async fn plugin_market_install(
    app: AppHandle,
    name: String,
    version: String,
) -> Result<InstalledSummary, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let market = app.state::<Market>();
        let release = market
            .0
            .lock()
            .unwrap()
            .releases
            .iter()
            .find(|release| release.info.name == name && release.info.version == version)
            .cloned()
            .ok_or("市场条目已变更，请刷新后重试")?;
        if !release.info.compatible() {
            return Err("此插件要求更高版本的 WTools".into());
        }
        let target_version = Version::parse(&version).map_err(|_| "市场插件版本无效")?;
        let previous_blob = installation::market_target(&app, &name, &target_version)?;
        let url = catalog_url()?;
        let package_url = url.join(&release.package).map_err(|_| "插件包地址无效")?;
        let bytes = download(package_url, release.size, 60, "插件包")?;
        if bytes.len() != release.size || digest(&bytes) != release.sha256 {
            return Err("插件包大小或 SHA-256 校验不符".into());
        }
        drop(market);
        installation::install_market_package(app, bytes, &name, &version, previous_blob)
    })
    .await
    .map_err(|error| error.to_string())?
}
