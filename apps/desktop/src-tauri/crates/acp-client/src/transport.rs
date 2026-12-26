//! ACP transports:
//! 1. `BuiltinAcpAdapter`: wraps `agent_loop::run` + `providers::Provider` behind the ACP
//!    `SessionUpdate` streaming contract so Built-in and External ACP agents share one host API.
//! 2. `StdioAcpTransport`: spawns external ACP CLIs (ACP adapters/CLIs such as `npx @agentclientprotocol/claude-agent-acp`, `npx @agentclientprotocol/codex-acp`, `gemini --acp`, ...)
//!    over JSON-RPC 2.0 stdio with `initialize` handshake & latency probing.

use crate::guard::{BaselineSnapshot, GuardReport, WritePolicy};
use crate::protocol::{
    ClientCapabilities, ClientInfo, InitializeParams, JsonRpcRequest, JsonRpcResponse,
    SessionUpdate, ACP_PROTOCOL_VERSION,
};
use agent_loop::{LoopConfig, LoopError, LoopEvent, ToolExecutor};
use providers::Provider;
use serde::{Deserialize, Serialize};
use std::path::Path;
use std::process::Stdio;
use std::time::Instant;
use thiserror::Error;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::Command;
use tokio_util::sync::CancellationToken;

#[derive(Debug, Error)]
pub enum AcpError {
    #[error("builtin agent loop error: {0}")]
    Loop(#[from] LoopError),
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("json error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("acp protocol error: {0}")]
    Protocol(String),
    #[error("the agent did not respond in time. It may be waiting for sign-in or still starting; run its CLI once in a terminal to check")]
    Timeout,
    #[error("cancelled")]
    Cancelled,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HandshakeResult {
    pub ok: bool,
    pub latency_ms: u64,
    pub detail: String,
}

#[derive(Debug, Clone)]
pub struct TurnOutcome {
    pub final_text: String,
    pub guard_report: GuardReport,
}

/// `Standard` turns are never reverted, so skip hashing the whole tree for them.
pub(crate) fn capture_if_enforced(
    root: &Path,
    policy: &WritePolicy,
) -> std::io::Result<Option<BaselineSnapshot>> {
    if matches!(policy, WritePolicy::Standard) {
        Ok(None)
    } else {
        BaselineSnapshot::capture(root).map(Some)
    }
}

pub(crate) fn enforce_if_captured(
    snapshot: Option<BaselineSnapshot>,
    policy: &WritePolicy,
) -> std::io::Result<GuardReport> {
    match snapshot {
        Some(s) => s.enforce(policy),
        None => Ok(GuardReport::default()),
    }
}

/// Run one turn through the Built-in ACP Adapter with Strict Host Guard enforcement.
#[allow(clippy::too_many_arguments)]
pub async fn run_builtin_turn<E, F>(
    project_root: &Path,
    write_policy: &WritePolicy,
    provider: &dyn Provider,
    config: &LoopConfig,
    user_prompt: String,
    executor: &E,
    mut on_update: F,
    cancel: CancellationToken,
) -> Result<TurnOutcome, AcpError>
where
    E: ToolExecutor + ?Sized,
    F: FnMut(SessionUpdate) + Send,
{
    let snapshot = capture_if_enforced(project_root, write_policy)?;
    let mut call_seq: u64 = 0;

    let (final_text, _messages) = agent_loop::run(
        provider,
        config,
        user_prompt,
        executor,
        |ev| match ev {
            LoopEvent::Delta(text) => on_update(SessionUpdate::AgentMessageChunk { text }),
            LoopEvent::ToolUse { name } => {
                call_seq += 1;
                on_update(SessionUpdate::ToolCall {
                    id: format!("builtin-call-{call_seq}"),
                    name,
                    detail: String::new(),
                });
            }
            LoopEvent::ToolFinished { name, is_error } => {
                on_update(SessionUpdate::ToolCallUpdate {
                    id: format!("builtin-call-{call_seq}"),
                    name,
                    detail: String::new(),
                    is_error,
                });
            }
            LoopEvent::Usage {
                input_tokens,
                output_tokens,
            } => on_update(SessionUpdate::Usage {
                input_tokens,
                output_tokens,
            }),
        },
        cancel,
    )
    .await?;

    let guard_report = enforce_if_captured(snapshot, write_policy)?;
    Ok(TurnOutcome {
        final_text,
        guard_report,
    })
}

/// Probe an external ACP CLI by spawning it and sending a JSON-RPC `initialize` request.
pub async fn test_stdio_handshake(
    command: &str,
    args: &[String],
    timeout_ms: u64,
) -> HandshakeResult {
    let started = Instant::now();
    let spawn = Command::new(command)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn();

    let mut child = match spawn {
        Ok(c) => c,
        Err(e) => {
            return HandshakeResult {
                ok: false,
                latency_ms: started.elapsed().as_millis() as u64,
                detail: format!("failed to spawn `{command}`: {e}"),
            };
        }
    };

    let Some(mut stdin) = child.stdin.take() else {
        return HandshakeResult {
            ok: false,
            latency_ms: started.elapsed().as_millis() as u64,
            detail: "child stdin unavailable".into(),
        };
    };
    let Some(stdout) = child.stdout.take() else {
        return HandshakeResult {
            ok: false,
            latency_ms: started.elapsed().as_millis() as u64,
            detail: "child stdout unavailable".into(),
        };
    };

    let req = JsonRpcRequest::new(
        1,
        "initialize",
        Some(
            serde_json::to_value(InitializeParams {
                protocol_version: ACP_PROTOCOL_VERSION,
                client_capabilities: ClientCapabilities::default(),
                client_info: ClientInfo {
                    name: "super-agent".into(),
                    version: env!("CARGO_PKG_VERSION").into(),
                },
            })
            .unwrap_or_default(),
        ),
    );
    let mut line = serde_json::to_string(&req).unwrap_or_default();
    line.push('\n');

    if let Err(e) = stdin.write_all(line.as_bytes()).await {
        return HandshakeResult {
            ok: false,
            latency_ms: started.elapsed().as_millis() as u64,
            detail: format!("write failed: {e}"),
        };
    }
    let _ = stdin.flush().await;

    let mut reader = BufReader::new(stdout).lines();
    let read_res = tokio::time::timeout(
        std::time::Duration::from_millis(timeout_ms),
        reader.next_line(),
    )
    .await;

    let _ = child.kill().await;
    let latency_ms = started.elapsed().as_millis() as u64;

    match read_res {
        Ok(Ok(Some(resp_line))) => match serde_json::from_str::<JsonRpcResponse>(&resp_line) {
            Ok(resp) if resp.error.is_none() => HandshakeResult {
                ok: true,
                latency_ms,
                detail: format!("ACP v{ACP_PROTOCOL_VERSION} handshake OK ({latency_ms}ms)"),
            },
            Ok(resp) => HandshakeResult {
                ok: false,
                latency_ms,
                detail: resp
                    .error
                    .map(|e| e.message)
                    .unwrap_or_else(|| "ACP error".into()),
            },
            Err(e) => HandshakeResult {
                ok: false,
                latency_ms,
                detail: format!("invalid JSON-RPC response: {e}"),
            },
        },
        Ok(Ok(None)) => HandshakeResult {
            ok: false,
            latency_ms,
            detail: "process exited before ACP initialize response".into(),
        },
        Ok(Err(e)) => HandshakeResult {
            ok: false,
            latency_ms,
            detail: format!("read error: {e}"),
        },
        Err(_) => HandshakeResult {
            ok: false,
            latency_ms,
            detail: format!("timed out after {timeout_ms}ms waiting for ACP initialize"),
        },
    }
}
