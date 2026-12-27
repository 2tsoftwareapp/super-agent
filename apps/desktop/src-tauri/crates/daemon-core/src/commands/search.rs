//! `code_search` tool and embedding settings.

use super::*;
use crate::search_service::{EmbedStatus, SearchService};

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct EmbeddingSettings {
    pub provider_id: Option<String>,
    pub model: Option<String>,
}

pub(super) fn validate_embedding_settings(
    provider_id: Option<String>,
    model: Option<String>,
) -> Result<EmbeddingSettings, String> {
    let provider_id = provider_id
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty());
    let model = model
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty());
    if let Some(id) = &provider_id {
        let vendor = providers::vendor::vendor(id)
            .ok_or_else(|| format!("unknown embedding provider: {id}"))?;
        if !providers::embeddings::embedding_capable(vendor) {
            return Err(format!(
                "provider {id} does not support OpenAI-compatible embeddings"
            ));
        }
    }
    Ok(EmbeddingSettings { provider_id, model })
}

pub(super) fn embedding_settings_path(data_dir: &Path) -> PathBuf {
    data_dir.join("embedding-settings.json")
}

pub(super) fn load_embedding_settings_from(data_dir: &Path) -> Result<EmbeddingSettings, String> {
    use crate::persist::Loaded;
    let path = embedding_settings_path(data_dir);
    match crate::persist::load_json::<EmbeddingSettings>(&path) {
        Loaded::Ok(v) => Ok(v),
        Loaded::Missing => Ok(EmbeddingSettings::default()),
        // Unparseable: quarantined as `.corrupt.<ts>` and defaults used (user re-saves their choice).
        Loaded::Corrupt {
            moved_to: Some(_), ..
        } => Ok(EmbeddingSettings::default()),
        // Unreadable (permissions, not a file): surface it rather than guessing.
        Loaded::Corrupt {
            error,
            moved_to: None,
        } => Err(format!(
            "cannot read embedding settings {}: {error}",
            path.display()
        )),
    }
}

pub(super) fn save_embedding_settings_to(
    data_dir: &Path,
    settings: &EmbeddingSettings,
) -> Result<(), String> {
    crate::persist::write_json_atomic(&embedding_settings_path(data_dir), settings)
}

pub fn get_embedding_settings(state: &DaemonState) -> Result<EmbeddingSettings, String> {
    load_embedding_settings_from(state.paths.data_dir())
}

pub fn save_embedding_settings(
    state: &DaemonState,
    provider_id: Option<String>,
    model: Option<String>,
) -> Result<EmbeddingSettings, String> {
    let settings = validate_embedding_settings(provider_id, model)?;
    save_embedding_settings_to(state.paths.data_dir(), &settings)?;
    Ok(settings)
}

/// Background embedding progress for a project, for the UI progress bar.
pub fn get_search_index_status(state: &DaemonState, project_root: String) -> Option<EmbedStatus> {
    state.search.embed_status(Path::new(&project_root))
}

pub(super) async fn execute_code_search_tool(
    service: &SearchService,
    project_root: &Path,
    call: &providers::ToolCall,
    embedding: Option<&providers::embeddings::EmbeddingConfig>,
) -> ToolResult {
    let query = call
        .input
        .get("query")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let limit = call
        .input
        .get("limit")
        .and_then(|v| v.as_u64())
        .unwrap_or(8) as usize;
    if query.trim().is_empty() {
        return ToolResult {
            tool_call_id: call.id.clone(),
            content: "code_search requires a non-empty query".into(),
            is_error: true,
        };
    }

    let error_result = |content: String| ToolResult {
        tool_call_id: call.id.clone(),
        content,
        is_error: true,
    };
    let project = match service.project(project_root).await {
        Ok(project) => project,
        Err(e) => return error_result(format!("code_search error: {e}")),
    };

    let mut notes = Vec::new();
    let mut query_vector = None;
    if let Some(cfg) = embedding {
        // Chunk embedding runs in the background; only the query is embedded here.
        let status = project.ensure_embeddings(cfg).await;
        let policy = providers::http::HttpPolicy {
            max_retries: 1,
            first_byte_timeout: std::time::Duration::from_secs(20),
            ..Default::default()
        };
        match providers::embeddings::embed_texts(cfg, std::slice::from_ref(&query), &policy).await {
            Ok(mut vectors) => query_vector = vectors.pop().map(|v| (cfg.model.clone(), v)),
            Err(e) => notes.push(format!(
                "semantic search unavailable: {e}; lexical results only"
            )),
        }
        match status {
            Ok(s) if s.running => notes.push(format!(
                "semantic index still building: {}/{} chunks embedded; results are partial",
                s.done, s.total
            )),
            Ok(_) => {}
            Err(e) => notes.push(format!("semantic indexing failed: {e}")),
        }
    }

    let query_for_search = query.clone();
    let result = project
        .with_index(move |idx| {
            let lexical = idx.search(&query_for_search, limit)?;
            let Some((model, vector)) = query_vector else {
                return Ok(lexical);
            };
            let vector = idx.vector_search(&model, &vector, limit)?;
            Ok(::search::reciprocal_rank_fusion(&lexical, &vector, limit))
        })
        .await;

    let hits = match result {
        Err(e) => return error_result(format!("code_search error: {e}")),
        Ok(hits) => hits,
    };

    let mut out = String::new();
    for note in notes {
        out.push_str(&format!("[{note}]\n\n"));
    }
    if hits.is_empty() {
        out.push_str("no code matches");
    } else {
        for h in hits {
            out.push_str(&format!(
                "### {}:{} (score {:.4})\n```\n{}\n```\n\n",
                h.path, h.start_line, h.score, h.snippet
            ));
        }
    }
    ToolResult {
        tool_call_id: call.id.clone(),
        content: out,
        is_error: false,
    }
}
