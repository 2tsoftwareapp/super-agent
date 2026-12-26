//! Team Continuity (Git-First Markdown):
//! - Task Claiming parser for `tasks.md` (`- [ ] T004 [owner:@nam] [wip] ...`)
//! - Spec-drift SHA256 verification (`spec.md` vs `source_spec_sha256` in `plan.md`/`tasks.md`)
//! - File-per-item async Handoffs (`.super-agent/handoffs/<date>-<author>-<feature>.md`)
//! - Idempotent `init_team_config` bootstrapper (ADR-08 zero-config until team opts in)

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::path::Path;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClaimedTask {
    pub id: String,
    pub title: String,
    pub checked: bool,
    pub owner: Option<String>,
    pub status: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SpecDriftReport {
    pub drifted: bool,
    pub spec_sha256: Option<String>,
    pub plan_recorded_sha256: Option<String>,
    pub tasks_recorded_sha256: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HandoffEntry {
    pub rel_path: String,
    pub feature: String,
    pub author: String,
    pub content: String,
}

/// Parse task rows with lightweight team claiming tags:
/// `- [ ] T004 [owner:@nam] [status:in_progress] Implement OAuth refresh`
pub fn parse_claimed_tasks(markdown: &str) -> Vec<ClaimedTask> {
    let mut out = Vec::new();
    for line in markdown.lines() {
        let trimmed = line.trim();
        let (checked, rest) = if let Some(r) = trimmed
            .strip_prefix("- [x] ")
            .or_else(|| trimmed.strip_prefix("- [X] "))
        {
            (true, r)
        } else if let Some(r) = trimmed.strip_prefix("- [ ] ") {
            (false, r)
        } else {
            continue;
        };

        let mut owner: Option<String> = None;
        let mut status = if checked {
            "done".to_string()
        } else {
            "open".to_string()
        };
        let mut id = String::new();
        let mut title_parts = Vec::new();

        for token in rest.split_whitespace() {
            if id.is_empty()
                && token.starts_with('T')
                && token[1..].chars().all(|c| c.is_ascii_digit())
            {
                id = token.to_string();
            } else if let Some(inner) = token
                .strip_prefix("[owner:")
                .and_then(|s| s.strip_suffix(']'))
            {
                owner = Some(inner.to_string());
            } else if let Some(inner) = token
                .strip_prefix("[status:")
                .and_then(|s| s.strip_suffix(']'))
            {
                status = inner.to_string();
            } else if token == "[wip]" {
                status = "in_progress".into();
            } else {
                title_parts.push(token);
            }
        }

        out.push(ClaimedTask {
            id,
            title: title_parts.join(" "),
            checked,
            owner,
            status,
        });
    }
    out
}

fn extract_frontmatter_key(raw: &str, key: &str) -> Option<String> {
    let rest = raw.trim_start().strip_prefix("---")?;
    let end = rest.find("\n---")?;
    for line in rest[..end].lines() {
        if let Some((k, v)) = line.split_once(':') {
            if k.trim() == key {
                let val = v.trim().trim_matches('"').trim_matches('\'');
                if !val.is_empty() {
                    return Some(val.to_string());
                }
            }
        }
    }
    None
}

/// Detect whether `spec.md` has drifted since `plan.md` or `tasks.md` were generated.
pub fn check_spec_drift(feature_dir: &Path) -> SpecDriftReport {
    let spec_bytes = std::fs::read(feature_dir.join("spec.md")).ok();
    let spec_sha256 = spec_bytes.map(|b| format!("{:x}", Sha256::digest(&b)));

    let plan_recorded_sha256 = std::fs::read_to_string(feature_dir.join("plan.md"))
        .ok()
        .and_then(|s| extract_frontmatter_key(&s, "source_spec_sha256"));
    let tasks_recorded_sha256 = std::fs::read_to_string(feature_dir.join("tasks.md"))
        .ok()
        .and_then(|s| extract_frontmatter_key(&s, "source_spec_sha256"));

    let drifted = match &spec_sha256 {
        Some(current) => {
            plan_recorded_sha256
                .as_deref()
                .map(|p| p != current)
                .unwrap_or(false)
                || tasks_recorded_sha256
                    .as_deref()
                    .map(|t| t != current)
                    .unwrap_or(false)
        }
        None => false,
    };

    SpecDriftReport {
        drifted,
        spec_sha256,
        plan_recorded_sha256,
        tasks_recorded_sha256,
    }
}

/// Write a file-per-item handoff brief into `.super-agent/handoffs/` (zero merge conflicts).
pub fn write_handoff(
    project_root: &Path,
    feature: &str,
    author: &str,
    summary: &str,
    next_step: &str,
) -> Result<String, String> {
    let dir = project_root.join(".super-agent").join("handoffs");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;

    let ts = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let safe_author: String = author
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
        .collect();
    let safe_feat: String = feature
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '-'
            }
        })
        .collect();

    let filename = format!("{ts}-{safe_author}-{safe_feat}.md");
    let content = format!(
        "---\nfeature: {feature}\nauthor: {author}\ntimestamp: {ts}\n---\n# Handoff: {feature}\n\n## Summary\n{}\n\n## Next Exact Step\n{}\n",
        summary.trim(),
        next_step.trim()
    );
    std::fs::write(dir.join(&filename), content).map_err(|e| e.to_string())?;
    Ok(format!(".super-agent/handoffs/{filename}"))
}

