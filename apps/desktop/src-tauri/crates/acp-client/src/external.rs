//! External ACP agent host: drives a stdio ACP agent (`opencode acp`, `gemini --experimental-acp`, ...)
//! through exactly one turn: `initialize` → `session/new` → (model/mode) → `session/prompt`.
//!
//! The host answers the agent's client-side requests (`session/request_permission`,
//! `fs/*`, `terminal/*`) and wraps the whole turn in the Strict Host Guard, because agents run their
//! own shell/edit tools and may write without ever asking.
//!
//! Lessons applied from Paseo's ACP wrapper:
//! * model/mode live in `configOptions` selected by **category** and addressed by the option's own
//!   `id`; legacy `models`/`modes` blocks use `session/set_model` / `session/set_mode`;
//! * agents run in their own process group and are terminated with bounded SIGTERM → SIGKILL, so
//!   tools the agent spawned never outlive the turn;
//! * permission requests carry the agent's own options back to the user; "chooser" requests (a
//!   question, not a yes/no) are never auto-approved;
//! * failures include exit status, stderr, and the agent's advertised `authMethods`.

use crate::config::{augmented_path, resolve_command};
use crate::guard::{glob_match, WritePolicy};
use crate::protocol::{
    ClientCapabilities, ClientInfo, InitializeParams, JsonRpcRequest, McpServerSpec,
    PermissionChoice, PermissionOption, PermissionOutcome, PermissionRequest, SessionUpdate,
    ACP_PROTOCOL_VERSION,
};
use crate::transport::{AcpError, TurnOutcome};
use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::{Component, Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWriteExt, BufReader, Lines};
use tokio::process::{Child, ChildStdin, ChildStdout, Command};
use tokio::sync::{mpsc, watch};
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

const INIT_TIMEOUT: Duration = Duration::from_secs(30);
const NEW_SESSION_TIMEOUT: Duration = Duration::from_secs(60);
/// After `session/cancel` the agent gets this long to finish the turn before the host gives up.
const CANCEL_GRACE: Duration = Duration::from_secs(10);
const STDIN_CLOSE_GRACE: Duration = Duration::from_millis(300);
const TERMINATE_GRACE: Duration = Duration::from_secs(2);
const STDERR_TAIL_BYTES: usize = 4000;
const DEFAULT_TERMINAL_OUTPUT_LIMIT: usize = 1 << 20;
const ACP_AUTH_REQUIRED: i64 = -32000;
/// Agents such as OpenCode attach MCP tools to the model asynchronously after `session/new`
/// (observed: not visible to the model before ~3s). Prompting earlier silently runs without them.
const MCP_SETTLE: Duration = Duration::from_secs(3);

/// Decides agent permission requests (wired to the desktop approval UI by the host app).
#[async_trait]
pub trait PermissionHandler: Send + Sync {
    async fn decide(&self, request: &PermissionRequest) -> PermissionChoice;
}

/// Rejects everything; used when probing an agent without running a turn.
pub struct DenyAll;

#[async_trait]
impl PermissionHandler for DenyAll {
    async fn decide(&self, _request: &PermissionRequest) -> PermissionChoice {
        PermissionChoice::Behavior(PermissionOutcome::RejectOnce)
    }
}

