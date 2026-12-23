//! Strict Host Guard (ADR-05):
//! Captures a pre-turn baseline snapshot of the working tree (file hashes + pre-existing dirty
//! file contents) and enforces write-scope rules after every ACP turn.
//! Any unauthorized file mutation introduced *during* the turn is reverted without touching
//! pre-existing uncommitted developer edits.

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "mode", rename_all = "kebab-case")]
pub enum WritePolicy {
    ReadOnly,
    ScopedWrite { allowed_globs: Vec<String> },
    Standard,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GuardViolation {
    pub rel_path: String,
    pub reason: String,
    pub reverted: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct GuardReport {
    pub violations: Vec<GuardViolation>,
    pub checked_files: usize,
}

impl GuardReport {
    pub fn is_clean(&self) -> bool {
        self.violations.is_empty()
    }
}

#[derive(Debug, Clone)]
struct FileState {
    sha256: [u8; 32],
    /// Pre-turn bytes captured for rollback without losing developer's uncommitted edits.
    bytes: Option<Vec<u8>>,
}

const MAX_CAPTURE_BYTES: u64 = 2 * 1024 * 1024; // 2 MiB per file cap

/// Pre-turn snapshot of all relevant project files.
#[derive(Debug, Clone)]
pub struct BaselineSnapshot {
    root: PathBuf,
    files: BTreeMap<String, FileState>,
}

impl BaselineSnapshot {
    pub fn capture(root: &Path) -> std::io::Result<Self> {
        let mut files = BTreeMap::new();
        walk_project_files(root, root, &mut files)?;
        Ok(Self {
            root: root.to_path_buf(),
            files,
        })
    }

    /// Inspect working tree after a turn and revert any delta that violates `policy`.
    pub fn enforce(&self, policy: &WritePolicy) -> std::io::Result<GuardReport> {
        if matches!(policy, WritePolicy::Standard) {
            return Ok(GuardReport::default());
        }

        let mut after = BTreeMap::new();
        walk_project_files(&self.root, &self.root, &mut after)?;

        let all_paths: BTreeSet<String> = self
            .files
            .keys()
            .chain(after.keys())
            .cloned()
            .collect();

        let mut violations = Vec::new();
        for rel in &all_paths {
            let before_state = self.files.get(rel);
            let after_state = after.get(rel);

            let changed = match (before_state, after_state) {
                (Some(b), Some(a)) => b.sha256 != a.sha256,
                (None, Some(_)) => true,  // created during turn
                (Some(_), None) => true,  // deleted during turn
                (None, None) => false,
            };

            if !changed {
                continue;
            }

            if is_path_allowed(rel, policy) {
                continue;
            }

            // Violation detected: revert ONLY this turn's delta, preserving pre-turn dirty bytes.
            let abs = self.root.join(rel);
            let reverted = match before_state {
                None => {
                    // File did not exist before the turn -> delete it.
                    std::fs::remove_file(&abs).is_ok()
                }
                Some(FileState { bytes: Some(orig), .. }) => {
                    if let Some(parent) = abs.parent() {
                        let _ = std::fs::create_dir_all(parent);
                    }
                    std::fs::write(&abs, orig).is_ok()
                }
                Some(FileState { bytes: None, .. }) => false,
            };

            violations.push(GuardViolation {
                rel_path: rel.clone(),
                reason: match policy {
                    WritePolicy::ReadOnly => "read-only step forbids file modifications".into(),
                    WritePolicy::ScopedWrite { .. } => {
                        "path outside skill allowed_write_globs".into()
                    }
                    WritePolicy::Standard => unreachable!(),
                },
                reverted,
            });
        }

        Ok(GuardReport {
            violations,
            checked_files: all_paths.len(),
        })
    }
}

fn is_path_allowed(rel: &str, policy: &WritePolicy) -> bool {
    match policy {
        WritePolicy::Standard => true,
        WritePolicy::ReadOnly => false,
        WritePolicy::ScopedWrite { allowed_globs } => {
            allowed_globs.iter().any(|g| glob_match(g, rel))
        }
    }
}

/// Simple, deterministic glob matcher supporting `**`, `*`, and exact paths.
pub fn glob_match(pattern: &str, path: &str) -> bool {
    let p = pattern.replace('\\', "/");
    let s = path.replace('\\', "/");
    if let Some(prefix) = p.strip_suffix("/**") {
        return s == prefix || s.starts_with(&format!("{prefix}/"));
    }
    if let Some(suffix) = p.strip_prefix("**/") {
        return s == suffix || s.ends_with(&format!("/{suffix}")) || glob_match(suffix, &s);
    }
    if !p.contains('*') {
        return p == s;
    }
    // Single-wildcard match
    let parts: Vec<&str> = p.split('*').collect();
    let mut remainder = s.as_str();
    for (idx, part) in parts.iter().enumerate() {
        if part.is_empty() {
            continue;
        }
        if idx == 0 {
            if !remainder.starts_with(part) {
                return false;
            }
            remainder = &remainder[part.len()..];
        } else if idx == parts.len() - 1 {
            if !remainder.ends_with(part) {
                return false;
            }
            remainder = "";
        } else if let Some(pos) = remainder.find(part) {
            remainder = &remainder[pos + part.len()..];
        } else {
            return false;
        }
    }
    true
}

fn walk_project_files(
    root: &Path,
    dir: &Path,
    out: &mut BTreeMap<String, FileState>,
) -> std::io::Result<()> {
    let entries = match std::fs::read_dir(dir) {
        Ok(e) => e,
        Err(_) => return Ok(()),
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().to_string();
        if matches!(
            name.as_str(),
            ".git" | "node_modules" | "target" | ".turbo" | "dist"
        ) {
            continue;
        }
        let meta = match entry.metadata() {
            Ok(m) => m,
            Err(_) => continue,
        };
        if meta.file_type().is_symlink() {
            continue;
        }
        if meta.is_dir() {
            walk_project_files(root, &path, out)?;
        } else if meta.is_file() {
            let rel = path
                .strip_prefix(root)
                .unwrap_or(&path)
                .to_string_lossy()
                .replace('\\', "/");
            if meta.len() <= MAX_CAPTURE_BYTES {
                if let Ok(bytes) = std::fs::read(&path) {
                    let hash: [u8; 32] = Sha256::digest(&bytes).into();
                    out.insert(
                        rel,
                        FileState {
                            sha256: hash,
                            bytes: Some(bytes),
                        },
                    );
                }
            } else if let Ok(mut f) = std::fs::File::open(&path) {
                let mut hasher = Sha256::new();
                if std::io::copy(&mut f, &mut hasher).is_ok() {
                    let hash: [u8; 32] = hasher.finalize().into();
                    out.insert(
                        rel,
                        FileState {
                            sha256: hash,
                            bytes: None,
                        },
                    );
                }
            }
        }
    }
    Ok(())
}
