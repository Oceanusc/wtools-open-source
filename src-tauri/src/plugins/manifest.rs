mod rules;
pub(crate) use rules::release_patterns;

use super::archive::{safe_path, Package};
use crate::{launcher::catalog::{self, Payload}, clipboard::commands::encode_rgba_png, platform::WindowInfo, settings::preferences::Preferences};
use base64::{engine::general_purpose::STANDARD, Engine};
use regex::Regex;
use serde::{Deserialize, Serialize};
use rules::{content_kind, matches_extension, matches_rule, matches_window, window_payload};
use serde_json::{json, Value};
use std::{collections::HashSet, path::Path, sync::{Arc, LazyLock, OnceLock}};

const IMAGE_PNG_LIMIT: usize = 16 * 1024 * 1024;

#[derive(Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Manifest {
    pub name: String,
    pub version: String,
    #[serde(default)]
    pub main: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub plugin_name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub logo: String,
    #[serde(default)]
    pub author: String,
    #[serde(default)]
    pub preload: String,
    #[serde(default)]
    pub(super) plugin_setting: PluginSetting,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    wtools_runtime: Option<Value>,
    #[serde(default, skip_serializing_if = "Value::is_null")]
    platform: Value,
    #[serde(default)]
    pub features: Vec<Feature>,
    #[serde(skip)]
    names: Arc<OnceLock<(catalog::IndexedKeyword, catalog::IndexedKeyword)>>,
    #[serde(default)]
    pub(super) tools: Vec<ToolDefinition>,
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct ToolDefinition {
    pub name: String,
    pub description: String,
    pub input_schema: Value,
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(default, rename_all = "camelCase")]
pub(super) struct PluginSetting {
    pub width: u32,
    pub height: u32,
    pub min_width: u32,
    pub min_height: u32,
    pub rename_drop: bool,
}

impl Default for PluginSetting {
    fn default() -> Self {
        Self { width: 800, height: 570, min_width: 410, min_height: 300, rename_drop: false }
    }
}

impl PluginSetting {
    fn validate(&self) -> Result<(), String> {
        if !(320..=4096).contains(&self.width) || !(320..=4096).contains(&self.min_width)
            || !(240..=2160).contains(&self.height) || !(240..=2160).contains(&self.min_height)
        {
            return Err("pluginSetting 窗口宽度必须在 320–4096、高度必须在 240–2160 逻辑像素之间".into());
        }
        if self.min_width > self.width || self.min_height > self.height {
            return Err("pluginSetting 的最小尺寸不能大于初始尺寸".into());
        }
        Ok(())
    }
}

#[derive(Clone, Deserialize, Serialize)]
pub struct Feature {
    pub(super) code: String,
    #[serde(default)]
    explain: String,
    #[serde(default)]
    description: String,
    #[serde(default)]
    cmds: Vec<Value>,
    #[serde(default)]
    platform: Value,
    #[serde(default, rename = "mainPush")]
    main_push: Value,
    #[serde(skip)]
    keywords: Arc<OnceLock<KeywordIndex>>,
}

struct KeywordIndex {
    plugin_id: String,
    labels: std::collections::HashMap<String, (String, catalog::IndexedKeyword)>,
}

impl Feature {
    fn keyword_index(&self, plugin_id: &str) -> &KeywordIndex {
        self.keywords.get_or_init(|| KeywordIndex {
            plugin_id: plugin_id.to_owned(),
            labels: self.cmds.iter().filter_map(Value::as_str).map(|label| {
                let id = super::keyword_shortcut_key(plugin_id, &self.code, label);
                (label.to_owned(), (id, catalog::IndexedKeyword::new(label)))
            }).collect(),
        })
    }

