//! GitHub & GitLab Forge Adapter (ADR-03 & ADR-07):
//! - Auto-detects GitHub / GitLab (including self-hosted GitLab) from `origin` remote URL.
//! - Wraps `gh` / `glab` CLI to reuse local SSO/keyring auth without duplicating tokens.
//! - Formats Reviewer Checklist Sign-off into PR Review Body (never reverse-committing into author's branch).

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::Path;
use std::process::Command;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ForgeKind {
    Github,
    Gitlab,
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ForgeInfo {
    pub kind: ForgeKind,
    pub host: String,
    pub owner: String,
    pub repo: String,
    pub cli_available: bool,
    pub authenticated_user: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PullRequestSummary {
    pub number: u64,
    pub title: String,
    pub author: String,
    pub state: String,
    pub is_draft: bool,
    pub head_ref: String,
    pub base_ref: String,
    pub url: String,
    pub ci_status: String,
    pub review_decision: String,
    pub forge: ForgeKind,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PrCommentThread {
    pub id: String,
    pub author: String,
    pub body: String,
    pub path: Option<String>,
    pub line: Option<u32>,
    pub created_at: String,
    pub resolved: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PullRequestDetail {
    pub summary: PullRequestSummary,
    pub body: String,
    pub diff: String,
    pub changed_files: Vec<String>,
    pub comments: Vec<PrCommentThread>,
    pub linked_spec: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReviewVerdict {
    Comment,
    Approve,
    RequestChanges,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChecklistSignOffItem {
    pub label: String,
    pub checked: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DraftInlineComment {
    pub path: String,
    pub line: u32,
    pub body: String,
}

/// Parse SSH or HTTPS Git remote URL into `(ForgeKind, host, owner, repo)`.
pub fn parse_remote_url(url: &str) -> (ForgeKind, String, String, String) {
    let trimmed = url.trim().trim_end_matches(".git");
    let (host, path) = if let Some(rest) = trimmed.strip_prefix("git@") {
        rest.split_once(':').unwrap_or(("", ""))
    } else if let Some(rest) = trimmed
        .strip_prefix("https://")
        .or_else(|| trimmed.strip_prefix("http://"))
        .or_else(|| trimmed.strip_prefix("ssh://git@"))
    {
        rest.split_once('/').unwrap_or(("", ""))
    } else {
        return (
            ForgeKind::Unknown,
            String::new(),
            String::new(),
            String::new(),
        );
    };

    let host_lower = host.to_ascii_lowercase();
    let kind = if host_lower.contains("github") {
        ForgeKind::Github
    } else if host_lower.contains("gitlab") {
        ForgeKind::Gitlab
    } else {
        ForgeKind::Unknown
    };

    let mut segments: Vec<&str> = path.split('/').filter(|s| !s.is_empty()).collect();
    let repo = segments.pop().unwrap_or("").to_string();
    let owner = segments.join("/");
    (kind, host.to_string(), owner, repo)
}

pub fn detect_forge(project_root: &Path) -> ForgeInfo {
    let remote = Command::new("git")
        .args(["remote", "get-url", "origin"])
        .current_dir(project_root)
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .unwrap_or_default();

    let (kind, host, owner, repo) = parse_remote_url(&remote);
    let cli = match kind {
        ForgeKind::Github => Some("gh"),
        ForgeKind::Gitlab => Some("glab"),
        ForgeKind::Unknown => None,
    };

    let cli_available = cli
        .map(|c| {
            Command::new(c)
                .arg("--version")
                .output()
                .map(|o| o.status.success())
                .unwrap_or(false)
        })
        .unwrap_or(false);

    let authenticated_user = match kind {
        ForgeKind::Github if cli_available => Command::new("gh")
            .args(["api", "user", "--jq", ".login"])
            .output()
            .ok()
            .filter(|o| o.status.success())
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
            .filter(|s| !s.is_empty()),
        ForgeKind::Gitlab if cli_available => Command::new("glab")
            .args(["api", "user"])
            .output()
            .ok()
            .filter(|o| o.status.success())
            .and_then(|o| serde_json::from_slice::<Value>(&o.stdout).ok())
            .and_then(|v| {
                v.get("username")
                    .and_then(Value::as_str)
                    .map(ToString::to_string)
            }),
        _ => None,
    };

    ForgeInfo {
        kind,
        host,
        owner,
        repo,
        cli_available,
        authenticated_user,
    }
}

pub fn parse_github_pr_list_json(raw: &str) -> Result<Vec<PullRequestSummary>, String> {
    let arr: Vec<Value> = serde_json::from_str(raw).map_err(|e| e.to_string())?;
    Ok(arr
        .into_iter()
        .map(|v| PullRequestSummary {
            number: v.get("number").and_then(Value::as_u64).unwrap_or(0),
            title: v.get("title").and_then(Value::as_str).unwrap_or("").into(),
            author: v
                .pointer("/author/login")
                .and_then(Value::as_str)
                .unwrap_or("unknown")
                .into(),
            state: v
                .get("state")
                .and_then(Value::as_str)
                .unwrap_or("OPEN")
                .into(),
            is_draft: v.get("isDraft").and_then(Value::as_bool).unwrap_or(false),
            head_ref: v
                .get("headRefName")
                .and_then(Value::as_str)
                .unwrap_or("")
                .into(),
            base_ref: v
                .get("baseRefName")
                .and_then(Value::as_str)
                .unwrap_or("main")
                .into(),
            url: v.get("url").and_then(Value::as_str).unwrap_or("").into(),
            ci_status: "unknown".into(),
            review_decision: v
                .get("reviewDecision")
                .and_then(Value::as_str)
                .unwrap_or("PENDING")
                .into(),
            forge: ForgeKind::Github,
        })
        .collect())
}

pub fn parse_gitlab_mr_list_json(raw: &str) -> Result<Vec<PullRequestSummary>, String> {
    let arr: Vec<Value> = serde_json::from_str(raw).map_err(|e| e.to_string())?;
    Ok(arr
        .into_iter()
        .map(|v| PullRequestSummary {
            number: v.get("iid").and_then(Value::as_u64).unwrap_or(0),
            title: v.get("title").and_then(Value::as_str).unwrap_or("").into(),
            author: v
                .pointer("/author/username")
                .and_then(Value::as_str)
                .unwrap_or("unknown")
                .into(),
            state: v
                .get("state")
                .and_then(Value::as_str)
                .unwrap_or("opened")
                .to_ascii_uppercase(),
            is_draft: v.get("draft").and_then(Value::as_bool).unwrap_or(false),
            head_ref: v
                .get("source_branch")
                .and_then(Value::as_str)
                .unwrap_or("")
                .into(),
            base_ref: v
                .get("target_branch")
                .and_then(Value::as_str)
                .unwrap_or("main")
                .into(),
            url: v
                .get("web_url")
                .and_then(Value::as_str)
                .unwrap_or("")
                .into(),
            ci_status: "unknown".into(),
            review_decision: "PENDING".into(),
            forge: ForgeKind::Gitlab,
        })
        .collect())
}

/// Format structured Reviewer Checklist Sign-off markdown for PR Review Body (ADR-07).
/// Avoids reverse-committing into the author's branch or re-triggering CI.
pub fn format_review_body_with_checklist(
    summary: &str,
    drafts: &[DraftInlineComment],
    checklist: &[ChecklistSignOffItem],
    reviewer: &str,
) -> String {
    let mut out = String::new();
    if !summary.trim().is_empty() {
        out.push_str(summary.trim());
        out.push_str("\n\n");
    }
    if !drafts.is_empty() {
        out.push_str("### Inline Review Notes\n");
        for d in drafts {
            out.push_str(&format!("- `{}:{}` — {}\n", d.path, d.line, d.body.trim()));
        }
        out.push('\n');
    }
    if !checklist.is_empty() {
        let checked = checklist.iter().filter(|c| c.checked).count();
        out.push_str(&format!(
            "<!-- super-agent:checklist-signoff reviewer=\"{}\" checked=\"{}/{}\" -->\n",
            reviewer.trim(),
            checked,
            checklist.len()
        ));
        out.push_str(&format!(
            "### Reviewer Checklist Sign-off ({checked}/{})\n",
            checklist.len()
        ));
        for item in checklist {
            let mark = if item.checked { "x" } else { " " };
            out.push_str(&format!("- [{mark}] {}\n", item.label));
        }
    }
    out.trim_end().to_string()
}

pub fn list_pull_requests(project_root: &Path) -> Result<Vec<PullRequestSummary>, String> {
    let info = detect_forge(project_root);
    match info.kind {
        ForgeKind::Github => {
            let out = Command::new("gh")
                .args([
                    "pr",
                    "list",
                    "--state",
                    "open",
                    "--limit",
                    "30",
                    "--json",
                    "number,title,author,state,isDraft,headRefName,baseRefName,url,reviewDecision",
                ])
                .current_dir(project_root)
                .output()
                .map_err(|e| format!("gh pr list failed: {e}"))?;
            if !out.status.success() {
                return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
            }
            parse_github_pr_list_json(&String::from_utf8_lossy(&out.stdout))
        }
        ForgeKind::Gitlab => {
            let out = Command::new("glab")
                .args(["mr", "list", "--output", "json"])
                .current_dir(project_root)
                .output()
                .map_err(|e| format!("glab mr list failed: {e}"))?;
            if !out.status.success() {
                return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
            }
            parse_gitlab_mr_list_json(&String::from_utf8_lossy(&out.stdout))
        }
        ForgeKind::Unknown => Ok(Vec::new()),
    }
}

pub fn get_pull_request_detail(
    project_root: &Path,
    number: u64,
) -> Result<PullRequestDetail, String> {
    let info = detect_forge(project_root);
    match info.kind {
        ForgeKind::Github => {
            let view_out = Command::new("gh")
                .args([
                    "pr",
                    "view",
                    &number.to_string(),
                    "--json",
                    "number,title,body,author,state,isDraft,headRefName,baseRefName,url,reviewDecision,files,comments",
                ])
                .current_dir(project_root)
                .output()
                .map_err(|e| format!("gh pr view failed: {e}"))?;
            if !view_out.status.success() {
                return Err(String::from_utf8_lossy(&view_out.stderr).trim().to_string());
            }
            let v: Value = serde_json::from_slice(&view_out.stdout).map_err(|e| e.to_string())?;

            let diff_out = Command::new("gh")
                .args(["pr", "diff", &number.to_string()])
                .current_dir(project_root)
                .output()
                .ok()
                .filter(|o| o.status.success())
                .map(|o| String::from_utf8_lossy(&o.stdout).to_string())
                .unwrap_or_default();

            let changed_files: Vec<String> = v
                .get("files")
                .and_then(Value::as_array)
                .map(|arr| {
                    arr.iter()
                        .filter_map(|f| {
                            f.get("path")
                                .and_then(Value::as_str)
                                .map(ToString::to_string)
                        })
                        .collect()
                })
                .unwrap_or_default();

            let linked_spec = changed_files
                .iter()
                .find(|p| p.starts_with("specs/") && p.ends_with("/spec.md"))
                .cloned();

            let comments: Vec<PrCommentThread> = v
                .get("comments")
                .and_then(Value::as_array)
                .map(|arr| {
                    arr.iter()
                        .enumerate()
                        .map(|(i, c)| PrCommentThread {
                            id: c
                                .get("id")
                                .and_then(Value::as_str)
                                .map(ToString::to_string)
                                .unwrap_or_else(|| format!("c-{i}")),
                            author: c
                                .pointer("/author/login")
                                .and_then(Value::as_str)
                                .unwrap_or("unknown")
                                .into(),
                            body: c.get("body").and_then(Value::as_str).unwrap_or("").into(),
                            path: None,
                            line: None,
                            created_at: c
                                .get("createdAt")
                                .and_then(Value::as_str)
                                .unwrap_or("")
                                .into(),
                            resolved: false,
                        })
                        .collect()
                })
                .unwrap_or_default();

            let summary = PullRequestSummary {
                number,
                title: v.get("title").and_then(Value::as_str).unwrap_or("").into(),
                author: v
                    .pointer("/author/login")
                    .and_then(Value::as_str)
                    .unwrap_or("unknown")
                    .into(),
                state: v
                    .get("state")
                    .and_then(Value::as_str)
                    .unwrap_or("OPEN")
                    .into(),
                is_draft: v.get("isDraft").and_then(Value::as_bool).unwrap_or(false),
                head_ref: v
                    .get("headRefName")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .into(),
                base_ref: v
                    .get("baseRefName")
                    .and_then(Value::as_str)
                    .unwrap_or("main")
                    .into(),
                url: v.get("url").and_then(Value::as_str).unwrap_or("").into(),
                ci_status: "unknown".into(),
                review_decision: v
                    .get("reviewDecision")
                    .and_then(Value::as_str)
                    .unwrap_or("PENDING")
                    .into(),
                forge: ForgeKind::Github,
            };

            Ok(PullRequestDetail {
                summary,
                body: v.get("body").and_then(Value::as_str).unwrap_or("").into(),
                diff: diff_out,
                changed_files,
                comments,
                linked_spec,
            })
        }
        ForgeKind::Gitlab => Err("GitLab MR detail view requires `glab` CLI".into()),
        ForgeKind::Unknown => Err("No GitHub or GitLab remote detected for this repo".into()),
    }
}

pub fn submit_pr_review(
    project_root: &Path,
    number: u64,
    verdict: ReviewVerdict,
    summary: &str,
    drafts: &[DraftInlineComment],
    checklist: &[ChecklistSignOffItem],
) -> Result<String, String> {
    let info = detect_forge(project_root);
    let reviewer = info
        .authenticated_user
        .clone()
        .unwrap_or_else(|| "reviewer".into());
    let body = format_review_body_with_checklist(summary, drafts, checklist, &reviewer);

    match info.kind {
        ForgeKind::Github => {
            let flag = match verdict {
                ReviewVerdict::Comment => "--comment",
                ReviewVerdict::Approve => "--approve",
                ReviewVerdict::RequestChanges => "--request-changes",
            };
            let out = Command::new("gh")
                .args(["pr", "review", &number.to_string(), flag, "--body", &body])
                .current_dir(project_root)
                .output()
                .map_err(|e| format!("gh pr review failed: {e}"))?;
            if !out.status.success() {
                return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
            }
            Ok(body)
        }
        ForgeKind::Gitlab => {
            let out = Command::new("glab")
                .args(["mr", "note", &number.to_string(), "--message", &body])
                .current_dir(project_root)
                .output()
                .map_err(|e| format!("glab mr note failed: {e}"))?;
            if !out.status.success() {
                return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
            }
            Ok(body)
        }
        ForgeKind::Unknown => Err("No GitHub or GitLab remote detected".into()),
    }
}

/// `gh` arguments for publishing a previewed deliverable; `kind` is `issue` or `pr`.
pub fn publish_args(
    kind: &str,
    title: &str,
    body: &str,
    labels: &[String],
) -> Result<Vec<String>, String> {
    if kind != "issue" && kind != "pr" {
        return Err(format!("unknown deliverable kind: {kind}"));
    }
    if title.trim().is_empty() {
        return Err("title is required".into());
    }
    let mut args: Vec<String> = [kind, "create", "--title", title, "--body", body]
        .map(String::from)
        .to_vec();
    for label in labels.iter().map(|l| l.trim()).filter(|l| !l.is_empty()) {
        args.extend(["--label".to_string(), label.to_string()]);
    }
    Ok(args)
}

/// Open a GitHub issue, or a pull request from the current (already pushed) branch.
/// Nothing is committed or pushed. Returns the URL.
pub fn publish_deliverable(
    project_root: &Path,
    kind: &str,
    title: &str,
    body: &str,
    labels: &[String],
) -> Result<String, String> {
    let args = publish_args(kind, title, body, labels)?;
    if detect_forge(project_root).kind != ForgeKind::Github {
        return Err("publishing needs a GitHub `origin` remote".into());
    }
    let out = Command::new("gh")
        .args(&args)
        .current_dir(project_root)
        .output()
        .map_err(|e| format!("gh: {e}"))?;
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
}

/// Commit any pending changes in `worktree`, push its branch to `origin` and open a pull/merge
/// request against `base` (the repo's default branch when `None`). Returns the PR URL.
pub fn create_pull_request(
    worktree: &Path,
    title: &str,
    body: &str,
    base: Option<&str>,
) -> Result<String, String> {
    use crate::worktree::{commit_all, git_in};
    if title.trim().is_empty() {
        return Err("title is required".into());
    }
    let branch = git_in(worktree, &["rev-parse", "--abbrev-ref", "HEAD"])?;
    if branch == "HEAD" {
        return Err("detached HEAD: nothing to open a pull request from".into());
    }
    let info = detect_forge(worktree);
    if info.kind == ForgeKind::Unknown {
        return Err("No GitHub or GitLab remote detected for this repo".into());
    }
    if !info.cli_available {
        return Err(format!(
            "the `{}` CLI is required to open pull requests",
            if info.kind == ForgeKind::Github {
                "gh"
            } else {
                "glab"
            }
        ));
    }
    commit_all(worktree, title)?;
    git_in(worktree, &["push", "-u", "origin", &branch])?;
    let run = |cmd: &str, args: Vec<String>| -> Result<String, String> {
        let out = Command::new(cmd)
            .args(&args)
            .current_dir(worktree)
            .output()
            .map_err(|e| format!("{cmd}: {e}"))?;
        if out.status.success() {
            Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
        } else {
            Err(String::from_utf8_lossy(&out.stderr).trim().to_string())
        }
    };
    match info.kind {
        ForgeKind::Github => {
            let mut args = vec![
                "pr", "create", "--head", &branch, "--title", title, "--body", body,
            ]
            .into_iter()
            .map(String::from)
            .collect::<Vec<_>>();
            if let Some(b) = base {
                args.extend(["--base".to_string(), b.to_string()]);
            }
            run("gh", args)
        }
        _ => {
            let mut args = vec![
                "mr",
                "create",
                "--source-branch",
                &branch,
                "--title",
                title,
                "--description",
                body,
                "--yes",
            ]
            .into_iter()
            .map(String::from)
            .collect::<Vec<_>>();
            if let Some(b) = base {
                args.extend(["--target-branch".to_string(), b.to_string()]);
            }
            run("glab", args)
        }
    }
}

#[cfg(test)]
mod publish_tests {
    use super::publish_args;

    #[test]
    fn builds_gh_arguments_and_rejects_bad_input() {
        let labels = ["spec".to_string(), " ".to_string()];
        let args = publish_args("issue", "T", "B", &labels).unwrap();
        assert_eq!(
            args,
            ["issue", "create", "--title", "T", "--body", "B", "--label", "spec"]
        );
        assert!(publish_args("repo", "T", "B", &[]).is_err());
        assert!(publish_args("pr", "  ", "B", &[]).is_err());
    }
}
