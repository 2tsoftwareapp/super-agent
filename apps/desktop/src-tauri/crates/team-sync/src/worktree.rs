//! Git Worktree lifecycle manager (on-demand isolation + shared build cache).

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::process::Command;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorktreeInfo {
    pub path: String,
    pub head: String,
    pub branch: Option<String>,
    pub is_main: bool,
}

pub fn list_worktrees(project_root: &Path) -> Result<Vec<WorktreeInfo>, String> {
    let out = Command::new("git")
        .args(["worktree", "list", "--porcelain"])
        .current_dir(project_root)
        .output()
        .map_err(|e| format!("git worktree list failed: {e}"))?;
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
    }
    let stdout = String::from_utf8_lossy(&out.stdout);
    Ok(parse_worktree_porcelain(&stdout))
}

pub fn parse_worktree_porcelain(raw: &str) -> Vec<WorktreeInfo> {
    let mut result = Vec::new();
    let mut path: Option<String> = None;
    let mut head = String::new();
    let mut branch: Option<String> = None;

    for line in raw.lines().chain(std::iter::once("")) {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            if let Some(p) = path.take() {
                let is_main = result.is_empty();
                result.push(WorktreeInfo {
                    path: p,
                    head: std::mem::take(&mut head),
                    branch: branch.take(),
                    is_main,
                });
            }
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix("worktree ") {
            path = Some(rest.to_string());
        } else if let Some(rest) = trimmed.strip_prefix("HEAD ") {
            head = rest.to_string();
        } else if let Some(rest) = trimmed.strip_prefix("branch ") {
            branch = Some(rest.strip_prefix("refs/heads/").unwrap_or(rest).to_string());
        }
    }
    result
}

pub fn create_worktree(
    project_root: &Path,
    slug: &str,
    branch_name: &str,
    base_ref: Option<&str>,
) -> Result<PathBuf, String> {
    let safe_slug: String = slug
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '-'
            }
        })
        .collect();
    let wt_dir = project_root
        .join(".super-agent")
        .join("worktrees")
        .join(&safe_slug);
    if let Some(parent) = wt_dir.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }

    exclude_worktree_dir(project_root);

    let mut args = vec![
        "worktree".to_string(),
        "add".to_string(),
        "-b".to_string(),
        branch_name.to_string(),
        wt_dir.to_string_lossy().to_string(),
    ];
    if let Some(base) = base_ref {
        args.push(base.to_string());
    }

    let out = Command::new("git")
        .args(&args)
        .current_dir(project_root)
        .output()
        .map_err(|e| format!("git worktree add failed: {e}"))?;
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
    }
    Ok(wt_dir)
}

/// Keep `.super-agent/worktrees/` out of the main checkout's `git status` without touching `.gitignore`.
fn exclude_worktree_dir(project_root: &Path) {
    let Ok(out) = Command::new("git")
        .args(["rev-parse", "--git-path", "info/exclude"])
        .current_dir(project_root)
        .output()
    else {
        return;
    };
    if !out.status.success() {
        return;
    }
    let rel = String::from_utf8_lossy(&out.stdout).trim().to_string();
    let path = if Path::new(&rel).is_absolute() {
        PathBuf::from(rel)
    } else {
        project_root.join(rel)
    };
    let entry = ".super-agent/worktrees/";
    let existing = std::fs::read_to_string(&path).unwrap_or_default();
    if existing.lines().any(|l| l.trim() == entry) {
        return;
    }
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let sep = if existing.is_empty() || existing.ends_with('\n') {
        ""
    } else {
        "\n"
    };
    let _ = std::fs::write(&path, format!("{existing}{sep}{entry}\n"));
}

pub fn remove_worktree(project_root: &Path, worktree_path: &Path) -> Result<(), String> {
    let out = Command::new("git")
        .args([
            "worktree",
            "remove",
            "--force",
            &worktree_path.to_string_lossy(),
        ])
        .current_dir(project_root)
        .output()
        .map_err(|e| format!("git worktree remove failed: {e}"))?;
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
    }
    Ok(())
}

/// Run git in `dir`, returning its trimmed stdout.
pub fn git_in(dir: &Path, args: &[&str]) -> Result<String, String> {
    let out = Command::new("git")
        .args(args)
        .current_dir(dir)
        .output()
        .map_err(|e| format!("git {}: {e}", args.join(" ")))?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
    } else {
        let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
        let msg = if err.is_empty() {
            String::from_utf8_lossy(&out.stdout).trim().to_string()
        } else {
            err
        };
        Err(format!("git {}: {msg}", args.join(" ")))
    }
}

/// Stage and commit everything in `dir` if anything changed. Returns whether a commit was made.
pub fn commit_all(dir: &Path, message: &str) -> Result<bool, String> {
    git_in(dir, &["add", "-A"])?;
    if git_in(dir, &["status", "--porcelain"])?.is_empty() {
        return Ok(false);
    }
    git_in(dir, &["commit", "-q", "-m", message])?;
    Ok(true)
}

/// Commit everything in `worktree_path` (if anything changed) and merge its branch into the
/// branch checked out in `project_root` with a merge commit. Aborts cleanly on conflicts.
/// Returns `(branch, target_branch)`.
pub fn merge_worktree_branch(
    project_root: &Path,
    worktree_path: &Path,
    message: &str,
) -> Result<(String, String), String> {
    let branch = git_in(worktree_path, &["rev-parse", "--abbrev-ref", "HEAD"])?;
    if branch == "HEAD" {
        return Err("the worktree is on a detached HEAD; nothing to merge".into());
    }
    let target = git_in(project_root, &["rev-parse", "--abbrev-ref", "HEAD"])?;
    if target == branch {
        return Err("the project checkout is already on that branch".into());
    }
    if !git_in(
        project_root,
        &["status", "--porcelain", "--untracked-files=no"],
    )?
    .is_empty()
    {
        return Err(format!(
            "`{target}` has uncommitted changes; commit or stash them before merging"
        ));
    }
    commit_all(worktree_path, message)?;
    if let Err(e) = git_in(
        project_root,
        &[
            "merge",
            "--no-ff",
            "-m",
            &format!("Merge {branch}"),
            &branch,
        ],
    ) {
        let _ = git_in(project_root, &["merge", "--abort"]);
        return Err(format!("merge into `{target}` failed and was aborted: {e}"));
    }
    Ok((branch, target))
}

/// Shared Cargo target directory for worktrees of the same repo when `share_build_cache` is on.
pub fn shared_cargo_target_dir(project_root: &Path) -> PathBuf {
    project_root
        .join(".super-agent")
        .join("shared-cargo-target")
}