    fn keyword_hit(&self, plugin_id: &str, label: &str, query: &str, normalized: &str,
        prefs: &Preferences, enabled: bool) -> Option<String>
    {
        let index = self.keyword_index(plugin_id);
        let (cached_id, keyword) = index.labels.get(label)?;
        let alternate;
        let id = if index.plugin_id == plugin_id {
            cached_id
        } else {
            alternate = super::keyword_shortcut_key(plugin_id, &self.code, label);
            &alternate
        };
        (prefs.command_enabled(id) == enabled
            && (keyword.matches(normalized) || prefs.alias_matches(id, query))).then(|| id.clone())
    }
}

#[test]
fn keyword_index_keeps_live_overrides_and_plugin_identity() {
    let f: Feature = serde_json::from_value(json!({"code":"notes","cmds":["记事本"]})).unwrap();
    let mut prefs = Preferences::default();
    let id = super::keyword_shortcut_key("a", "notes", "记事本");
    assert_eq!(f.keyword_hit("a", "记事本", "JSB", "jsb", &prefs, true), Some(id.clone()));
    prefs.command_overrides.insert(id, crate::launcher::command_manager::Override {
        enabled: false, aliases: vec!["memo".into()],
    });
    assert!(f.keyword_hit("a", "记事本", "jsb", "jsb", &prefs, true).is_none());
    assert!(f.keyword_hit("a", "记事本", "memo", "memo", &prefs, false).is_some());
    assert!(f.keyword_hit("b", "记事本", "jsb", "jsb", &prefs, true).is_some());
    assert!(serde_json::to_value(f).unwrap().get("keywords").is_none());
}

#[derive(Clone, Serialize)]
pub struct Enter {
    pub code: String,
    #[serde(rename = "type")]
    kind: &'static str,
    payload: EnterPayload,
}

#[derive(Clone, Serialize)]
#[serde(untagged)]
enum EnterPayload {
    Json(Value),
    #[serde(skip_serializing)]
    Image(Arc<arboard::ImageData<'static>>),
}

fn node_preload() -> &'static Regex {
    static RULE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"\brequire\s*\(|\bmodule\.exports\b|\bprocess\.(env|versions|platform|cwd)\b|['\x22]node:").unwrap()
    });
    &RULE
}

fn preload_requirements(script: &str) -> String {
    static REQUIRE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r#"\brequire\s*\(\s*["'](node:)?([a-zA-Z][a-zA-Z0-9_/-]{0,63})["']"#).unwrap()
    });
    let mut seen = HashSet::new();
    let modules = REQUIRE.captures_iter(script)
        .filter_map(|capture| capture.get(2).map(|name| name.as_str()))
        .filter(|name| seen.insert(*name))
        .take(5)
        .collect::<Vec<_>>();
    if modules.is_empty() {
        "插件 preload 使用了需要 Electron 或 Node.js 的接口，WTools 仅支持浏览器兼容的 preload。".into()
    } else {
        format!("插件 preload 使用了 {}，WTools 仅支持浏览器兼容的 preload。", modules.join("、"))
    }
}

impl Manifest {
    pub(super) fn valid_pattern(pattern: &str) -> bool { rules::compile_pattern(pattern).is_some() }

    pub(super) fn feature_enter(&self, code: &str) -> Option<Enter> {
        self.features.iter().any(|feature| feature.code == code && windows(&feature.platform))
            .then(|| Enter { code: code.to_owned(), kind: "text", payload: EnterPayload::Json(json!("")) })
    }