pub struct ExternalTurn<'a> {
    pub command: &'a str,
    pub args: &'a [String],
    pub project_root: &'a Path,
    /// Agent-native model id (e.g. `openai/gpt-5.2`), chosen from [`probe_external_agent`].
    pub model: Option<&'a str>,
    /// Desired ACP session mode (e.g. `plan` for read-only steps, `build` for implementation).
    pub mode: Option<&'a str>,
    /// Adapter-specific metadata sent as `_meta` in `session/new`.
    pub session_meta: Option<Value>,
    pub write_policy: &'a WritePolicy,
    /// MCP servers offered to the agent. HTTP servers are only sent if the agent advertises support.
    pub mcp_servers: &'a [McpServerSpec],
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelChoice {
    pub value: String,
    pub name: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentProbe {
    pub agent_name: Option<String>,
    pub agent_version: Option<String>,
    pub models: Vec<ModelChoice>,
    pub current_model: Option<String>,
    pub modes: Vec<String>,
    /// Human-readable login instructions when the agent says it needs authentication.
    pub auth_hint: Option<String>,
    /// Whether the agent accepts HTTP MCP servers in `session/new`.
    pub supports_http_mcp: bool,
}

// ---------------------------------------------------------------------------------------------
// Process handling
// ---------------------------------------------------------------------------------------------

#[cfg(unix)]
const SIGTERM: i32 = libc::SIGTERM;
#[cfg(unix)]
const SIGKILL: i32 = libc::SIGKILL;
#[cfg(not(unix))]
const SIGTERM: i32 = 15;
#[cfg(not(unix))]
const SIGKILL: i32 = 9;

#[cfg(unix)]
fn signal_group(pid: Option<u32>, sig: i32) {
    if let Some(pid) = pid {
        // SAFETY: plain syscall; a negative pid addresses the process group we created.
        unsafe {
            libc::kill(-(pid as i32), sig);
        }
    }
}

#[cfg(not(unix))]
fn signal_group(_pid: Option<u32>, _sig: i32) {}

/// Bounded termination: SIGTERM the whole group, wait, then SIGKILL stragglers.
async fn terminate(child: &mut Child, pid: Option<u32>) {
    signal_group(pid, SIGTERM);
    if tokio::time::timeout(TERMINATE_GRACE, child.wait())
        .await
        .is_err()
    {
        signal_group(pid, SIGKILL);
        let _ = child.kill().await;
    }
    // Anything the agent daemonised inside its group must not outlive the turn.
    signal_group(pid, SIGKILL);
}

fn own_process_group(cmd: &mut Command) {
    cmd.kill_on_drop(true);
    #[cfg(unix)]
    cmd.process_group(0);
}

fn exit_description(code: Option<i32>, signal: Option<i32>) -> String {
    match (code, signal) {
        (_, Some(sig)) => format!("signal {sig}"),
        (Some(c), _) => format!("exit code {c}"),
        _ => "unknown exit status".into(),
    }
}

#[cfg(unix)]
fn status_parts(status: &std::process::ExitStatus) -> (Option<i32>, Option<i32>) {
    use std::os::unix::process::ExitStatusExt;
    (status.code(), status.signal())
}

#[cfg(not(unix))]
fn status_parts(status: &std::process::ExitStatus) -> (Option<i32>, Option<i32>) {
    (status.code(), None)
}

struct Conn {
    child: Child,
    pid: Option<u32>,
    stdin: ChildStdin,
    lines: Lines<BufReader<ChildStdout>>,
    next_id: u64,
    stderr_tail: Arc<Mutex<String>>,
    auth_methods: Vec<String>,
}

impl Conn {
    fn spawn(
        command: &str,
        args: &[String],
        cwd: &Path,
        extra_env: &[(&str, &str)],
    ) -> Result<Self, AcpError> {
        let resolved = resolve_command(command);
        let mut cmd = Command::new(&resolved);
        cmd.args(args)
            .current_dir(cwd)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            // GUI-launched apps get a minimal PATH; make sure node-based CLIs can find their runtime.
            .env("PATH", augmented_path());
        for (k, v) in extra_env {
            cmd.env(k, v);
        }
        own_process_group(&mut cmd);
        let mut child = cmd
            .spawn()
            .map_err(|e| AcpError::Protocol(format!("failed to spawn `{command}`: {e}")))?;
        let pid = child.id();
        let stdin = child
            .stdin
            .take()
            .ok_or_else(|| AcpError::Protocol("child stdin unavailable".into()))?;
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| AcpError::Protocol("child stdout unavailable".into()))?;
        let tail = Arc::new(Mutex::new(String::new()));
        if let Some(mut stderr) = child.stderr.take() {
            let tail = tail.clone();
            tokio::spawn(async move {
                let mut buf = [0u8; 1024];
                while let Ok(n) = stderr.read(&mut buf).await {
                    if n == 0 {
                        break;
                    }
                    if let Ok(mut t) = tail.lock() {
                        t.push_str(&String::from_utf8_lossy(&buf[..n]));
                        keep_tail(&mut t, STDERR_TAIL_BYTES);
                    }
                }
            });
        }
        Ok(Self {
            child,
            pid,
            stdin,
            lines: BufReader::new(stdout).lines(),
            next_id: 1,
            stderr_tail: tail,
            auth_methods: Vec::new(),
        })
    }

    async fn send(&mut self, value: &Value) -> Result<(), AcpError> {
        let mut line = serde_json::to_string(value)?;
        line.push('\n');
        self.stdin.write_all(line.as_bytes()).await?;
        self.stdin.flush().await?;
        Ok(())
    }

    /// Explain an unexpected EOF with exit status and the agent's stderr.
    async fn disconnect_error(&mut self) -> AcpError {
        let status = tokio::time::timeout(Duration::from_secs(1), self.child.wait()).await;
        // Let the stderr reader drain what the dying process wrote.
        tokio::time::sleep(Duration::from_millis(50)).await;
        let head = match status {
            Ok(Ok(s)) => {
                let (code, sig) = status_parts(&s);
                format!("ACP agent disconnected ({})", exit_description(code, sig))
            }
            _ => "ACP agent disconnected".to_string(),
        };
        let tail = self
            .stderr_tail
            .lock()
            .map(|t| t.trim().to_string())
            .unwrap_or_default();
        AcpError::Protocol(if tail.is_empty() {
            head
        } else {
            format!("{head}: {tail}")
        })
    }

    fn auth_hint(&self) -> Option<String> {
        if self.auth_methods.is_empty() {
            None
        } else {
            Some(self.auth_methods.join("; "))
        }
    }

    /// Send a request and pump messages until its response arrives, serving the agent's
    /// notifications and client-side requests in the meantime.
    async fn call<F: FnMut(SessionUpdate) + Send>(
        &mut self,
        method: &str,
        params: Value,
        ctx: &mut TurnCtx<'_, F>,
        cancel: Option<(&CancellationToken, &str)>,
        timeout: Option<Duration>,
    ) -> Result<Value, AcpError> {
        let id = self.next_id;
        self.next_id += 1;
        let req = JsonRpcRequest::new(id, method, Some(params));
        if let Err(e) = self.send(&serde_json::to_value(&req)?).await {
            // A dead agent surfaces as a broken pipe; the exit status and stderr are the real story.
            return Err(match e {
                AcpError::Io(_) => self.disconnect_error().await,
                other => other,
            });
        }

        let deadline = timeout.map(|d| Instant::now() + d);
        let mut grace_until: Option<Instant> = None;

        loop {
            let cancel_fut = async {
                match (cancel, grace_until) {
                    (Some((token, _)), None) => token.cancelled().await,
                    _ => std::future::pending().await,
                }
            };
            let deadline_fut = async {
                match deadline {
                    Some(d) => tokio::time::sleep_until(d).await,
                    None => std::future::pending().await,
                }
            };
            let grace_fut = async {
                match grace_until {
                    Some(g) => tokio::time::sleep_until(g).await,
                    None => std::future::pending().await,
                }
            };

            let line = tokio::select! {
                l = self.lines.next_line() => l?,
                _ = deadline_fut => return Err(AcpError::Timeout),
                _ = grace_fut => return Err(AcpError::Cancelled),
                _ = cancel_fut => {
                    if let Some((_, sid)) = cancel {
                        let note = json!({
                            "jsonrpc": "2.0",
                            "method": "session/cancel",
                            "params": { "sessionId": sid }
                        });
                        let _ = self.send(&note).await;
                    }
                    grace_until = Some(Instant::now() + CANCEL_GRACE);
                    continue;
                }
            };

            let Some(line) = line else {
                return Err(self.disconnect_error().await);
            };
            let Ok(msg) = serde_json::from_str::<Value>(&line) else {
                continue; // agents may log to stdout; ignore non-JSON lines
            };

            if let Some(m) = msg["method"].as_str() {
                if msg.get("id").is_some() {
                    let req_id = msg["id"].clone();
                    let reply = match ctx.handle_agent_request(m, &msg["params"]).await {
                        Ok(result) => json!({ "jsonrpc": "2.0", "id": req_id, "result": result }),
                        Err((code, message)) => json!({
                            "jsonrpc": "2.0", "id": req_id,
                            "error": { "code": code, "message": message }
                        }),
                    };
                    if let Err(e) = self.send(&reply).await {
                        return Err(match e {
                            AcpError::Io(_) => self.disconnect_error().await,
                            other => other,
                        });
                    }
                } else if m == "session/update" {
                    ctx.apply_update(&msg["params"]);
                }
                continue;
            }

            if msg["id"].as_u64() == Some(id) {
                if grace_until.is_some() {
                    return Err(AcpError::Cancelled);
                }
                if let Some(err) = msg.get("error").filter(|e| !e.is_null()) {
                    let code = err["code"].as_i64().unwrap_or(0);
                    let mut message = err["message"].as_str().unwrap_or("ACP error").to_string();
                    if let Some(name) = err["data"]["errorName"].as_str() {
                        message = format!("{message} ({name})");
                    }
                    if code == ACP_AUTH_REQUIRED {
                        message = match self.auth_hint() {
                            Some(hint) => format!("{message} — authenticate first: {hint}"),
                            None => format!("{message} — authenticate first"),
                        };
                    }
                    return Err(AcpError::Protocol(message));
                }
                return Ok(msg["result"].clone());
            }
        }
    }

    /// Graceful first (close stdin), then bounded SIGTERM → SIGKILL on the whole group.
    async fn shutdown(self) {
        let Conn {
            mut child,
            pid,
            stdin,
            ..
        } = self;
        drop(stdin);
        if tokio::time::timeout(STDIN_CLOSE_GRACE, child.wait())
            .await
            .is_ok()
        {
            signal_group(pid, SIGKILL);
        } else {
            terminate(&mut child, pid).await;
        }
    }
}

