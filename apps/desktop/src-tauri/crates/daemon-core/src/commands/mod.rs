//! Tauri command surface: the bridge between UI and the speckit machine.
//!
//! run_step flow: gate evaluation → context assembly → verbatim template prompt
//! → provider streaming (relayed as Tauri events) → write sanitization → disk.

use crate::events::{now_ms, ApprovalOption, ApprovalRequestInfo, StepStreamPayload};
use crate::runs::{RunAuthor, RunManager, RunMeta, RunStatus};
use crate::DaemonState;
use providers::live::{AnthropicProvider, OpenAiCompatProvider};
use providers::{Credential, Provider, ToolResult};
use serde::{Deserialize, Serialize};
use speckit_core::gates::{evaluate, GateVerdict};
use speckit_core::runner::{ArtifactContext, StepRunner};
use speckit_core::{PipelineState, Step, TemplateStore};
use std::path::{Path, PathBuf};
use std::sync::Arc;

mod agent;
mod lsp;
mod memory;
mod parallel;
mod pipeline;
mod search;
mod templates;
mod trace;
mod workspace;

pub use self::agent::*;
pub use self::lsp::*;
pub use self::memory::*;
pub use self::parallel::*;
pub use self::pipeline::*;
pub use self::search::*;
pub use self::templates::*;
pub use self::trace::*;
pub use self::workspace::*;

pub fn store_provider_key(provider_id: String, key: String) -> Result<String, String> {
    providers::credentials::store(&provider_id, &key).map_err(|e| e.to_string())
}

pub fn delete_provider_key(provider_id: String) -> Result<(), String> {
    providers::credentials::delete(&provider_id).map_err(|e| e.to_string())
}

pub fn has_provider_key(provider_id: String) -> bool {
    providers::credentials::retrieve(&provider_id).is_ok()
}

pub async fn list_models(provider_id: String) -> Result<Vec<providers::models::ModelInfo>, String> {
    let client = reqwest::Client::new();
    providers::models::fetch_models(&provider_id, &client)
        .await
        .map_err(|e| e.to_string())
}

/// Serializable vendor metadata for the settings UI — no secrets, just
/// display/config fields from vendors.json.
#[derive(serde::Serialize)]
pub struct VendorInfo {
    pub id: String,
    pub display: String,
    pub kind: String,
    pub env: String,
    pub placeholder: String,
    pub source: String,
    pub note: Option<String>,
}

pub fn list_vendor_configs() -> Vec<VendorInfo> {
    providers::vendor::vendors()
        .iter()
        .map(|v| VendorInfo {
            id: v.id.clone(),
            display: v.display.clone(),
            kind: v.kind.clone(),
            env: v.env.clone(),
            placeholder: v.placeholder.clone(),
            source: v.source.clone(),
            note: v.note.clone(),
        })
        .collect()
}

pub fn list_skills(project_root: Option<String>) -> Vec<skill_registry::SkillDef> {
    let root = project_root.as_deref().map(PathBuf::from);
    skill_registry::SkillRegistry::load(root.as_deref(), None).list()
}

pub fn list_workflows(project_root: Option<String>) -> Vec<workflow_engine::WorkflowDef> {
    let root = project_root.as_deref().map(PathBuf::from);
    workflow_engine::WorkflowRegistry::load(root.as_deref()).list()
}

/// The loopback MCP server is per run (bound to that run's project), so it only exists while an
/// external ACP agent is working; report that honestly instead of a fake endpoint.
pub fn get_mcp_status(state: &DaemonState) -> super_agent_mcp::BuiltinMcpStatus {
    if let Some(active) = state.runs.active_mcp_status() {
        return active;
    }
    super_agent_mcp::BuiltinMcpStatus {
        running: false,
        endpoint: "starts with each external ACP agent run".into(),
        transport: "Loopback Streamable HTTP (bearer token, per run)".into(),
        tool_groups: vec!["memory".into(), "code_search".into(), "lsp".into()],
    }
}

pub fn list_external_mcp(project_root: Option<String>) -> Vec<super_agent_mcp::ExternalMcpStatus> {
    let Some(root) = project_root else {
        return Vec::new();
    };
    let entries = super_agent_mcp::load_external_mcp_configs(Path::new(&root));
    super_agent_mcp::evaluate_external_mcp_status(&entries, |k| {
        std::env::var(k)
            .ok()
            .filter(|v| !v.trim().is_empty())
            .is_some()
    })
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod native_mode_tests;
