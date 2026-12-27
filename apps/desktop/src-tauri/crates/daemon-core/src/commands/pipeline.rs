//! Speckit pipeline: gates, artifacts and templates.

use super::*;

#[derive(Debug, Serialize)]
pub struct GateInfo {
    pub allowed: bool,
    pub needs_confirmation: bool,
    pub reason: Option<String>,
}

pub fn scan_pipeline(project_root: String) -> Result<PipelineState, String> {
    Ok(PipelineState::scan(&project_root))
}

pub fn check_gate(
    step: String,
    project_root: String,
    feature_slug: Option<String>,
) -> Result<GateInfo, String> {
    if step.eq_ignore_ascii_case("chat") {
        return Ok(GateInfo {
            allowed: true,
            needs_confirmation: false,
            reason: None,
        });
    }
    let step = parse_step(&step)?;
    let state = PipelineState::scan(&project_root);
    let feature = feature_or_active(&state, feature_slug.as_deref());
    Ok(match evaluate(step, feature, state.has_constitution) {
        GateVerdict::Allow => GateInfo {
            allowed: true,
            needs_confirmation: false,
            reason: None,
        },
        GateVerdict::RequireConfirmation { reason } => GateInfo {
            allowed: true,
            needs_confirmation: true,
            reason: Some(reason),
        },
        GateVerdict::Block { reason } => GateInfo {
            allowed: false,
            needs_confirmation: false,
            reason: Some(reason),
        },
    })
}

pub fn template_count() -> Result<usize, String> {
    let store = TemplateStore::load_verified(template_root()).map_err(|e| e.to_string())?;
    Ok(store.len())
}

pub(super) fn template_root() -> PathBuf {
    if let Ok(p) = std::env::var("SUPER_AGENT_SPECKIT_CONTENT") {
        return p.into();
    }
    for candidate in [
        PathBuf::from("../speckit-templates"),
        PathBuf::from("apps/desktop/speckit-templates"),
        PathBuf::from("speckit-templates"),
    ] {
        if candidate.is_dir() {
            return candidate;
        }
    }
    if let Ok(exe) = std::env::current_exe() {
        for ancestor in exe.ancestors().take(6) {
            let candidate = ancestor.join("speckit-templates");
            if candidate.is_dir() {
                return candidate;
            }
            let desktop_candidate = ancestor.join("apps/desktop/speckit-templates");
            if desktop_candidate.is_dir() {
                return desktop_candidate;
            }
        }
    }
    PathBuf::from("speckit-templates")
}

pub(super) fn parse_step(s: &str) -> Result<Step, String> {
    for step in Step::ALL {
        if format!("{step:?}").to_lowercase() == s.to_lowercase() {
            return Ok(step);
        }
    }
    Err(format!("unknown step: {s}"))
}

pub(super) fn feature_or_active<'a>(
    state: &'a PipelineState,
    slug: Option<&str>,
) -> Option<&'a speckit_core::FeatureArtifacts> {
    match slug {
        Some(s) => state.features.iter().find(|f| f.slug == s),
        None => state.features.last(),
    }
}

/// Per-artifact context budget (~25k tokens at 4 chars/token). Oversized artifacts
/// are truncated with an explicit marker so the model knows content is missing —
/// silent truncation here would corrupt downstream artifacts.
pub(super) const ARTIFACT_CONTEXT_BUDGET: usize = 100_000;

pub(super) fn read_context(path: &Path, rel: &str) -> Option<ArtifactContext> {
    let full = path.join(rel);
    std::fs::read_to_string(full).ok().map(|content| ArtifactContext {
        rel_path: rel.to_string(),
        content: if content.len() > ARTIFACT_CONTEXT_BUDGET {
            format!(
                "{}\n\n[TRUNCATED: artifact is {} chars, budget {} — read the file directly if sections are missing]",
                &content[..ARTIFACT_CONTEXT_BUDGET],
                content.len(),
                ARTIFACT_CONTEXT_BUDGET
            )
        } else {
            content
        },
    })
}

pub(super) fn slugify(text: &str) -> String {
    let mut out = String::new();
    for word in text.split_whitespace().take(4) {
        let clean: String = word
            .chars()
            .filter(|c| c.is_alphanumeric() || *c == '-')
            .collect::<String>()
            .to_lowercase();
        if !clean.is_empty() {
            if !out.is_empty() {
                out.push('-');
            }
            out.push_str(&clean);
        }
    }
    if out.is_empty() {
        "feature".into()
    } else {
        out
    }
}

pub(super) fn next_feature_dir(project_root: &Path, user_input: &str) -> PathBuf {
    let specs = project_root.join("specs");
    let mut max_n = 0u32;
    if let Ok(entries) = std::fs::read_dir(&specs) {
        for e in entries.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            if let Some(num) = name.get(..3).and_then(|s| s.parse::<u32>().ok()) {
                max_n = max_n.max(num);
            }
        }
    }
    specs.join(format!("{:03}-{}", max_n + 1, slugify(user_input)))
}