fn keep_tail(s: &mut String, max: usize) {
    if s.len() > max {
        let cut = s.len() - max;
        let cut = (cut..s.len())
            .find(|i| s.is_char_boundary(*i))
            .unwrap_or(s.len());
        s.drain(..cut);
    }
}

// ---------------------------------------------------------------------------------------------
// Client-side terminals
// ---------------------------------------------------------------------------------------------

#[derive(Clone, Debug, Default)]
struct TerminalExit {
    exit_code: Option<i32>,
    signal: Option<i32>,
}

struct Terminal {
    pid: Option<u32>,
    /// (retained tail of the output, whether the head was dropped to honour the byte limit)
    output: Arc<Mutex<(String, bool)>>,
    exit_rx: watch::Receiver<Option<TerminalExit>>,
    kill_tx: mpsc::UnboundedSender<()>,
}

fn terminal_exit_json(exit: &TerminalExit) -> Value {
    json!({
        "exitCode": exit.exit_code,
        "signal": exit.signal.map(|s| s.to_string()),
    })
}

fn pipe_into(
    stream: impl AsyncRead + Send + Unpin + 'static,
    output: Arc<Mutex<(String, bool)>>,
    limit: usize,
) {
    tokio::spawn(async move {
        let mut stream = stream;
        let mut buf = [0u8; 4096];
        while let Ok(n) = stream.read(&mut buf).await {
            if n == 0 {
                break;
            }
            if let Ok(mut g) = output.lock() {
                g.0.push_str(&String::from_utf8_lossy(&buf[..n]));
                if g.0.len() > limit {
                    keep_tail(&mut g.0, limit);
                    g.1 = true;
                }
            }
        }
    });
}

// ---------------------------------------------------------------------------------------------
// Turn context: notifications + client-side requests
// ---------------------------------------------------------------------------------------------

struct TurnCtx<'a, F: FnMut(SessionUpdate) + Send> {
    root: &'a Path,
    policy: &'a WritePolicy,
    permissions: &'a dyn PermissionHandler,
    cancel: Option<&'a CancellationToken>,
    on_update: F,
    /// Assistant messages in arrival order; a tool call closes the current one.
    messages: Vec<String>,
    last_key: Option<String>,
    tool_epoch: u64,
    tool_names: HashMap<String, String>,
    terminals: HashMap<String, Terminal>,
    terminal_seq: u64,
}

fn first_str<'v>(v: &'v Value, keys: &[&str]) -> Option<&'v str> {
    keys.iter()
        .find_map(|k| v[*k].as_str())
        .filter(|s| !s.is_empty())
}

