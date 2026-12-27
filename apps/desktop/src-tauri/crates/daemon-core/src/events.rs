//! Sequenced event bus shared between runs and WebSocket subscribers.

use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};
use tokio::sync::broadcast;

#[derive(Debug, Serialize, Deserialize, Clone)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum StepStreamPayload {
    RunContext {
        feature_slug: Option<String>,
    },
    Delta {
        text: String,
    },
    ToolUse {
        name: String,
    },
    ToolResult {
        name: String,
        ok: bool,
        detail: String,
    },
    ArtifactWritten {
        path: String,
    },
    /// Tokens of one provider request. `input_tokens + output_tokens` is what the context
    /// window held after it; summed over requests they are the billed totals.
    Usage {
        model: String,
        input_tokens: u64,
        output_tokens: u64,
    },
    /// Which model serves the run, when it is not simply the composer's pick.
    ProviderNotice {
        message: String,
    },
    GateBlocked {
        reason: String,
    },
    Done {
        feature_slug: Option<String>,
    },
    Error {
        message: String,
    },
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct ApprovalOption {
    pub option_id: String,
    pub name: String,
    /// `allow_once` | `allow_always` | `reject_once` | `reject_always`
    pub kind: String,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct ApprovalRequestInfo {
    pub approval_id: String,
    pub run_id: String,
    pub tool: String,
    pub detail: String,
    pub preview: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub options: Vec<ApprovalOption>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub chooser: bool,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum DaemonEventKind {
    StepStream { payload: StepStreamPayload },
    ApprovalRequest { request: ApprovalRequestInfo },
    ApprovalResolved { approval_id: String },
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct DaemonEvent {
    pub seq: u64,
    pub run_id: String,
    pub ts_ms: u64,
    #[serde(flatten)]
    pub kind: DaemonEventKind,
}

const DEFAULT_HISTORY_LIMIT: usize = 4096;
const BROADCAST_CAPACITY: usize = 2048;

pub struct EventBus {
    next_seq: AtomicU64,
    tx: broadcast::Sender<DaemonEvent>,
    history: Mutex<VecDeque<DaemonEvent>>,
    history_limit: usize,
}

impl Default for EventBus {
    fn default() -> Self {
        Self::new(DEFAULT_HISTORY_LIMIT)
    }
}

impl EventBus {
    pub fn new(history_limit: usize) -> Self {
        let (tx, _) = broadcast::channel(BROADCAST_CAPACITY);
        Self {
            next_seq: AtomicU64::new(1),
            tx,
            history: Mutex::new(VecDeque::with_capacity(history_limit.min(512))),
            history_limit,
        }
    }

    pub fn publish(&self, run_id: impl Into<String>, kind: DaemonEventKind) -> DaemonEvent {
        let seq = self.next_seq.fetch_add(1, Ordering::Relaxed);
        let event = DaemonEvent {
            seq,
            run_id: run_id.into(),
            ts_ms: now_ms(),
            kind,
        };
        if let Ok(mut hist) = self.history.lock() {
            if hist.len() >= self.history_limit {
                hist.pop_front();
            }
            hist.push_back(event.clone());
        }
        let _ = self.tx.send(event.clone());
        event
    }

    pub fn subscribe(&self) -> broadcast::Receiver<DaemonEvent> {
        self.tx.subscribe()
    }

    pub fn events_after(&self, after_seq: u64) -> Vec<DaemonEvent> {
        self.history
            .lock()
            .map(|hist| {
                hist.iter()
                    .filter(|ev| ev.seq > after_seq)
                    .cloned()
                    .collect()
            })
            .unwrap_or_default()
    }

    /// Ensures future events get a `seq` greater than `seq`. Needed after a restart: persisted runs
    /// keep their old sequence numbers, and clients subscribe `after_seq` = the max they hydrated,
    /// so a bus restarting at 1 would have every live event silently dropped as already seen.
    pub fn advance_to(&self, seq: u64) {
        self.next_seq
            .fetch_max(seq.saturating_add(1), Ordering::Relaxed);
    }

    pub fn latest_seq(&self) -> u64 {
        self.next_seq.load(Ordering::Relaxed).saturating_sub(1)
    }
}

pub fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

#[cfg(test)]
mod advance_tests {
    use super::*;

    #[test]
    fn advance_to_keeps_seq_above_persisted_history() {
        let bus = EventBus::default();
        bus.advance_to(4694);
        assert_eq!(bus.latest_seq(), 4694);
        let ev = bus.publish(
            "r",
            DaemonEventKind::StepStream {
                payload: crate::events::StepStreamPayload::Delta { text: "x".into() },
            },
        );
        assert_eq!(ev.seq, 4695);
        bus.advance_to(10); // never moves backwards
        assert_eq!(bus.latest_seq(), 4695);
    }
}
