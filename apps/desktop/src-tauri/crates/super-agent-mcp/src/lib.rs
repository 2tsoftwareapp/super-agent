//! super-agent-mcp: In-process Loopback Streamable HTTP MCP server + external `.super-agent/mcp.json` loader.

pub mod external;
pub mod server;

pub use external::{
    evaluate_external_mcp_status, is_write_tool, load_external_mcp_configs, ExternalMcpEntry,
    ExternalMcpStatus, McpToolPolicy,
};
pub use server::{BuiltinMcpStatus, LoopbackMcpServer, McpToolHandler, McpToolInfo};

#[cfg(test)]
mod tests {
    use super::*;
    use async_trait::async_trait;
    use serde_json::{json, Value};
    use std::fs;
    use std::sync::Arc;
    use tempfile::tempdir;

    struct EchoHandler;

    #[async_trait]
    impl McpToolHandler for EchoHandler {
        fn list_tools(&self) -> Vec<McpToolInfo> {
            vec![McpToolInfo {
                name: "lsp_references".into(),
                description: "Find symbol references".into(),
                input_schema: json!({"type": "object"}),
            }]
        }

        async fn call_tool(&self, name: &str, arguments: Value) -> Result<Value, String> {
            if name == "lsp_references" {
                Ok(json!({"symbol": arguments["symbol"], "hits": 4}))
            } else {
                Err(format!("unknown tool {name}"))
            }
        }
    }

    #[tokio::test]
    async fn loopback_mcp_rejects_missing_token_and_serves_authenticated_rpc() {
        let srv = LoopbackMcpServer::start(Arc::new(EchoHandler))
            .await
            .unwrap();
        let client = reqwest::Client::new();

        // 1. Missing bearer token MUST be rejected with 401
        let unauth = client
            .post(srv.endpoint_url())
            .json(&json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list"}))
            .send()
            .await
            .unwrap();
        assert_eq!(unauth.status(), 401);

        // 2. Authenticated tools/list returns registered tools
        let list_resp: Value = client
            .post(srv.endpoint_url())
            .bearer_auth(&srv.token)
            .json(&json!({"jsonrpc": "2.0", "id": 2, "method": "tools/list"}))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(list_resp["result"]["tools"][0]["name"], "lsp_references");

        // 3. Authenticated tools/call executes handler
        let call_resp: Value = client
            .post(srv.endpoint_url())
            .bearer_auth(&srv.token)
            .json(&json!({
                "jsonrpc": "2.0",
                "id": 3,
                "method": "tools/call",
                "params": { "name": "lsp_references", "arguments": { "symbol": "refresh" } }
            }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(call_resp["result"]["isError"], false);
        let text = call_resp["result"]["content"][0]["text"].as_str().unwrap();
        assert!(text.contains("\"hits\":4"));
    }

    #[test]
    fn external_mcp_json_loads_without_secrets_and_reports_missing_env() {
        let dir = tempdir().unwrap();
        let cfg_dir = dir.path().join(".super-agent");
        fs::create_dir_all(&cfg_dir).unwrap();
        fs::write(
            cfg_dir.join("mcp.json"),
            r#"{
              "servers": {
                "sentry": {
                  "url": "https://mcp.sentry.dev/mcp",
                  "required_env": ["SENTRY_AUTH_TOKEN"],
                  "policy": "read-only"
                },
                "postgres": {
                  "command": "npx",
                  "args": ["-y", "@modelcontextprotocol/server-postgres"],
                  "required_env": ["PG_READONLY_URL"]
                }
              }
            }"#,
        )
        .unwrap();

        let entries = load_external_mcp_configs(dir.path());
        assert_eq!(entries.len(), 2);

        let statuses = evaluate_external_mcp_status(&entries, |k| k == "SENTRY_AUTH_TOKEN");
        let sentry = statuses.iter().find(|s| s.name == "sentry").unwrap();
        assert!(sentry.ready);
        assert_eq!(sentry.policy, McpToolPolicy::ReadOnly);

        let pg = statuses.iter().find(|s| s.name == "postgres").unwrap();
        assert!(!pg.ready);
        assert_eq!(pg.missing_env, vec!["PG_READONLY_URL"]);
    }

    #[test]
    fn write_tool_classifier_distinguishes_reads_from_mutations() {
        assert!(is_write_tool("create_issue"));
        assert!(is_write_tool("submit_review"));
        assert!(is_write_tool("post_comment"));
        assert!(!is_write_tool("get_pr_diff"));
        assert!(!is_write_tool("list_issues"));
        assert!(!is_write_tool("lsp_references"));
    }

    #[tokio::test]
    async fn loopback_mcp_handles_notifications_ping_and_plain_string_results() {
        struct Text;
        #[async_trait]
        impl McpToolHandler for Text {
            fn list_tools(&self) -> Vec<McpToolInfo> {
                vec![]
            }
            async fn call_tool(&self, _: &str, _: Value) -> Result<Value, String> {
                Ok(Value::String("plain text".into()))
            }
        }
        let srv = LoopbackMcpServer::start(Arc::new(Text)).await.unwrap();
        let client = reqwest::Client::new();
        let note = client
            .post(srv.endpoint_url())
            .bearer_auth(&srv.token)
            .json(&json!({"jsonrpc": "2.0", "method": "notifications/initialized"}))
            .send()
            .await
            .unwrap();
        assert_eq!(note.status(), 202);
        assert!(note.text().await.unwrap().is_empty());

        let ping: Value = client
            .post(srv.endpoint_url())
            .bearer_auth(&srv.token)
            .json(&json!({"jsonrpc": "2.0", "id": 1, "method": "ping"}))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(ping["result"], json!({}));

        let call: Value = client
            .post(srv.endpoint_url())
            .bearer_auth(&srv.token)
            .json(&json!({"jsonrpc": "2.0", "id": 2, "method": "tools/call", "params": {"name": "x"}}))
            .send().await.unwrap().json().await.unwrap();
        assert_eq!(call["result"]["content"][0]["text"], "plain text");

        let get = client
            .get(srv.endpoint_url())
            .bearer_auth(&srv.token)
            .send()
            .await
            .unwrap();
        assert_eq!(get.status(), 405);
    }
}
