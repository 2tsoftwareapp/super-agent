//! `super-agentd` CLI entry point: `serve`, `status`, `stop`.

use daemon_core::events::now_ms;
use daemon_core::paths::DaemonPaths;
use daemon_core::{DaemonState, DAEMON_VERSION};
use std::fs::File;
use std::net::{IpAddr, SocketAddr};
use std::time::Duration;
use super_agentd::{new_token, start_server, DaemonConfig, DaemonInfo};

#[tokio::main]
async fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let cmd = args.first().map(String::as_str).unwrap_or("serve");

    let exit_code = match cmd {
        "serve" => run_serve(&args[1..]).await,
        "status" => run_status().await,
        "stop" => run_stop().await,
        "install-service" => {
            let log = DaemonPaths::resolve().daemon_log_path();
            report(super_agentd::service::install(
                args.iter().any(|a| a == "--print"),
                &log,
            ))
        }
        "uninstall-service" => report(super_agentd::service::uninstall()),
        "-h" | "--help" | "help" => {
            eprintln!("Usage: super-agentd [serve [--host HOST] [--port PORT] | status | stop | install-service [--print] | uninstall-service]");
            0
        }
        other => {
            eprintln!("unknown subcommand `{other}` (expected: serve | status | stop | install-service | uninstall-service)");
            2
        }
    };
    std::process::exit(exit_code);
}

fn report(r: Result<String, String>) -> i32 {
    match r {
        Ok(msg) => {
            println!("{msg}");
            0
        }
        Err(e) => {
            eprintln!("{e}");
            1
        }
    }
}

async fn run_serve(args: &[String]) -> i32 {
    let paths = DaemonPaths::resolve();
    if let Err(e) = paths.ensure_dirs() {
        eprintln!("failed to create {}: {e}", paths.home.display());
        return 1;
    }

    // Rolling, redacted file logs; guard must live until exit so buffered lines are flushed.
    let _log_guard = daemon_core::logging::init(&paths.logs_dir());

    let _lock_guard = match acquire_lock(&paths.daemon_lock_path()) {
        Ok(g) => g,
        Err(e) => {
            // Exit 0 so a launch-at-login supervisor does not respawn-loop while the app's own
            // daemon is already serving.
            eprintln!("super-agentd already running or lock failed: {e}");
            return 0;
        }
    };

    let mut cfg = DaemonConfig::load(&paths.config_path());
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--host" if i + 1 < args.len() => {
                cfg.host = args[i + 1].clone();
                i += 2;
            }
            "--port" if i + 1 < args.len() => {
                if let Ok(p) = args[i + 1].parse::<u16>() {
                    cfg.port = p;
                }
                i += 2;
            }
            _ => i += 1,
        }
    }

    let ip: IpAddr = match cfg.host.parse() {
        Ok(ip) => ip,
        Err(e) => {
            eprintln!("invalid host `{}`: {e}", cfg.host);
            return 1;
        }
    };

    let state = match DaemonState::open(paths.clone()) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("failed to initialize daemon state: {e}");
            return 1;
        }
    };

    daemon_core::automations::spawn_scheduler(state.clone());

    let token = new_token();
    let requested_addr = SocketAddr::new(ip, cfg.port);
    let server = match start_server(state.clone(), requested_addr, token.clone()).await {
        Ok(s) => s,
        Err(_) => {
            // If configured port is occupied by an unrelated process, fall back to an ephemeral port.
            match start_server(state.clone(), SocketAddr::new(ip, 0), token.clone()).await {
                Ok(s) => s,
                Err(e) => {
                    eprintln!("failed to start server: {e}");
                    return 1;
                }
            }
        }
    };

    let info = DaemonInfo {
        pid: std::process::id(),
        host: server.addr.ip().to_string(),
        port: server.addr.port(),
        token,
        version: DAEMON_VERSION.to_string(),
        started_at_ms: now_ms(),
        home: paths.home.to_string_lossy().to_string(),
    };
    if let Err(e) = info.write_secure(&paths.daemon_json_path()) {
        eprintln!("failed to write daemon.json: {e}");
        let _ = server.shutdown_tx.send(true);
        return 1;
    }

    eprintln!(
        "super-agentd v{} listening on {} (pid {}, home {})",
        info.version,
        info.base_url(),
        info.pid,
        info.home
    );

    wait_for_shutdown(server.shutdown_tx.clone()).await;

    eprintln!("super-agentd shutting down...");
    state.runs.cancel_all();
    // Give active ACP runs a brief window to kill their process groups cleanly.
    let deadline = tokio::time::Instant::now() + Duration::from_secs(4);
    while state.runs.active_run_count() > 0 && tokio::time::Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(100)).await;
    }

    let _ = server.shutdown_tx.send(true);
    let _ = tokio::time::timeout(Duration::from_secs(2), server.join).await;
    let _ = std::fs::remove_file(paths.daemon_json_path());
    0
}

