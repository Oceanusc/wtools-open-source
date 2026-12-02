use super::{api_error::ApiError, manifest::Feature, runtime, Registry};
use serde_json::{json, Value};
use std::sync::Mutex;
use tauri::{AppHandle, Manager};

pub(super) const ROUTE: &str = "/_wtools/features";

fn validate(value: &Value) -> Result<Feature, ApiError> {
    if value.to_string().len() > 64 * 1024 { return Err(ApiError::limit("单个动态功能最多 64 KiB")); }
    let feature: Feature = serde_json::from_value(value.clone()).map_err(|_| "无效的功能定义")?;
    if feature.code.trim().is_empty() || feature.code.len() > 256 || feature.code.chars().any(char::is_control) { return Err("功能 code 须为 1–256 字节且不能包含控制字符".into()); }
    let commands = value["cmds"].as_array().filter(|commands| !commands.is_empty() && commands.len() <= 128).ok_or("功能须包含 1–128 条指令")?;
    for command in commands {
        if let Some(keyword) = command.as_str() {
            if keyword.trim().is_empty() || keyword.len() > 512 { return Err("功能关键词不能为空或超过 512 字节".into()); }
        } else if !command.is_object() || !matches!(command["type"].as_str(), Some("regex" | "over" | "img" | "files" | "window")) {
            return Err("不支持的匹配指令".into());
        }
        if command["type"] == "regex" && !command["match"].as_str().is_some_and(super::manifest::Manifest::valid_pattern) { return Err("匹配指令的正则表达式无效".into()); }
        if command.get("exclude").is_some_and(|value| !value.as_str().is_some_and(super::manifest::Manifest::valid_pattern)) { return Err("排除正则表达式无效".into()); }
        let min=command.get("minLength").map(|value|value.as_u64().ok_or("minLength 须为非负整数")).transpose()?.unwrap_or(0);
        let max=command.get("maxLength").map(|value|value.as_u64().ok_or("maxLength 须为非负整数")).transpose()?.unwrap_or(u64::MAX);
        if min>max {return Err("minLength 不能超过 maxLength".into());}
    }
    Ok(feature)
}

pub(super) fn perform(app: &AppHandle, label: &str, body: &[u8]) -> Result<Value, ApiError> {
    let id = runtime::data_id(app, label).ok_or_else(ApiError::closed)?;
    if body.len() > 64 * 1024 { return Err(ApiError::limit("功能请求超过 64 KiB")); }
    let request: Value = serde_json::from_slice(body).map_err(|_| "无效的功能请求")?;
    let state = app.state::<Mutex<Registry>>();
    let mut registry = state.lock().unwrap();
    let plugin = registry.installed.iter().find(|plugin| plugin.id == id && plugin.available()).ok_or_else(ApiError::closed)?;
    if request["op"] == "set" && !plugin.dynamic_feature_codes.contains(&request["feature"]["code"].as_str().unwrap_or("").to_owned()) && (plugin.dynamic_feature_codes.len() >= 64 || plugin.manifest.features.len() >= 128) {
        return Err(ApiError::limit("每个插件最多 64 个动态功能，总功能数最多 128 个"));
    }
    if request["op"] == "get" {
        let features: Vec<_> = plugin.manifest.features.iter().filter(|feature| plugin.dynamic_feature_codes.contains(&feature.code)).collect();
        return Ok(json!(features));
    }
    let code = if request["op"] == "set" { validate(&request["feature"])?.code }
        else { request["code"].as_str().ok_or("缺少功能 code")?.to_owned() };
    if plugin.manifest.features.iter().any(|feature| feature.code == code) && !plugin.dynamic_feature_codes.contains(&code) {
        return Err("不能覆盖或删除清单中的静态功能".into());
    }
    let feature = if request["op"] == "set" { Some(validate(&request["feature"])?) }
        else if request["op"] == "remove" { None } else { return Err("无效的动态功能操作".into()); };
    registry.update(|plugins| {
        let plugin = plugins.iter_mut().find(|plugin| plugin.id == id).ok_or("插件已关闭")?;
        if feature.is_some() && !plugin.dynamic_feature_codes.contains(&code) && (plugin.dynamic_feature_codes.len() >= 64 || plugin.manifest.features.len() >= 128) {
            return Err("每个插件最多 64 个动态功能，总功能数最多 128 个".into());
        }
        plugin.manifest.features.retain(|feature| feature.code != code);
        plugin.dynamic_feature_codes.retain(|current| current != &code);
        if let Some(feature) = feature {
            plugin.manifest.features.push(feature);
            plugin.dynamic_feature_codes.push(code);
        }
        Ok(())
    }).map_err(ApiError::operation)?;
    drop(registry);
    super::commands::notify(app);
    Ok(json!(true))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn dynamic_features_require_stable_codes_and_usable_commands() {
        assert!(validate(&json!({"code":"favorite", "cmds":["打开收藏"]})).is_ok());
        assert!(validate(&json!({"code":"", "cmds":["打开收藏"]})).is_err());
        assert!(validate(&json!({"code":"favorite", "cmds":[]})).is_err());
    }
}
