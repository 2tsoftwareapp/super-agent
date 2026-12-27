//! team-sync: GitHub & GitLab Forge adapter, CODEOWNERS policy, PR Checklist Sign-off,
//! and on-demand Git Worktree isolation.

pub mod codeowners;
pub mod continuity;
pub mod forge;
pub mod knowledge;
pub mod worktree;

pub use codeowners::{
    is_distinct_reviewer, load_codeowners, owners_for_path, parse_codeowners, CodeownersRule,
};
pub use continuity::{
    check_spec_drift, init_team_config, latest_handoff, parse_claimed_tasks, write_handoff,
    ClaimedTask, HandoffEntry, SpecDriftReport,
};
pub use forge::{
    create_pull_request, detect_forge, format_review_body_with_checklist, get_pull_request_detail,
    list_pull_requests, parse_github_pr_list_json, parse_gitlab_mr_list_json, parse_remote_url,
    publish_deliverable, submit_pr_review, ChecklistSignOffItem, DraftInlineComment, ForgeInfo,
    ForgeKind, PrCommentThread, PullRequestDetail, PullRequestSummary, ReviewVerdict,
};
pub use knowledge::{
    build_knowledge_graph, promote_to_team_memory, search_graph, KnowledgeEdge, KnowledgeGraph,
    KnowledgeNode, KnowledgeNodeType,
};
pub use worktree::{
    commit_all, create_worktree, git_in, list_worktrees, merge_worktree_branch,
    parse_worktree_porcelain, remove_worktree, shared_cargo_target_dir, WorktreeInfo,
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
            (
                ForgeKind::Github,
                "github.com".into(),
                "2tsoftwareapp".into(),
                "super-agent".into()
            )
        );
        assert_eq!(
            parse_remote_url("git@github.com:truongnat/aix.git"),
            (
                ForgeKind::Github,
                "github.com".into(),
                "truongnat".into(),
                "aix".into()
            )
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
                ChecklistSignOffItem {
                    label: "Matches spec.md".into(),
                    checked: true,
                },
                ChecklistSignOffItem {
                    label: "Audit log on failure".into(),
                    checked: false,
                },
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
        assert!(Command::new("git")
            .args(["init", "-b", "main"])
            .current_dir(root)
            .status()
            .unwrap()
            .success());
        assert!(Command::new("git")
            .args(["config", "user.email", "test@example.com"])
            .current_dir(root)
            .status()
            .unwrap()
            .success());
        assert!(Command::new("git")
            .args(["config", "user.name", "Test"])
            .current_dir(root)
            .status()
            .unwrap()
            .success());
        fs::write(root.join("README.md"), "# test\n").unwrap();
        assert!(Command::new("git")
            .args(["add", "."])
            .current_dir(root)
            .status()
            .unwrap()
            .success());
        assert!(Command::new("git")
            .args(["commit", "-m", "init"])
            .current_dir(root)
            .status()
            .unwrap()
            .success());

        let wt = create_worktree(root, "pr-42", "review/pr-42", Some("main")).unwrap();
        assert!(wt.join("README.md").is_file());

        // The worktree dir must not pollute the main checkout's `git status`.
        let status = Command::new("git")
            .args(["status", "--porcelain"])
            .current_dir(root)
            .output()
            .unwrap();
        assert_eq!(
            String::from_utf8_lossy(&status.stdout).trim(),
            "",
            "worktree dir should be excluded"
        );

        let listed = list_worktrees(root).unwrap();
        assert_eq!(listed.len(), 2);
        assert!(listed
            .iter()
            .any(|w| w.branch.as_deref() == Some("review/pr-42")));

        remove_worktree(root, &wt).unwrap();
        let listed_after = list_worktrees(root).unwrap();
        assert_eq!(listed_after.len(), 1);
    }

    #[test]
    fn knowledge_graph_builds_nodes_edges_and_ranks_hybrid_vector_search() {
        let dir = tempdir().unwrap();
        let root = dir.path();
        fs::create_dir_all(root.join(".super-agent/memory/decisions")).unwrap();
        fs::create_dir_all(root.join("specs/001-oauth-login")).unwrap();
        fs::write(
            root.join(".super-agent/constitution.md"),
            "# Team Constitution\nAll auth calls require audit logs.\n",
        )
        .unwrap();
        fs::write(
            root.join(".super-agent/memory/decisions/ADR-003-oauth.md"),
            "# ADR-003 OAuth Audit\nGoverns 001-oauth-login and derives from constitution.\n",
        )
        .unwrap();
        fs::write(
            root.join("specs/001-oauth-login/spec.md"),
            "# Spec 001 OAuth Login\nImplements PKCE and refresh retry.\n",
        )
        .unwrap();

        let graph = build_knowledge_graph(root);
        assert_eq!(graph.nodes.len(), 3);
        assert!(graph.edges.iter().any(|e| e.relation == "GOVERNS"));

        let hits = search_graph(&graph, "oauth audit", None, 0.2);
        assert!(!hits.nodes.is_empty());
        assert_eq!(hits.nodes[0].node_type, KnowledgeNodeType::Adr);

        let promoted = promote_to_team_memory(
            root,
            "gotchas",
            "samesite-cookie",
            "SameSite Cookie",
            "Use Lax for Safari.",
        )
        .unwrap();
        assert_eq!(promoted, ".super-agent/memory/gotchas/samesite-cookie.md");
        assert!(root.join(&promoted).is_file());
    }

    #[test]
    fn continuity_locks_task_claiming_spec_drift_handoff_and_idempotent_init() {
        let dir = tempdir().unwrap();
        let root = dir.path();

        let tasks = parse_claimed_tasks(
            "- [x] T001 [owner:@linh] PKCE flow\n- [ ] T004 [owner:@nam] [wip] Refresh retry\n- [ ] T005 Integration tests\n",
        );
        assert_eq!(tasks.len(), 3);
        assert_eq!(tasks[0].owner.as_deref(), Some("@linh"));
        assert_eq!(tasks[1].status, "in_progress");
        assert_eq!(tasks[2].owner, None);

        // Spec drift check
        let feat = root.join("specs/001-oauth");
        fs::create_dir_all(&feat).unwrap();
        fs::write(feat.join("spec.md"), "# Spec v1\n").unwrap();
        let v1_hash = check_spec_drift(&feat).spec_sha256.unwrap();
        fs::write(
            feat.join("plan.md"),
            format!("---\nsource_spec_sha256: {v1_hash}\n---\n# Plan\n"),
        )
        .unwrap();
        assert!(!check_spec_drift(&feat).drifted);
        fs::write(feat.join("spec.md"), "# Spec v2 changed!\n").unwrap();
        assert!(check_spec_drift(&feat).drifted);

        // Handoff write + latest read
        let h_path =
            write_handoff(root, "001-oauth", "linh", "Done T001-T003", "Start T004").unwrap();
        assert!(root.join(&h_path).is_file());
        let latest = latest_handoff(root, "001-oauth").unwrap();
        assert_eq!(latest.author, "linh");
        assert!(latest.content.contains("Start T004"));

        // Idempotent init_team_config
        let first = init_team_config(root).unwrap();
        assert_eq!(first.len(), 2);
        let second = init_team_config(root).unwrap();
        assert!(second.is_empty());
    }

    #[test]
    fn merge_worktree_branch_commits_and_merges_and_aborts_on_conflict() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let git = |cwd: &std::path::Path, args: &[&str]| {
            let o = std::process::Command::new("git")
                .args(["-c", "user.email=t@t", "-c", "user.name=t"])
                .args(args)
                .current_dir(cwd)
                .output()
                .unwrap();
            assert!(
                o.status.success(),
                "git {args:?}: {}",
                String::from_utf8_lossy(&o.stderr)
            );
        };
        git(root, &["init", "-q", "-b", "main"]);
        std::fs::write(root.join("a.txt"), "base\n").unwrap();
        git(root, &["add", "."]);
        git(root, &["commit", "-q", "-m", "init"]);

        let wt = create_worktree(root, "ok", "agent/ok", None).unwrap();
        std::fs::write(wt.join("new.txt"), "hello\n").unwrap();
        let (branch, target) = merge_worktree_branch(root, &wt, "agent work").unwrap();
        assert_eq!((branch.as_str(), target.as_str()), ("agent/ok", "main"));
        assert!(root.join("new.txt").exists());

        // Conflict: both sides change a.txt.
        let wt2 = create_worktree(root, "bad", "agent/bad", None).unwrap();
        std::fs::write(wt2.join("a.txt"), "theirs\n").unwrap();
        std::fs::write(root.join("a.txt"), "ours\n").unwrap();
        git(root, &["commit", "-qam", "ours"]);
        let err = merge_worktree_branch(root, &wt2, "agent work").unwrap_err();
        assert!(err.contains("aborted"), "{err}");
        assert_eq!(
            std::fs::read_to_string(root.join("a.txt")).unwrap(),
            "ours\n"
        );
        let st = std::process::Command::new("git")
            .args(["status", "--porcelain"])
            .current_dir(root)
            .output()
            .unwrap();
        assert!(
            String::from_utf8_lossy(&st.stdout).trim().is_empty(),
            "main left clean"
        );
    }

    #[test]
    fn create_pull_request_requires_a_forge_remote_and_title() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let git = |args: &[&str]| {
            assert!(std::process::Command::new("git")
                .args(args)
                .current_dir(root)
                .output()
                .unwrap()
                .status
                .success());
        };
        git(&["init", "-q", "-b", "main"]);
        assert!(create_pull_request(root, " ", "", None)
            .unwrap_err()
            .contains("title"));
        git(&[
            "-c",
            "user.email=t@t",
            "-c",
            "user.name=t",
            "commit",
            "-q",
            "--allow-empty",
            "-m",
            "i",
        ]);
        let err = create_pull_request(root, "t", "", None).unwrap_err();
        assert!(err.contains("No GitHub or GitLab remote"), "{err}");
    }
}
