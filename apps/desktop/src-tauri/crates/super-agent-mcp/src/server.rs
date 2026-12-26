//! In-process Loopback Streamable HTTP MCP Server (`127.0.0.1:<ephemeral_port>/mcp`).
//! Authenticated with a per-instance bearer token so local ACP agents can share warm
//! LSP, Hybrid Search, Memory, SpecKit, and Forge capabilities without spawning duplicate processes.

use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::sync::Arc;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::TcpListener;
use tokio::sync::oneshot;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct McpToolInfo {
    pub name: String,
    pub description: String,
    pub input_schema: Value,
}

#[async_trait]
pub trait McpToolHandler: Send + Sync {
    fn list_tools(&self) -> Vec<McpToolInfo>;
    async fn call_tool(&self, name: &str, arguments: Value) -> Result<Value, String>;
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BuiltinMcpStatus {
    pub running: bool,
    pub endpoint: String,
    pub transport: String,
    pub tool_groups: Vec<String>,
}

pub struct LoopbackMcpServer {
    pub addr: std::net::SocketAddr,
    pub token: String,
    shutdown_tx: Option<oneshot::Sender<()>>,
}

impl LoopbackMcpServer {
    pub async fn start(handler: Arc<dyn McpToolHandler>) -> std::io::Result<Self> {
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let addr = listener.local_addr()?;
        let token = generate_session_token(addr.port());
        let expected_auth = format!("Bearer {token}");
        let (tx, mut rx) = oneshot::channel::<()>();

        tokio::spawn(async move {
            loop {
                tokio::select! {
                    _ = &mut rx => break,
                    accept_res = listener.accept() => {
                        let Ok((stream, _)) = accept_res else { break; };
                        let h = Arc::clone(&handler);
                        let auth = expected_auth.clone();
                        tokio::spawn(async move {
                            let _ = handle_http_connection(stream, h, &auth).await;
                        });
                    }
                }
            }
        });

        Ok(Self {
            addr,
            token,
            shutdown_tx: Some(tx),
        })
    }

    pub fn endpoint_url(&self) -> String {
        format!("http://{}/mcp", self.addr)
    }

