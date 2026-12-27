use std::time::{Duration, Instant};

use speckit_core::tasks::parse_tasks;

use super::*;

const SLUG: &str = "001-demo";
const TASKS_REL: &str = "specs/001-demo/tasks.md";

/// 12 tasks, 6 of them `[P]`.
const TASKS: &str = "\
## Phase 1: Setup
- [ ] T001 setup
## Phase 2: User Story 1
- [ ] T002 [P] a
- [ ] T003 [P] b
- [ ] T004 c
## Phase 3: User Story 2
- [ ] T005 [P] d
- [ ] T006 [P] e
- [ ] T007 f
## Phase 4: User Story 3
- [ ] T008 [P] g
- [ ] T009 [P] h
- [ ] T010 i
## Phase 5: User Story 4
- [ ] T011 j
## Phase 6: User Story 5
- [ ] T012 k
";

#[derive(Default)]
struct Fake {
    delay: Duration,
    /// Task whose tests never pass.
    broken: Option<&'static str>,
    /// Tasks that all write the same file, so that they conflict.
    clash: Vec<&'static str>,
    approve: bool,
    resolutions: Mutex<Vec<String>>,
    cancel_on: Option<(&'static str, CancellationToken)>,
}

#[async_trait::async_trait]
impl Worker for Fake {
    async fn implement(
        &self,
        task: &Task,
        dir: &Path,
        _run_id: &str,
        _feedback: Option<&str>,
    ) -> Result<(), String> {
        tokio::time::sleep(self.delay).await;
        let file = if self.clash.contains(&task.id.as_str()) {
            "shared.txt".to_string()
        } else {
            format!("{}.txt", task.id)
        };
        std::fs::write(dir.join(file), format!("{}\n", task.id)).unwrap();
        if let Some((id, token)) = &self.cancel_on {
            if *id == task.id {
                token.cancel();
            }
        }
        Ok(())
    }

    async fn test(&self, dir: &Path) -> Result<(), String> {
        match self.broken {
            Some(id) if dir.to_string_lossy().ends_with(id) => Err("assertion failed".into()),
            _ => Ok(()),
        }
    }

    async fn resolve(&self, task: &Task, dir: &Path, files: &[String]) -> Result<(), String> {
        for file in files {
            std::fs::write(dir.join(file), format!("merged with {}\n", task.id)).unwrap();
        }
        Ok(())
    }

    async fn approve_resolution(&self, _task: &Task, diff: &str) -> bool {
        self.resolutions.lock().unwrap().push(diff.to_string());
        self.approve
    }
}

fn repo() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    git_in(root, &["init", "-q", "-b", "main"]).unwrap();
    git_in(root, &["config", "user.email", "t@example.com"]).unwrap();
    git_in(root, &["config", "user.name", "t"]).unwrap();
    git_in(root, &["config", "commit.gpgsign", "false"]).unwrap();
    std::fs::create_dir_all(root.join("specs/001-demo")).unwrap();
    std::fs::write(root.join(TASKS_REL), TASKS).unwrap();
    team_sync::commit_all(root, "init").unwrap();
    dir
}

async fn run(root: &Path, fake: Arc<Fake>, agents: usize, cancel: CancellationToken) -> JobStatus {
    let board = new_board(
        "job".into(),
        &root.to_string_lossy(),
        SLUG,
        "main".into(),
        agents,
        parse_tasks(TASKS).unwrap(),
    );
    let integration = prepare(root, SLUG).unwrap();
    run_job(
        root.to_path_buf(),
        integration,
        TASKS_REL.into(),
        Arc::clone(&board),
        fake,
        1,
        cancel,
    )
    .await;
    let status = lock(&board).clone();
    status
}

fn assert_main_untouched(root: &Path, head: &str) {
    assert_eq!(git_in(root, &["rev-parse", "HEAD"]).unwrap(), head);
    assert_eq!(git_in(root, &["status", "--porcelain"]).unwrap(), "");
}

