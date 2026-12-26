//! Attaches to an already-running `super-agentd` daemon or spawns a detached one.
//!
//! Because `super-agentd` is spawned in its own session (`setsid` on Unix,
//! `DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP` on Windows), closing or restarting
//! the Tauri desktop app leaves all running agents untouched.

use daemon_core::paths::DaemonPaths;
use serde::{Deserialize, Serialize};
use std::fs::OpenOptions;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::Duration;
use super_agentd::DaemonInfo;

pub const APP_VERSION: &str = env!("CARGO_PKG_VERSION");

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DaemonConnection {
    pub base_url: String,
    pub token: String,
    pub app_version: String,
    pub daemon_version: String,
    pub version_mismatch: bool,
    pub pid: u32,
    pub home: String,
}

#[derive(Debug, Deserialize)]
struct HealthResponse {
    ok: bool,
    version: String,
    pid: u32,
    active_runs: usize,
}

async fn probe_health(base_url: &str) -> Option<HealthResponse> {
    let client = reqwest::Client::builder()
        .timeout(Duration::from_millis(1500))
        .build()
        .ok()?;
    let resp = client
        .get(format!("{base_url}/api/health"))
        .send()
        .await
        .ok()?;
    if !resp.status().is_success() {
        return None;
    }
    resp.json::<HealthResponse>().await.ok().filter(|h| h.ok)
}

pub async fn ensure_daemon() -> Result<DaemonConnection, String> {
    let paths = DaemonPaths::resolve();
    paths.ensure_dirs().map_err(|e| e.to_string())?;

    if let Some(info) = DaemonInfo::read(&paths.daemon_json_path()) {
        if let Some(health) = probe_health(&info.base_url()).await {
            let mismatch = health.version != APP_VERSION;
            let binary_newer = resolve_daemon_binary()
                .ok()
                .map(|bin| binary_modified_after(&bin, info.started_at_ms))
                .unwrap_or(false);
            if (mismatch || binary_newer) && health.active_runs == 0 {
                // Safe to upgrade an idle stale daemon automatically.
                let _ = request_stop(&info).await;
                for _ in 0..25 {
                    if probe_health(&info.base_url()).await.is_none() {
                        break;
                    }
                    tokio::time::sleep(Duration::from_millis(100)).await;
                }
            } else {
                return Ok(DaemonConnection {
                    base_url: info.base_url(),
                    token: info.token,
                    app_version: APP_VERSION.to_string(),
                    daemon_version: health.version,
                    version_mismatch: mismatch || binary_newer,
                    pid: health.pid,
                    home: info.home,
                });
            }
        }
    }

    spawn_detached(&paths)?;

    for _ in 0..60 {
        tokio::time::sleep(Duration::from_millis(100)).await;
        if let Some(info) = DaemonInfo::read(&paths.daemon_json_path()) {
            if let Some(health) = probe_health(&info.base_url()).await {
                return Ok(DaemonConnection {
                    base_url: info.base_url(),
                    token: info.token,
                    app_version: APP_VERSION.to_string(),
                    daemon_version: health.version.clone(),
                    version_mismatch: health.version != APP_VERSION,
                    pid: health.pid,
                    home: info.home,
                });
            }
        }
    }

    Err(format!(
        "super-agentd did not become healthy within 6s (check {})",
        paths.daemon_log_path().display()
    ))
}

pub async fn stop_daemon() -> Result<(), String> {
    let paths = DaemonPaths::resolve();
    let Some(info) = DaemonInfo::read(&paths.daemon_json_path()) else {
        return Ok(());
    };
    request_stop(&info).await
}

async fn request_stop(info: &DaemonInfo) -> Result<(), String> {
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(3))
        .build()
        .map_err(|e| e.to_string())?;
    let resp = client
        .post(format!("{}/api/daemon/stop", info.base_url()))
        .bearer_auth(&info.token)
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if resp.status().is_success() {
        Ok(())
    } else {
        Err(format!("daemon stop failed: HTTP {}", resp.status()))
    }
}

fn binary_modified_after(bin: &std::path::Path, started_at_ms: u64) -> bool {
    let Ok(meta) = std::fs::metadata(bin) else {
        return false;
    };
    let Ok(modified) = meta.modified() else {
        return false;
    };
    let Ok(dur) = modified.duration_since(std::time::UNIX_EPOCH) else {
        return false;
    };
    (dur.as_millis() as u64) > started_at_ms
}

fn resolve_daemon_binary() -> Result<PathBuf, String> {
    if let Ok(custom) = std::env::var("SUPER_AGENTD_BIN") {
        let p = PathBuf::from(custom);
        if p.is_file() {
            return Ok(p);
        }
    }

    let bin_name = if cfg!(windows) {
        "super-agentd.exe"
    } else {
        "super-agentd"
    };

    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let sibling = dir.join(bin_name);
            if sibling.is_file() {
                return Ok(sibling);
            }
            // Tauri sidecar naming convention: super-agentd-<target-triple>
            if let Ok(entries) = std::fs::read_dir(dir) {
                for entry in entries.flatten() {
                    let name = entry.file_name();
                    let s = name.to_string_lossy();
                    if s.starts_with("super-agentd-") && entry.path().is_file() {
                        return Ok(entry.path());
                    }
                }
            }
        }
    }

    // Fallback to PATH lookup
    Ok(PathBuf::from(bin_name))
}

fn spawn_detached(paths: &DaemonPaths) -> Result<(), String> {
    let bin = resolve_daemon_binary()?;
    let log_file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(paths.daemon_log_path())
        .map_err(|e| format!("cannot open daemon log: {e}"))?;
    let log_err = log_file
        .try_clone()
        .map_err(|e| format!("cannot clone daemon log fd: {e}"))?;

    let mut cmd = Command::new(&bin);
    cmd.arg("serve")
        .env("SUPER_AGENT_HOME", &paths.home)
        .stdin(Stdio::null())
        .stdout(Stdio::from(log_file))
        .stderr(Stdio::from(log_err));

    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        unsafe {
            cmd.pre_exec(|| {
                libc::setsid();
                Ok(())
            });
        }
    }

    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
        const DETACHED_PROCESS: u32 = 0x0000_0008;
        cmd.creation_flags(CREATE_NEW_PROCESS_GROUP | DETACHED_PROCESS);
    }

    cmd.spawn()
        .map_err(|e| format!("failed to spawn `{}`: {e}", bin.display()))?;
    Ok(())
}
