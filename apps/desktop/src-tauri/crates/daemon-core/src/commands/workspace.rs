//! Git, pull requests, worktrees and team knowledge.

use super::*;

pub fn detect_forge(project_root: String) -> team_sync::ForgeInfo {
    team_sync::detect_forge(Path::new(&project_root))
}

pub fn publish_github_deliverable(
    project_root: String,
    kind: String,
    title: String,
    body: String,
    labels: Vec<String>,
) -> Result<String, String> {
    team_sync::publish_deliverable(Path::new(&project_root), &kind, &title, &body, &labels)
}

pub fn list_pull_requests(
    project_root: String,
) -> Result<Vec<team_sync::PullRequestSummary>, String> {
    team_sync::list_pull_requests(Path::new(&project_root))
}

pub fn get_pull_request_detail(
    project_root: String,
    number: u64,
) -> Result<team_sync::PullRequestDetail, String> {
    team_sync::get_pull_request_detail(Path::new(&project_root), number)
}

pub fn submit_pr_review(
    project_root: String,
    number: u64,
    verdict: team_sync::ReviewVerdict,
    summary: String,
    drafts: Vec<team_sync::DraftInlineComment>,
    checklist: Vec<team_sync::ChecklistSignOffItem>,
) -> Result<String, String> {
    team_sync::submit_pr_review(
        Path::new(&project_root),
        number,
        verdict,
        &summary,
        &drafts,
        &checklist,
    )
}

pub fn list_worktrees(project_root: String) -> Result<Vec<team_sync::WorktreeInfo>, String> {
    team_sync::list_worktrees(Path::new(&project_root))
}

pub fn create_pr_worktree(
    project_root: String,
    slug: String,
    branch_name: String,
    base_ref: Option<String>,
) -> Result<String, String> {
    team_sync::create_worktree(
        Path::new(&project_root),
        &slug,
        &branch_name,
        base_ref.as_deref(),
    )
    .map(|p| p.to_string_lossy().to_string())
}

/// Remove an isolated worktree. Only paths under `<project>/.super-agent/worktrees/` are accepted.
pub fn remove_agent_worktree(project_root: String, worktree_path: String) -> Result<(), String> {
    let root = Path::new(&project_root);
    let wt = Path::new(&worktree_path);
    let base = root.join(".super-agent").join("worktrees");
    if !wt.starts_with(&base) || wt == base {
        return Err("refusing to remove a path outside .super-agent/worktrees".into());
    }
    team_sync::remove_worktree(root, wt)
}

/// Commit the agent's work in an isolated worktree and merge its branch into the project's
/// current branch. Returns `"<branch> -> <target>"`.
pub fn merge_agent_worktree(project_root: String, worktree_path: String) -> Result<String, String> {
    let root = Path::new(&project_root);
    let wt = Path::new(&worktree_path);
    let base = root.join(".super-agent").join("worktrees");
    if !wt.starts_with(&base) || wt == base {
        return Err("refusing to merge a path outside .super-agent/worktrees".into());
    }
    let (branch, target) =
        team_sync::merge_worktree_branch(root, wt, "Agent changes (Super Agent)")?;
    Ok(format!("{branch} -> {target}"))
}

/// Push an isolated worktree's branch and open a pull/merge request. Returns the URL.
pub fn open_agent_pull_request(
    project_root: String,
    worktree_path: String,
    title: String,
    body: String,
) -> Result<String, String> {
    let root = Path::new(&project_root);
    let wt = Path::new(&worktree_path);
    let base = root.join(".super-agent").join("worktrees");
    if !wt.starts_with(&base) || wt == base {
        return Err(
            "refusing to open a pull request from a path outside .super-agent/worktrees".into(),
        );
    }
    team_sync::create_pull_request(wt, &title, &body, None)
}

pub fn get_knowledge_graph(project_root: String) -> team_sync::KnowledgeGraph {
    team_sync::build_knowledge_graph(Path::new(&project_root))
}

pub fn search_knowledge_graph(
    project_root: String,
    query: String,
    node_type: Option<team_sync::KnowledgeNodeType>,
    min_score: Option<f32>,
) -> team_sync::KnowledgeGraph {
    let graph = team_sync::build_knowledge_graph(Path::new(&project_root));
    team_sync::search_graph(&graph, &query, node_type, min_score.unwrap_or(0.15))
}

pub fn promote_to_team_memory(
    project_root: String,
    category: String,
    slug: String,
    title: String,
    body: String,
) -> Result<String, String> {
    team_sync::promote_to_team_memory(Path::new(&project_root), &category, &slug, &title, &body)
}

pub fn write_team_handoff(
    project_root: String,
    feature: String,
    author: String,
    summary: String,
    next_step: String,
) -> Result<String, String> {
    team_sync::write_handoff(
        Path::new(&project_root),
        &feature,
        &author,
        &summary,
        &next_step,
    )
}

pub fn get_latest_handoff(
    project_root: String,
    feature: String,
) -> Option<team_sync::HandoffEntry> {
    team_sync::latest_handoff(Path::new(&project_root), &feature)
}

pub fn check_feature_spec_drift(
    project_root: String,
    feature_slug: String,
) -> team_sync::SpecDriftReport {
    team_sync::check_spec_drift(&Path::new(&project_root).join("specs").join(feature_slug))
}

pub fn init_team_config(project_root: String) -> Result<Vec<String>, String> {
    team_sync::init_team_config(Path::new(&project_root))
}

