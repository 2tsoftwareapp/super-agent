//! Parallel Implement: run the tasks of a `tasks.md` graph with several agents at once.
//!
//! Every task gets its own git worktree and `aix/<feature>/<task>` branch, cut from the
//! integration branch `aix/<feature>/integration`. A task that passes the tests is merged back,
//! one merge at a time. The project's own checkout and branch are never written to.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use serde::Serialize;
use speckit_core::tasks::{mark_done, Task};
use team_sync::git_in;
use tokio::task::JoinSet;
use tokio_util::sync::CancellationToken;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum TaskState {
    Queued,
    Running,
    Testing,
    Merging,
    NeedsReview,
    Merged,
    Cancelled,
}

#[derive(Debug, Clone, Serialize)]
pub struct TaskStatus {
    #[serde(flatten)]
    pub task: Task,
    pub state: TaskState,
    pub attempts: u32,
    /// Agent run of the latest attempt.
    pub run_id: Option<String>,
    pub note: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum JobState {
    Running,
    /// Every task is merged and the tests pass on the integration branch.
    Done,
    /// Something needs a person: see the tasks and `message`.
    Incomplete,
    Cancelled,
}

#[derive(Debug, Clone, Serialize)]
pub struct JobStatus {
    /// Also the id of the run that holds the job's own approvals and cancellation.
    pub job_id: String,
    pub project_root: String,
    pub feature_slug: String,
    pub branch: String,
    /// Branch that was checked out when the job started.
    pub base_branch: String,
    pub max_agents: usize,
    pub state: JobState,
    pub tasks: Vec<TaskStatus>,
    pub message: Option<String>,
    pub pr_url: Option<String>,
}

pub type Board = Arc<Mutex<JobStatus>>;

/// Jobs of this daemon, keyed by project root and feature.
#[derive(Default)]
pub struct Jobs(Mutex<HashMap<(String, String), Board>>);

impl Jobs {
    fn map(&self) -> std::sync::MutexGuard<'_, HashMap<(String, String), Board>> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn get(&self, project_root: &str, feature_slug: &str) -> Option<Board> {
        self.map()
            .get(&(project_root.to_string(), feature_slug.to_string()))
            .cloned()
    }

    pub fn insert(&self, board: Board) {
        let key = {
            let b = lock(&board);
            (b.project_root.clone(), b.feature_slug.clone())
        };
        self.map().insert(key, board);
    }

    pub fn remove(&self, project_root: &str, feature_slug: &str) {
        self.map()
            .remove(&(project_root.to_string(), feature_slug.to_string()));
    }
}

pub fn lock(board: &Board) -> std::sync::MutexGuard<'_, JobStatus> {
    board.lock().unwrap_or_else(|e| e.into_inner())
}

/// What the scheduler needs from the outside world.
#[async_trait::async_trait]
pub trait Worker: Send + Sync + 'static {
    /// Let an agent implement `task` in `dir`. `feedback` is why the previous attempt failed.
    async fn implement(
        &self,
        task: &Task,
        dir: &Path,
        run_id: &str,
        feedback: Option<&str>,
    ) -> Result<(), String>;
    /// Run the tests in `dir`; the error is their output.
    async fn test(&self, dir: &Path) -> Result<(), String>;
    /// Let the integrator agent resolve the conflicted `files` of a merge in progress in `dir`.
    async fn resolve(&self, task: &Task, dir: &Path, files: &[String]) -> Result<(), String>;
    /// Show the resolution (a combined three-way diff) to the user.
    async fn approve_resolution(&self, task: &Task, diff: &str) -> bool;
}

pub fn integration_branch(feature_slug: &str) -> String {
    format!("aix/{feature_slug}/integration")
}

/// Already in the form `create_worktree` would sanitize it to.
fn worktree_slug(feature_slug: &str, name: &str) -> String {
    format!("parallel-{feature_slug}-{name}")
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '-'
            }
        })
        .collect()
}

fn worktree_dir(root: &Path, feature_slug: &str, name: &str) -> PathBuf {
    root.join(".super-agent")
        .join("worktrees")
        .join(worktree_slug(feature_slug, name))
}

