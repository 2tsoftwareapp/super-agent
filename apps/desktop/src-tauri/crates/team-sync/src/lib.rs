//! team-sync: GitHub & GitLab Forge adapter, CODEOWNERS policy, PR Checklist Sign-off,
//! and on-demand Git Worktree isolation.

pub mod codeowners;
pub mod forge;
pub mod worktree;

pub use codeowners::{is_distinct_reviewer, load_codeowners, owners_for_path, parse_codeowners, CodeownersRule};
pub use forge::{
    detect_forge, format_review_body_with_checklist, get_pull_request_detail, list_pull_requests,
    parse_github_pr_list_json, parse_gitlab_mr_list_json, parse_remote_url, submit_pr_review,
    ChecklistSignOffItem, DraftInlineComment, ForgeInfo, ForgeKind, PrCommentThread,
    PullRequestDetail, PullRequestSummary, ReviewVerdict,
};
pub use worktree::{
    create_worktree, list_worktrees, parse_worktree_porcelain, remove_worktree,
    shared_cargo_target_dir, WorktreeInfo,
};

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::process::Command;
    use tempfile::tempdir;

    #[test]
    fn remote_url_parser_handles_github_gitlab_ssh_and_self_hosted() {
        assert_eq!(
            parse_remote_url("https://github.com/2tsoftwareapp/super-agent.git"),
            (ForgeKind::Github, "github.com".into(), "2tsoftwareapp".into(), "super-agent".into())
        );
        assert_eq!(
            parse_remote_url("git@github.com:truongnat/aix.git"),
            (ForgeKind::Github, "github.com".into(), "truongnat".into(), "aix".into())
        );
        assert_eq!(
            parse_remote_url("git@gitlab.company.internal:platform/core/super-agent.git"),
            (
                ForgeKind::Gitlab,
                "gitlab.company.internal".into(),
                "platform/core".into(),
                "super-agent".into()
            )
        );
    }

    #[test]
    fn codeowners_uses_last_matching_rule_and_distinct_reviewer_enforces_separation() {
        let rules = parse_codeowners(
            "# Default\n* @default-lead\n/.super-agent/ @platform-team @truongnat\n*.rs @rust-owners\n",
        );
        assert_eq!(owners_for_path(&rules, "README.md"), vec!["@default-lead"]);
        assert_eq!(
            owners_for_path(&rules, ".super-agent/constitution.md"),
            vec!["@platform-team", "@truongnat"]
        );
        assert_eq!(owners_for_path(&rules, "src/main.rs"), vec!["@rust-owners"]);

        assert!(!is_distinct_reviewer("@truongnat", "truongnat"));
        assert!(!is_distinct_reviewer("Nam", "@nam"));
        assert!(is_distinct_reviewer("@nam", "@linh"));
    }

    #[test]
    fn review_body_formats_inline_drafts_and_checklist_signoff_without_git_commits() {
        let body = format_review_body_with_checklist(
            "Looks solid overall, one timeout fix needed.",
            &[DraftInlineComment {
                path: "src/auth/oauth.ts".into(),
                line: 41,
                body: "Add 5s timeout guard per NFR-2".into(),
            }],
            &[
                ChecklistSignOffItem { label: "Matches spec.md".into(), checked: true },
                ChecklistSignOffItem { label: "Audit log on failure".into(), checked: false },
            ],
            "linh",
        );
        assert!(body.contains("`src/auth/oauth.ts:41`"));
        assert!(body.contains("super-agent:checklist-signoff reviewer=\"linh\" checked=\"1/2\""));
        assert!(body.contains("- [x] Matches spec.md"));
        assert!(body.contains("- [ ] Audit log on failure"));
    }

    #[test]
    fn github_and_gitlab_pr_json_parsers_normalize_to_common_summary() {
        let gh = parse_github_pr_list_json(
            r#"[{"number":42,"title":"feat(auth): OAuth","author":{"login":"nam"},"state":"OPEN","isDraft":true,"headRefName":"feat/001","baseRefName":"main","url":"https://github.com/o/r/pull/42","reviewDecision":"REVIEW_REQUIRED"}]"#,
        )
        .unwrap();
        assert_eq!(gh.len(), 1);
        assert_eq!(gh[0].number, 42);
        assert_eq!(gh[0].forge, ForgeKind::Github);
        assert!(gh[0].is_draft);

        let gl = parse_gitlab_mr_list_json(
            r#"[{"iid":108,"title":"fix: timeout","author":{"username":"linh"},"state":"opened","draft":false,"source_branch":"fix/108","target_branch":"main","web_url":"https://gitlab.com/o/r/-/merge_requests/108"}]"#,
        )
        .unwrap();
        assert_eq!(gl.len(), 1);
        assert_eq!(gl[0].number, 108);
        assert_eq!(gl[0].forge, ForgeKind::Gitlab);
        assert_eq!(gl[0].author, "linh");
    }

    #[test]
    fn git_worktree_lifecycle_create_list_and_remove_roundtrip() {
        let dir = tempdir().unwrap();
        let root = dir.path();
        assert!(Command::new("git").args(["init", "-b", "main"]).current_dir(root).status().unwrap().success());
        assert!(Command::new("git").args(["config", "user.email", "test@example.com"]).current_dir(root).status().unwrap().success());
        assert!(Command::new("git").args(["config", "user.name", "Test"]).current_dir(root).status().unwrap().success());
        fs::write(root.join("README.md"), "# test\n").unwrap();
        assert!(Command::new("git").args(["add", "."]).current_dir(root).status().unwrap().success());
        assert!(Command::new("git").args(["commit", "-m", "init"]).current_dir(root).status().unwrap().success());

        let wt = create_worktree(root, "pr-42", "review/pr-42", Some("main")).unwrap();
        assert!(wt.join("README.md").is_file());

        let listed = list_worktrees(root).unwrap();
        assert_eq!(listed.len(), 2);
        assert!(listed.iter().any(|w| w.branch.as_deref() == Some("review/pr-42")));

        remove_worktree(root, &wt).unwrap();
        let listed_after = list_worktrees(root).unwrap();
        assert_eq!(listed_after.len(), 1);
    }
}
