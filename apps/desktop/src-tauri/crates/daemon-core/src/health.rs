//! Startup preflight and local storage retention.
//!
//! * [`preflight`]: verifies the things the daemon silently depends on (git, writable
//!   data/log directories, credential store) and says how to fix what is missing.
//! * [`storage_usage`] / [`purge`]: disk usage per category and safe cleanup. Purging never
//!   touches memory, automations, approvers, the audit log, or runs that are still active.

use crate::paths::DaemonPaths;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    Ok,
    Warn,
    Fail,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Check {
    pub id: String,
    pub label: String,
    pub status: Status,
    pub detail: String,
    /// Actionable guidance, present when the check is not ok.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fix: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PreflightReport {
    pub healthy: bool,
    pub checks: Vec<Check>,
}

fn ok(id: &str, label: &str, detail: impl Into<String>) -> Check {
    Check {
        id: id.into(),
        label: label.into(),
        status: Status::Ok,
        detail: detail.into(),
        fix: None,
    }
}

fn bad(id: &str, label: &str, status: Status, detail: impl Into<String>, fix: &str) -> Check {
    Check {
        id: id.into(),
        label: label.into(),
        status,
        detail: detail.into(),
        fix: Some(fix.into()),
    }
}

fn dir_writable(dir: &Path) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let probe = dir.join(format!(".write-probe-{}", std::process::id()));
    std::fs::write(&probe, b"").map_err(|e| e.to_string())?;
    let _ = std::fs::remove_file(probe);
    Ok(())
}

pub fn preflight(paths: &DaemonPaths) -> PreflightReport {
    let mut checks = Vec::new();

    checks.push(match std::process::Command::new("git").arg("--version").output() {
        Ok(o) if o.status.success() => ok("git", "git", String::from_utf8_lossy(&o.stdout).trim().to_string()),
        Ok(o) => bad("git", "git", Status::Fail, format!("git exited with {}", o.status),
            "Reinstall git and make sure `git --version` works in a terminal."),
        Err(e) => bad("git", "git", Status::Fail, e.to_string(),
            "Install git (macOS: `xcode-select --install`; Linux: your package manager; Windows: git-scm.com) and restart Super Agent."),
    });

    for (id, label, dir) in [
        ("data_dir", "Data directory", paths.data_dir().to_path_buf()),
        ("logs_dir", "Log directory", paths.logs_dir()),
    ] {
        checks.push(match dir_writable(&dir) {
            Ok(()) => ok(id, label, dir.display().to_string()),
            Err(e) => bad(id, label, Status::Fail, format!("{}: {e}", dir.display()),
                "Make the folder writable (check ownership/permissions and free disk space), or set SUPER_AGENT_HOME to another location."),
        });
    }

    checks.push(match providers::credentials::store_writable() {
        Ok(()) => ok("credentials", "Provider key store", "readable and writable"),
        Err(e) => bad("credentials", "Provider key store", Status::Warn, e,
            "Provider keys cannot be saved. Fix the permissions of that folder, or provide keys through *_API_KEY environment variables."),
    });

    let healthy = checks.iter().all(|c| c.status != Status::Fail);
    PreflightReport { healthy, checks }
}

// ---------------------------------------------------------------- storage

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StorageCategory {
    pub id: String,
    pub label: String,
    pub bytes: u64,
    pub purgeable: bool,
    pub description: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StorageUsage {
    pub total_bytes: u64,
    pub categories: Vec<StorageCategory>,
}

fn dir_size(path: &Path) -> u64 {
    let Ok(meta) = std::fs::symlink_metadata(path) else {
        return 0;
    };
    if meta.is_file() {
        return meta.len();
    }
    if !meta.is_dir() {
        return 0;
    }
    std::fs::read_dir(path)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| dir_size(&e.path()))
        .sum()
}

/// Leftovers: orphaned temp files, backups and quarantined corrupt files, anywhere in the home.
fn leftover_files(home: &Path) -> Vec<PathBuf> {
    fn walk(dir: &Path, out: &mut Vec<PathBuf>, depth: usize) {
        if depth > 3 {
            return;
        }
        for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let p = e.path();
            let name = e.file_name().to_string_lossy().to_string();
            let Ok(ft) = e.file_type() else { continue };
            if ft.is_dir() {
                // memory & search indexes hold their own files; never look inside
                if name != "memory" && name != "search" {
                    walk(&p, out, depth + 1);
                }
            } else if name.contains(".tmp") || name.contains(".corrupt.") || name.contains(".bak.")
            {
                out.push(p);
            }
        }
    }
    let mut out = Vec::new();
    walk(home, &mut out, 0);
    out
}

