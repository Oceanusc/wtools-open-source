use super::config::{McpServiceItem, ProviderItem};
use crate::app::session::Session;
use std::{collections::BTreeMap, sync::Mutex};
use tauri::State;

#[tauri::command]
pub fn settings_providers_config(
    state: State<'_, Mutex<Session>>,
    providers: Option<Vec<ProviderItem>>,
) -> Result<Vec<ProviderItem>, String> {
    let mut session = state.lock().unwrap();
    let Some(next) = providers else {
        return Ok(session.prefs.modules.providers.clone());
    };
    session
        .prefs
        .update(|prefs| prefs.modules.providers = next.clone())
        .map_err(|error| format!("无法保存提供商设置：{error}"))?;
    Ok(next)
}

#[tauri::command]
pub fn settings_mcp_config(
    state: State<'_, Mutex<Session>>,
    services: Option<Vec<McpServiceItem>>,
) -> Result<Vec<McpServiceItem>, String> {
    let mut session = state.lock().unwrap();
    let Some(next) = services else {
        return Ok(session.prefs.modules.mcp_services.clone());
    };
    session
        .prefs
        .update(|prefs| prefs.modules.mcp_services = next.clone())
        .map_err(|error| format!("无法保存 MCP 服务配置：{error}"))?;
    Ok(next)
}

#[tauri::command]
pub fn settings_permissions_config(
    app: tauri::AppHandle,
    state: State<'_, Mutex<Session>>,
    permissions: Option<BTreeMap<String, Vec<String>>>,
) -> Result<BTreeMap<String, Vec<String>>, String> {
    let mut session = state.lock().unwrap();
    let Some(next) = permissions else {
        return Ok(session.prefs.modules.plugin_permissions.clone());
    };
    if next.len() > 512
        || next.iter().any(|(name, values)| {
            name.is_empty()
                || name.len() > 120
                || values.iter().any(|value| {
                    !crate::plugins::permissions::CAPABILITIES.contains(&value.as_str())
                })
        })
    {
        return Err("插件名称或权限配置无效".into());
    }
    session
        .prefs
        .update(|prefs| prefs.modules.plugin_permissions = next.clone())
        .map_err(|error| format!("无法保存权限配置：{error}"))?;
    drop(session);
    crate::plugins::permissions::changed(&app);
    Ok(next)
}
