//! Standalone detached daemon library for Super Agent.

pub mod cli;
pub mod service;

pub mod http;

use daemon_core::{DaemonState, DAEMON_VERSION};
use serde::{Deserialize, Serialize};
use std::net::SocketAddr;
use std::path::Path;
use std::sync::Arc;
use tokio::sync::watch;

pub const DEFAULT_HOST: &str = "127.0.0.1";
pub const DEFAULT_PORT: u16 = 7474;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DaemonConfig {
    #[serde(default = "default_host")]
    pub host: String,
    #[serde(default = "default_port")]
    pub port: u16,
}

fn default_host() -> String {
    DEFAULT_HOST.to_string()
}

fn default_port() -> u16 {
    DEFAULT_PORT
}

impl Default for DaemonConfig {
    fn default() -> Self {
        Self {
            host: default_host(),
            port: default_port(),
        }
    }
}

impl DaemonConfig {
    pub fn load(path: &Path) -> Self {
        let mut cfg = std::fs::read_to_string(path)
            .ok()
            .and_then(|s| serde_json::from_str::<DaemonConfig>(&s).ok())
            .unwrap_or_default();
        if let Ok(h) = std::env::var("SUPER_AGENT_HOST") {
            if !h.trim().is_empty() {
                cfg.host = h.trim().to_string();
            }
        }
        if let Ok(p) = std::env::var("SUPER_AGENT_PORT") {
            if let Ok(port) = p.trim().parse::<u16>() {
                cfg.port = port;
            }
        }
        cfg
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DaemonInfo {
    pub pid: u32,
    pub host: String,
    pub port: u16,
    pub token: String,
    pub version: String,
    pub started_at_ms: u64,
    pub home: String,
}

impl DaemonInfo {
    pub fn base_url(&self) -> String {
        format!("http://{}:{}", self.host, self.port)
    }

    pub fn read(path: &Path) -> Option<Self> {
        let text = std::fs::read_to_string(path).ok()?;
        serde_json::from_str(&text).ok()
    }

    pub fn write_secure(&self, path: &Path) -> std::io::Result<()> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let tmp = path.with_extension("json.tmp");
        let body = serde_json::to_string_pretty(self)
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
        std::fs::write(&tmp, body)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600));
        }
        std::fs::rename(&tmp, path)?;
        Ok(())
    }
}

pub struct RunningServer {
    pub addr: SocketAddr,
    pub token: String,
    pub shutdown_tx: watch::Sender<bool>,
    pub join: tokio::task::JoinHandle<()>,
}

/// Bind and serve the HTTP + WebSocket daemon API on `bind_addr`.
pub async fn start_server(
    state: Arc<DaemonState>,
    bind_addr: SocketAddr,
    token: String,
) -> Result<RunningServer, String> {
    let (shutdown_tx, mut shutdown_rx) = watch::channel(false);
    let router = http::build_router(Arc::clone(&state), token.clone(), shutdown_tx.clone());
    let listener = tokio::net::TcpListener::bind(bind_addr)
        .await
        .map_err(|e| format!("failed to bind {bind_addr}: {e}"))?;
    let addr = listener
        .local_addr()
        .map_err(|e| format!("failed to read local addr: {e}"))?;

    let join = tokio::spawn(async move {
        let server = axum::serve(listener, router).with_graceful_shutdown(async move {
            let _ = shutdown_rx.wait_for(|v| *v).await;
        });
        let _ = server.await;
    });

    Ok(RunningServer {
        addr,
        token,
        shutdown_tx,
        join,
    })
}

pub fn new_token() -> String {
    format!(
        "{}{}",
        uuid::Uuid::new_v4().simple(),
        uuid::Uuid::new_v4().simple()
    )
}

pub fn version() -> &'static str {
    DAEMON_VERSION
}