pub fn storage_usage(paths: &DaemonPaths) -> StorageUsage {
    let home = paths.data_dir();
    let leftovers: u64 = leftover_files(home).iter().map(|p| dir_size(p)).sum();
    let categories = vec![
        StorageCategory { id: "logs".into(), label: "Logs".into(), bytes: dir_size(&paths.logs_dir()), purgeable: true,
            description: "Rotated daemon logs. The newest file is kept.".into() },
        StorageCategory { id: "runs".into(), label: "Run history".into(), bytes: dir_size(&paths.runs_dir()), purgeable: true,
            description: "Journals of finished runs older than the retention period. Active runs are never removed.".into() },
        StorageCategory { id: "search".into(), label: "Search indexes".into(), bytes: dir_size(&home.join("search")), purgeable: true,
            description: "Code-search caches. They are rebuilt on the next search.".into() },
        StorageCategory { id: "leftovers".into(), label: "Temp, backup and recovered files".into(), bytes: leftovers, purgeable: true,
            description: "Orphaned temp files, .bak copies and .corrupt files older than 7 days.".into() },
        StorageCategory { id: "memory".into(), label: "Memory".into(), bytes: dir_size(&paths.memory_dir()), purgeable: false,
            description: "Your saved project memory. Not touched by cleanup.".into() },
    ];
    let total_bytes = dir_size(home);
    StorageUsage {
        total_bytes,
        categories,
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct PurgeReport {
    pub freed_bytes: u64,
    pub removed_files: u64,
}

fn age_days(path: &Path) -> Option<u64> {
    let modified = std::fs::metadata(path).ok()?.modified().ok()?;
    Some(
        std::time::SystemTime::now()
            .duration_since(modified)
            .ok()?
            .as_secs()
            / 86_400,
    )
}

fn remove(path: &Path, report: &mut PurgeReport) {
    let size = dir_size(path);
    let res = if path.is_dir() {
        std::fs::remove_dir_all(path)
    } else {
        std::fs::remove_file(path)
    };
    if res.is_ok() {
        report.freed_bytes += size;
        report.removed_files += 1;
    }
}

/// Purge the given categories. `active_run_ids` are journals that must survive;
/// `runs_older_than_days` is the retention for finished run journals.
pub fn purge(
    paths: &DaemonPaths,
    categories: &[String],
    active_run_ids: &[String],
    runs_older_than_days: u64,
) -> PurgeReport {
    let mut report = PurgeReport::default();
    for cat in categories {
        match cat.as_str() {
            "logs" => {
                // keep the newest log file (the one being written), remove the rest
                let mut logs: Vec<(std::time::SystemTime, PathBuf)> =
                    std::fs::read_dir(paths.logs_dir())
                        .into_iter()
                        .flatten()
                        .flatten()
                        .filter(|e| e.file_name().to_string_lossy().contains(".log"))
                        .filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path())))
                        .collect();
                logs.sort_by_key(|l| std::cmp::Reverse(l.0));
                for (_, p) in logs.into_iter().skip(1) {
                    remove(&p, &mut report);
                }
            }
            "runs" => {
                for e in std::fs::read_dir(paths.runs_dir())
                    .into_iter()
                    .flatten()
                    .flatten()
                {
                    let p = e.path();
                    let stem = p
                        .file_stem()
                        .and_then(|s| s.to_str())
                        .unwrap_or("")
                        .to_string();
                    if p.extension().and_then(|s| s.to_str()) != Some("jsonl")
                        || active_run_ids.contains(&stem)
                    {
                        continue;
                    }
                    if age_days(&p).is_some_and(|d| d >= runs_older_than_days) {
                        remove(&p, &mut report);
                    }
                }
            }
            "search" => {
                for e in std::fs::read_dir(paths.data_dir().join("search"))
                    .into_iter()
                    .flatten()
                    .flatten()
                {
                    remove(&e.path(), &mut report);
                }
            }
            "leftovers" => {
                for p in leftover_files(paths.data_dir()) {
                    let name = p
                        .file_name()
                        .map(|n| n.to_string_lossy().to_string())
                        .unwrap_or_default();
                    if name.contains(".tmp") || age_days(&p).is_some_and(|d| d >= 7) {
                        remove(&p, &mut report);
                    }
                }
            }
            _ => {} // unknown and non-purgeable categories (memory) are ignored
        }
    }
    report
}

