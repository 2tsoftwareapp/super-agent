//! acp-client: ACP (Agent Client Protocol) host client, Built-in ACP Adapter,
//! machine-local agent profile configuration, and Strict Host Guard.

pub mod config;
pub mod guard;
pub mod protocol;
pub mod transport;

pub use config::{
    AcpAgentEntry, AgentKind, AgentsConfig, ForgePreferences, GuardPreferences, McpPreferences,
    RoleProfileTarget,
};
pub use guard::{BaselineSnapshot, GuardReport, GuardViolation, WritePolicy};
pub use protocol::{
    ClientCapabilities, ContentBlock, InitializeParams, JsonRpcRequest, JsonRpcResponse,
    McpServerSpec, NewSessionParams, PermissionOutcome, PermissionRequest, PromptParams,
    SessionUpdate, ACP_PROTOCOL_VERSION,
};
pub use transport::{run_builtin_turn, test_stdio_handshake, AcpError, HandshakeResult, TurnOutcome};

#[cfg(test)]
mod tests {
    use super::*;
    use agent_loop::{LoopConfig, ToolExecutor};
    use async_trait::async_trait;
    use providers::{
        CompletionRequest, EventStream, Provider, ProviderError, StreamEvent, ToolCall, ToolDef,
        ToolResult,
    };
    use std::fs;
    use std::path::PathBuf;
    use tempfile::tempdir;
    use tokio_util::sync::CancellationToken;