fn feature_branches(root: &Path, feature_slug: &str) -> Result<Vec<String>, String> {
    let out = git_in(
        root,
        &[
            "for-each-ref",
            "--format=%(refname:short)",
            &format!("refs/heads/aix/{feature_slug}/"),
        ],
    )?;
    Ok(out.lines().map(str::to_string).collect())
}

/// Create the integration branch and its worktree. Refuses to reuse leftovers of an earlier job.
pub fn prepare(root: &Path, feature_slug: &str) -> Result<PathBuf, String> {
    git_in(root, &["rev-parse", "--verify", "HEAD"])
        .map_err(|_| "parallel implement needs a git repository with a commit".to_string())?;
    let left = feature_branches(root, feature_slug)?;
    if !left.is_empty() {
        return Err(format!(
            "branches of an earlier run still exist ({}); discard them first",
            left.join(", ")
        ));
    }
    team_sync::create_worktree(
        root,
        &worktree_slug(feature_slug, "integration"),
        &integration_branch(feature_slug),
        None,
    )
}

/// Remove every worktree and branch of the feature's parallel jobs.
pub fn discard(root: &Path, feature_slug: &str) -> Result<(), String> {
    for branch in feature_branches(root, feature_slug)? {
        let name = branch.rsplit('/').next().unwrap_or_default();
        remove_dir(root, &worktree_dir(root, feature_slug, name));
        git_in(root, &["branch", "-D", &branch])?;
    }
    Ok(())
}

fn remove_dir(root: &Path, dir: &Path) {
    if dir.exists() {
        if let Err(e) = team_sync::remove_worktree(root, dir) {
            tracing::warn!("could not remove worktree {}: {e}", dir.display());
        }
    }
}

struct Ctx {
    root: PathBuf,
    feature_slug: String,
    integration: PathBuf,
    board: Board,
    worker: Arc<dyn Worker>,
    cancel: CancellationToken,
    max_fixes: u32,
    /// `git worktree add` is not safe to run concurrently.
    create: tokio::sync::Mutex<()>,
    merge: tokio::sync::Mutex<()>,
}

impl Ctx {
    fn update(&self, id: &str, change: impl FnOnce(&mut TaskStatus)) {
        if let Some(t) = lock(&self.board).tasks.iter_mut().find(|t| t.task.id == id) {
            change(t);
        }
    }

    fn set(&self, id: &str, state: TaskState) {
        self.update(id, |t| t.state = state);
    }

    fn check_cancelled(&self) -> Result<(), String> {
        if self.cancel.is_cancelled() {
            return Err("cancelled".into());
        }
        Ok(())
    }

    async fn run_task(&self, task: Task) -> Result<(), String> {
        let name = task.id.as_str();
        let branch = format!("aix/{}/{name}", self.feature_slug);
        let base = integration_branch(&self.feature_slug);
        let dir = {
            let _guard = self.create.lock().await;
            team_sync::create_worktree(
                &self.root,
                &worktree_slug(&self.feature_slug, name),
                &branch,
                Some(&base),
            )?
        };
        let job_id = lock(&self.board).job_id.clone();
        let message = format!("{}: {}", task.id, task.title);
        let mut feedback: Option<String> = None;
        let mut passed = false;
        for attempt in 1..=self.max_fixes + 1 {
            self.check_cancelled()?;
            let run_id = format!("{job_id}-{name}-{attempt}");
            self.update(name, |t| {
                t.state = TaskState::Running;
                t.attempts = attempt;
                t.run_id = Some(run_id.clone());
            });
            let result = self
                .worker
                .implement(&task, &dir, &run_id, feedback.as_deref())
                .await;
            if let Err(e) = result {
                feedback = Some(e);
                continue;
            }
            // Commit before testing so that test by-products stay out of the branch.
            team_sync::commit_all(&dir, &message)?;
            self.set(name, TaskState::Testing);
            match self.worker.test(&dir).await {
                Ok(()) => {
                    passed = true;
                    break;
                }
                Err(e) => feedback = Some(e),
            }
        }
        if !passed {
            return Err(feedback.unwrap_or_else(|| "tests failed".into()));
        }
        if git_in(&dir, &["rev-list", "--count", &format!("{base}..HEAD")])? == "0" {
            return Err("the agent changed nothing".into());
        }

        {
            let _guard = self.merge.lock().await;
            self.check_cancelled()?;
            self.set(name, TaskState::Merging);
            self.merge_branch(&task, &branch).await?;
        }
        remove_dir(&self.root, &dir);
        git_in(&self.root, &["branch", "-D", &branch])?;
        Ok(())
    }