pub fn latest_handoff(project_root: &Path, feature: &str) -> Option<HandoffEntry> {
    let dir = project_root.join(".super-agent").join("handoffs");
    let mut entries: Vec<_> = std::fs::read_dir(&dir)
        .ok()?
        .flatten()
        .filter(|e| e.path().extension().and_then(|x| x.to_str()) == Some("md"))
        .collect();
    entries.sort_by_key(|e| e.file_name());
    entries.reverse();

    for entry in entries {
        let path = entry.path();
        if let Ok(content) = std::fs::read_to_string(&path) {
            let feat = extract_frontmatter_key(&content, "feature").unwrap_or_default();
            if feat == feature {
                let author = extract_frontmatter_key(&content, "author")
                    .unwrap_or_else(|| "teammate".into());
                let rel_path = path
                    .strip_prefix(project_root)
                    .unwrap_or(&path)
                    .to_string_lossy()
                    .replace('\\', "/");
                return Some(HandoffEntry {
                    rel_path,
                    feature: feat,
                    author,
                    content,
                });
            }
        }
    }
    None
}

/// Idempotently scaffold `.super-agent/` team config in a repo without overwriting existing files.
pub fn init_team_config(project_root: &Path) -> Result<Vec<String>, String> {
    let base = project_root.join(".super-agent");
    let mut created = Vec::new();
    for sub in [
        "memory/decisions",
        "memory/gotchas",
        "handoffs",
        "skills",
        "workflows",
    ] {
        std::fs::create_dir_all(base.join(sub)).map_err(|e| e.to_string())?;
    }

    let constitution = base.join("constitution.md");
    if !constitution.exists() {
        std::fs::write(
            &constitution,
            "# Team Constitution\n\n1. All behavior changes require verifiable unit or regression tests.\n2. Reviewer checklists are human-owned and never checked by agents.\n",
        )
        .map_err(|e| e.to_string())?;
        created.push(".super-agent/constitution.md".into());
    }

    let team_yaml = base.join("team.yaml");
    if !team_yaml.exists() {
        std::fs::write(
            &team_yaml,
            "version: 1\ngates:\n  require_distinct_reviewer: true\n  spec_drift_warning: true\n",
        )
        .map_err(|e| e.to_string())?;
        created.push(".super-agent/team.yaml".into());
    }

    Ok(created)
}