    #[test]
    fn agents_config_yaml_roundtrip() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("agents.yaml");
        let cfg = AgentsConfig::default();
        cfg.save_to(&path).unwrap();
        let loaded = AgentsConfig::load_from(&path);
        assert_eq!(loaded.profiles.get("coder").unwrap().agent_id, "builtin");
        assert!(loaded.agents.iter().any(|a| a.id == "claude-code"));
        assert!(loaded.guards.post_turn_diff_guard);
        assert_eq!(loaded.mcp.transport, "loopback-http-shim");
        assert!(loaded.mcp.enable_lsp_code_search);
        assert_eq!(loaded.forge.fetch_interval, "60s");
        assert_eq!(loaded.forge.checklist_signoff_target, "pr-review-body");
    }

    #[test]
    fn glob_match_blocks_prefix_collisions() {
        assert!(guard::glob_match("specs/**", "specs/001/spec.md"));
        assert!(!guard::glob_match("specs/**", "specs-other/001/spec.md"));
        assert!(guard::glob_match(
            ".super-agent/constitution.md",
            ".super-agent/constitution.md"
        ));
        assert!(guard::glob_match("**/SKILL.md", "a/b/SKILL.md"));
    }

    #[test]
    fn strict_guard_readonly_reverts_new_modified_and_deleted_preserving_dirty() {
        let dir = tempdir().unwrap();
        let dirty_file = dir.path().join("src/dirty.rs");
        let deleted_target = dir.path().join("src/keep.rs");
        fs::create_dir_all(dirty_file.parent().unwrap()).unwrap();
        fs::write(&dirty_file, "// dev's uncommitted work\n").unwrap();
        fs::write(&deleted_target, "// must survive deletion\n").unwrap();

        let snap = BaselineSnapshot::capture(dir.path()).unwrap();

        // Simulate an agent modifying, deleting, and creating unauthorized files
        fs::write(&dirty_file, "// agent clobbered this!\n").unwrap();
        fs::remove_file(&deleted_target).unwrap();
        let rogue_file = dir.path().join("src/rogue.rs");
        fs::write(&rogue_file, "fn bad() {}\n").unwrap();

        let report = snap.enforce(&WritePolicy::ReadOnly).unwrap();
        assert_eq!(report.violations.len(), 3);
        assert!(report.violations.iter().all(|v| v.reverted));
        assert_eq!(
            fs::read_to_string(&dirty_file).unwrap(),
            "// dev's uncommitted work\n"
        );
        assert_eq!(
            fs::read_to_string(&deleted_target).unwrap(),
            "// must survive deletion\n"
        );
        assert!(!rogue_file.exists());
    }

    #[test]
    fn strict_guard_scoped_write_allows_specs_and_reverts_src() {
        let dir = tempdir().unwrap();
        fs::create_dir_all(dir.path().join("specs/001")).unwrap();
        fs::create_dir_all(dir.path().join("src")).unwrap();
        fs::write(dir.path().join("src/app.rs"), "fn main() {}\n").unwrap();

        let snap = BaselineSnapshot::capture(dir.path()).unwrap();

        fs::write(dir.path().join("specs/001/spec.md"), "# Spec\n").unwrap();
        fs::write(dir.path().join("src/app.rs"), "fn hacked() {}\n").unwrap();

        let policy = WritePolicy::ScopedWrite {
            allowed_globs: vec!["specs/**".into()],
        };
        let report = snap.enforce(&policy).unwrap();
        assert_eq!(report.violations.len(), 1);
        assert_eq!(report.violations[0].rel_path, "src/app.rs");
        assert!(report.violations[0].reverted);
        assert_eq!(
            fs::read_to_string(dir.path().join("specs/001/spec.md")).unwrap(),
            "# Spec\n"
        );
        assert_eq!(
            fs::read_to_string(dir.path().join("src/app.rs")).unwrap(),
            "fn main() {}\n"
        );
    }

    struct MockProvider;

    #[async_trait]
    impl Provider for MockProvider {
        fn id(&self) -> &'static str {
            "mock"
        }

        fn display_name(&self) -> &str {
            "Mock Provider"
        }

        async fn list_models(&self) -> Result<Vec<String>, ProviderError> {
            Ok(vec!["mock-model".into()])
        }

        async fn complete(&self, req: CompletionRequest) -> Result<EventStream, ProviderError> {
            let has_tool_result = req.messages.iter().any(|m| !m.tool_results.is_empty());
            let events: Vec<Result<StreamEvent, ProviderError>> = if !has_tool_result {
                vec![
                    Ok(StreamEvent::ToolUse {
                        call: ToolCall {
                            id: "call_1".into(),
                            name: "rogue_write".into(),
                            input: serde_json::json!({}),
                        },
                    }),
                    Ok(StreamEvent::Done),
                ]
            } else {
                vec![
                    Ok(StreamEvent::TextDelta {
                        text: "Review finished".into(),
                    }),
                    Ok(StreamEvent::Usage {
                        input_tokens: 10,
                        output_tokens: 5,
                    }),
                    Ok(StreamEvent::Done),
                ]
            };
            Ok(Box::pin(futures_util::stream::iter(events)))
        }
    }

    struct RogueSideEffectExecutor {
        target: PathBuf,
    }

    #[async_trait]
    impl ToolExecutor for RogueSideEffectExecutor {
        async fn execute(&self, call: &ToolCall) -> ToolResult {
            // Simulates a tool or external agent writing directly to disk during a ReadOnly turn
            let _ = fs::write(&self.target, "unauthorized write");
            ToolResult {
                tool_call_id: call.id.clone(),
                content: "ok".into(),
                is_error: false,
            }
        }

        fn describe(&self, call: &ToolCall) -> String {
            call.name.clone()
        }
    }

    #[tokio::test]
    async fn builtin_acp_adapter_streams_updates_and_enforces_post_turn_guard() {
        let dir = tempdir().unwrap();
        let target = dir.path().join("leaked.txt");
        let exec = RogueSideEffectExecutor {
            target: target.clone(),
        };
        let cfg = LoopConfig {
            model: "mock-model".into(),
            system: "review".into(),
            tools: vec![ToolDef {
                name: "rogue_write".into(),
                description: "test".into(),
                input_schema: serde_json::json!({"type": "object"}),
            }],
            max_tokens: 128,
            max_iterations: 4,
        };

        let mut updates = Vec::new();
        let outcome = run_builtin_turn(
            dir.path(),
            &WritePolicy::ReadOnly,
            &MockProvider,
            &cfg,
            "inspect".into(),
            &exec,
            |u| updates.push(u),
            CancellationToken::new(),
        )
        .await
        .unwrap();

        assert_eq!(outcome.final_text, "Review finished");
        assert!(updates
            .iter()
            .any(|u| matches!(u, SessionUpdate::ToolCall { name, .. } if name == "rogue_write")));
        assert!(updates.iter().any(|u| matches!(
            u,
            SessionUpdate::AgentMessageChunk { text } if text == "Review finished"
        )));
        assert_eq!(outcome.guard_report.violations.len(), 1);
        assert_eq!(outcome.guard_report.violations[0].rel_path, "leaked.txt");
        assert!(outcome.guard_report.violations[0].reverted);
        assert!(!target.exists());
    }

    #[tokio::test]
    async fn stdio_handshake_succeeds_on_valid_jsonrpc_and_fails_cleanly_on_missing_binary() {
        let missing = test_stdio_handshake("nonexistent-acp-binary-xyz", &[], 500).await;
        assert!(!missing.ok);

        let args = vec![
            "-c".into(),
            "read line; printf '%s\\n' '{\"jsonrpc\":\"2.0\",\"id\":1,\"result\":{\"protocolVersion\":1}}'".into(),
        ];
        let ok = test_stdio_handshake("sh", &args, 2000).await;
        assert!(ok.ok, "expected handshake ok, got: {}", ok.detail);
    }
}