/// Compact, human-readable description of what a tool is about to do.
fn tool_call_detail(u: &Value) -> String {
    let raw = &u["rawInput"];
    let command = raw["command"]
        .as_str()
        .map(str::to_owned)
        .or_else(|| {
            raw["command"].as_array().map(|a| {
                a.iter()
                    .filter_map(Value::as_str)
                    .collect::<Vec<_>>()
                    .join(" ")
            })
        })
        .filter(|s| !s.is_empty());
    let detail = command
        .or_else(|| {
            first_str(
                raw,
                &["filePath", "file_path", "path", "pattern", "query", "url"],
            )
            .map(str::to_owned)
        })
        .or_else(|| u["locations"][0]["path"].as_str().map(str::to_owned))
        .or_else(|| u["title"].as_str().map(str::to_owned))
        .unwrap_or_default();
    truncate(&detail, 200)
}

/// One-line outcome of a finished tool call: diff target, first output line, or the title.
fn tool_result_detail(u: &Value) -> String {
    for item in u["content"].as_array().into_iter().flatten() {
        match item["type"].as_str() {
            Some("diff") => {
                if let Some(path) = item["path"].as_str() {
                    return format!("edited {path}");
                }
            }
            Some("content") => {
                if let Some(line) = item["content"]["text"]
                    .as_str()
                    .and_then(|t| t.lines().find(|l| !l.trim().is_empty()))
                {
                    return truncate(line.trim(), 160);
                }
            }
            _ => {}
        }
    }
    truncate(u["title"].as_str().unwrap_or(""), 160)
}

fn truncate(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        s.to_string()
    } else {
        format!("{}…", s.chars().take(max).collect::<String>())
    }
}

impl<'a, F: FnMut(SessionUpdate) + Send> TurnCtx<'a, F> {
    fn new(
        root: &'a Path,
        policy: &'a WritePolicy,
        permissions: &'a dyn PermissionHandler,
        cancel: Option<&'a CancellationToken>,
        on_update: F,
    ) -> Self {
        Self {
            root,
            policy,
            permissions,
            cancel,
            on_update,
            messages: Vec::new(),
            last_key: None,
            tool_epoch: 0,
            tool_names: HashMap::new(),
            terminals: HashMap::new(),
            terminal_seq: 0,
        }
    }

    fn apply_update(&mut self, params: &Value) {
        let u = &params["update"];
        match u["sessionUpdate"].as_str().unwrap_or("") {
            "agent_message_chunk" => {
                let text = u["content"]["text"].as_str().unwrap_or("");
                if text.is_empty() {
                    return;
                }
                let key = format!(
                    "{}#{}",
                    u["messageId"].as_str().unwrap_or(""),
                    self.tool_epoch
                );
                if self.last_key.as_deref() != Some(key.as_str()) {
                    self.messages.push(String::new());
                    self.last_key = Some(key);
                }
                if let Some(m) = self.messages.last_mut() {
                    m.push_str(text);
                }
                (self.on_update)(SessionUpdate::AgentMessageChunk { text: text.into() });
            }
            "agent_thought_chunk" => {
                let text = u["content"]["text"].as_str().unwrap_or("");
                if !text.is_empty() {
                    (self.on_update)(SessionUpdate::AgentThoughtChunk { text: text.into() });
                }
            }
            "tool_call" => {
                let id = u["toolCallId"].as_str().unwrap_or("").to_string();
                let name = u["name"]
                    .as_str()
                    .filter(|s| !s.is_empty())
                    .or_else(|| u["kind"].as_str())
                    .unwrap_or("tool")
                    .to_string();
                self.tool_names.insert(id.clone(), name.clone());
                self.tool_epoch += 1;
                (self.on_update)(SessionUpdate::ToolCall {
                    id,
                    name,
                    detail: tool_call_detail(u),
                });
            }
            "tool_call_update" => {
                let status = u["status"].as_str().unwrap_or("");
                if status == "completed" || status == "failed" {
                    let id = u["toolCallId"].as_str().unwrap_or("").to_string();
                    let name = self
                        .tool_names
                        .get(&id)
                        .cloned()
                        .unwrap_or_else(|| "tool".into());
                    (self.on_update)(SessionUpdate::ToolCallUpdate {
                        id,
                        name,
                        detail: tool_result_detail(u),
                        is_error: status == "failed",
                    });
                }
            }
            "current_mode_update" => {
                if let Some(mode) = u["currentModeId"].as_str() {
                    (self.on_update)(SessionUpdate::CurrentModeUpdate { mode: mode.into() });
                }
            }
            // plan, usage_update, available_commands_update, ...: not surfaced.
            _ => {}
        }
    }

