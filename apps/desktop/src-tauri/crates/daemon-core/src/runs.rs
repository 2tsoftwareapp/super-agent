//! Multi-run manager: owns active and recent runs, cancellation tokens,
//! pending approval payloads + oneshot channels, per-run MCP status, and
//! append-only `.jsonl` persistence so runs survive UI restarts.

use crate::events::{
    now_ms, ApprovalRequestInfo, DaemonEvent, DaemonEventKind, EventBus, StepStreamPayload,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::fs::OpenOptions;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use tokio::sync::oneshot;
use tokio_util::sync::CancellationToken;

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum RunStatus {
    Running,
    WaitingApproval,
    Done,
    Error,
    Cancelled,
}

impl RunStatus {
    pub fn is_active(self) -> bool {
        matches!(self, Self::Running | Self::WaitingApproval)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RunAuthor {
    pub name: String,
    pub detail: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RunMeta {
    pub run_id: String,
    pub project_root: String,
    pub feature_slug: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chat_id: Option<String>,
    pub step: String,
    pub user_input: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub author: Option<RunAuthor>,
    pub status: RunStatus,
    pub started_at_ms: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub finished_at_ms: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RunSnapshot {
    #[serde(flatten)]
    pub meta: RunMeta,
    pub events: Vec<DaemonEvent>,
    pub pending_approvals: Vec<ApprovalRequestInfo>,
    pub latest_seq: u64,
}

/// The user's answer to an approval request.
#[derive(Debug, Clone, Default)]
pub struct ApprovalAnswer {
    pub approved: bool,
    pub option_id: Option<String>,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Serialize)]
pub struct Tokens {
    pub input: u64,
    pub output: u64,
}

struct PendingApproval {
    payload: ApprovalRequestInfo,
    tx: oneshot::Sender<ApprovalAnswer>,
}

struct RunEntry {
    meta: RunMeta,
    cancel_token: CancellationToken,
    events: Vec<DaemonEvent>,
    pending_approvals: HashMap<String, PendingApproval>,
    mcp_status: Option<super_agent_mcp::BuiltinMcpStatus>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "record", rename_all = "snake_case")]
enum JournalLine {
    Meta(RunMeta),
    Event(DaemonEvent),
}

pub struct RunManager {
    runs_dir: PathBuf,
    events: Arc<EventBus>,
    runs: Mutex<HashMap<String, RunEntry>>,
    /// Maps approval_id -> run_id for O(1) lookup on `respond_approval`.
    approval_index: Mutex<HashMap<String, String>>,
    audit: Arc<crate::audit::AuditLog>,
}

impl RunManager {
    pub fn new(runs_dir: PathBuf, events: Arc<EventBus>) -> Self {
        let _ = std::fs::create_dir_all(&runs_dir);
        let audit_path = runs_dir
            .parent()
            .map(|p| p.join("audit.jsonl"))
            .unwrap_or_else(|| runs_dir.join("audit.jsonl"));
        let mgr = Self {
            audit: Arc::new(crate::audit::AuditLog::open(audit_path)),
            runs_dir,
            events,
            runs: Mutex::new(HashMap::new()),
            approval_index: Mutex::new(HashMap::new()),
        };
        mgr.load_recent_from_disk(64);
        mgr
    }

    pub fn audit(&self) -> &Arc<crate::audit::AuditLog> {
        &self.audit
    }

    pub fn register_run(&self, meta: RunMeta) -> CancellationToken {
        let cancel_token = CancellationToken::new();
        let run_id = meta.run_id.clone();
        let agent = meta
            .author
            .as_ref()
            .map(|a| a.name.as_str())
            .unwrap_or("builtin");
        self.audit.record(
            "run_started",
            &format!("agent:{agent}"),
            &meta.project_root,
            &run_id,
            serde_json::json!({ "step": meta.step, "chat_id": meta.chat_id, "prompt_chars": meta.user_input.chars().count() }),
        );
        self.append_journal(&run_id, &JournalLine::Meta(meta.clone()));
        let entry = RunEntry {
            meta,
            cancel_token: cancel_token.clone(),
            events: Vec::new(),
            pending_approvals: HashMap::new(),
            mcp_status: None,
        };
        if let Ok(mut guard) = self.runs.lock() {
            guard.insert(run_id, entry);
        }
        cancel_token
    }

    pub fn emit_stream(&self, run_id: &str, payload: StepStreamPayload) -> DaemonEvent {
        let ev = self.events.publish(
            run_id,
            DaemonEventKind::StepStream {
                payload: payload.clone(),
            },
        );
        self.append_journal(run_id, &JournalLine::Event(ev.clone()));
        if let Ok(mut guard) = self.runs.lock() {
            if let Some(entry) = guard.get_mut(run_id) {
                if let StepStreamPayload::RunContext {
                    feature_slug: Some(slug),
                } = &payload
                {
                    entry.meta.feature_slug = Some(slug.clone());
                    self.append_journal(run_id, &JournalLine::Meta(entry.meta.clone()));
                }
                if let StepStreamPayload::Done {
                    feature_slug: Some(slug),
                } = &payload
                {
                    entry.meta.feature_slug = Some(slug.clone());
                }
                entry.events.push(ev.clone());
            }
        }
        ev
    }

    pub fn request_approval(
        &self,
        run_id: &str,
        request: ApprovalRequestInfo,
    ) -> Result<oneshot::Receiver<ApprovalAnswer>, String> {
        let (tx, rx) = oneshot::channel();
        let approval_id = request.approval_id.clone();
        {
            let mut runs = self.runs.lock().map_err(|e| e.to_string())?;
            let entry = runs
                .get_mut(run_id)
                .ok_or_else(|| format!("unknown run: {run_id}"))?;
            entry.pending_approvals.insert(
                approval_id.clone(),
                PendingApproval {
                    payload: request.clone(),
                    tx,
                },
            );
            entry.meta.status = RunStatus::WaitingApproval;
        }
        if let Ok(mut idx) = self.approval_index.lock() {
            idx.insert(approval_id, run_id.to_string());
        }
        let (project, tool, detail) = (
            self.project_of(run_id),
            request.tool.clone(),
            request.detail.clone(),
        );
        self.audit.record(
            "approval_requested",
            "agent",
            &project,
            run_id,
            serde_json::json!({ "approval_id": request.approval_id, "tool": tool, "detail": truncate(&detail, 300) }),
        );
        let ev = self
            .events
            .publish(run_id, DaemonEventKind::ApprovalRequest { request });
        self.append_journal(run_id, &JournalLine::Event(ev));
        Ok(rx)
    }

    pub fn clear_pending_approval(&self, run_id: &str, approval_id: &str) {
        if let Ok(mut idx) = self.approval_index.lock() {
            idx.remove(approval_id);
        }
        if let Ok(mut runs) = self.runs.lock() {
            if let Some(entry) = runs.get_mut(run_id) {
                entry.pending_approvals.remove(approval_id);
                if entry.pending_approvals.is_empty()
                    && entry.meta.status == RunStatus::WaitingApproval
                {
                    entry.meta.status = RunStatus::Running;
                }
            }
        }
        let _ = self.events.publish(
            run_id,
            DaemonEventKind::ApprovalResolved {
                approval_id: approval_id.to_string(),
            },
        );
    }

    /// Every approval currently waiting for an answer, with the run it belongs to.
    pub fn all_pending_approvals(&self) -> Vec<PendingApprovalView> {
        let Ok(runs) = self.runs.lock() else {
            return Vec::new();
        };
        let mut out: Vec<PendingApprovalView> = runs
            .values()
            .flat_map(|e| {
                e.pending_approvals.values().map(|p| PendingApprovalView {
                    approval: p.payload.clone(),
                    project_root: e.meta.project_root.clone(),
                    agent: e
                        .meta
                        .author
                        .as_ref()
                        .map(|a| a.name.clone())
                        .unwrap_or_else(|| "builtin".into()),
                })
            })
            .collect();
        out.sort_by(|a, b| a.approval.approval_id.cmp(&b.approval.approval_id));
        out
    }

    /// Project root of the run an approval belongs to.
    pub fn project_for_approval(&self, approval_id: &str) -> Option<String> {
        let run_id = self.approval_index.lock().ok()?.get(approval_id).cloned()?;
        Some(self.project_of(&run_id))
    }

    fn project_of(&self, run_id: &str) -> String {
        self.runs
            .lock()
            .ok()
            .and_then(|r| r.get(run_id).map(|e| e.meta.project_root.clone()))
            .unwrap_or_default()
    }

    pub fn respond_approval(
        &self,
        approval_id: &str,
        approved: bool,
        option_id: Option<String>,
    ) -> Result<(), String> {
        self.respond_approval_as(approval_id, approved, option_id, "user")
    }

    /// Like [`respond_approval`](Self::respond_approval) but records who decided (`user`,
    /// `remote:<approver>`, `policy`) in the audit log.
    pub fn respond_approval_as(
        &self,
        approval_id: &str,
        approved: bool,
        option_id: Option<String>,
        decider: &str,
    ) -> Result<(), String> {
        let run_id = self
            .approval_index
            .lock()
            .map_err(|e| e.to_string())?
            .remove(approval_id)
            .ok_or_else(|| format!("no pending approval: {approval_id}"))?;

        let pending = {
            let mut runs = self.runs.lock().map_err(|e| e.to_string())?;
            let entry = runs
                .get_mut(&run_id)
                .ok_or_else(|| format!("run already gone: {run_id}"))?;
            let removed = entry.pending_approvals.remove(approval_id);
            if entry.pending_approvals.is_empty() && entry.meta.status == RunStatus::WaitingApproval
            {
                entry.meta.status = RunStatus::Running;
            }
            removed
        };

        let _ = self.events.publish(
            &run_id,
            DaemonEventKind::ApprovalResolved {
                approval_id: approval_id.to_string(),
            },
        );
        self.audit.record(
            "approval_resolved",
            decider,
            &self.project_of(&run_id),
            &run_id,
            serde_json::json!({ "approval_id": approval_id, "approved": approved, "option_id": option_id }),
        );

        match pending {
            Some(p) => {
                p.tx.send(ApprovalAnswer {
                    approved,
                    option_id,
                })
                .map_err(|_| "loop already gone".to_string())
            }
            None => Err(format!("no pending approval: {approval_id}")),
        }
    }

    pub fn set_mcp_status(&self, run_id: &str, status: Option<super_agent_mcp::BuiltinMcpStatus>) {
        if let Ok(mut runs) = self.runs.lock() {
            if let Some(entry) = runs.get_mut(run_id) {
                entry.mcp_status = status;
            }
        }
    }

    pub fn active_mcp_status(&self) -> Option<super_agent_mcp::BuiltinMcpStatus> {
        self.runs
            .lock()
            .ok()?
            .values()
            .find_map(|entry| entry.mcp_status.clone())
    }

    /// Tokens per model, summed over the runs whose id starts with `prefix`.
    pub fn usage_by_prefix(&self, prefix: &str) -> BTreeMap<String, Tokens> {
        let mut usage: BTreeMap<String, Tokens> = BTreeMap::new();
        let Ok(runs) = self.runs.lock() else {
            return usage;
        };
        let events = runs
            .iter()
            .filter(|(id, _)| id.starts_with(prefix))
            .flat_map(|(_, entry)| &entry.events);
        for event in events {
            if let DaemonEventKind::StepStream {
                payload:
                    StepStreamPayload::Usage {
                        model,
                        input_tokens,
                        output_tokens,
                    },
            } = &event.kind
            {
                let total = usage.entry(model.clone()).or_default();
                total.input += input_tokens;
                total.output += output_tokens;
            }
        }
        usage
    }

    pub fn finish_run(&self, run_id: &str, status: RunStatus) {
        let mut removed_approvals = Vec::new();
        let meta_to_save = if let Ok(mut runs) = self.runs.lock() {
            if let Some(entry) = runs.get_mut(run_id) {
                entry.meta.status = status;
                self.audit.record(
                    "run_finished",
                    "daemon",
                    &entry.meta.project_root,
                    run_id,
                    serde_json::json!({ "status": format!("{status:?}").to_lowercase() }),
                );
                entry.meta.finished_at_ms = Some(now_ms());
                entry.mcp_status = None;
                for (id, _) in entry.pending_approvals.drain() {
                    removed_approvals.push(id);
                }
                Some(entry.meta.clone())
            } else {
                None
            }
        } else {
            None
        };
        if let Ok(mut idx) = self.approval_index.lock() {
            for id in &removed_approvals {
                idx.remove(id);
            }
        }
        for id in removed_approvals {
            let _ = self.events.publish(
                run_id,
                DaemonEventKind::ApprovalResolved { approval_id: id },
            );
        }
        if let Some(meta) = meta_to_save {
            self.append_journal(run_id, &JournalLine::Meta(meta));
        }
    }

    pub fn cancel_run(&self, run_id: Option<&str>) -> Result<(), String> {
        let runs = self.runs.lock().map_err(|e| e.to_string())?;
        if let Some(id) = run_id {
            match runs.get(id) {
                Some(entry) if entry.meta.status.is_active() => {
                    entry.cancel_token.cancel();
                    Ok(())
                }
                Some(_) => Err("run is no longer active".into()),
                None => Err("run not found".into()),
            }
        } else {
            let mut cancelled_any = false;
            for entry in runs.values() {
                if entry.meta.status.is_active() {
                    entry.cancel_token.cancel();
                    cancelled_any = true;
                }
            }
            if cancelled_any {
                Ok(())
            } else {
                Err("no run in progress".into())
            }
        }
    }

    pub fn cancel_all(&self) {
        if let Ok(runs) = self.runs.lock() {
            for entry in runs.values() {
                if entry.meta.status.is_active() {
                    entry.cancel_token.cancel();
                }
            }
        }
    }

    pub fn active_run_count(&self) -> usize {
        self.runs
            .lock()
            .map(|runs| runs.values().filter(|e| e.meta.status.is_active()).count())
            .unwrap_or(0)
    }

    pub fn get_run(&self, run_id: &str) -> Option<RunSnapshot> {
        let latest_seq = self.events.latest_seq();
        let runs = self.runs.lock().ok()?;
        runs.get(run_id).map(|entry| snapshot_of(entry, latest_seq))
    }

    pub fn list_runs(&self, project_root: Option<&str>) -> Vec<RunSnapshot> {
        let latest_seq = self.events.latest_seq();
        let Ok(runs) = self.runs.lock() else {
            return Vec::new();
        };
        let mut list: Vec<RunSnapshot> = runs
            .values()
            .filter(|e| {
                project_root
                    .map(|root| e.meta.project_root == root)
                    .unwrap_or(true)
            })
            .map(|e| snapshot_of(e, latest_seq))
            .collect();
        list.sort_by_key(|s| s.meta.started_at_ms);
        list
    }

    fn journal_path(&self, run_id: &str) -> PathBuf {
        let safe: String = run_id
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                    c
                } else {
                    '_'
                }
            })
            .collect();
        self.runs_dir.join(format!("{safe}.jsonl"))
    }

    fn append_journal(&self, run_id: &str, line: &JournalLine) {
        let path = self.journal_path(run_id);
        let Ok(json) = serde_json::to_string(line) else {
            return;
        };
        if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(path) {
            let _ = writeln!(file, "{json}");
        }
    }

    fn load_recent_from_disk(&self, max_runs: usize) {
        let Ok(entries) = std::fs::read_dir(&self.runs_dir) else {
            return;
        };
        let mut files: Vec<(std::time::SystemTime, PathBuf)> = entries
            .flatten()
            .filter_map(|e| {
                let path = e.path();
                if path.extension().and_then(|s| s.to_str()) != Some("jsonl") {
                    return None;
                }
                let modified = e.metadata().ok()?.modified().ok()?;
                Some((modified, path))
            })
            .collect();
        files.sort_by_key(|f| std::cmp::Reverse(f.0));
        files.truncate(max_runs);

        let Ok(mut runs) = self.runs.lock() else {
            return;
        };
        for (_, path) in files {
            if let Some(entry) = load_journal_file(&path) {
                if let Some(max_seq) = entry.events.iter().map(|e| e.seq).max() {
                    self.events.advance_to(max_seq);
                }
                runs.insert(entry.meta.run_id.clone(), entry);
            }
        }
    }
}

