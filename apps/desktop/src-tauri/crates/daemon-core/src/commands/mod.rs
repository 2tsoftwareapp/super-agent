//! Tauri command surface: the bridge between UI and the speckit machine.
//!
//! run_step flow: gate evaluation → context assembly → verbatim template prompt
//! → provider streaming (relayed as Tauri events) → write sanitization → disk.

use crate::events::{now_ms, ApprovalOption, ApprovalRequestInfo, StepStreamPayload};
use crate::runs::{RunAuthor, RunManager, RunMeta, RunStatus};
use crate::DaemonState;
use providers::fallback::{FallbackProvider, Route};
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
    if providers::vendor::vendor(&provider_id).is_some_and(|v| v.keyless) {
        providers::vendor::set_endpoint(&provider_id, None)?;
        return Ok(());
    }
    providers::credentials::delete(&provider_id).map_err(|e| e.to_string())
}

pub fn has_provider_key(provider_id: String) -> bool {
    // A local server counts as connected once its endpoint is saved.
    match providers::vendor::vendor(&provider_id) {
        Some(v) if v.keyless => providers::vendor::saved_endpoint(&provider_id).is_some(),
        _ => providers::credentials::retrieve(&provider_id).is_ok(),
    }
}

pub async fn list_models(provider_id: String) -> Result<Vec<providers::models::ModelInfo>, String> {
    let client = reqwest::Client::new();
    providers::models::fetch_models(&provider_id, &client)
        .await
        .map_err(|e| e.to_string())
}

pub fn save_provider_endpoint(provider_id: String, base_url: String) -> Result<(), String> {
    providers::vendor::set_endpoint(&provider_id, Some(&base_url))
}

#[derive(serde::Serialize)]
pub struct ConnectionTest {
    pub ok: bool,
    pub latency_ms: u64,
    pub models: Vec<String>,
    pub detail: String,
}

/// Check a provider is reachable and list its models. `base_url` applies to local endpoints only.
pub async fn test_provider_connection(
    provider_id: String,
    base_url: Option<String>,
) -> Result<ConnectionTest, String> {
    let base_url = base_url
        .filter(|u| !u.trim().is_empty())
        .map(|u| providers::vendor::normalize_base_url(&u))
        .transpose()?;
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(10))
        .build()
        .map_err(|e| e.to_string())?;
    let started = std::time::Instant::now();
    let result =
        providers::models::fetch_models_from(&provider_id, &client, base_url.as_deref()).await;
    let latency_ms = started.elapsed().as_millis() as u64;
    Ok(match result {
        Ok(models) => ConnectionTest {
            ok: true,
            latency_ms,
            detail: format!("{} model(s) available", models.len()),
            models: models.into_iter().map(|m| m.id).collect(),
        },
        Err(e) => ConnectionTest {
            ok: false,
            latency_ms,
            models: Vec::new(),
            detail: e.to_string(),
        },
    })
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
    pub keyless: bool,
    pub base_url: String,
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
            keyless: v.keyless,
            base_url: v.resolved_base_url(),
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
