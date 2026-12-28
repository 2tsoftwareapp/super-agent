//! Commands for Parallel Implement: plan, start, watch, cancel and publish a job.

use super::*;

use crate::parallel::{self, lock, JobState, JobStatus, TaskState, Worker};
use crate::runs::{PendingApprovalView, Tokens};
use speckit_core::tasks::{parse_tasks, Task};
use std::collections::BTreeMap;
use tokio_util::sync::CancellationToken;

const TEST_TIMEOUT_SECS: u64 = 900;
const APPROVAL_TIMEOUT_SECS: u64 = 3600;
/// Model turns assumed per task for the cost estimate.
const ESTIMATED_TURNS: u64 = 8;
const ESTIMATED_OUTPUT_TOKENS: u64 = 4000;
const CONTEXT_FILES: [&str; 4] = [
    ".specify/memory/constitution.md",
    "spec.md",
    "plan.md",
    "tasks.md",
];

#[derive(Debug, Serialize)]
pub struct ParallelPlan {
    pub tasks: Vec<Task>,
    /// Rough guess of the tokens the unfinished tasks will use.
    pub estimated_tokens: u64,
    /// Guessed from the project's manifests; may be empty.
    pub test_command: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ParallelStartInput {
    pub project_root: String,
    pub feature_slug: String,
    pub max_agents: Option<usize>,
    pub max_fixes: Option<u32>,
    pub test_command: String,
    pub provider_id: String,
    pub model: String,
    #[serde(default)]
    pub agent_id: Option<String>,
    #[serde(default)]
    pub approval_mode: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct ParallelStatus {
    #[serde(flatten)]
    pub job: JobStatus,
    /// Waiting on the user, from the job itself and its agents.
    pub approvals: Vec<PendingApprovalView>,
    /// Task id to the tokens its agents used, per model.
    pub usage: BTreeMap<String, BTreeMap<String, Tokens>>,
}

struct Feature {
    tasks_rel: String,
    tasks: Vec<Task>,
    context: String,
}

fn load_feature(project_root: &Path, feature_slug: &str) -> Result<Feature, String> {
    let state = PipelineState::scan(project_root);
    let dir = state
        .features
        .iter()
        .find(|f| f.slug == feature_slug)
        .map(|f| f.dir.clone())
        .ok_or_else(|| format!("unknown feature `{feature_slug}`"))?;
    let text = std::fs::read_to_string(dir.join("tasks.md"))
        .map_err(|_| "tasks.md missing — run /speckit.tasks first".to_string())?;
    let tasks = parse_tasks(&text)?;
    if tasks.is_empty() {
        return Err("tasks.md has no task items".into());
    }
    let mut context = String::new();
    for rel in CONTEXT_FILES {
        let base = if rel.starts_with(".specify") {
            project_root
        } else {
            &dir
        };
        if let Some(artifact) = read_context(base, rel) {
            context.push_str(&format!(
                "\n\n--- Current artifact `{}` ---\n{}",
                artifact.rel_path, artifact.content
            ));
        }
    }
    let tasks_rel = dir
        .join("tasks.md")
        .strip_prefix(project_root)
        .map(|p| p.to_string_lossy().into_owned())
        .map_err(|_| "the feature folder is outside the project".to_string())?;
    Ok(Feature {
        tasks_rel,
        tasks,
        context,
    })
}

fn detect_test_command(root: &Path) -> String {
    let package_test = std::fs::read_to_string(root.join("package.json"))
        .ok()
        .and_then(|s| serde_json::from_str::<serde_json::Value>(&s).ok())
        .is_some_and(|v| v["scripts"]["test"].is_string());
    let command = if root.join("Cargo.toml").exists() {
        "cargo test"
    } else if package_test {
        "npm test"
    } else if root.join("go.mod").exists() {
        "go test ./..."
    } else if root.join("pyproject.toml").exists() || root.join("pytest.ini").exists() {
        "pytest"
    } else {
        ""
    };
    command.to_string()
}

pub fn parallel_plan(project_root: String, feature_slug: String) -> Result<ParallelPlan, String> {
    let root = Path::new(&project_root);
    let feature = load_feature(root, &feature_slug)?;
    let pending = feature.tasks.iter().filter(|t| !t.done).count() as u64;
    let per_task = (feature.context.len() as u64 / 4) * ESTIMATED_TURNS + ESTIMATED_OUTPUT_TOKENS;
    Ok(ParallelPlan {
        estimated_tokens: pending * per_task,
        tasks: feature.tasks,
        test_command: detect_test_command(root),
    })
}

/// Drives agents and tests for one job through the daemon's normal run pipeline.
struct DaemonWorker {
    state: Arc<DaemonState>,
    input: ParallelStartInput,
    context: String,
    job_id: String,
    cancel: CancellationToken,
    policy: crate::policy::Policy,
}

impl DaemonWorker {
    async fn agent(&self, dir: &Path, run_id: &str, prompt: String) -> Result<(), String> {
        let input = RunStepInput {
            step: "chat".into(),
            project_root: self.input.project_root.clone(),
            run_id: Some(run_id.to_string()),
            feature_slug: None,
            chat_id: Some(format!("parallel-{run_id}")),
            user_input: prompt,
            provider_id: self.input.provider_id.clone(),
            model: self.input.model.clone(),
            agent_id: self.input.agent_id.clone(),
            approval_mode: self.input.approval_mode.clone(),
            confirmed: None,
            author: None,
            workdir: Some(dir.to_path_buf()),
        };
        let (run_id, input, token) = prepare_run(&self.state, input)?;
        let run = drive_run(Arc::clone(&self.state), run_id.clone(), input, token);
        tokio::pin!(run);
        tokio::select! {
            result = &mut run => result,
            _ = self.cancel.cancelled() => {
                let _ = self.state.runs.cancel_run(Some(&run_id));
                run.await
            }
        }
    }
}

#[async_trait::async_trait]
impl Worker for DaemonWorker {
    async fn implement(
        &self,
        task: &Task,
        dir: &Path,
        run_id: &str,
        feedback: Option<&str>,
    ) -> Result<(), String> {
        let mut prompt = format!(
            "Implement exactly one task of this feature: {id} — {title}\n\n\
             You are in a git worktree of your own; other agents work on other tasks at the same \
             time. Change only what this task needs. Do not edit tasks.md and do not commit, \
             merge or switch branches.",
            id = task.id,
            title = task.title,
        );
        if let Some(feedback) = feedback {
            prompt.push_str(&format!(
                "\n\nThe previous attempt failed. Fix it. Output:\n{}",
                parallel::tail(feedback, 8000)
            ));
        }
        prompt.push_str(&self.context);
        self.agent(dir, run_id, prompt).await
    }

    async fn test(&self, dir: &Path) -> Result<(), String> {
        let sandbox = if self.policy.sandbox.enabled {
            let network = self.policy.sandbox.network == crate::policy::SandboxNetwork::On;
            // The policy asks for a sandbox: without one the tests do not run at all.
            Some(executor::Sandbox::new(
                dir,
                network,
                &self.policy.protected_paths,
            )?)
        } else {
            None
        };
        let input = serde_json::json!({
            "command": self.input.test_command,
            "timeout_secs": TEST_TIMEOUT_SECS,
        });
        let denylist = executor::default_denylist();
        let run = executor::execute_tool_in(dir, "run_shell", &input, &denylist, sandbox.as_ref());
        let output = tokio::select! {
            output = run => output.map_err(|e| e.to_string())?,
            _ = self.cancel.cancelled() => return Err("cancelled".into()),
        };
        if output.starts_with("exit 0:") {
            Ok(())
        } else {
            Err(output)
        }
    }

    async fn resolve(&self, task: &Task, dir: &Path, files: &[String]) -> Result<(), String> {
        let prompt = format!(
            "You are the integrator. Merging task {id} — {title} left conflicts in: {files}.\n\
             Resolve them so that the intent of both sides is kept, and remove every conflict \
             marker. Do not commit or abort the merge.{context}",
            id = task.id,
            title = task.title,
            files = files.join(", "),
            context = self.context,
        );
        let run_id = format!("{}-{}-integrate", self.job_id, task.id);
        self.agent(dir, &run_id, prompt).await
    }

    async fn approve_resolution(&self, task: &Task, diff: &str) -> bool {
        let approval_id = uuid_simple();
        let info = ApprovalRequestInfo {
            approval_id: approval_id.clone(),
            run_id: self.job_id.clone(),
            tool: "merge".into(),
            detail: format!("Accept the conflict resolution for {}", task.id),
            preview: Some(executor::truncate_utf8(diff, 20_000).to_string()),
            options: Vec::new(),
            chooser: false,
        };
        let Ok(answer) = self.state.runs.request_approval(&self.job_id, info) else {
            return false;
        };
        let answer = tokio::select! {
            answer = tokio::time::timeout(
                std::time::Duration::from_secs(APPROVAL_TIMEOUT_SECS),
                answer,
            ) => matches!(answer, Ok(Ok(a)) if a.approved),
            _ = self.cancel.cancelled() => false,
        };
        self.state
            .runs
            .clear_pending_approval(&self.job_id, &approval_id);
        answer
    }
}

pub fn parallel_start(
    state: Arc<DaemonState>,
    input: ParallelStartInput,
) -> Result<ParallelStatus, String> {
    let root = PathBuf::from(&input.project_root);
    let slug = input.feature_slug.clone();
    let command = input.test_command.trim().to_string();
    if command.is_empty() {
        return Err("a test command is required to verify each task".into());
    }
    let policy = crate::policy::Policy::load(&root)?;
    if let Some(reason) = policy.violation("run_shell", &format!("run `{command}`")) {
        return Err(reason);
    }
    let agent = input
        .agent_id
        .clone()
        .filter(|a| !a.trim().is_empty())
        .unwrap_or_else(|| "builtin".into());
    if !policy.agent_allowed(&agent) {
        return Err(format!(
            "blocked by project policy: agent `{agent}` is not allowed in this project"
        ));
    }
    if state
        .parallel
        .get(&input.project_root, &slug)
        .is_some_and(|b| lock(&b).state == JobState::Running)
    {
        return Err("a parallel run of this feature is already in progress".into());
    }
    let feature = load_feature(&root, &slug)?;
    if feature.tasks.iter().all(|t| t.done) {
        return Err("every task is already checked off".into());
    }
    let base_branch = team_sync::git_in(&root, &["rev-parse", "--abbrev-ref", "HEAD"])?;
    let integration = parallel::prepare(&root, &slug)?;

    let job_id = uuid::Uuid::new_v4().simple().to_string();
    let cancel = state.runs.register_run(RunMeta {
        run_id: job_id.clone(),
        project_root: input.project_root.clone(),
        feature_slug: Some(slug.clone()),
        chat_id: Some(format!("parallel-{job_id}")),
        step: "parallel".into(),
        user_input: format!("Parallel implement: {slug} (tests: `{command}`)"),
        author: Some(RunAuthor {
            name: agent,
            detail: input.model.clone(),
        }),
        status: RunStatus::Running,
        started_at_ms: now_ms(),
        finished_at_ms: None,
    });
    let max_agents = input.max_agents.unwrap_or(3).clamp(2, 4);
    let max_fixes = input.max_fixes.unwrap_or(2).min(5);
    let board = parallel::new_board(
        job_id.clone(),
        &input.project_root,
        &slug,
        base_branch,
        max_agents,
        feature.tasks,
    );
    state.parallel.insert(Arc::clone(&board));

    let worker = Arc::new(DaemonWorker {
        state: Arc::clone(&state),
        context: feature.context,
        job_id: job_id.clone(),
        cancel: cancel.clone(),
        policy,
        input,
    });
    let tasks_rel = feature.tasks_rel;
    let job = lock(&board).clone();
    tokio::spawn(async move {
        parallel::run_job(
            root,
            integration,
            tasks_rel,
            Arc::clone(&board),
            worker,
            max_fixes,
            cancel,
        )
        .await;
        let outcome = match lock(&board).state {
            JobState::Done => RunStatus::Done,
            JobState::Cancelled => RunStatus::Cancelled,
            _ => RunStatus::Error,
        };
        state.runs.finish_run(&job_id, outcome);
    });
    Ok(ParallelStatus {
        job,
        approvals: Vec::new(),
        usage: BTreeMap::new(),
    })
}

pub fn parallel_status(
    state: &DaemonState,
    project_root: String,
    feature_slug: String,
) -> Option<ParallelStatus> {
    let job = lock(&state.parallel.get(&project_root, &feature_slug)?).clone();
    // Every run of the job, the integrator's included, is named after it.
    let approvals = state
        .runs
        .all_pending_approvals()
        .into_iter()
        .filter(|a| a.approval.run_id.starts_with(&job.job_id))
        .collect();
    // Attempts and the integrator are separate runs named `<job>-<task>-…`.
    let usage = job
        .tasks
        .iter()
        .map(|t| {
            let prefix = format!("{}-{}-", job.job_id, t.task.id);
            (t.task.id.clone(), state.runs.usage_by_prefix(&prefix))
        })
        .filter(|(_, usage)| !usage.is_empty())
        .collect();
    Some(ParallelStatus {
        job,
        approvals,
        usage,
    })
}

pub fn parallel_cancel(
    state: &DaemonState,
    project_root: String,
    feature_slug: String,
) -> Result<(), String> {
    let board = state
        .parallel
        .get(&project_root, &feature_slug)
        .ok_or("no parallel run for this feature")?;
    let job_id = lock(&board).job_id.clone();
    state.runs.cancel_run(Some(&job_id))
}

/// Drop the worktrees and branches a finished job left behind.
pub fn parallel_discard(
    state: &DaemonState,
    project_root: String,
    feature_slug: String,
) -> Result<(), String> {
    let running = state
        .parallel
        .get(&project_root, &feature_slug)
        .is_some_and(|b| lock(&b).state == JobState::Running);
    if running {
        return Err("cancel the running job first".into());
    }
    parallel::discard(Path::new(&project_root), &feature_slug)?;
    state.parallel.remove(&project_root, &feature_slug);
    Ok(())
}

fn pr_body(job: &JobStatus) -> String {
    let mut body = format!(
        "Implemented by Super Agent's parallel run of `{}`.\n\n| Task | Requirements | Result |\n|---|---|---|\n",
        job.feature_slug
    );
    for t in &job.tasks {
        let mut refs = t.task.requirements.clone();
        refs.extend(t.task.story.clone());
        body.push_str(&format!(
            "| {} {} | {} | {} |\n",
            t.task.id,
            t.task.title.replace('|', "\\|"),
            refs.join(", "),
            if t.state == TaskState::Merged {
                "merged"
            } else {
                "not merged"
            },
        ));
    }
    body
}

/// Push the integration branch and open a pull request. Returns its URL.
pub fn parallel_create_pr(
    state: &DaemonState,
    project_root: String,
    feature_slug: String,
) -> Result<String, String> {
    let board = state
        .parallel
        .get(&project_root, &feature_slug)
        .ok_or("no parallel run for this feature")?;
    let job = lock(&board).clone();
    if job.state == JobState::Running {
        return Err("the run is still in progress".into());
    }
    let root = Path::new(&project_root);
    // A fresh checkout holds nothing but what was merged.
    let dir = root
        .join(".super-agent")
        .join("worktrees")
        .join(format!("parallel-pr-{}", job.job_id));
    let path = dir.to_string_lossy().into_owned();
    team_sync::git_in(root, &["worktree", "add", &path, &job.branch])?;
    let base = (job.base_branch != "HEAD").then_some(job.base_branch.as_str());
    let url = team_sync::create_pull_request(
        &dir,
        &format!("Implement {feature_slug}"),
        &pr_body(&job),
        base,
    );
    let _ = team_sync::remove_worktree(root, &dir);
    let url = url?;
    state.runs.audit().record(
        "pull_request_opened",
        "user",
        &project_root,
        &job.job_id,
        serde_json::json!({ "branch": job.branch, "url": url }),
    );
    lock(&board).pr_url = Some(url.clone());
    Ok(url)
}