    async fn handle_agent_request(
        &mut self,
        method: &str,
        params: &Value,
    ) -> Result<Value, (i64, String)> {
        match method {
            "session/request_permission" => Ok(self.request_permission(params).await),
            "fs/read_text_file" => {
                let path = params["path"]
                    .as_str()
                    .ok_or((-32602, "path required".to_string()))?;
                let abs = confine(self.root, path).map_err(|e| (-32602, e))?;
                let text = std::fs::read_to_string(&abs).map_err(|e| (-32603, e.to_string()))?;
                let line = params["line"].as_u64().unwrap_or(1).max(1) as usize;
                let limit = params["limit"].as_u64().map(|l| l as usize);
                let content = if line > 1 || limit.is_some() {
                    text.lines()
                        .skip(line - 1)
                        .take(limit.unwrap_or(usize::MAX))
                        .collect::<Vec<_>>()
                        .join("\n")
                } else {
                    text
                };
                Ok(json!({ "content": content }))
            }
            "fs/write_text_file" => {
                let path = params["path"]
                    .as_str()
                    .ok_or((-32602, "path required".to_string()))?;
                let content = params["content"]
                    .as_str()
                    .ok_or((-32602, "content required".to_string()))?;
                let abs = confine(self.root, path).map_err(|e| (-32602, e))?;
                let root = self
                    .root
                    .canonicalize()
                    .map_err(|e| (-32603, e.to_string()))?;
                let rel = abs
                    .strip_prefix(&root)
                    .unwrap_or(&abs)
                    .to_string_lossy()
                    .replace('\\', "/");
                let allowed = match self.policy {
                    WritePolicy::Standard => true,
                    WritePolicy::ReadOnly => false,
                    WritePolicy::ScopedWrite { allowed_globs } => {
                        allowed_globs.iter().any(|g| glob_match(g, &rel))
                    }
                };
                if !allowed {
                    return Err((
                        -32602,
                        format!("write to `{rel}` blocked by host guard for this step"),
                    ));
                }
                if let Some(parent) = abs.parent() {
                    let _ = std::fs::create_dir_all(parent);
                }
                std::fs::write(&abs, content).map_err(|e| (-32603, e.to_string()))?;
                Ok(Value::Null)
            }
            "terminal/create" => self.terminal_create(params),
            "terminal/output" => {
                let t = self.terminal(params)?;
                let (output, truncated) = t.output.lock().map(|g| g.clone()).unwrap_or_default();
                let exit = t.exit_rx.borrow().clone();
                let mut out = json!({ "output": output, "truncated": truncated });
                if let Some(exit) = exit {
                    out["exitStatus"] = terminal_exit_json(&exit);
                }
                Ok(out)
            }
            "terminal/wait_for_exit" => {
                let mut rx = self.terminal(params)?.exit_rx.clone();
                let cancel = self.cancel.cloned();
                loop {
                    if let Some(exit) = rx.borrow().clone() {
                        return Ok(terminal_exit_json(&exit));
                    }
                    tokio::select! {
                        changed = rx.changed() => {
                            if changed.is_err() {
                                return Err((-32603, "terminal closed".into()));
                            }
                        }
                        _ = async {
                            match &cancel {
                                Some(c) => c.cancelled().await,
                                None => std::future::pending().await,
                            }
                        } => return Err((-32800, "cancelled".into())),
                    }
                }
            }
            "terminal/kill" => {
                let _ = self.terminal(params)?.kill_tx.send(());
                Ok(Value::Null)
            }
            "terminal/release" => {
                let id = params["terminalId"].as_str().unwrap_or("");
                if let Some(t) = self.terminals.remove(id) {
                    let _ = t.kill_tx.send(());
                }
                Ok(Value::Null)
            }
            other => Err((-32601, format!("unsupported client method `{other}`"))),
        }
    }

    async fn request_permission(&mut self, params: &Value) -> Value {
        let call = &params["toolCall"];
        let options: Vec<PermissionOption> = params["options"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|o| {
                Some(PermissionOption {
                    option_id: o["optionId"].as_str()?.to_string(),
                    name: o["name"].as_str().unwrap_or("").to_string(),
                    kind: o["kind"].as_str().unwrap_or("").to_string(),
                })
            })
            .collect();
        let detail = {
            let d = tool_call_detail(call);
            if d.is_empty() {
                truncate(&call["rawInput"].to_string(), 400)
            } else {
                d
            }
        };
        let req = PermissionRequest {
            request_id: 0,
            session_id: params["sessionId"].as_str().unwrap_or("").into(),
            tool_name: call["title"]
                .as_str()
                .or_else(|| call["kind"].as_str())
                .unwrap_or("tool")
                .to_string(),
            detail,
            options,
        };
        // Never prompt (or approve) on behalf of a run that is being cancelled.
        let cancelled = PermissionChoice::Behavior(PermissionOutcome::Cancelled);
        let choice = match self.cancel {
            Some(token) => tokio::select! {
                c = self.permissions.decide(&req) => if token.is_cancelled() { cancelled } else { c },
                _ = token.cancelled() => cancelled,
            },
            None => self.permissions.decide(&req).await,
        };
        permission_result(&choice, &req.options)
    }

    fn terminal(&self, params: &Value) -> Result<&Terminal, (i64, String)> {
        let id = params["terminalId"].as_str().unwrap_or("");
        self.terminals
            .get(id)
            .ok_or_else(|| (-32602, format!("unknown terminal `{id}`")))
    }

    fn terminal_create(&mut self, params: &Value) -> Result<Value, (i64, String)> {
        let command = params["command"]
            .as_str()
            .ok_or((-32602, "command required".to_string()))?;
        let args: Vec<String> = params["args"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|a| a.as_str().map(str::to_owned))
            .collect();
        let cwd = match params["cwd"].as_str() {
            Some(c) => confine(self.root, c).map_err(|e| (-32602, e))?,
            None => self.root.to_path_buf(),
        };
        // A bare command string with spaces is a shell line (ACP allows this).
        let (program, argv): (String, Vec<String>) =
            if args.is_empty() && command.contains(char::is_whitespace) {
                ("sh".into(), vec!["-c".into(), command.into()])
            } else {
                (command.into(), args)
            };
        let limit = params["outputByteLimit"]
            .as_u64()
            .map(|l| l as usize)
            .unwrap_or(DEFAULT_TERMINAL_OUTPUT_LIMIT)
            .max(1);
        let mut cmd = Command::new(resolve_command(&program));
        cmd.args(&argv)
            .current_dir(cwd)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .env("PATH", augmented_path());
        for e in params["env"].as_array().into_iter().flatten() {
            if let (Some(n), Some(v)) = (e["name"].as_str(), e["value"].as_str()) {
                cmd.env(n, v);
            }
        }
        own_process_group(&mut cmd);
        let mut child = cmd
            .spawn()
            .map_err(|e| (-32603, format!("failed to spawn `{program}`: {e}")))?;
        let pid = child.id();
        let output = Arc::new(Mutex::new((String::new(), false)));
        if let Some(s) = child.stdout.take() {
            pipe_into(s, output.clone(), limit);
        }
        if let Some(s) = child.stderr.take() {
            pipe_into(s, output.clone(), limit);
        }
        let (exit_tx, exit_rx) = watch::channel(None);
        let (kill_tx, mut kill_rx) = mpsc::unbounded_channel::<()>();
        tokio::spawn(async move {
            let status = tokio::select! {
                s = child.wait() => s.ok(),
                _ = kill_rx.recv() => {
                    terminate(&mut child, pid).await;
                    child.wait().await.ok()
                }
            };
            let (exit_code, signal) = status.as_ref().map(status_parts).unwrap_or((None, None));
            let _ = exit_tx.send(Some(TerminalExit { exit_code, signal }));
        });
        self.terminal_seq += 1;
        let id = format!("term-{}", self.terminal_seq);
        self.terminals.insert(
            id.clone(),
            Terminal {
                pid,
                output,
                exit_rx,
                kill_tx,
            },
        );
        Ok(json!({ "terminalId": id }))
    }