async fn run_status() -> i32 {
    let paths = DaemonPaths::resolve();
    let Some(info) = DaemonInfo::read(&paths.daemon_json_path()) else {
        println!(
            "{}",
            serde_json::json!({ "running": false, "home": paths.home.display().to_string() })
        );
        return 1;
    };
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(2))
        .build()
        .unwrap_or_default();
    let url = format!("{}/api/health", info.base_url());
    match client.get(&url).send().await {
        Ok(resp) if resp.status().is_success() => {
            let health: serde_json::Value = resp.json().await.unwrap_or_default();
            println!(
                "{}",
                serde_json::json!({
                    "running": true,
                    "url": info.base_url(),
                    "pid": info.pid,
                    "version": info.version,
                    "home": info.home,
                    "health": health,
                })
            );
            0
        }
        _ => {
            println!(
                "{}",
                serde_json::json!({
                    "running": false,
                    "stale_daemon_json": true,
                    "home": info.home,
                })
            );
            1
        }
    }
}

async fn run_stop() -> i32 {
    let paths = DaemonPaths::resolve();
    let Some(info) = DaemonInfo::read(&paths.daemon_json_path()) else {
        eprintln!("super-agentd is not running");
        return 0;
    };
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(3))
        .build()
        .unwrap_or_default();
    let url = format!("{}/api/daemon/stop", info.base_url());
    match client.post(&url).bearer_auth(&info.token).send().await {
        Ok(resp) if resp.status().is_success() => {
            for _ in 0..30 {
                if !paths.daemon_json_path().exists() {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
            eprintln!("super-agentd stopped");
            0
        }
        Ok(resp) => {
            eprintln!("failed to stop super-agentd: HTTP {}", resp.status());
            1
        }
        Err(_) => {
            let _ = std::fs::remove_file(paths.daemon_json_path());
            eprintln!("super-agentd was not reachable (cleaned stale daemon.json)");
            0
        }
    }
}

async fn wait_for_shutdown(shutdown_tx: tokio::sync::watch::Sender<bool>) {
    let mut rx = shutdown_tx.subscribe();
    let api_stop = async move {
        let _ = rx.wait_for(|v| *v).await;
    };

    #[cfg(unix)]
    {
        use tokio::signal::unix::{signal, SignalKind};
        let mut sigterm = signal(SignalKind::terminate()).ok();
        let mut sigint = signal(SignalKind::interrupt()).ok();
        tokio::select! {
            _ = api_stop => {}
            _ = async {
                if let Some(ref mut s) = sigterm {
                    s.recv().await;
                } else {
                    std::future::pending::<()>().await;
                }
            } => {}
            _ = async {
                if let Some(ref mut s) = sigint {
                    s.recv().await;
                } else {
                    std::future::pending::<()>().await;
                }
            } => {}
        }
    }

    #[cfg(not(unix))]
    {
        tokio::select! {
            _ = api_stop => {}
            _ = tokio::signal::ctrl_c() => {}
        }
    }
}

struct LockGuard {
    _file: File,
}

fn acquire_lock(path: &std::path::Path) -> Result<LockGuard, String> {
    let file = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(path)
        .map_err(|e| e.to_string())?;
    #[cfg(unix)]
    {
        use std::os::unix::io::AsRawFd;
        let rc = unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) };
        if rc != 0 {
            return Err("another super-agentd instance holds daemon.lock".into());
        }
    }
    Ok(LockGuard { _file: file })
}
