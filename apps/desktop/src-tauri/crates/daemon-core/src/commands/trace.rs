//! Spec traceability: the requirement matrix and the user's link decisions.

use super::*;
use traceability::{Matrix, Options};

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
pub async fn trace_matrix(project_root: String, feature_slug: String) -> Result<Matrix, String> {
    blocking(move || {
        let options = Options {
            suggest: true,
            record_new: true,
        };
        traceability::build(Path::new(&project_root), Some(&feature_slug), options)?
            .pop()
            .ok_or_else(|| format!("no spec.md for feature `{feature_slug}`"))
    })
    .await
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
