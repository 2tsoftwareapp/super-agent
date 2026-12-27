//! Scheduled automations: run a saved prompt on a schedule through the normal run pipeline.
//!
//! Definitions persist in `<home>/automations.json`. A background task wakes every
//! [`TICK_SECS`] seconds and starts due automations via [`commands::start_run_step`], so runs
//! appear in the UI like any other run (chat id `auto-<id>`). Unattended runs default to
//! approval mode `ask`: anything needing consent waits (and is rejected after 10 minutes).

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};

use crate::commands::{self, RunStepInput};
use crate::events::now_ms;
use crate::DaemonState;

const TICK_SECS: u64 = 15;
const MIN_INTERVAL_MINUTES: u32 = 5;
const DAY_MS: i64 = 86_400_000;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Schedule {
    /// Every N minutes (minimum 5).
    Interval { minutes: u32 },
    /// Every day at a wall-clock time. `utc_offset_minutes` is the local offset east of UTC.
    Daily {
        hour: u8,
        minute: u8,
        #[serde(default)]
        utc_offset_minutes: i32,
    },
    /// Whenever the project's HEAD commit changes (polled each tick).
    OnCommit,
}

impl Schedule {
    fn validate(&self) -> Result<(), String> {
        match self {
            Schedule::Interval { minutes } if *minutes < MIN_INTERVAL_MINUTES => Err(format!(
                "interval must be at least {MIN_INTERVAL_MINUTES} minutes"
            )),
            Schedule::Daily { hour, minute, .. } if *hour > 23 || *minute > 59 => {
                Err("daily time must be HH:MM within 00:00-23:59".into())
            }
            _ => Ok(()),
        }
    }

    fn is_event(&self) -> bool {
        matches!(self, Schedule::OnCommit)
    }

