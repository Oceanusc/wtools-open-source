use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Deserialize, PartialEq, Serialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ProviderItem {
    pub id: String,
    pub category: String,
    pub name: String,
    pub base_url: String,
    pub api_key: String,
    pub model: String,
    pub enabled: bool,
}

impl Default for ProviderItem {
    fn default() -> Self {
        Self {
            id: String::new(),
            category: "ai".into(),
            name: String::new(),
            base_url: String::new(),
            api_key: String::new(),
            model: String::new(),
            enabled: true,
        }
    }
}

#[derive(Clone, Deserialize, PartialEq, Serialize)]
#[serde(default, rename_all = "camelCase")]
pub struct McpServiceItem {
    pub id: String,
    pub name: String,
    pub transport: String,
    pub command_or_url: String,
    pub args: String,
    pub enabled: bool,
}

impl Default for McpServiceItem {
    fn default() -> Self {
        Self {
            id: String::new(),
            name: String::new(),
            transport: "stdio".into(),
            command_or_url: String::new(),
            args: String::new(),
            enabled: true,
        }
    }
}

#[derive(Clone, Deserialize, PartialEq, Serialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ScheduledTaskItem {
    pub id: String,
    pub name: String,
    pub cron: String,
    pub command: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command_id: Option<String>,
    pub enabled: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_run_minute: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_result: Option<String>,
}

impl Default for ScheduledTaskItem {
    fn default() -> Self {
        Self {
            id: String::new(),
            name: String::new(),
            cron: "0 * * * *".into(),
            command: String::new(),
            command_id: None,
            enabled: true,
            last_run_minute: None,
            last_result: None,
        }
    }
}

fn default_http_port() -> u16 {
    31200
}

#[derive(Clone, Deserialize, PartialEq, Serialize)]
#[serde(default, rename_all = "camelCase")]
pub struct HttpServiceConfig {
    pub enabled: bool,
    pub mcp_enabled: bool,
    #[serde(default = "default_http_port")]
    pub port: u16,
    pub token: String,
}

impl Default for HttpServiceConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            port: default_http_port(),
            token: String::new(),
            mcp_enabled: false,
        }
    }
}

#[derive(Clone, Default, Deserialize, PartialEq, Serialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ExtraModulesConfig {
    pub providers: Vec<ProviderItem>,
    pub mcp_services: Vec<McpServiceItem>,
    pub scheduled_tasks: Vec<ScheduledTaskItem>,
    pub plugin_permissions: BTreeMap<String, Vec<String>>,
    pub http_service: HttpServiceConfig,
}