    pub fn parse(package: &Package) -> Result<Self, String> {
        let raw = package
            .get("plugin.json")
            .ok_or("插件包根目录缺少 plugin.json")?;
        if raw.len() > 256 * 1024 {
            return Err("plugin.json 体积过大".into());
        }
        let raw = raw.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(raw);
        let mut m: Self = serde_json::from_slice(raw)
            .map_err(|e| format!("无法读取插件清单：{e}"))?;
        if !windows(&m.platform) {
            return Err("该插件未声明支持 Windows".into());
        }
        if !valid_name(&m.name) || m.version.trim().is_empty() || m.version.len() > 64 {
            return Err("插件名称或版本无效".into());
        }
        m.plugin_setting.validate()?;
        if let Some(reason) = m.runtime_unavailable() {
            return Err(reason.into());
        }
        if m.main.trim().is_empty() && !m.preload.trim().is_empty() {
            return Err("Web 插件必须提供 main 指向的 HTML 页面。".into());
        }
        m.main = safe_path(&m.main).ok_or("main 必须是包内 HTML 相对路径")?;
        if !m.main.to_ascii_lowercase().ends_with(".html") || package.get(&m.main).is_none() {
            return Err("找不到 main 指向的 HTML 页面".into());
        }
        if !m.preload.trim().is_empty() {
            m.preload = safe_path(&m.preload).ok_or("preload 必须是包内相对路径")?;
            let data = package.get(&m.preload).ok_or("找不到插件声明的 preload")?;
            if data.len() > 1024 * 1024 {
                return Err("preload 超过 WTools 的 1 MiB 脚本上限。".into());
            }
            let script = std::str::from_utf8(data).map_err(|_| "preload 不是 UTF-8 JavaScript")?;
            if node_preload().is_match(script) {
                return Err(preload_requirements(script));
            }
        }
        if m.features.len() > 128
            || m.features
                .iter()
                .any(|f| f.code.len() > 256 || f.cmds.len() > 128)
        {
            return Err("插件声明了过多功能或指令".into());
        }
        if m.tools.len() > 32 { return Err("插件最多声明 32 个 MCP 工具".into()); }
        let mut tool_names = HashSet::new();
        for tool in &m.tools {
            if tool.name.is_empty() || tool.name.len() > 48
                || !tool.name.bytes().all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-'))
                || !tool_names.insert(tool.name.clone()) || tool.description.len() > 4096
                || tool.input_schema["type"] != "object" || tool.input_schema.to_string().len() > 16 * 1024 {
                return Err("MCP 工具名称须唯一且为 1–48 个英文字母、数字、_ 或 -；inputSchema 须为不超过 16 KiB 的 object schema".into());
            }
        }
        Ok(m)
    }

