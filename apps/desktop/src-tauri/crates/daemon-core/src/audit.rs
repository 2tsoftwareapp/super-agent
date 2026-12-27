//! Tamper-evident audit log of everything the daemon does on a user's behalf.
//!
//! One JSON object per line in `<home>/audit.jsonl`. Each entry carries the SHA-256 of the
//! previous entry's hash plus its own canonical fields, so editing or deleting a line breaks
//! the chain from that point on ([`AuditLog::verify`]). The log only records metadata (who,
//! what, where, when); prompt text and file contents are never stored.

use std::io::Write;
use std::path::PathBuf;
use std::sync::Mutex;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

use crate::events::now_ms;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct AuditEntry {
    pub seq: u64,
    pub ts_ms: u64,
    /// `run_started`, `run_finished`, `approval_requested`, `approval_resolved`, `policy_denied`,
    /// `automation_fired`, `tool_call`, `worktree_merged`, `worktree_removed`, `pull_request_opened`, ...
    pub kind: String,
    /// Who or what caused it: `user`, `agent:<id>`, `automation:<name>`, `remote:<approver>`, `policy`.
    pub actor: String,
    #[serde(default)]
    pub project_root: String,
    #[serde(default)]
    pub run_id: String,
    #[serde(default)]
    pub detail: Value,
    pub prev_hash: String,
    pub hash: String,
}

#[derive(Debug, Default, Clone, Deserialize)]
pub struct AuditFilter {
    #[serde(default)]
    pub since_ms: Option<u64>,
    #[serde(default)]
    pub until_ms: Option<u64>,
    #[serde(default)]
    pub project_root: Option<String>,
    #[serde(default)]
    pub kind: Option<String>,
}

#[derive(Debug, Serialize, PartialEq)]
pub struct VerifyReport {
    pub ok: bool,
    pub entries: u64,
    /// Sequence number of the first entry that does not match the chain.
    pub broken_at: Option<u64>,
}

struct Tail {
    seq: u64,
    hash: String,
}

pub struct AuditLog {
    path: PathBuf,
    tail: Mutex<Tail>,
}

fn entry_hash(e: &AuditEntry) -> String {
    let canonical = json!([
        e.seq,
        e.ts_ms,
        e.kind,
        e.actor,
        e.project_root,
        e.run_id,
        e.detail,
        e.prev_hash
    ]);
    let digest = Sha256::digest(canonical.to_string().as_bytes());
    digest.iter().map(|b| format!("{b:02x}")).collect()
}

const GENESIS: &str = "0000000000000000000000000000000000000000000000000000000000000000";

impl AuditLog {
    pub fn open(path: PathBuf) -> Self {
        let entries = read_entries(&path);
        let tail = entries
            .last()
            .map(|e| Tail {
                seq: e.seq,
                hash: e.hash.clone(),
            })
            .unwrap_or(Tail {
                seq: 0,
                hash: GENESIS.into(),
            });
        Self {
            path,
            tail: Mutex::new(tail),
        }
    }

    /// Append one entry. Best-effort: a failing disk never blocks the action being audited.
    pub fn record(&self, kind: &str, actor: &str, project_root: &str, run_id: &str, detail: Value) {
        let Ok(mut tail) = self.tail.lock() else {
            return;
        };
        let mut entry = AuditEntry {
            seq: tail.seq + 1,
            ts_ms: now_ms(),
            kind: kind.into(),
            actor: actor.into(),
            project_root: project_root.into(),
            run_id: run_id.into(),
            detail,
            prev_hash: tail.hash.clone(),
            hash: String::new(),
        };
        entry.hash = entry_hash(&entry);
        let Ok(line) = serde_json::to_string(&entry) else {
            return;
        };
        if let Some(parent) = self.path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let written = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.path)
            .and_then(|mut f| writeln!(f, "{line}"));
        if written.is_ok() {
            tail.seq = entry.seq;
            tail.hash = entry.hash;
        }
    }

    /// One agent tool call (or reviewer action) and whether it was allowed to run.
    pub fn record_tool_call(
        &self,
        actor: &str,
        project_root: &str,
        run_id: &str,
        tool: &str,
        detail: &str,
        approved: bool,
    ) {
        self.record(
            "tool_call",
            actor,
            project_root,
            run_id,
            json!({ "tool": tool, "detail": detail, "approved": approved }),
        );
    }

    pub fn query(&self, filter: &AuditFilter) -> Vec<AuditEntry> {
        read_entries(&self.path)
            .into_iter()
            .filter(|e| filter.since_ms.is_none_or(|t| e.ts_ms >= t))
            .filter(|e| filter.until_ms.is_none_or(|t| e.ts_ms <= t))
            .filter(|e| {
                filter
                    .project_root
                    .as_deref()
                    .is_none_or(|p| e.project_root == p)
            })
            .filter(|e| filter.kind.as_deref().is_none_or(|k| e.kind == k))
            .collect()
    }

    pub fn verify(&self) -> VerifyReport {
        let entries = read_entries(&self.path);
        let mut prev = GENESIS.to_string();
        for (expected_seq, e) in (1u64..).zip(entries.iter()) {
            if e.seq != expected_seq || e.prev_hash != prev || entry_hash(e) != e.hash {
                return VerifyReport {
                    ok: false,
                    entries: entries.len() as u64,
                    broken_at: Some(e.seq),
                };
            }
            prev = e.hash.clone();
        }
        VerifyReport {
            ok: true,
            entries: entries.len() as u64,
            broken_at: None,
        }
    }

    /// `json` (array) or `csv` (header + one row per entry, detail as JSON).
    pub fn export(&self, filter: &AuditFilter, format: &str) -> Result<String, String> {
        let entries = self.query(filter);
        match format {
            "json" => serde_json::to_string_pretty(&entries).map_err(|e| e.to_string()),
            "csv" => {
                let mut out = String::from("seq,time,kind,actor,project_root,run_id,detail,hash\n");
                for e in entries {
                    let cells = [
                        e.seq.to_string(),
                        e.ts_ms.to_string(),
                        e.kind,
                        e.actor,
                        e.project_root,
                        e.run_id,
                        e.detail.to_string(),
                        e.hash,
                    ];
                    out.push_str(
                        &cells
                            .iter()
                            .map(|c| csv_cell(c))
                            .collect::<Vec<_>>()
                            .join(","),
                    );
                    out.push('\n');
                }
                Ok(out)
            }
            other => Err(format!("unknown format `{other}` (expected json or csv)")),
        }
    }
}