    pub fn status(&self) -> BuiltinMcpStatus {
        BuiltinMcpStatus {
            running: true,
            endpoint: self.endpoint_url(),
            transport: "Loopback Streamable HTTP + stdio shim".into(),
            tool_groups: vec![
                "lsp".into(),
                "code_search".into(),
                "memory".into(),
                "speckit".into(),
                "forge".into(),
            ],
        }
    }
}

impl Drop for LoopbackMcpServer {
    fn drop(&mut self) {
        if let Some(tx) = self.shutdown_tx.take() {
            let _ = tx.send(());
        }
    }
}

fn generate_session_token(port: u16) -> String {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let seed = format!("super-agent-mcp-{}-{port}-{nanos}", std::process::id());
    let digest = Sha256::digest(seed.as_bytes());
    format!("{:x}", digest)[..32].to_string()
}

async fn handle_http_connection(
    stream: tokio::net::TcpStream,
    handler: Arc<dyn McpToolHandler>,
    expected_auth: &str,
) -> std::io::Result<()> {
    let (read_half, mut write_half) = stream.into_split();
    let mut reader = BufReader::new(read_half);

    let mut request_line = String::new();
    if reader.read_line(&mut request_line).await? == 0 {
        return Ok(());
    }
    let parts: Vec<&str> = request_line.split_whitespace().collect();
    let method = parts.first().copied().unwrap_or("");
    let path = parts.get(1).copied().unwrap_or("");

    let mut content_length: usize = 0;
    let mut auth_header = String::new();
    loop {
        let mut header_line = String::new();
        let n = reader.read_line(&mut header_line).await?;
        if n == 0 || header_line == "\r\n" || header_line == "\n" {
            break;
        }
        if let Some((k, v)) = header_line.split_once(':') {
            let key = k.trim().to_ascii_lowercase();
            let val = v.trim();
            if key == "content-length" {
                content_length = val.parse().unwrap_or(0);
            } else if key == "authorization" {
                auth_header = val.to_string();
            }
        }
    }

    if path == "/mcp" && method != "POST" {
        // Streamable HTTP clients may probe with GET for an SSE stream; we only serve POST.
        return write_http_response(
            &mut write_half,
            "405 Method Not Allowed",
            &json!({"error": "use POST"}).to_string(),
        )
        .await;
    }
    if method != "POST" || path != "/mcp" {
        return write_http_response(
            &mut write_half,
            "404 Not Found",
            &json!({"error": "not found"}).to_string(),
        )
        .await;
    }

    if auth_header != expected_auth {
        return write_http_response(
            &mut write_half,
            "401 Unauthorized",
            &json!({"error": "invalid or missing bearer token"}).to_string(),
        )
        .await;
    }

    let mut body = vec![0u8; content_length.min(1024 * 1024)];
    reader.read_exact(&mut body).await?;

    let req: Value = match serde_json::from_slice(&body) {
        Ok(v) => v,
        Err(e) => {
            return write_http_response(
                &mut write_half,
                "400 Bad Request",
                &json!({"jsonrpc": "2.0", "id": null, "error": {"code": -32700, "message": e.to_string()}}).to_string(),
            )
            .await;
        }
    };

    let id = req.get("id").cloned().unwrap_or(Value::Null);
    let rpc_method = req.get("method").and_then(Value::as_str).unwrap_or("");
    let params = req.get("params").cloned().unwrap_or(Value::Null);

    // JSON-RPC notifications (no id, e.g. `notifications/initialized`) get 202 Accepted and no body.
    if req.get("id").is_none() {
        return write_http_response(&mut write_half, "202 Accepted", "").await;
    }

    let resp = match rpc_method {
        "ping" => json!({ "jsonrpc": "2.0", "id": id, "result": {} }),
        "initialize" => json!({
            "jsonrpc": "2.0",
            "id": id,
            "result": {
                "protocolVersion": "2025-03-26",
                "serverInfo": { "name": "super-agent-mcp", "version": env!("CARGO_PKG_VERSION") },
                "capabilities": { "tools": {} }
            }
        }),
        "tools/list" => {
            let tools: Vec<Value> = handler
                .list_tools()
                .into_iter()
                .map(|t| {
                    json!({
                        "name": t.name,
                        "description": t.description,
                        "inputSchema": t.input_schema
                    })
                })
                .collect();
            json!({
                "jsonrpc": "2.0",
                "id": id,
                "result": { "tools": tools }
            })
        }
        "tools/call" => {
            let tool_name = params.get("name").and_then(Value::as_str).unwrap_or("");
            let args = params
                .get("arguments")
                .cloned()
                .unwrap_or_else(|| json!({}));
            match handler.call_tool(tool_name, args).await {
                Ok(val) => json!({
                    "jsonrpc": "2.0",
                    "id": id,
                    "result": {
                        // Plain strings go through verbatim; anything else is serialized JSON.
                        "content": [{ "type": "text", "text": match &val {
                            Value::String(s) => s.clone(),
                            other => other.to_string(),
                        } }],
                        "isError": false
                    }
                }),
                Err(err) => json!({
                    "jsonrpc": "2.0",
                    "id": id,
                    "result": {
                        "content": [{ "type": "text", "text": err }],
                        "isError": true
                    }
                }),
            }
        }
        _ => json!({
            "jsonrpc": "2.0",
            "id": id,
            "error": { "code": -32601, "message": format!("method not found: {rpc_method}") }
        }),
    };

    write_http_response(&mut write_half, "200 OK", &resp.to_string()).await
}

async fn write_http_response(
    write_half: &mut tokio::net::tcp::OwnedWriteHalf,
    status: &str,
    body: &str,
) -> std::io::Result<()> {
    let raw = format!(
        "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    write_half.write_all(raw.as_bytes()).await?;
    write_half.flush().await
}