    pub(super) fn runtime_unavailable(&self) -> Option<&'static str> {
        let name = self.name.strip_prefix("dev/").unwrap_or(&self.name);
        if name.eq_ignore_ascii_case("wtools-quickcommand") {
            return Some("此快捷命令接入插件已停止支持。");
        }
        self.wtools_runtime
            .as_ref()
            .map(|_| "此插件依赖外部运行环境，WTools 仅运行 Web 插件。")
    }

    pub(super) fn matches_name(&self, normalized: &str) -> bool {
        let (title, name) = self.names.get_or_init(|| (
            catalog::IndexedKeyword::new(self.title()),
            catalog::IndexedKeyword::new(&self.name),
        ));
        title.matches(normalized) || name.matches(normalized)
    }

    pub fn title(&self) -> &str {
        if !self.title.trim().is_empty() {
            &self.title
        } else if !self.plugin_name.trim().is_empty() {
            &self.plugin_name
        } else {
            &self.name
        }
    }

    pub fn default_enter(&self) -> Enter {
        Enter {
            code: self
                .features
                .iter()
                .find(|f| windows(&f.platform))
                .map(|f| f.code.clone())
                .unwrap_or_default(),
            kind: "text",
            payload: EnterPayload::Json(json!("")),
        }
    }

    pub(super) fn keyword_enter(&self, code: &str, keyword: &str) -> Option<Enter> {
        self.features.iter()
            .filter(|feature| feature.code == code && windows(&feature.platform))
            .any(|feature| feature.cmds.iter().any(|rule| rule.as_str() == Some(keyword)))
            .then(|| Enter {
                code: code.to_owned(), kind: "text", payload: EnterPayload::Json(json!(keyword)),
            })
    }

    pub(super) fn commands(
        &self,
        query: &str,
        normalized: &str,
        context: Option<&Payload>,
        plugin_id: &str,
        prefs: &Preferences,
    ) -> Vec<(String, Enter, String)> {
        if query.is_empty() && context.is_none() {
            return vec![];
        }
        let mut hits = Vec::new();
        for f in self.features.iter().filter(|f| windows(&f.platform)) {
            let exact_keyword = if context.is_none() {
                f.cmds.iter().find(|rule| rule.as_str()
                    .is_some_and(|label| label.eq_ignore_ascii_case(query)))
            } else {
                None
            };
            for rule in exact_keyword.into_iter().chain(&f.cmds) {
                if rule.get("type").and_then(Value::as_str) == Some("over") {
                    continue;
                }
                if let Some(label) = rule.as_str() {
                    if context.is_some() { continue; }
                    if let Some(id) = f.keyword_hit(plugin_id, label, query, normalized, prefs, true) {
                        hits.push((
                            label.to_owned(),
                            Enter {
                                code: f.code.clone(),
                                kind: "text",
                                payload: EnterPayload::Json(json!(query)),
                            },
                            id,
                        ));
                        break;
                    }
                    continue;
                }
                if let Some((kind, payload)) = matches_rule(rule, query, context) {
                    let id = super::rule_shortcut_key(plugin_id, &f.code, rule);
                    let title = self.rule_title(f, rule);
                    if !prefs.command_enabled(&id) || (context.is_some() && !query.is_empty()
                        && !catalog::keyword_matches(title, query) && !prefs.alias_matches(&id, query))
                    {
                        continue;
                    }
                    hits.push((
                        title.into(),
                        Enter {
                            code: f.code.clone(),
                            kind,
                            payload,
                        },
                        id,
                    ));
                    break;
                }
            }
            let mut labels = HashSet::new();
            for rule in &f.cmds {
                if rule.get("type").and_then(Value::as_str) != Some("over") {
                    continue;
                }
                let title = self.rule_title(f, rule);
                let id = super::rule_shortcut_key(plugin_id, &f.code, rule);
                if !prefs.command_enabled(&id) || (context.is_some() && !query.is_empty()
                    && !catalog::keyword_matches(title, query) && !prefs.alias_matches(&id, query))
                {
                    continue;
                }
                if let Some((kind, payload)) = matches_rule(rule, query, context) {
                    if labels.insert(title) {
                        hits.push((title.to_owned(), Enter { code: f.code.clone(), kind, payload }, id));
                    }
                }
            }
        }
        hits
    }

    fn rule_title<'a>(&'a self, feature: &'a Feature, rule: &'a Value) -> &'a str {
        rule.get("label").and_then(Value::as_str).filter(|label| !label.is_empty())
            .or_else(|| (!feature.explain.is_empty()).then_some(feature.explain.as_str()))
            .or_else(|| (!feature.description.is_empty()).then_some(feature.description.as_str()))
            .unwrap_or(self.title())
    }

    pub(super) fn supports_main_push(&self) -> bool {
        self.runtime_unavailable().is_none() && self.features.iter().any(|feature| {
            feature.main_push.as_bool() == Some(true) && windows(&feature.platform) && !feature.cmds.is_empty()
        })
    }

    pub(super) fn disabled_keyword_matches(&self, query: &str, normalized: &str, plugin_id: &str, prefs: &Preferences) -> bool {
        if query.is_empty() { return false; }
        self.features.iter().filter(|feature| windows(&feature.platform)).any(|feature| {
            feature.cmds.iter().filter_map(Value::as_str).any(|label| {
                feature.keyword_hit(plugin_id, label, query, normalized, prefs, false).is_some()
            })
        })
    }

    pub(super) fn main_push_commands(
        &self, query: &str, context: Option<&Payload>, plugin_id: &str, prefs: &Preferences,
    ) -> Vec<(String, Enter, String)> {
        let text = match context {
            Some(Payload::Text(text)) => text.as_ref(),
            None => query.trim(),
            _ => return Vec::new(),
        };
        if text.trim().is_empty() || text.len() > 64 * 1024 {
            return Vec::new();
        }
        let lower_text = text.trim().to_lowercase();
        let mut codes = HashSet::new();
        self.features.iter().filter(|feature| feature.main_push.as_bool() == Some(true) && windows(&feature.platform))
            .filter_map(|feature| {
                let named = feature.cmds.iter().filter_map(Value::as_str).find_map(|label| {
                    let id = super::keyword_shortcut_key(plugin_id, &feature.code, label);
                    let matches = catalog::keyword_matches(label, text) || prefs.alias_matches(&id, text)
                        || lower_text.strip_prefix(&label.to_lowercase())
                            .and_then(|rest| rest.chars().next()).is_some_and(char::is_whitespace);
                    (matches && prefs.command_enabled(&id))
                        .then(|| (label, "text", EnterPayload::Json(json!(text)), id))
                });
                let matched = named.or_else(|| feature.cmds.iter().find_map(|rule| {
                    let (kind, payload) = matches_rule(rule, query, context)?;
                    let id = super::rule_shortcut_key(plugin_id, &feature.code, rule);
                    let title = self.rule_title(feature, rule);
                    (prefs.command_enabled(&id) && (context.is_none() || query.is_empty()
                        || catalog::keyword_matches(title, query) || prefs.alias_matches(&id, query)))
                        .then(|| (title, kind, payload, id))
                }));
                let (title, kind, payload, id) = matched?;
                codes.insert(feature.code.as_str()).then(|| {
                    (title.to_owned(), Enter { code: feature.code.clone(), kind, payload }, id)
                })
            })
            .take(2)
            .collect()
    }

    pub(super) fn window_commands(
        &self, query: &str, window: &WindowInfo, limit: usize, plugin_id: &str, prefs: &Preferences,
    ) -> Vec<(String, Enter, String)> {
        let mut hits = Vec::new();
        let mut payload = None;
        for feature in self.features.iter().filter(|feature| windows(&feature.platform)) {
            for rule in &feature.cmds {
                if rule.get("type").and_then(Value::as_str) != Some("window") { continue; }
                let title = self.rule_title(feature, rule);
                let id = super::rule_shortcut_key(plugin_id, &feature.code, rule);
                if !prefs.command_enabled(&id)
                    || (!query.is_empty() && !catalog::keyword_matches(title, query) && !prefs.alias_matches(&id, query))
                    || !matches_window(rule, window)
                {
                    continue;
                }
                let payload = payload.get_or_insert_with(|| window_payload(window));
                hits.push((title.to_owned(), Enter {
                    code: feature.code.clone(), kind: "window", payload: EnterPayload::Json(payload.clone()),
                }, id));
                if hits.len() == limit { return hits; }
            }
        }
        hits
    }

    pub(super) fn shortcut_rule(&self, code: &str, digest: &str, window: bool) -> Option<(&str, &Value)> {
        self.features.iter()
            .filter(|feature| feature.code == code && windows(&feature.platform))
            .find_map(|feature| {
                let rule = feature.cmds.iter().find(|rule| {
                    rule.get("type").and_then(Value::as_str)
                        .is_some_and(|kind| if window { kind == "window" } else { content_kind(kind) })
                        && super::digest(rule.to_string()) == digest
                })?;
                Some((self.rule_title(feature, rule), rule))
            })
    }

    pub(super) fn window_shortcut(&self, code: &str, digest: &str, window: &WindowInfo) -> Option<(String, Enter)> {
        let (title, rule) = self.shortcut_rule(code, digest, true)?;
        matches_window(rule, window).then(|| (title.to_owned(), Enter {
            code: code.to_owned(), kind: "window", payload: EnterPayload::Json(window_payload(window)),
        }))
    }

    pub(super) fn content_shortcut(&self, code: &str, digest: &str, context: &Payload) -> Option<(String, Enter)> {
        let (title, rule) = self.shortcut_rule(code, digest, false)?;
        let (kind, payload) = matches_rule(rule, "", Some(context))?;
        Some((title.to_owned(), Enter { code: code.to_owned(), kind, payload }))
    }

    pub(super) fn declared_commands<'a>(
        &'a self, plugin_id: &'a str,
    ) -> impl Iterator<Item = (String, &'a str, &'a str)> + 'a {
        self.features.iter().filter(|feature| windows(&feature.platform)).flat_map(move |feature| {
            feature.cmds.iter().filter_map(move |rule| {
                if let Some(label) = rule.as_str() {
                    return Some((super::keyword_shortcut_key(plugin_id, &feature.code, label), label, "text"));
                }
                let kind = rule.get("type")?.as_str()?;
                (kind == "window" || content_kind(kind)).then(|| {
                    (super::rule_shortcut_key(plugin_id, &feature.code, rule), self.rule_title(feature, rule), kind)
                })
            })
        })
    }
}