pub(super) const MAX_UNTRACKED_DIFF_FILES: usize = 50;
pub(super) const MAX_UNTRACKED_DIFF_BYTES: u64 = 512 * 1024;

pub(super) fn run_git(root: &str, args: &[&str]) -> Result<std::process::Output, String> {
    std::process::Command::new("git")
        .args(args)
        .current_dir(root)
        .output()
        .map_err(|e| {
            if e.kind() == std::io::ErrorKind::NotFound {
                "git executable not found — install git or add it to PATH".to_string()
            } else {
                format!("failed to run git: {e}")
            }
        })
}

pub(super) fn git_error_line(out: &std::process::Output) -> String {
    String::from_utf8_lossy(&out.stderr)
        .lines()
        .next()
        .unwrap_or("unknown git error")
        .trim()
        .to_string()
}

pub(super) fn compute_working_diff(project_root: &str) -> Result<String, String> {
    if !Path::new(project_root).is_dir() {
        return Err(format!("Project folder not found: {project_root}"));
    }
    let inside = run_git(project_root, &["rev-parse", "--is-inside-work-tree"])?;
    if !inside.status.success() {
        return Err(format!(
            "Not a usable git repository ({}). Run `git init` in the project folder.",
            git_error_line(&inside)
        ));
    }

    // A fresh `git init` has no HEAD, so `git diff HEAD` fails: there every non-ignored file is new.
    let has_head = run_git(project_root, &["rev-parse", "--verify", "-q", "HEAD"])?
        .status
        .success();
    let mut diff = String::new();
    if has_head {
        let tracked = run_git(
            project_root,
            &["diff", "--no-color", "--no-ext-diff", "HEAD"],
        )?;
        if !tracked.status.success() {
            return Err(format!("git diff failed: {}", git_error_line(&tracked)));
        }
        diff = String::from_utf8_lossy(&tracked.stdout).into_owned();
    }

    // Files the agent just created are untracked and invisible to `git diff`; add them as new-file diffs.
    let list_args: &[&str] = if has_head {
        &["ls-files", "--others", "--exclude-standard", "-z"]
    } else {
        &[
            "ls-files",
            "--cached",
            "--others",
            "--exclude-standard",
            "-z",
        ]
    };
    let listed = run_git(project_root, list_args)?;
    if listed.status.success() {
        let mut seen = std::collections::HashSet::new();
        for raw in listed
            .stdout
            .split(|b| *b == 0)
            .filter(|p| !p.is_empty() && seen.insert(p.to_vec()))
            .take(MAX_UNTRACKED_DIFF_FILES)
        {
            let rel = String::from_utf8_lossy(raw).into_owned();
            let too_big = std::fs::metadata(Path::new(project_root).join(&rel))
                .map(|m| m.len() > MAX_UNTRACKED_DIFF_BYTES)
                .unwrap_or(true);
            if too_big {
                continue;
            }
            let out = run_git(
                project_root,
                &[
                    "diff",
                    "--no-color",
                    "--no-ext-diff",
                    "--no-index",
                    "--",
                    "/dev/null",
                    &rel,
                ],
            )?;
            // `--no-index` exits 1 when the files differ, which is the expected case here.
            if matches!(out.status.code(), Some(0) | Some(1)) {
                if !diff.is_empty() && !diff.ends_with('\n') {
                    diff.push('\n');
                }
                diff.push_str(&String::from_utf8_lossy(&out.stdout));
            }
        }
    }
    Ok(diff)
}

pub fn get_git_branch(project_root: String) -> Option<String> {
    let out = run_git(&project_root, &["rev-parse", "--abbrev-ref", "HEAD"]).ok()?;
    let branch = if out.status.success() {
        String::from_utf8_lossy(&out.stdout).trim().to_string()
    } else {
        // Unborn branch (no commits yet): HEAD only points at a branch name.
        let sym = run_git(&project_root, &["symbolic-ref", "--short", "-q", "HEAD"]).ok()?;
        if !sym.status.success() {
            return None;
        }
        String::from_utf8_lossy(&sym.stdout).trim().to_string()
    };
    if branch.is_empty() {
        None
    } else {
        Some(branch)
    }
}

pub fn get_working_diff(project_root: String) -> Result<String, String> {
    compute_working_diff(&project_root)
}

pub(super) fn local_branches(project_root: &str) -> Result<Vec<String>, String> {
    let out = run_git(
        project_root,
        &["for-each-ref", "--format=%(refname:short)", "refs/heads"],
    )?;
    if !out.status.success() {
        return Err(git_error_line(&out));
    }
    Ok(String::from_utf8_lossy(&out.stdout)
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(String::from)
        .collect())
}

pub fn list_git_branches(project_root: String) -> Result<Vec<String>, String> {
    local_branches(&project_root)
}

/// Switch the checked-out branch. The name must match an existing local branch
/// (so it can never be parsed as a git option), and no `--force` is used: git
/// refuses the switch if local changes would be overwritten and we surface that.
pub fn checkout_git_branch(project_root: String, branch: String) -> Result<String, String> {
    if !local_branches(&project_root)?.iter().any(|b| b == &branch) {
        return Err(format!("`{branch}` is not a local branch"));
    }
    let out = run_git(&project_root, &["checkout", &branch, "--"])?;
    if !out.status.success() {
        return Err(git_error_line(&out));
    }
    Ok(branch)
}

pub fn is_git_repo(project_root: String) -> bool {
    std::path::Path::new(&project_root).join(".git").exists()
}
