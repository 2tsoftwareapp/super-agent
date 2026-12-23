//! External MCP server registry loaded from `.super-agent/mcp.json`.
//! Repo files NEVER contain secrets — only env var names (`required_env`) whose values
//! are resolved locally on each developer's machine.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum McpToolPolicy {
    ReadAutoWriteAsk,
    AlwaysAsk,
    ReadOnly,
}

impl Default for McpToolPolicy {
    fn default() -> Self {
        Self::ReadAutoWriteAsk
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExternalMcpEntry {
    pub name: String,
    #[serde(default)]
    pub command: Option<String>,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default)]
    pub url: Option<String>,
    #[serde(default)]
    pub required_env: Vec<String>,
    #[serde(default)]
    pub policy: McpToolPolicy,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExternalMcpStatus {
    pub name: String,
    pub transport: String,
    pub policy: McpToolPolicy,
    pub missing_env: Vec<String>,
    pub ready: bool,
}

#[derive(Debug, Deserialize)]
struct McpJsonFile {
    #[serde(default)]
    servers: BTreeMap<String, RawServerConfig>,
}

#[derive(Debug, Deserialize)]
struct RawServerConfig {
    #[serde(default)]
    command: Option<String>,
    #[serde(default)]
    args: Vec<String>,
    #[serde(default)]
    url: Option<String>,
    #[serde(default)]
    required_env: Vec<String>,
    #[serde(default)]
    policy: McpToolPolicy,
}

pub fn load_external_mcp_configs(project_root: &Path) -> Vec<ExternalMcpEntry> {
    let path = project_root.join(".super-agent").join("mcp.json");
    let Ok(raw) = std::fs::read_to_string(&path) else {
        return Vec::new();
    };
    let Ok(parsed) = serde_json::from_str::<McpJsonFile>(&raw) else {
        return Vec::new();
    };
    parsed
        .servers
        .into_iter()
        .map(|(name, cfg)| ExternalMcpEntry {
            name,
            command: cfg.command,
            args: cfg.args,
            url: cfg.url,
            required_env: cfg.required_env,
            policy: cfg.policy,
        })
        .collect()
}

pub fn evaluate_external_mcp_status<F>(
    entries: &[ExternalMcpEntry],
    has_env: F,
) -> Vec<ExternalMcpStatus>
where
    F: Fn(&str) -> bool,
{
    entries
        .iter()
        .map(|e| {
            let missing_env: Vec<String> = e
                .required_env
                .iter()
                .filter(|k| !has_env(k))
                .cloned()
                .collect();
            let transport = if e.url.is_some() {
                "http".into()
            } else {
                "stdio".into()
            };
            let ready = missing_env.is_empty() && (e.url.is_some() || e.command.is_some());
            ExternalMcpStatus {
                name: e.name.clone(),
                transport,
                policy: e.policy,
                missing_env,
                ready,
            }
        })
        .collect()
}

/// Classify whether a tool name is mutating (write) and therefore requires human approval
/// under `ReadAutoWriteAsk` or is denied under `ReadOnly`.
pub fn is_write_tool(tool_name: &str) -> bool {
    let lower = tool_name.to_lowercase();
    const WRITE_PREFIXES: [&str; 12] = [
        "create_", "update_", "delete_", "write_", "edit_", "post_", "submit_", "push_",
        "merge_", "close_", "comment_", "mutate_",
    ];
    WRITE_PREFIXES.iter().any(|p| lower.starts_with(p))
}