pub fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 120
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-/@".contains(&b))
        && !name
            .split('/')
            .any(|v| v.is_empty() || v == "." || v == "..")
}

fn windows(value: &Value) -> bool {
    value.is_null()
        || value.as_str() == Some("win32")
        || value
            .as_array()
            .is_some_and(|a| a.iter().any(|p| p.as_str() == Some("win32")))
}

impl Enter {
    pub(super) fn kind(&self) -> &str { self.kind }
    pub(super) fn is_text_content_rule(&self) -> bool {
        matches!(self.kind, "regex" | "over")
    }

    pub(super) fn is_regex(&self) -> bool {
        self.kind == "regex"
    }

    pub(super) fn is_recommendation(&self) -> bool {
        self.kind == "over"
    }

    pub(super) fn is_window_match(&self) -> bool {
        self.kind == "window"
    }

    pub fn prepare(mut self) -> Result<Self, String> {
        let payload = match &mut self.payload {
            EnterPayload::Image(image) => {
                let png = encode_rgba_png(image.width as u32, image.height as u32, &image.bytes)
                    .map_err(|error| format!("无法编码插件图片：{error}"))?;
                if png.len() > IMAGE_PNG_LIMIT {
                    return Err("图片编码后超过插件输入的 16 MiB 上限".into());
                }
                let uri = format!("data:image/png;base64,{}", STANDARD.encode(png));
                self.payload = EnterPayload::Json(Value::String(uri));
                return Ok(self);
            }
            EnterPayload::Json(payload) if self.kind == "files" => payload,
            _ => return Ok(self),
        };
        let file_type = payload.get("fileType").and_then(Value::as_str);
        let extensions = payload.get("extensions").and_then(Value::as_array);
        let items = payload
            .get("items")
            .and_then(Value::as_array)
            .ok_or("文件指令参数无效")?;
        let mut files = Vec::with_capacity(items.len());
        for item in items {
            let path = item
                .get("path")
                .and_then(Value::as_str)
                .ok_or("文件路径无效")?;
            let attrs = std::fs::metadata(path).ok();
            let is_file = attrs.as_ref().is_some_and(|v| v.is_file());
            let is_dir = attrs.as_ref().is_some_and(|v| v.is_dir());
            if (file_type == Some("file") && !is_file) || (file_type == Some("directory") && !is_dir) {
                return Err("剪贴板中的项目类型与插件指令不匹配".into());
            }
            if let Some(allowed) = extensions {
                if !is_file && !is_dir {
                    return Err("无法确认剪贴板中的项目类型以筛选扩展名".into());
                }
                if is_file && !matches_extension(Path::new(path), allowed) {
                    return Err("剪贴板中的文件扩展名与插件指令不匹配".into());
                }
            }
            let mut item = item.clone();
            item["isFile"] = json!(is_file);
            item["isDirectory"] = json!(is_dir);
            files.push(item);
        }
        *payload = json!(files);
        Ok(self)
    }
}
