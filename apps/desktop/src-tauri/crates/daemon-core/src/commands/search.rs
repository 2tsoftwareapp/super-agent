//! `code_search` tool and embedding settings.

use super::*;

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

pub(super) async fn execute_code_search_tool(
    data_dir: &Path,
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

    let data = data_dir.to_path_buf();
    let root = project_root.to_path_buf();
    let embedding_model = embedding.map(|cfg| cfg.model.clone());
    // tantivy/sqlite are synchronous; keep indexing off the async runtime threads.
    let prepared = tokio::task::spawn_blocking(move || {
        let mut idx =
            ::search::ProjectIndex::open_or_create(&data, &root).map_err(|e| e.to_string())?;
        idx.index_project().map_err(|e| e.to_string())?;
        match embedding_model {
            Some(model) => idx.pending_embeddings(&model).map_err(|e| e.to_string()),
            None => Ok(Vec::new()),
        }
    })
    .await;

    let pending = match prepared {
        Err(e) => {
            return ToolResult {
                tool_call_id: call.id.clone(),
                content: format!("code_search task failed: {e}"),
                is_error: true,
            }
        }
        Ok(Err(e)) => {
            return ToolResult {
                tool_call_id: call.id.clone(),
                content: format!("code_search error: {e}"),
                is_error: true,
            }
        }
        Ok(Ok(pending)) => pending,
    };

    let mut semantic_error = None;
    let mut embedded = None;
    if let Some(cfg) = embedding {
        let mut seen = std::collections::HashSet::new();
        let unique_pending = pending
            .into_iter()
            .filter(|chunk| seen.insert(chunk.content_hash.clone()))
            .collect::<Vec<_>>();
        let mut inputs = unique_pending
            .iter()
            .map(|chunk| chunk.content.clone())
            .collect::<Vec<_>>();
        inputs.push(query.clone());
        match providers::embeddings::embed_texts(cfg, &inputs).await {
            Ok(vectors) if vectors.len() == inputs.len() => {
                let query_vector = vectors.last().cloned().unwrap_or_default();
                let pairs = unique_pending
                    .iter()
                    .map(|chunk| chunk.content_hash.clone())
                    .zip(vectors.iter().take(unique_pending.len()).cloned())
                    .collect::<Vec<_>>();
                embedded = Some((pairs, query_vector));
            }
            Ok(_) => semantic_error = Some("embedding response length mismatch".to_string()),
            Err(e) => semantic_error = Some(e.to_string()),
        }
    }

    let data = data_dir.to_path_buf();
    let root = project_root.to_path_buf();
    let model = embedding.map(|cfg| cfg.model.clone());
    let query_for_search = query.clone();
    let result = tokio::task::spawn_blocking(move || {
        let mut idx =
            ::search::ProjectIndex::open_or_create(&data, &root).map_err(|e| e.to_string())?;
        let lexical = idx
            .search(&query_for_search, limit)
            .map_err(|e| e.to_string())?;
        if let (Some(model), Some((pairs, query_vector))) = (model, embedded) {
            idx.store_embeddings(&model, &pairs)
                .map_err(|e| e.to_string())?;
            let vector = idx
                .vector_search(&model, &query_vector, limit)
                .map_err(|e| e.to_string())?;
            Ok::<Vec<::search::Hit>, String>(::search::reciprocal_rank_fusion(
                &lexical, &vector, limit,
            ))
        } else {
            Ok::<Vec<::search::Hit>, String>(lexical)
        }
    })
    .await;

    let hits = match result {
        Err(e) => {
            return ToolResult {
                tool_call_id: call.id.clone(),
                content: format!("code_search task failed: {e}"),
                is_error: true,
            }
        }
        Ok(Err(e)) => {
            return ToolResult {
                tool_call_id: call.id.clone(),
                content: format!("code_search error: {e}"),
                is_error: true,
            }
        }
        Ok(Ok(hits)) => hits,
    };

    let mut out = String::new();
    if let Some(error) = semantic_error {
        out.push_str(&format!(
            "[semantic search unavailable: {error}; lexical results only]\n\n"
        ));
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