    async fn merge_branch(&self, task: &Task, branch: &str) -> Result<(), String> {
        let dir = self.integration.as_path();
        let message = format!("Merge {}: {}", task.id, task.title);
        let Err(error) = git_in(dir, &["merge", "--no-ff", "-m", &message, branch]) else {
            return Ok(());
        };
        let resolved = self.resolve_conflict(task, dir).await;
        if resolved.is_err() {
            let _ = git_in(dir, &["merge", "--abort"]);
        }
        resolved.map_err(|e| format!("merge conflict not resolved: {e} ({error})"))
    }

    async fn resolve_conflict(&self, task: &Task, dir: &Path) -> Result<(), String> {
        let files: Vec<String> = git_in(dir, &["diff", "--name-only", "--diff-filter=U"])?
            .lines()
            .map(str::to_string)
            .collect();
        if files.is_empty() {
            return Err("git could not merge the branch".into());
        }
        self.worker.resolve(task, dir, &files).await?;
        for file in &files {
            let text = std::fs::read_to_string(dir.join(file)).unwrap_or_default();
            if text
                .lines()
                .any(|l| l.starts_with("<<<<<<< ") || l.starts_with(">>>>>>> "))
            {
                return Err(format!("conflict markers are left in {file}"));
            }
        }
        // While the paths are still unmerged, `git diff` is the combined three-way diff.
        let mut args = vec!["diff", "--"];
        args.extend(files.iter().map(String::as_str));
        let diff = git_in(dir, &args)?;
        self.worker.test(dir).await?;
        if !self.worker.approve_resolution(task, &diff).await {
            return Err("the resolution was rejected".into());
        }
        let mut args = vec!["add", "-A", "--"];
        args.extend(files.iter().map(String::as_str));
        git_in(dir, &args)?;
        git_in(dir, &["add", "-u"])?;
        git_in(dir, &["commit", "--no-edit"])?;
        Ok(())
    }
}

/// Tick the merged tasks in the integration branch's own `tasks.md`, when it has one.
fn record_progress(ctx: &Ctx, tasks_rel: &str) -> Result<(), String> {
    if git_in(&ctx.integration, &["ls-files", "--", tasks_rel])?.is_empty() {
        return Ok(());
    }
    let merged: Vec<String> = lock(&ctx.board)
        .tasks
        .iter()
        .filter(|t| t.state == TaskState::Merged)
        .map(|t| t.task.id.clone())
        .collect();
    let path = ctx.integration.join(tasks_rel);
    let text = std::fs::read_to_string(&path).map_err(|e| e.to_string())?;
    let marked = mark_done(&text, &merged);
    if marked != text {
        std::fs::write(&path, marked).map_err(|e| e.to_string())?;
        git_in(
            &ctx.integration,
            &[
                "commit",
                "-q",
                "-m",
                "Mark completed tasks",
                "--",
                tasks_rel,
            ],
        )?;
    }
    Ok(())
}

/// Run the job on `board` until no task can make progress, then clean up.
pub async fn run_job(
    root: PathBuf,
    integration: PathBuf,
    tasks_rel: String,
    board: Board,
    worker: Arc<dyn Worker>,
    max_fixes: u32,
    cancel: CancellationToken,
) {
    let (feature_slug, max_agents) = {
        let b = lock(&board);
        (b.feature_slug.clone(), b.max_agents.max(1))
    };
    let ctx = Arc::new(Ctx {
        root,
        feature_slug,
        integration,
        board,
        worker,
        cancel,
        max_fixes,
        create: Default::default(),
        merge: Default::default(),
    });

    let mut running: JoinSet<()> = JoinSet::new();
    loop {
        while running.len() < max_agents && !ctx.cancel.is_cancelled() {
            let Some(task) = claim_next(&ctx.board) else {
                break;
            };
            let ctx = Arc::clone(&ctx);
            running.spawn(async move {
                let id = task.id.clone();
                match ctx.run_task(task).await {
                    Ok(()) => ctx.set(&id, TaskState::Merged),
                    Err(e) => {
                        let cancelled = ctx.cancel.is_cancelled();
                        ctx.update(&id, |t| {
                            t.state = if cancelled {
                                TaskState::Cancelled
                            } else {
                                TaskState::NeedsReview
                            };
                            t.note = Some(tail(&e, 2000));
                        });
                    }
                }
            });
        }
        if running.join_next().await.is_none() {
            break;
        }
    }
    finish(&ctx, &tasks_rel).await;
}