#[cfg(test)]
mod tests {
    use super::*;

    fn setup() -> (tempfile::TempDir, DaemonPaths) {
        let d = tempfile::tempdir().unwrap();
        let p = DaemonPaths::with_home(d.path());
        p.ensure_dirs().unwrap();
        (d, p)
    }

    fn age(path: &Path, days: u64) {
        let t = std::time::SystemTime::now() - std::time::Duration::from_secs(days * 86_400 + 60);
        std::fs::File::options()
            .write(true)
            .open(path)
            .unwrap()
            .set_modified(t)
            .unwrap();
    }

    #[test]
    fn preflight_reports_writable_dirs() {
        let (_d, p) = setup();
        let r = preflight(&p);
        for id in ["data_dir", "logs_dir"] {
            assert_eq!(
                r.checks.iter().find(|c| c.id == id).unwrap().status,
                Status::Ok
            );
        }
    }

    #[test]
    fn preflight_flags_unwritable_data_dir_with_fix() {
        let d = tempfile::tempdir().unwrap();
        let blocker = d.path().join("file");
        std::fs::write(&blocker, "x").unwrap();
        let p = DaemonPaths::with_home(blocker.join("sub")); // cannot create a dir under a file
        let r = preflight(&p);
        let c = r.checks.iter().find(|c| c.id == "data_dir").unwrap();
        assert_eq!(c.status, Status::Fail);
        assert!(c.fix.as_deref().unwrap().contains("SUPER_AGENT_HOME"));
        assert!(!r.healthy);
    }

    #[test]
    fn purge_keeps_memory_active_runs_and_recent_runs() {
        let (_d, p) = setup();
        std::fs::write(p.memory_dir().join("note.md"), "keep me").unwrap();
        let old_done = p.runs_dir().join("old-done.jsonl");
        let old_active = p.runs_dir().join("old-active.jsonl");
        let recent = p.runs_dir().join("recent.jsonl");
        for f in [&old_done, &old_active, &recent] {
            std::fs::write(f, "x".repeat(100)).unwrap();
        }
        age(&old_done, 40);
        age(&old_active, 40);

        let report = purge(
            &p,
            &["runs".into(), "memory".into()],
            &["old-active".into()],
            30,
        );
        assert_eq!(report.removed_files, 1);
        assert!(!old_done.exists());
        assert!(old_active.exists() && recent.exists());
        assert!(p.memory_dir().join("note.md").exists());
    }

    #[test]
    fn purge_logs_keeps_newest() {
        let (_d, p) = setup();
        for (name, days) in [
            ("daemon.2026-01-01.log", 3),
            ("daemon.2026-01-02.log", 2),
            ("daemon.2026-01-03.log", 0),
        ] {
            let f = p.logs_dir().join(name);
            std::fs::write(&f, "log").unwrap();
            if days > 0 {
                age(&f, days);
            }
        }
        let r = purge(&p, &["logs".into()], &[], 30);
        assert_eq!(r.removed_files, 2);
        assert!(p.logs_dir().join("daemon.2026-01-03.log").exists());
    }

    #[test]
    fn purge_search_and_leftovers_and_usage_reflects_it() {
        let (_d, p) = setup();
        std::fs::create_dir_all(p.data_dir().join("search/abc")).unwrap();
        std::fs::write(p.data_dir().join("search/abc/seg"), vec![0u8; 5000]).unwrap();
        std::fs::write(p.data_dir().join("automations.json.tmp123"), "t").unwrap();
        let stale = p.data_dir().join("config.json.corrupt.1");
        let fresh = p.data_dir().join("config.json.corrupt.2");
        std::fs::write(&stale, "s").unwrap();
        std::fs::write(&fresh, "f").unwrap();
        age(&stale, 10);

        let before = storage_usage(&p);
        assert!(
            before
                .categories
                .iter()
                .find(|c| c.id == "search")
                .unwrap()
                .bytes
                >= 5000
        );

        purge(&p, &["search".into(), "leftovers".into()], &[], 30);
        let after = storage_usage(&p);
        assert_eq!(
            after
                .categories
                .iter()
                .find(|c| c.id == "search")
                .unwrap()
                .bytes,
            0
        );
        assert!(!stale.exists(), "stale .corrupt file removed");
        assert!(fresh.exists(), "recent .corrupt file kept for inspection");
        assert!(!p.data_dir().join("automations.json.tmp123").exists());
        assert!(after.total_bytes < before.total_bytes);
    }
}
