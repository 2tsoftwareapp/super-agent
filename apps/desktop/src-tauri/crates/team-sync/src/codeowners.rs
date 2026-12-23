//! CODEOWNERS parser and distinct-reviewer policy enforcement (ADR-05 / ADR-07).

use serde::{Deserialize, Serialize};
use std::path::Path;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CodeownersRule {
    pub pattern: String,
    pub owners: Vec<String>,
}

pub fn load_codeowners(project_root: &Path) -> Vec<CodeownersRule> {
    let candidates = [
        project_root.join(".github/CODEOWNERS"),
        project_root.join(".gitlab/CODEOWNERS"),
        project_root.join("CODEOWNERS"),
        project_root.join("docs/CODEOWNERS"),
    ];
    for path in candidates {
        if let Ok(raw) = std::fs::read_to_string(&path) {
            return parse_codeowners(&raw);
        }
    }
    Vec::new()
}

pub fn parse_codeowners(raw: &str) -> Vec<CodeownersRule> {
    raw.lines()
        .filter_map(|line| {
            let trimmed = line.trim();
            if trimmed.is_empty() || trimmed.starts_with('#') {
                return None;
            }
            let mut parts = trimmed.split_whitespace();
            let pattern = parts.next()?.to_string();
            let owners: Vec<String> = parts.map(ToString::to_string).collect();
            if owners.is_empty() {
                None
            } else {
                Some(CodeownersRule { pattern, owners })
            }
        })
        .collect()
}

/// Evaluate CODEOWNERS rules using GitHub/GitLab semantics: last matching pattern wins.
pub fn owners_for_path(rules: &[CodeownersRule], rel_path: &str) -> Vec<String> {
    let norm = rel_path.trim_start_matches('/').replace('\\', "/");
    let mut matched: Option<&[String]> = None;
    for rule in rules {
        if pattern_matches(&rule.pattern, &norm) {
            matched = Some(&rule.owners);
        }
    }
    matched.map(|s| s.to_vec()).unwrap_or_default()
}

fn pattern_matches(pattern: &str, rel_path: &str) -> bool {
    if pattern == "*" {
        return true;
    }
    let clean = pattern.trim_start_matches('/');
    if let Some(dir) = clean.strip_suffix('/') {
        return rel_path == dir || rel_path.starts_with(&format!("{dir}/"));
    }
    if let Some(ext) = clean.strip_prefix("*.") {
        return rel_path.ends_with(&format!(".{ext}"));
    }
    rel_path == clean || rel_path.starts_with(&format!("{clean}/"))
}

/// Returns true iff `reviewer` is a distinct non-empty identity from `author`.
pub fn is_distinct_reviewer(author: &str, reviewer: &str) -> bool {
    let a = author.trim().trim_start_matches('@').to_ascii_lowercase();
    let r = reviewer.trim().trim_start_matches('@').to_ascii_lowercase();
    !a.is_empty() && !r.is_empty() && a != r
}