pub fn read_artifact(
    project_root: String,
    feature_slug: Option<String>,
    rel_path: String,
) -> Result<String, String> {
    let root = PathBuf::from(&project_root);
    let base = if rel_path.starts_with(".specify") {
        root
    } else {
        match feature_slug {
            Some(slug) => root.join("specs").join(slug),
            None => {
                let state = PipelineState::scan(&project_root);
                match state.features.last() {
                    Some(f) => f.dir.clone(),
                    None => return Err("no feature yet".into()),
                }
            }
        }
    };
    let path = executor::resolve_scoped(&base, &rel_path).map_err(|e| e.to_string())?;
    std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))
}

pub fn write_artifact(
    project_root: String,
    feature_slug: Option<String>,
    rel_path: String,
    content: String,
) -> Result<(), String> {
    // Human edits bypass agent sanitization — the reviewer owns the artifact.
    let root = PathBuf::from(&project_root);
    let base = if rel_path.starts_with(".specify") {
        root
    } else {
        match feature_slug {
            Some(slug) => root.join("specs").join(slug),
            None => return Err("feature slug required".into()),
        }
    };
    let path = executor::resolve_scoped(&base, &rel_path).map_err(|e| e.to_string())?;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    std::fs::write(&path, content).map_err(|e| e.to_string())
}

/// Write a standalone spec bundle to `specs/<feature>/export/` and return its path.
pub fn export_bundle(
    project_root: String,
    feature_slug: String,
    format: String,
    content: String,
) -> Result<String, String> {
    if !matches!(format.as_str(), "md" | "html") {
        return Err(format!("unsupported export format: {format}"));
    }
    let specs = PathBuf::from(&project_root).join("specs");
    let rel = format!("{feature_slug}/export/{feature_slug}.{format}");
    let path = executor::resolve_scoped(&specs, &rel).map_err(|e| e.to_string())?;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    std::fs::write(&path, content).map_err(|e| e.to_string())?;
    Ok(path.display().to_string())
}

/// Reviewer-only checkbox flip on a checklist artifact. This is the sole path
/// by which checklist items become checked — agents cannot reach it through any
/// tool, and their prose approvals are stripped at the write boundary.
pub fn flip_checklist_item(
    project_root: String,
    feature_slug: String,
    rel_path: String,
    line_index: usize,
    checked: bool,
    audit: &crate::audit::AuditLog,
) -> Result<(), String> {
    let root = PathBuf::from(&project_root);
    let base = root.join("specs").join(&feature_slug);
    let path = executor::resolve_scoped(&base, &rel_path).map_err(|e| e.to_string())?;
    let content = std::fs::read_to_string(&path).map_err(|e| e.to_string())?;
    let flipped = speckit_core::runner::flip_checkbox(&content, line_index, checked)
        .map_err(|e| e.to_string())?;
    std::fs::write(&path, flipped).map_err(|e| e.to_string())?;
    audit.record_tool_call(
        "user",
        &project_root,
        "",
        "reviewer_checkbox_flip",
        &format!("{rel_path}:{line_index} → {checked}"),
        true,
    );
    Ok(())
}

/// Copy the feature's spec dir and constitution into a timestamped backup folder
/// under `.speckit-desktop/backups/`. Best-effort — failures never block a run.
pub(super) fn snapshot_artifacts(
    project_root: &std::path::Path,
    feature_slug: Option<&str>,
    step: &str,
) {
    let ts = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let backup_dir = project_root
        .join(".speckit-desktop")
        .join("backups")
        .join(format!("{ts}-{step}"));
    let copy_dir = |src: std::path::PathBuf, dst: std::path::PathBuf| {
        if !src.exists() {
            return;
        }
        let _ = std::fs::create_dir_all(&dst);
        if let Ok(entries) = std::fs::read_dir(&src) {
            for entry in entries.flatten() {
                let from = entry.path();
                if from.is_file() {
                    let _ = std::fs::copy(&from, dst.join(entry.file_name()));
                }
            }
        }
    };
    if let Some(slug) = feature_slug {
        copy_dir(
            project_root.join("specs").join(slug),
            backup_dir.join("specs").join(slug),
        );
    }
    copy_dir(
        project_root.join(".specify").join("memory"),
        backup_dir.join("memory"),
    );
    // Retention: keep the newest 20 backups per project.
    let backups_root = project_root.join(".speckit-desktop").join("backups");
    if let Ok(mut entries) =
        std::fs::read_dir(&backups_root).map(|rd| rd.flatten().collect::<Vec<_>>())
    {
        entries.sort_by_key(|e| e.file_name());
        if entries.len() > 20 {
            for old in &entries[..entries.len() - 20] {
                let _ = std::fs::remove_dir_all(old.path());
            }
        }
    }
}