fn state_of(status: &JobStatus, id: &str) -> TaskState {
    status.tasks.iter().find(|t| t.task.id == id).unwrap().state
}

#[tokio::test(flavor = "multi_thread")]
async fn three_agents_halve_the_time_and_clean_up() {
    let mut times = Vec::new();
    for agents in [1, 3] {
        let dir = repo();
        let root = dir.path();
        let head = git_in(root, &["rev-parse", "HEAD"]).unwrap();
        let fake = Arc::new(Fake {
            delay: Duration::from_millis(1500),
            ..Default::default()
        });
        let started = Instant::now();
        let status = run(root, fake, agents, CancellationToken::new()).await;
        times.push(started.elapsed());

        assert_eq!(status.state, JobState::Done, "{:?}", status.message);
        assert_main_untouched(root, &head);
        assert_eq!(team_sync::list_worktrees(root).unwrap().len(), 1);
        assert_eq!(
            feature_branches(root, SLUG).unwrap(),
            [integration_branch(SLUG)]
        );
        let spec = format!("{}:{TASKS_REL}", integration_branch(SLUG));
        let merged = git_in(root, &["show", &spec]).unwrap();
        assert_eq!(merged.matches("- [X]").count(), 12);
    }
    assert!(times[1] * 2 <= times[0], "{times:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn failing_task_needs_review_and_blocks_its_dependents() {
    let dir = repo();
    let fake = Arc::new(Fake {
        broken: Some("T002"),
        ..Default::default()
    });
    let status = run(dir.path(), fake, 3, CancellationToken::new()).await;

    assert_eq!(status.state, JobState::Incomplete);
    assert_eq!(state_of(&status, "T002"), TaskState::NeedsReview);
    assert_eq!(state_of(&status, "T004"), TaskState::Queued);
    assert_eq!(state_of(&status, "T007"), TaskState::Merged);
    let failed = status.tasks.iter().find(|t| t.task.id == "T002").unwrap();
    assert_eq!(failed.attempts, 2);
    // Its worktree stays for the user to inspect, until discarded.
    assert_eq!(team_sync::list_worktrees(dir.path()).unwrap().len(), 2);
    discard(dir.path(), SLUG).unwrap();
    assert_eq!(team_sync::list_worktrees(dir.path()).unwrap().len(), 1);
    assert!(feature_branches(dir.path(), SLUG).unwrap().is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn conflicts_are_resolved_only_with_approval() {
    for approve in [true, false] {
        let dir = repo();
        let fake = Arc::new(Fake {
            clash: vec!["T002", "T003"],
            approve,
            ..Default::default()
        });
        let status = run(dir.path(), Arc::clone(&fake), 3, CancellationToken::new()).await;

        let diffs = fake.resolutions.lock().unwrap().clone();
        assert_eq!(diffs.len(), 1);
        assert!(diffs[0].contains("diff --cc shared.txt"), "{}", diffs[0]);
        let blocked = status
            .tasks
            .iter()
            .filter(|t| t.state == TaskState::NeedsReview)
            .count();
        assert_eq!(blocked, usize::from(!approve));
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn cancel_leaves_no_worktree_and_keeps_main_clean() {
    let dir = repo();
    let root = dir.path();
    let head = git_in(root, &["rev-parse", "HEAD"]).unwrap();
    let cancel = CancellationToken::new();
    let fake = Arc::new(Fake {
        cancel_on: Some(("T002", cancel.clone())),
        ..Default::default()
    });
    let status = run(root, fake, 3, cancel).await;

    assert_eq!(status.state, JobState::Cancelled);
    assert_main_untouched(root, &head);
    assert_eq!(team_sync::list_worktrees(root).unwrap().len(), 1);
    assert_eq!(
        feature_branches(root, SLUG).unwrap(),
        [integration_branch(SLUG)]
    );
}
