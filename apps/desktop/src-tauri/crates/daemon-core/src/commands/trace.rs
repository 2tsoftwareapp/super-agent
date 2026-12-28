//! Spec traceability: the requirement matrix and the user's link decisions.

use super::*;
use traceability::{Matrix, Options};

const LSP_QUERIES: usize = 30;
const LSP_BUDGET: std::time::Duration = std::time::Duration::from_secs(8);

/// Walking and parsing the project blocks, so it runs off the async threads.
async fn blocking<T: Send + 'static>(
    job: impl FnOnce() -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    tokio::task::spawn_blocking(job)
        .await
        .map_err(|e| e.to_string())?
}

/// The matrix shown in the app. Links seen for the first time are recorded, so
/// that later changes to them count as drift.
pub async fn trace_matrix(
    project_root: String,
    feature_slug: String,
    lsp: &::lsp::LspManager,
) -> Result<Matrix, String> {
    let root = PathBuf::from(&project_root);
    let mut matrix = blocking(move || {
        let options = Options {
            suggest: true,
            record_new: true,
        };
        traceability::build(Path::new(&project_root), Some(&feature_slug), options)?
            .pop()
            .ok_or_else(|| format!("no spec.md for feature `{feature_slug}`"))
    })
    .await?;
    let references = references(&root, &matrix, lsp).await;
    if references.is_empty() {
        return Ok(matrix);
    }
    blocking(move || {
        traceability::add_reference_suggestions(&root, &mut matrix, &references);
        Ok(matrix)
    })
    .await
}

/// Who calls the linked code. Best effort: a missing or slow language server
/// only means fewer suggestions, and a server still indexing answers on a later
/// refresh.
async fn references(
    root: &Path,
    matrix: &Matrix,
    lsp: &::lsp::LspManager,
) -> Vec<traceability::Reference> {
    let mut out = Vec::new();
    // Do not restart a server that failed once for every query.
    let mut unavailable = std::collections::HashSet::new();
    let collect = async {
        for query in traceability::reference_queries(matrix, LSP_QUERIES) {
            let path = root.join(&query.file);
            let extension = path.extension().map(|e| e.to_os_string());
            if unavailable.contains(&extension) {
                continue;
            }
            let Ok(client) = lsp.client_for_path(root, &path).await else {
                unavailable.insert(extension);
                continue;
            };
            let (line, column) = (query.line as u32, query.column as u32);
            let Ok(locations) = client.find_references(&path, line, column, false).await else {
                continue;
            };
            out.extend(locations.into_iter().map(|l| traceability::Reference {
                requirement: query.requirement.clone(),
                file: l.path,
                line: l.line as usize,
            }));
        }
    };
    // What arrived before the deadline is still used.
    let _ = tokio::time::timeout(LSP_BUDGET, collect).await;
    out
}

/// The matrix as `md` or `csv`.
pub async fn trace_export(
    project_root: String,
    feature_slug: String,
    format: String,
) -> Result<String, String> {
    blocking(move || {
        let matrices = traceability::build(
            Path::new(&project_root),
            Some(&feature_slug),
            Options::default(),
        )?;
        match format.as_str() {
            "md" => Ok(traceability::to_markdown(&matrices)),
            "csv" => Ok(traceability::to_csv(&matrices)),
            other => Err(format!("unknown export format: {other}")),
        }
    })
    .await
}

#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum TraceDecision {
    Confirm {
        requirement: String,
        file: String,
        symbol: String,
    },
    Unlink {
        requirement: String,
        file: String,
        symbol: String,
    },
    /// The reviewer checked the changed code against the requirement.
    Accept { requirement: String },
}

/// Reviewer-only: agents have no tool that reaches this.
pub async fn trace_decide(
    project_root: String,
    feature_slug: String,
    decision: TraceDecision,
    audit: &crate::audit::AuditLog,
) -> Result<(), String> {
    let detail = format!("{feature_slug}: {decision:?}");
    let root = project_root.clone();
    let result = blocking(move || {
        let (root, feature) = (Path::new(&root), feature_slug.as_str());
        match &decision {
            TraceDecision::Confirm {
                requirement,
                file,
                symbol,
            } => traceability::confirm(root, feature, requirement, file, symbol),
            TraceDecision::Unlink {
                requirement,
                file,
                symbol,
            } => traceability::unlink(root, feature, requirement, file, symbol),
            TraceDecision::Accept { requirement } => {
                traceability::accept(root, feature, Some(requirement))
            }
        }
    })
    .await;
    audit.record_tool_call(
        "user",
        &project_root,
        "",
        "trace_link_decision",
        &detail,
        result.is_ok(),
    );
    result
}

/// Current matrix of one feature, for the `analyze` step to check.
pub(super) async fn trace_context(project_root: &Path, feature: &str) -> Option<ArtifactContext> {
    let (root, feature) = (project_root.to_path_buf(), feature.to_string());
    let report = blocking(move || {
        let matrices = traceability::build(&root, Some(&feature), Options::default())?;
        Ok(traceability::to_markdown(&matrices))
    })
    .await;
    match report {
        Ok(report) => Some(ArtifactContext {
            rel_path: "traceability.md".into(),
            content: format!(
                "For every requirement marked \"Needs re-check\", read the linked code and report whether it still satisfies the requirement.\n\n{report}"
            ),
        }),
        Err(e) => {
            tracing::warn!("analyze: no traceability matrix: {e}");
            None
        }
    }
}