    /// First fire time strictly after `after_ms` (epoch milliseconds).
    pub fn next_after(&self, after_ms: u64) -> u64 {
        match self {
            Schedule::OnCommit => 0, // event-driven: never time-due
            Schedule::Interval { minutes } => {
                after_ms + u64::from((*minutes).max(MIN_INTERVAL_MINUTES)) * 60_000
            }
            Schedule::Daily {
                hour,
                minute,
                utc_offset_minutes,
            } => {
                let off = i64::from(*utc_offset_minutes) * 60_000;
                let local = after_ms as i64 + off;
                let day_start = local - local.rem_euclid(DAY_MS);
                let mut at = day_start + (i64::from(*hour) * 60 + i64::from(*minute)) * 60_000;
                if at <= local {
                    at += DAY_MS;
                }
                (at - off).max(0) as u64
            }
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Automation {
    pub id: String,
    pub name: String,
    pub project_root: String,
    pub prompt: String,
    #[serde(default = "default_agent")]
    pub agent_id: String,
    #[serde(default)]
    pub model: String,
    #[serde(default = "default_provider")]
    pub provider_id: String,
    /// "ask" | "auto-edit" | "full-auto"
    #[serde(default = "default_approval")]
    pub approval_mode: String,
    /// Run in a fresh `agent/auto-*` git worktree instead of the live checkout.
    #[serde(default)]
    pub isolate: bool,
    /// How many clean `auto-*` worktrees to keep for this automation (older ones are pruned).
    #[serde(default = "default_keep")]
    pub isolate_keep: u32,
    pub schedule: Schedule,
    #[serde(default = "default_true")]
    pub enabled: bool,
    /// Last seen HEAD for `on_commit` triggers.
    #[serde(default)]
    pub last_head: Option<String>,
    #[serde(default)]
    pub next_run_at_ms: u64,
    #[serde(default)]
    pub last_run_at_ms: Option<u64>,
    #[serde(default)]
    pub last_run_id: Option<String>,
    #[serde(default)]
    pub last_error: Option<String>,
}

fn default_agent() -> String {
    "builtin".into()
}
fn default_provider() -> String {
    "anthropic".into()
}
fn default_approval() -> String {
    "ask".into()
}
fn default_keep() -> u32 {
    5
}
fn default_true() -> bool {
    true
}

/// What the UI sends when creating or editing an automation.
#[derive(Debug, Clone, Deserialize)]
pub struct AutomationInput {
    #[serde(default)]
    pub id: Option<String>,
    pub name: String,
    pub project_root: String,
    pub prompt: String,
    #[serde(default = "default_agent")]
    pub agent_id: String,
    #[serde(default)]
    pub model: String,
    #[serde(default = "default_provider")]
    pub provider_id: String,
    #[serde(default = "default_approval")]
    pub approval_mode: String,
    #[serde(default)]
    pub isolate: bool,
    #[serde(default = "default_keep")]
    pub isolate_keep: u32,
    pub schedule: Schedule,
    #[serde(default = "default_true")]
    pub enabled: bool,
}

/// On-disk schema version of `automations.json`.
const SCHEMA_VERSION: u32 = 1;

pub struct AutomationStore {
    path: PathBuf,
    items: Mutex<Vec<Automation>>,
}

impl AutomationStore {
    pub fn open(path: PathBuf) -> Self {
        // v0 = bare array (pre-versioning); v1 = { schemaVersion, items }. Nothing to transform yet.
        let items = crate::persist::load_versioned::<Vec<Automation>, _>(
            &path,
            SCHEMA_VERSION,
            |_from, v| Ok(v),
        )
        .unwrap_or_default();
        Self {
            path,
            items: Mutex::new(items),
        }
    }

    pub fn list(&self) -> Vec<Automation> {
        self.items.lock().map(|g| g.clone()).unwrap_or_default()
    }

    pub fn get(&self, id: &str) -> Option<Automation> {
        self.list().into_iter().find(|a| a.id == id)
    }

    fn persist(path: &Path, items: &[Automation]) {
        if let Err(e) = crate::persist::save_versioned(path, SCHEMA_VERSION, &items) {
            tracing::error!("could not save automations: {e}");
        }
    }

    pub fn upsert(&self, input: AutomationInput, now: u64) -> Result<Automation, String> {
        if input.name.trim().is_empty() {
            return Err("name is required".into());
        }
        if input.prompt.trim().is_empty() {
            return Err("prompt is required".into());
        }
        if !Path::new(&input.project_root).is_dir() {
            return Err(format!("project folder not found: {}", input.project_root));
        }
        if !matches!(
            input.approval_mode.as_str(),
            "ask" | "auto-edit" | "full-auto"
        ) {
            return Err("approval_mode must be ask, auto-edit or full-auto".into());
        }
        input.schedule.validate()?;

        let mut items = self
            .items
            .lock()
            .map_err(|_| "automation store poisoned".to_string())?;
        let existing = input
            .id
            .as_deref()
            .and_then(|id| items.iter().position(|a| a.id == id));
        let (prev_run_at, prev_run_id, prev_err, id, prev_head) = match existing {
            Some(i) => (
                items[i].last_run_at_ms,
                items[i].last_run_id.clone(),
                items[i].last_error.clone(),
                items[i].id.clone(),
                items[i].last_head.clone(),
            ),
            None => (
                None,
                None,
                None,
                uuid::Uuid::new_v4().simple().to_string(),
                None,
            ),
        };
        let automation = Automation {
            id,
            name: input.name.trim().to_string(),
            project_root: input.project_root,
            prompt: input.prompt,
            agent_id: input.agent_id,
            model: input.model,
            provider_id: input.provider_id,
            approval_mode: input.approval_mode,
            isolate: input.isolate,
            isolate_keep: input.isolate_keep.max(1),
            last_head: prev_head,
            next_run_at_ms: input.schedule.next_after(now),
            schedule: input.schedule,
            enabled: input.enabled,
            last_run_at_ms: prev_run_at,
            last_run_id: prev_run_id,
            last_error: prev_err,
        };
        match existing {
            Some(i) => items[i] = automation.clone(),
            None => items.push(automation.clone()),
        }
        Self::persist(&self.path, &items);
        Ok(automation)
    }

    pub fn delete(&self, id: &str) -> bool {
        let Ok(mut items) = self.items.lock() else {
            return false;
        };
        let before = items.len();
        items.retain(|a| a.id != id);
        let changed = items.len() != before;
        if changed {
            Self::persist(&self.path, &items);
        }
        changed
    }

    fn due(&self, now: u64) -> Vec<Automation> {
        self.list()
            .into_iter()
            .filter(|a| a.enabled && !a.schedule.is_event() && a.next_run_at_ms <= now)
            .collect()
    }

    fn set_head(&self, id: &str, head: &str) {
        let Ok(mut items) = self.items.lock() else {
            return;
        };
        if let Some(a) = items.iter_mut().find(|a| a.id == id) {
            a.last_head = Some(head.to_string());
            Self::persist(&self.path, &items);
        }
    }

    fn record_fire(&self, id: &str, now: u64, result: &Result<String, String>, advance: bool) {
        let Ok(mut items) = self.items.lock() else {
            return;
        };
        if let Some(a) = items.iter_mut().find(|a| a.id == id) {
            a.last_run_at_ms = Some(now);
            match result {
                Ok(run_id) => {
                    a.last_run_id = Some(run_id.clone());
                    a.last_error = None;
                }
                Err(e) => a.last_error = Some(e.clone()),
            }
            if advance {
                a.next_run_at_ms = a.schedule.next_after(now);
            }
            Self::persist(&self.path, &items);
        }
    }
}

fn slugify(name: &str) -> String {
    let s: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .collect();
    s.split('-')
        .filter(|p| !p.is_empty())
        .collect::<Vec<_>>()
        .join("-")
        .chars()
        .take(32)
        .collect()
}

fn git_head(root: &str) -> Option<String> {
    let out = std::process::Command::new("git")
        .args(["rev-parse", "HEAD"])
        .current_dir(root)
        .output()
        .ok()?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).trim().to_string())
}

fn is_clean(path: &str) -> bool {
    std::process::Command::new("git")
        .args(["status", "--porcelain"])
        .current_dir(path)
        .output()
        .map(|o| o.status.success() && o.stdout.is_empty())
        .unwrap_or(false)
}

/// Remove the oldest clean `auto-<slug>-*` worktrees beyond `keep`. Branches are kept, and
/// worktrees with uncommitted changes are never touched.
fn prune_worktrees(project_root: &str, prefix: &str, keep: usize) {
    let Ok(list) = team_sync::list_worktrees(Path::new(project_root)) else {
        return;
    };
    let base = Path::new(project_root)
        .join(".super-agent")
        .join("worktrees");
    // git reports canonical paths (e.g. /private/var on macOS).
    let base = base.canonicalize().unwrap_or(base);
    let mut mine: Vec<_> = list
        .into_iter()
        .filter(|w| {
            let p = Path::new(&w.path);
            p.starts_with(&base)
                && p.file_name()
                    .map(|n| {
                        let n = n.to_string_lossy();
                        // `auto-<slug>-<unix seconds>`: the suffix must be all digits so that
                        // `auto-review-` never matches another automation's `auto-review-x-123`.
                        n.strip_prefix(prefix)
                            .map(|r| !r.is_empty() && r.bytes().all(|b| b.is_ascii_digit()))
                            .unwrap_or(false)
                    })
                    .unwrap_or(false)
        })
        .collect();
    // Slugs end in a unix timestamp, so name order is age order.
    mine.sort_by(|a, b| a.path.cmp(&b.path));
    let excess = mine.len().saturating_sub(keep);
    for w in mine.into_iter().take(excess) {
        if is_clean(&w.path) {
            let _ = team_sync::remove_worktree(Path::new(project_root), Path::new(&w.path));
        }
    }
}

/// Start one run for `automation`. Refuses to overlap with its own previous run.
pub fn fire(state: &Arc<DaemonState>, automation: &Automation) -> Result<String, String> {
    if let Some(prev) = automation.last_run_id.as_deref() {
        if state
            .runs
            .get_run(prev)
            .map(|s| s.meta.status.is_active())
            .unwrap_or(false)
        {
            return Err("previous run is still active".into());
        }
    }
    let project_root = if automation.isolate {
        let prefix = format!("auto-{}-", slugify(&automation.name));
        let slug = format!("{prefix}{}", now_ms() / 1000);
        // Prune before creating so that `keep` includes the one about to be made.
        prune_worktrees(
            &automation.project_root,
            &prefix,
            (automation.isolate_keep as usize).saturating_sub(1),
        );
        team_sync::create_worktree(
            Path::new(&automation.project_root),
            &slug,
            &format!("agent/{slug}"),
            None,
        )?
        .to_string_lossy()
        .to_string()
    } else {
        automation.project_root.clone()
    };
    state.runs.audit().record(
        "automation_fired",
        &format!("automation:{}", automation.name),
        &project_root,
        "",
        serde_json::json!({ "automation_id": automation.id, "schedule": automation.schedule, "isolated": automation.isolate }),
    );
    commands::start_run_step(
        Arc::clone(state),
        RunStepInput {
            step: "chat".into(),
            project_root,
            run_id: None,
            feature_slug: None,
            chat_id: Some(format!("auto-{}", automation.id)),
            user_input: automation.prompt.clone(),
            provider_id: automation.provider_id.clone(),
            model: automation.model.clone(),
            agent_id: Some(automation.agent_id.clone()),
            approval_mode: Some(automation.approval_mode.clone()),
            confirmed: None,
            author: None,
            workdir: None,
        },
    )
}

/// "Run now" from the UI: does not move the schedule.
pub fn run_now(state: &Arc<DaemonState>, id: &str) -> Result<String, String> {
    let automation = state.automations.get(id).ok_or("automation not found")?;
    let result = fire(state, &automation);
    state.automations.record_fire(id, now_ms(), &result, false);
    result
}

/// Spawn the background scheduler. Overdue automations (e.g. after the daemon was down) run once.
pub fn spawn_scheduler(state: Arc<DaemonState>) {
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(std::time::Duration::from_secs(TICK_SECS));
        loop {
            tick.tick().await;
            let now = now_ms();
            for automation in state
                .automations
                .list()
                .into_iter()
                .filter(|a| a.enabled && a.schedule.is_event())
            {
                let Some(head) = git_head(&automation.project_root) else {
                    continue;
                };
                let Some(seen) = automation.last_head.clone() else {
                    // First observation: remember it, don't fire for history.
                    state.automations.set_head(&automation.id, &head);
                    continue;
                };
                if seen == head {
                    continue;
                }
                let active = automation
                    .last_run_id
                    .as_deref()
                    .and_then(|r| state.runs.get_run(r))
                    .map(|s| s.meta.status.is_active())
                    .unwrap_or(false);
                // Commits made while our own run is active (e.g. by the agent) are not triggers.
                state.automations.set_head(&automation.id, &head);
                if active {
                    continue;
                }
                let result = fire(&state, &automation);
                if let Err(e) = &result {
                    tracing::warn!(automation = %automation.name, "commit-triggered run skipped: {e}");
                }
                state
                    .automations
                    .record_fire(&automation.id, now, &result, false);
            }
            for automation in state.automations.due(now) {
                let result = fire(&state, &automation);
                if let Err(e) = &result {
                    tracing::warn!(automation = %automation.name, "scheduled run skipped: {e}");
                }
                state
                    .automations
                    .record_fire(&automation.id, now, &result, true);
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    const MIN: u64 = 60_000;
    const HOUR: u64 = 60 * MIN;
    const DAY: u64 = 24 * HOUR;

    #[test]
    fn interval_advances_by_minutes_with_floor() {
        let s = Schedule::Interval { minutes: 30 };
        assert_eq!(s.next_after(1_000), 1_000 + 30 * MIN);
        assert_eq!(Schedule::Interval { minutes: 1 }.next_after(0), 5 * MIN);
    }

    #[test]
    fn daily_utc_fires_today_if_still_ahead_else_tomorrow() {
        let s = Schedule::Daily {
            hour: 9,
            minute: 30,
            utc_offset_minutes: 0,
        };
        let day0 = 100 * DAY;
        assert_eq!(s.next_after(day0 + 8 * HOUR), day0 + 9 * HOUR + 30 * MIN);
        assert_eq!(
            s.next_after(day0 + 9 * HOUR + 30 * MIN),
            day0 + DAY + 9 * HOUR + 30 * MIN
        );
        assert_eq!(
            s.next_after(day0 + 20 * HOUR),
            day0 + DAY + 9 * HOUR + 30 * MIN
        );
    }

    #[test]
    fn daily_respects_local_offset() {
        // 09:00 at UTC+7 is 02:00 UTC.
        let s = Schedule::Daily {
            hour: 9,
            minute: 0,
            utc_offset_minutes: 420,
        };
        let day0 = 100 * DAY;
        assert_eq!(s.next_after(day0), day0 + 2 * HOUR);
        assert_eq!(s.next_after(day0 + 3 * HOUR), day0 + DAY + 2 * HOUR);
        // Negative offset (UTC-5): 09:00 local is 14:00 UTC.
        let w = Schedule::Daily {
            hour: 9,
            minute: 0,
            utc_offset_minutes: -300,
        };
        assert_eq!(w.next_after(day0), day0 + 14 * HOUR);
    }

    #[test]
    fn validation_rejects_bad_schedules() {
        assert!(Schedule::Interval { minutes: 2 }.validate().is_err());
        assert!(Schedule::Daily {
            hour: 24,
            minute: 0,
            utc_offset_minutes: 0
        }
        .validate()
        .is_err());
        assert!(Schedule::Daily {
            hour: 23,
            minute: 59,
            utc_offset_minutes: 0
        }
        .validate()
        .is_ok());
    }

    fn input(root: &str) -> AutomationInput {
        AutomationInput {
            id: None,
            name: "Daily review".into(),
            project_root: root.into(),
            prompt: "Summarize yesterday's commits".into(),
            agent_id: "builtin".into(),
            model: String::new(),
            provider_id: "anthropic".into(),
            approval_mode: "ask".into(),
            isolate: false,
            isolate_keep: 5,
            schedule: Schedule::Interval { minutes: 10 },
            enabled: true,
        }
    }

    #[test]
    fn store_roundtrips_updates_and_deletes() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("automations.json");
        let store = AutomationStore::open(file.clone());
        let root = dir.path().to_str().unwrap();

        let created = store.upsert(input(root), 1_000).unwrap();
        assert_eq!(created.next_run_at_ms, 1_000 + 10 * MIN);

        let mut edit = input(root);
        edit.id = Some(created.id.clone());
        edit.name = "Renamed".into();
        let updated = store.upsert(edit, 2_000).unwrap();
        assert_eq!(updated.id, created.id);
        assert_eq!(store.list().len(), 1);

        // Reload from disk.
        assert_eq!(AutomationStore::open(file).list()[0].name, "Renamed");

        assert!(store.delete(&created.id));
        assert!(store.list().is_empty());
    }

    #[test]
    fn store_rejects_invalid_input() {
        let dir = tempfile::tempdir().unwrap();
        let store = AutomationStore::open(dir.path().join("a.json"));
        let root = dir.path().to_str().unwrap();
        let mut bad = input(root);
        bad.prompt = "  ".into();
        assert!(store.upsert(bad, 0).is_err());
        let mut bad = input("/definitely/not/here");
        bad.name = "x".into();
        assert!(store.upsert(bad, 0).is_err());
        let mut bad = input(root);
        bad.approval_mode = "yolo".into();
        assert!(store.upsert(bad, 0).is_err());
    }

    #[test]
    fn due_only_returns_enabled_overdue_and_fire_advances_schedule() {
        let dir = tempfile::tempdir().unwrap();
        let store = AutomationStore::open(dir.path().join("a.json"));
        let root = dir.path().to_str().unwrap();
        let a = store.upsert(input(root), 0).unwrap();
        assert!(store.due(5 * MIN).is_empty());
        assert_eq!(store.due(10 * MIN).len(), 1);
        store.record_fire(&a.id, 10 * MIN, &Ok("run-1".into()), true);
        let after = store.get(&a.id).unwrap();
        assert_eq!(after.next_run_at_ms, 20 * MIN);
        assert_eq!(after.last_run_id.as_deref(), Some("run-1"));
        assert!(store.due(11 * MIN).is_empty());
    }

    #[test]
    fn on_commit_is_event_driven_not_time_driven() {
        let dir = tempfile::tempdir().unwrap();
        let store = AutomationStore::open(dir.path().join("a.json"));
        let mut inp = input(dir.path().to_str().unwrap());
        inp.schedule = Schedule::OnCommit;
        let a = store.upsert(inp, 0).unwrap();
        assert!(store.due(u64::MAX - 1).is_empty());
        assert_eq!(a.next_run_at_ms, 0);
        store.set_head(&a.id, "abc");
        assert_eq!(store.get(&a.id).unwrap().last_head.as_deref(), Some("abc"));
    }

    #[test]
    fn prune_removes_only_old_clean_worktrees() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let git = |args: &[&str], cwd: &Path| {
            let ok = std::process::Command::new("git")
                .args(["-c", "user.email=t@t", "-c", "user.name=t"])
                .args(args)
                .current_dir(cwd)
                .output()
                .unwrap()
                .status
                .success();
            assert!(ok, "git {args:?}");
        };
        git(&["init", "-q"], root);
        git(&["commit", "-q", "--allow-empty", "-m", "init"], root);
        let mut paths = vec![];
        for ts in [100, 200, 300] {
            let slug = format!("auto-x-{ts}");
            paths.push(
                team_sync::create_worktree(root, &slug, &format!("agent/{slug}"), None).unwrap(),
            );
        }
        std::fs::write(paths[0].join("dirty.txt"), "wip").unwrap();
        // A different automation whose slug extends this one must be left alone.
        let other =
            team_sync::create_worktree(root, "auto-x-y-100", "agent/auto-x-y-100", None).unwrap();
        prune_worktrees(root.to_str().unwrap(), "auto-x-", 1);
        assert!(other.exists(), "other automation's worktree is not touched");
        assert!(paths[0].exists(), "dirty worktree is kept");
        assert!(!paths[1].exists(), "old clean worktree is pruned");
        assert!(paths[2].exists(), "newest is kept");
    }

    #[test]
    fn slugify_is_filesystem_safe() {
        assert_eq!(slugify("Daily  Review!! (main)"), "daily-review-main");
    }

    #[test]
    fn legacy_unversioned_file_is_migrated_and_corrupt_file_is_preserved() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("automations.json");
        std::fs::write(&path, "[]").unwrap();
        let store = AutomationStore::open(path.clone());
        assert!(store.list().is_empty());
        assert!(
            dir.path().join("automations.json.bak.1").exists(),
            "backup before upgrade"
        );

        std::fs::write(&path, "{ definitely not json").unwrap();
        let store = AutomationStore::open(path.clone());
        assert!(store.list().is_empty());
        let kept = std::fs::read_dir(dir.path())
            .unwrap()
            .flatten()
            .any(|e| e.file_name().to_string_lossy().contains(".corrupt."));
        assert!(kept, "corrupt original must be preserved for inspection");
    }
}