fn snapshot_of(entry: &RunEntry, latest_seq: u64) -> RunSnapshot {
    RunSnapshot {
        meta: entry.meta.clone(),
        events: entry.events.clone(),
        pending_approvals: entry
            .pending_approvals
            .values()
            .map(|p| p.payload.clone())
            .collect(),
        latest_seq,
    }
}

fn load_journal_file(path: &Path) -> Option<RunEntry> {
    let text = std::fs::read_to_string(path).ok()?;
    let mut meta: Option<RunMeta> = None;
    let mut events = Vec::new();
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        match serde_json::from_str::<JournalLine>(trimmed) {
            Ok(JournalLine::Meta(m)) => meta = Some(m),
            Ok(JournalLine::Event(ev)) => events.push(ev),
            Err(_) => {}
        }
    }
    let mut meta = meta?;
    // Any run left in active state when a previous daemon exited is now interrupted.
    if meta.status.is_active() {
        meta.status = RunStatus::Error;
        meta.finished_at_ms = Some(now_ms());
    }
    Some(RunEntry {
        meta,
        cancel_token: CancellationToken::new(),
        events,
        pending_approvals: HashMap::new(),
        mcp_status: None,
    })
}

fn truncate(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        s.to_string()
    } else {
        format!("{}…", s.chars().take(max).collect::<String>())
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct PendingApprovalView {
    #[serde(flatten)]
    pub approval: ApprovalRequestInfo,
    pub project_root: String,
    pub agent: String,
}

#[cfg(test)]
mod usage_tests {
    use super::*;

    #[test]
    fn usage_adds_up_the_runs_of_one_task() {
        let dir = tempfile::tempdir().unwrap();
        let runs = RunManager::new(dir.path().join("runs"), Arc::new(EventBus::default()));
        for run_id in ["job-T1-1", "job-T1-integrate", "job-T10-1"] {
            runs.register_run(RunMeta {
                run_id: run_id.into(),
                project_root: "/p".into(),
                feature_slug: None,
                chat_id: None,
                step: "chat".into(),
                user_input: String::new(),
                author: None,
                status: RunStatus::Running,
                started_at_ms: 0,
                finished_at_ms: None,
            });
            runs.emit_stream(
                run_id,
                StepStreamPayload::Usage {
                    model: "m".into(),
                    input_tokens: 10,
                    output_tokens: 1,
                },
            );
        }
        assert_eq!(
            runs.usage_by_prefix("job-T1-")["m"],
            Tokens {
                input: 20,
                output: 2
            }
        );
    }
}