/// The first queued task whose dependencies are all merged, now marked as running.
fn claim_next(board: &Board) -> Option<Task> {
    let mut b = lock(board);
    let merged: Vec<String> = b
        .tasks
        .iter()
        .filter(|t| t.state == TaskState::Merged)
        .map(|t| t.task.id.clone())
        .collect();
    let next = b.tasks.iter_mut().find(|t| {
        t.state == TaskState::Queued && t.task.depends_on.iter().all(|d| merged.contains(d))
    })?;
    next.state = TaskState::Running;
    Some(next.task.clone())
}

async fn finish(ctx: &Ctx, tasks_rel: &str) {
    let merged_any = lock(&ctx.board)
        .tasks
        .iter()
        .any(|t| t.state == TaskState::Merged && !t.task.done);
    let (state, message) = if ctx.cancel.is_cancelled() {
        let ids: Vec<String> = lock(&ctx.board)
            .tasks
            .iter()
            .map(|t| t.task.id.clone())
            .collect();
        for id in ids {
            let branch = format!("aix/{}/{id}", ctx.feature_slug);
            remove_dir(&ctx.root, &worktree_dir(&ctx.root, &ctx.feature_slug, &id));
            let _ = git_in(&ctx.root, &["branch", "-D", &branch]);
        }
        (JobState::Cancelled, None)
    } else {
        let recorded = record_progress(ctx, tasks_rel);
        let tested = ctx.worker.test(&ctx.integration).await;
        let all_merged = lock(&ctx.board)
            .tasks
            .iter()
            .all(|t| t.state == TaskState::Merged);
        match (recorded, tested) {
            (_, Err(e)) => (
                JobState::Incomplete,
                Some(format!(
                    "tests fail on the integration branch:\n{}",
                    tail(&e, 2000)
                )),
            ),
            (Err(e), _) => (JobState::Incomplete, Some(e)),
            _ if all_merged => (JobState::Done, None),
            _ => (
                JobState::Incomplete,
                Some("some tasks need review; tasks that depend on them did not run".into()),
            ),
        }
    };
    remove_dir(&ctx.root, &ctx.integration);
    if !merged_any {
        let _ = git_in(
            &ctx.root,
            &["branch", "-D", &integration_branch(&ctx.feature_slug)],
        );
    }
    let mut b = lock(&ctx.board);
    if state == JobState::Cancelled {
        for t in b.tasks.iter_mut().filter(|t| t.state == TaskState::Queued) {
            t.state = TaskState::Cancelled;
        }
    }
    b.state = state;
    b.message = message;
}

/// The last `max` bytes of `s`: test failures are reported at the end of the output.
pub(crate) fn tail(s: &str, max: usize) -> String {
    let mut start = s.len().saturating_sub(max);
    while !s.is_char_boundary(start) {
        start += 1;
    }
    s[start..].to_string()
}

pub fn new_board(
    job_id: String,
    project_root: &str,
    feature_slug: &str,
    base_branch: String,
    max_agents: usize,
    tasks: Vec<Task>,
) -> Board {
    Arc::new(Mutex::new(JobStatus {
        job_id,
        project_root: project_root.to_string(),
        feature_slug: feature_slug.to_string(),
        branch: integration_branch(feature_slug),
        base_branch,
        max_agents,
        state: JobState::Running,
        tasks: tasks
            .into_iter()
            .map(|task| TaskStatus {
                state: if task.done {
                    TaskState::Merged
                } else {
                    TaskState::Queued
                },
                task,
                attempts: 0,
                run_id: None,
                note: None,
            })
            .collect(),
        message: None,
        pr_url: None,
    }))
}

#[cfg(test)]
mod tests;