    /// Kill every terminal the agent left running when the turn ends.
    fn cleanup_terminals(&mut self) {
        for (_, t) in self.terminals.drain() {
            let _ = t.kill_tx.send(());
            signal_group(t.pid, SIGKILL);
        }
    }
}

/// Map a host decision onto the option the agent offered (`allow_once`, `reject_once`, ...).
fn permission_result(choice: &PermissionChoice, options: &[PermissionOption]) -> Value {
    let cancelled = json!({ "outcome": { "outcome": "cancelled" } });
    let selected = |id: &str| json!({ "outcome": { "outcome": "selected", "optionId": id } });
    match choice {
        PermissionChoice::Option(id) => {
            if options.iter().any(|o| &o.option_id == id) {
                selected(id)
            } else {
                cancelled
            }
        }
        PermissionChoice::Behavior(outcome) => {
            let preference: &[&str] = match outcome {
                PermissionOutcome::AllowOnce => &["allow_once", "allow_always"],
                PermissionOutcome::AllowAlways => &["allow_always", "allow_once"],
                PermissionOutcome::RejectOnce => &["reject_once", "reject_always"],
                PermissionOutcome::Cancelled => &[],
            };
            preference
                .iter()
                .find_map(|kind| options.iter().find(|o| o.kind == *kind))
                .map(|o| selected(&o.option_id))
                .unwrap_or(cancelled)
        }
    }
}

/// Resolve `raw` inside `root`, rejecting `..` escapes and symlinks that leave the project.
fn confine(root: &Path, raw: &str) -> Result<PathBuf, String> {
    let root = root
        .canonicalize()
        .map_err(|e| format!("project root: {e}"))?;
    let p = Path::new(raw);
    let joined = if p.is_absolute() {
        p.to_path_buf()
    } else {
        root.join(p)
    };
    let mut norm = PathBuf::new();
    for c in joined.components() {
        match c {
            Component::ParentDir => {
                norm.pop();
            }
            Component::CurDir => {}
            other => norm.push(other.as_os_str()),
        }
    }
    let mut anc = norm.as_path();
    while !anc.exists() {
        anc = anc.parent().ok_or_else(|| "invalid path".to_string())?;
    }
    let canon = anc.canonicalize().map_err(|e| e.to_string())?;
    let rest = norm.strip_prefix(anc).map_err(|e| e.to_string())?;
    let full = canon.join(rest);
    if full.starts_with(&root) {
        Ok(full)
    } else {
        Err(format!("path `{raw}` is outside the project root"))
    }
}

#[cfg(test)]
pub(crate) fn tool_call_detail_for_test(u: &Value) -> String {
    tool_call_detail(u)
}

#[cfg(test)]
pub(crate) fn tool_result_detail_for_test(u: &Value) -> String {
    tool_result_detail(u)
}

#[cfg(test)]
pub(crate) fn confine_for_test(root: &Path, raw: &str) -> Result<PathBuf, String> {
    confine(root, raw)
}

// ---------------------------------------------------------------------------------------------
// Session config discovery (category-based, as ACP intends)
// ---------------------------------------------------------------------------------------------

fn init_params() -> Value {
    serde_json::to_value(InitializeParams {
        protocol_version: ACP_PROTOCOL_VERSION,
        client_capabilities: ClientCapabilities::for_turns(),
        client_info: ClientInfo {
            name: "super-agent".into(),
            version: env!("CARGO_PKG_VERSION").into(),
        },
    })
    .unwrap_or_default()
}

/// The select config option of `category` (`model`, `mode`, ...). Agents that omit `category`
/// are matched by `id` instead.
fn find_select<'v>(session: &'v Value, category: &str) -> Option<&'v Value> {
    let all = session["configOptions"].as_array()?;
    let is_select = |o: &&Value| o["type"].as_str().map(|t| t == "select").unwrap_or(true);
    all.iter()
        .filter(is_select)
        .find(|o| o["category"].as_str() == Some(category))
        .or_else(|| {
            all.iter()
                .filter(is_select)
                .find(|o| o["category"].is_null() && o["id"].as_str() == Some(category))
        })
}

fn flatten_choices(options: &Value) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for o in options.as_array().into_iter().flatten() {
        if o["options"].is_array() {
            out.extend(flatten_choices(&o["options"]));
        } else if let Some(v) = o["value"].as_str() {
            out.push((v.to_string(), o["name"].as_str().unwrap_or(v).to_string()));
        }
    }
    out
}