/// Quote a cell and neutralise spreadsheet formula injection (`=`, `+`, `-`, `@` prefixes).
fn csv_cell(s: &str) -> String {
    let guarded = if s.starts_with(['=', '+', '-', '@']) {
        format!("'{s}")
    } else {
        s.to_string()
    };
    format!("\"{}\"", guarded.replace('"', "\"\""))
}

fn read_entries(path: &PathBuf) -> Vec<AuditEntry> {
    std::fs::read_to_string(path)
        .map(|t| {
            t.lines()
                .filter_map(|l| serde_json::from_str::<AuditEntry>(l).ok())
                .collect()
        })
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn log() -> (tempfile::TempDir, AuditLog) {
        let dir = tempfile::tempdir().unwrap();
        let log = AuditLog::open(dir.path().join("audit.jsonl"));
        (dir, log)
    }

    #[test]
    fn chain_verifies_and_survives_reopen() {
        let (dir, log) = log();
        log.record(
            "run_started",
            "agent:claude-code",
            "/p",
            "r1",
            json!({"step": "chat"}),
        );
        log.record(
            "approval_resolved",
            "user",
            "/p",
            "r1",
            json!({"approved": true}),
        );
        assert_eq!(
            log.verify(),
            VerifyReport {
                ok: true,
                entries: 2,
                broken_at: None
            }
        );
        let reopened = AuditLog::open(dir.path().join("audit.jsonl"));
        reopened.record("run_finished", "agent:claude-code", "/p", "r1", json!({}));
        assert_eq!(reopened.verify().entries, 3);
        assert!(reopened.verify().ok);
    }

    #[test]
    fn tampering_and_deletion_are_detected() {
        let (dir, log) = log();
        for i in 0..4 {
            log.record("k", "user", "/p", "", json!({ "i": i }));
        }
        let path = dir.path().join("audit.jsonl");
        let text = std::fs::read_to_string(&path).unwrap();
        // Edit entry 2.
        std::fs::write(&path, text.replacen("\"i\":1", "\"i\":99", 1)).unwrap();
        assert_eq!(log.verify().broken_at, Some(2));
        // Delete entry 2.
        let kept: Vec<&str> = text
            .lines()
            .enumerate()
            .filter(|(i, _)| *i != 1)
            .map(|(_, l)| l)
            .collect();
        std::fs::write(&path, kept.join("\n") + "\n").unwrap();
        assert!(!log.verify().ok);
    }

    #[test]
    fn filters_and_csv_export_neutralise_formulas() {
        let (_d, log) = log();
        log.record("run_started", "=cmd|' /C calc'!A0", "/a", "r1", json!({}));
        log.record(
            "policy_denied",
            "policy",
            "/b",
            "r2",
            json!({"rule": "deny"}),
        );
        let only_b = log.query(&AuditFilter {
            project_root: Some("/b".into()),
            ..Default::default()
        });
        assert_eq!(only_b.len(), 1);
        let only_kind = log.query(&AuditFilter {
            kind: Some("run_started".into()),
            ..Default::default()
        });
        assert_eq!(only_kind.len(), 1);
        let csv = log.export(&AuditFilter::default(), "csv").unwrap();
        assert!(csv.starts_with("seq,time,kind"));
        assert!(csv.contains("\"'=cmd"), "{csv}");
        assert!(log.export(&AuditFilter::default(), "xml").is_err());
    }
}