fn parse_models(session: &Value) -> (Vec<ModelChoice>, Option<String>) {
    if let Some(opt) = find_select(session, "model") {
        let models = flatten_choices(&opt["options"])
            .into_iter()
            .map(|(value, name)| ModelChoice { value, name })
            .collect();
        return (models, opt["currentValue"].as_str().map(str::to_owned));
    }
    let mut out = Vec::new();
    for m in session["models"]["availableModels"]
        .as_array()
        .into_iter()
        .flatten()
    {
        if let Some(id) = m["modelId"].as_str() {
            out.push(ModelChoice {
                value: id.into(),
                name: m["name"].as_str().unwrap_or(id).into(),
            });
        }
    }
    (
        out,
        session["models"]["currentModelId"]
            .as_str()
            .map(str::to_owned),
    )
}

fn parse_modes(session: &Value) -> Vec<String> {
    let legacy: Vec<String> = session["modes"]["availableModes"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|m| m["id"].as_str().map(str::to_owned))
        .collect();
    if !legacy.is_empty() {
        return legacy;
    }
    find_select(session, "mode")
        .map(|o| {
            flatten_choices(&o["options"])
                .into_iter()
                .map(|(v, _)| v)
                .collect()
        })
        .unwrap_or_default()
}

fn auth_methods(init: &Value) -> Vec<String> {
    init["authMethods"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|m| {
            m["description"]
                .as_str()
                .or_else(|| m["name"].as_str())
                .map(str::to_owned)
        })
        .collect()
}

fn supports_http_mcp(init: &Value) -> bool {
    init["agentCapabilities"]["mcpCapabilities"]["http"]
        .as_bool()
        .unwrap_or(false)
}

fn mcp_servers_json(servers: &[McpServerSpec], http_ok: bool) -> Vec<Value> {
    servers
        .iter()
        .filter(|s| !s.is_http() || http_ok)
        .map(McpServerSpec::to_acp_json)
        .collect()
}

/// Spawn the agent, open a session and report which models/modes it offers. No prompt is sent.
pub async fn probe_external_agent(
    command: &str,
    args: &[String],
    cwd: &Path,
) -> Result<AgentProbe, AcpError> {
    // Probing must never pop an interactive sign-in (Gemini opens a browser unless told not to).
    let mut conn = Conn::spawn(command, args, cwd, &[("NO_BROWSER", "true")])?;
    let policy = WritePolicy::ReadOnly;
    let deny = DenyAll;
    let mut ctx = TurnCtx::new(cwd, &policy, &deny, None, |_u: SessionUpdate| {});
    let result = async {
        let init = conn
            .call(
                "initialize",
                init_params(),
                &mut ctx,
                None,
                Some(INIT_TIMEOUT),
            )
            .await?;
        conn.auth_methods = auth_methods(&init);
        let session = conn
            .call(
                "session/new",
                json!({ "cwd": cwd.to_string_lossy(), "mcpServers": [] }),
                &mut ctx,
                None,
                Some(NEW_SESSION_TIMEOUT),
            )
            .await;
        let (models, current_model, modes, auth_hint) = match session {
            Ok(session) => {
                let (m, c) = parse_models(&session);
                (m, c, parse_modes(&session), None)
            }
            // An unauthenticated agent is still "installed"; report how to log in instead of failing.
            Err(AcpError::Protocol(msg)) if msg.contains("authenticate first") => (
                Vec::new(),
                None,
                Vec::new(),
                Some(conn.auth_hint().unwrap_or(msg)),
            ),
            Err(e) => return Err(e),
        };
        Ok::<_, AcpError>(AgentProbe {
            agent_name: init["agentInfo"]["name"].as_str().map(str::to_owned),
            agent_version: init["agentInfo"]["version"].as_str().map(str::to_owned),
            models,
            current_model,
            modes,
            auth_hint,
            supports_http_mcp: supports_http_mcp(&init),
        })
    }
    .await;
    conn.shutdown().await;
    result
}

/// Run one prompt turn on an external ACP agent under the Strict Host Guard.
pub async fn run_external_turn<F>(
    turn: ExternalTurn<'_>,
    prompt: String,
    permissions: &dyn PermissionHandler,
    on_update: F,
    cancel: CancellationToken,
) -> Result<TurnOutcome, AcpError>
where
    F: FnMut(SessionUpdate) + Send,
{
    let snapshot = crate::transport::capture_if_enforced(turn.project_root, turn.write_policy)?;
    let mut conn = Conn::spawn(turn.command, turn.args, turn.project_root, &[])?;
    let mut ctx = TurnCtx::new(
        turn.project_root,
        turn.write_policy,
        permissions,
        Some(&cancel),
        on_update,
    );

    let result = drive_turn(&mut conn, &turn, prompt, &mut ctx, &cancel).await;
    ctx.cleanup_terminals();
    conn.shutdown().await;

    // Always enforce, including after errors and cancellation: an agent may have written before failing.
    let guard_report = crate::transport::enforce_if_captured(snapshot, turn.write_policy)?;
    result?;
    let final_text = ctx
        .messages
        .iter()
        .rev()
        .find(|m| !m.trim().is_empty())
        .cloned()
        .unwrap_or_default();
    Ok(TurnOutcome {
        final_text,
        guard_report,
    })
}

async fn set_model<F: FnMut(SessionUpdate) + Send>(
    conn: &mut Conn,
    ctx: &mut TurnCtx<'_, F>,
    session: &Value,
    sid: &str,
    model: &str,
) -> Result<(), AcpError> {
    let reject = |why: String| AcpError::Protocol(format!("agent rejected model `{model}`: {why}"));
    if let Some(opt) = find_select(session, "model") {
        if !flatten_choices(&opt["options"])
            .iter()
            .any(|(v, _)| v == model)
        {
            return Err(reject("not offered by this agent".into()));
        }
        let config_id = opt["id"].as_str().unwrap_or("model");
        conn.call(
            "session/set_config_option",
            json!({ "sessionId": sid, "configId": config_id, "value": model }),
            ctx,
            None,
            Some(INIT_TIMEOUT),
        )
        .await
        .map_err(|e| reject(e.to_string()))?;
        return Ok(());
    }
    if let Some(models) = session["models"]["availableModels"].as_array() {
        if !models.iter().any(|m| m["modelId"].as_str() == Some(model)) {
            return Err(reject("not offered by this agent".into()));
        }
        conn.call(
            "session/set_model",
            json!({ "sessionId": sid, "modelId": model }),
            ctx,
            None,
            Some(INIT_TIMEOUT),
        )
        .await
        .map_err(|e| reject(e.to_string()))?;
        return Ok(());
    }
    Err(reject("this agent does not expose model selection".into()))
}

/// Best effort: the Strict Host Guard is the real enforcement, mode only steers the agent.
/// Applies an ACP session mode. A mode written `!id` is *required*: if the agent does not offer it
/// (or rejects it) the turn fails instead of silently running in whatever mode the agent started in
/// (Claude Code starts in `auto`, which never asks). Plain `id` stays best effort.
async fn set_mode<F: FnMut(SessionUpdate) + Send>(
    conn: &mut Conn,
    ctx: &mut TurnCtx<'_, F>,
    session: &Value,
    sid: &str,
    mode: &str,
) -> Result<(), AcpError> {
    let (mode, required) = match mode.strip_prefix('!') {
        Some(m) => (m, true),
        None => (mode, false),
    };
    let legacy_has = session["modes"]["availableModes"]
        .as_array()
        .map(|a| a.iter().any(|m| m["id"].as_str() == Some(mode)))
        .unwrap_or(false);
    let mut attempt = None;
    if legacy_has {
        attempt = Some(
            conn.call(
                "session/set_mode",
                json!({ "sessionId": sid, "modeId": mode }),
                ctx,
                None,
                Some(INIT_TIMEOUT),
            )
            .await,
        );
    } else if let Some(opt) = find_select(session, "mode") {
        if flatten_choices(&opt["options"])
            .iter()
            .any(|(v, _)| v == mode)
        {
            let config_id = opt["id"].as_str().unwrap_or("mode");
            attempt = Some(
                conn.call(
                    "session/set_config_option",
                    json!({ "sessionId": sid, "configId": config_id, "value": mode }),
                    ctx,
                    None,
                    Some(INIT_TIMEOUT),
                )
                .await,
            );
        }
    }
    match attempt {
        Some(Ok(_)) => Ok(()),
        _ if !required => Ok(()),
        Some(Err(e)) => Err(AcpError::Protocol(format!("agent rejected permission mode `{mode}`: {e}"))),
        None => Err(AcpError::Protocol(format!(
            "agent does not offer permission mode `{mode}`, so the requested approval level cannot be enforced; pick a different approval mode or agent"
        ))),
    }
}

async fn drive_turn<F: FnMut(SessionUpdate) + Send>(
    conn: &mut Conn,
    turn: &ExternalTurn<'_>,
    prompt: String,
    ctx: &mut TurnCtx<'_, F>,
    cancel: &CancellationToken,
) -> Result<(), AcpError> {
    let init = conn
        .call("initialize", init_params(), ctx, None, Some(INIT_TIMEOUT))
        .await?;
    conn.auth_methods = auth_methods(&init);

    let mcp_json = mcp_servers_json(turn.mcp_servers, supports_http_mcp(&init));
    let mut params = json!({
        "cwd": turn.project_root.to_string_lossy(),
        "mcpServers": mcp_json,
    });
    if let Some(meta) = &turn.session_meta {
        params["_meta"] = meta.clone();
    }
    let session = conn
        .call("session/new", params, ctx, None, Some(NEW_SESSION_TIMEOUT))
        .await?;
    let session_opened = Instant::now();
    let sid = session["sessionId"]
        .as_str()
        .ok_or_else(|| AcpError::Protocol("agent returned no sessionId".into()))?
        .to_string();

    if let Some(model) = turn.model.filter(|m| !m.trim().is_empty()) {
        set_model(conn, ctx, &session, &sid, model).await?;
    }
    if let Some(mode) = turn.mode {
        set_mode(conn, ctx, &session, &sid, mode).await?;
    }

    if !mcp_json.is_empty() {
        let ready_at = session_opened + MCP_SETTLE;
        tokio::select! {
            _ = tokio::time::sleep_until(ready_at) => {}
            _ = cancel.cancelled() => return Err(AcpError::Cancelled),
        }
    }

    let result = conn
        .call(
            "session/prompt",
            json!({ "sessionId": sid, "prompt": [{ "type": "text", "text": prompt }] }),
            ctx,
            Some((cancel, &sid)),
            None,
        )
        .await?;

    if let (Some(i), Some(o)) = (
        result["usage"]["inputTokens"].as_u64(),
        result["usage"]["outputTokens"].as_u64(),
    ) {
        (ctx.on_update)(SessionUpdate::Usage {
            input_tokens: i,
            output_tokens: o,
        });
    }
    match result["stopReason"].as_str().unwrap_or("end_turn") {
        "cancelled" => Err(AcpError::Cancelled),
        "refusal" => Err(AcpError::Protocol("agent refused the request".into())),
        _ => Ok(()),
    }
}
