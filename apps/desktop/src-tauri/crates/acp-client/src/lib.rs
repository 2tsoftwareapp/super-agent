//! acp-client: ACP (Agent Client Protocol) host client, Built-in ACP Adapter,
//! machine-local agent profile configuration, and Strict Host Guard.

pub mod config;
pub mod external;
pub mod guard;
pub mod protocol;
pub mod transport;

pub use config::{
    augmented_path, AcpAgentEntry, AgentKind, AgentsConfig, ForgePreferences, GuardPreferences,
    McpPreferences, ModelRef, RoleProfileTarget, StepPreset,
};
pub use external::{
    probe_external_agent, run_external_turn, AgentProbe, DenyAll, ExternalTurn, ModelChoice,
    PermissionHandler,
};
pub use guard::{BaselineSnapshot, GuardReport, GuardViolation, WritePolicy};
pub use protocol::{
    ClientCapabilities, ContentBlock, InitializeParams, JsonRpcRequest, JsonRpcResponse,
    McpServerSpec, NewSessionParams, PermissionChoice, PermissionOption, PermissionOutcome,
    PermissionRequest, PromptParams, SessionUpdate, ACP_PROTOCOL_VERSION,
};
pub use transport::{
    run_builtin_turn, test_stdio_handshake, AcpError, HandshakeResult, TurnOutcome,
};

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
    use std::path::{Path, PathBuf};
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

    // ---- External ACP host (fake agents are small POSIX shell scripts) ----

    const FAKE_HEAD: &str = r#"
read l; printf '%s\n' '{"jsonrpc":"2.0","id":1,"result":{"protocolVersion":1,"agentInfo":{"name":"Fake","version":"1"}}}'
read l; printf '%s\n' '{"jsonrpc":"2.0","id":2,"result":{"sessionId":"s1","configOptions":[{"id":"model","type":"select","currentValue":"a/x","options":[{"value":"a/x","name":"X"},{"group":"g","name":"G","options":[{"value":"b/y","name":"Y"}]}]},{"id":"mode","type":"select","currentValue":"build","options":[{"value":"build","name":"Build"},{"value":"plan","name":"Plan"}]}]}}'
"#;

    fn sh_args(script: &str) -> Vec<String> {
        vec!["-c".into(), script.into()]
    }

    struct Recorder {
        seen: std::sync::Mutex<Vec<String>>,
        answer: PermissionChoice,
    }

    #[async_trait]
    impl PermissionHandler for Recorder {
        async fn decide(&self, req: &PermissionRequest) -> PermissionChoice {
            self.seen.lock().unwrap().push(req.tool_name.clone());
            self.answer.clone()
        }
    }

    #[tokio::test]
    async fn external_turn_streams_picks_last_message_and_reverts_rogue_writes() {
        let dir = tempdir().unwrap();
        fs::write(dir.path().join("keep.txt"), "orig").unwrap();
        // Agent: set model (id 3), set mode (id 4), prompt (id 5); writes a rogue file with its own tools.
        let script = format!(
            r#"{FAKE_HEAD}
read l; printf '%s\n' '{{"jsonrpc":"2.0","id":3,"result":{{}}}}'
read l; printf '%s\n' '{{"jsonrpc":"2.0","id":4,"result":{{}}}}'
read l
printf '%s\n' '{{"jsonrpc":"2.0","method":"session/update","params":{{"update":{{"sessionUpdate":"agent_message_chunk","messageId":"m1","content":{{"type":"text","text":"let me look"}}}}}}}}'
printf '%s\n' '{{"jsonrpc":"2.0","method":"session/update","params":{{"update":{{"sessionUpdate":"tool_call","toolCallId":"t1","name":"shell","title":"shell","kind":"execute"}}}}}}'
echo leaked > rogue.txt; echo changed > keep.txt
printf '%s\n' '{{"jsonrpc":"2.0","method":"session/update","params":{{"update":{{"sessionUpdate":"tool_call_update","toolCallId":"t1","status":"completed","title":"echo leaked"}}}}}}'
printf '%s\n' '{{"jsonrpc":"2.0","method":"session/update","params":{{"update":{{"sessionUpdate":"agent_message_chunk","messageId":"m2","content":{{"type":"text","text":"FINAL "}}}}}}}}'
printf '%s\n' '{{"jsonrpc":"2.0","method":"session/update","params":{{"update":{{"sessionUpdate":"agent_message_chunk","messageId":"m2","content":{{"type":"text","text":"ARTIFACT"}}}}}}}}'
printf '%s\n' '{{"jsonrpc":"2.0","id":5,"result":{{"stopReason":"end_turn","usage":{{"inputTokens":7,"outputTokens":3}}}}}}'
"#
        );
        let args = sh_args(&script);
        let policy = WritePolicy::ReadOnly;
        let mut updates = Vec::new();
        let outcome = run_external_turn(
            ExternalTurn {
                command: "sh",
                args: &args,
                project_root: dir.path(),
                model: Some("b/y"),
                mode: Some("plan"),
                session_meta: None,
                write_policy: &policy,
                mcp_servers: &[],
            },
            "do it".into(),
            &DenyAll,
            |u| updates.push(u),
            CancellationToken::new(),
        )
        .await
        .unwrap();

        assert_eq!(outcome.final_text, "FINAL ARTIFACT");
        assert!(updates
            .iter()
            .any(|u| matches!(u, SessionUpdate::ToolCall { name, .. } if name == "shell")));
        assert!(updates.iter().any(
            |u| matches!(u, SessionUpdate::AgentMessageChunk { text } if text == "let me look")
        ));
        assert!(updates.iter().any(|u| matches!(
            u,
            SessionUpdate::ToolCallUpdate { name, detail, is_error: false, .. }
                if name == "shell" && detail == "echo leaked"
        )));
        assert!(updates.iter().any(|u| matches!(
            u,
            SessionUpdate::Usage {
                input_tokens: 7,
                output_tokens: 3
            }
        )));
        assert_eq!(outcome.guard_report.violations.len(), 2);
        assert!(!dir.path().join("rogue.txt").exists());
        assert_eq!(
            fs::read_to_string(dir.path().join("keep.txt")).unwrap(),
            "orig"
        );
    }

    #[tokio::test]
    async fn external_turn_answers_permission_and_confines_fs_writes() {
        let dir = tempdir().unwrap();
        let script = format!(
            r#"{FAKE_HEAD}
read l
printf '%s\n' '{{"jsonrpc":"2.0","id":"p1","method":"session/request_permission","params":{{"sessionId":"s1","toolCall":{{"title":"edit file","kind":"edit","rawInput":{{"path":"a"}}}},"options":[{{"optionId":"opt-no","name":"No","kind":"reject_once"}},{{"optionId":"opt-yes","name":"Yes","kind":"allow_once"}}]}}}}'
read r1
case "$r1" in *opt-yes*) echo yes > saw_allow.txt;; esac
printf '%s\n' '{{"jsonrpc":"2.0","id":"w1","method":"fs/write_text_file","params":{{"path":"../escape.txt","content":"x"}}}}'
read r2
case "$r2" in *outside*) echo blocked > saw_escape_block.txt;; esac
printf '%s\n' '{{"jsonrpc":"2.0","id":"w2","method":"fs/write_text_file","params":{{"path":"inside.txt","content":"hello"}}}}'
read r3
printf '%s\n' '{{"jsonrpc":"2.0","id":3,"result":{{"stopReason":"end_turn"}}}}'
"#
        );
        let args = sh_args(&script);
        let policy = WritePolicy::Standard;
        let handler = Recorder {
            seen: Default::default(),
            answer: PermissionChoice::Behavior(PermissionOutcome::AllowOnce),
        };
        run_external_turn(
            ExternalTurn {
                command: "sh",
                args: &args,
                project_root: dir.path(),
                model: None,
                mode: None,
                session_meta: None,
                write_policy: &policy,
                mcp_servers: &[],
            },
            "go".into(),
            &handler,
            |_| {},
            CancellationToken::new(),
        )
        .await
        .unwrap();

        assert_eq!(handler.seen.lock().unwrap().as_slice(), ["edit file"]);
        assert!(
            dir.path().join("saw_allow.txt").exists(),
            "host must map AllowOnce to the allow_once option id"
        );
        assert!(
            dir.path().join("saw_escape_block.txt").exists(),
            "path escapes must be rejected"
        );
        assert!(!dir.path().parent().unwrap().join("escape.txt").exists());
        assert_eq!(
            fs::read_to_string(dir.path().join("inside.txt")).unwrap(),
            "hello"
        );
    }

    #[tokio::test]
    async fn external_turn_readonly_policy_rejects_fs_write_and_cancel_sends_session_cancel() {
        let dir = tempdir().unwrap();
        let script = format!(
            r#"{FAKE_HEAD}
read l
printf '%s\n' '{{"jsonrpc":"2.0","id":"w1","method":"fs/write_text_file","params":{{"path":"nope.txt","content":"x"}}}}'
read r1
case "$r1" in *blocked*) echo seen > /dev/null;; esac
read c
case "$c" in *session/cancel*) printf '%s\n' '{{"jsonrpc":"2.0","id":3,"result":{{"stopReason":"cancelled"}}}}';; esac
"#
        );
        let args = sh_args(&script);
        let policy = WritePolicy::ReadOnly;
        let cancel = CancellationToken::new();
        let c2 = cancel.clone();
        tokio::spawn(async move {
            tokio::time::sleep(std::time::Duration::from_millis(600)).await;
            c2.cancel();
        });
        let started = std::time::Instant::now();
        let res = run_external_turn(
            ExternalTurn {
                command: "sh",
                args: &args,
                project_root: dir.path(),
                model: None,
                mode: None,
                session_meta: None,
                write_policy: &policy,
                mcp_servers: &[],
            },
            "go".into(),
            &DenyAll,
            |_| {},
            cancel,
        )
        .await;
        assert!(matches!(res, Err(AcpError::Cancelled)), "got {res:?}");
        assert!(
            started.elapsed() < std::time::Duration::from_secs(4),
            "agent must honour session/cancel before the grace timeout"
        );
        assert!(!dir.path().join("nope.txt").exists());
    }

    #[tokio::test]
    async fn external_turn_surfaces_agent_errors_and_missing_binary() {
        let dir = tempdir().unwrap();
        let policy = WritePolicy::ReadOnly;
        let script = format!(
            r#"{FAKE_HEAD}
read l
printf '%s\n' '{{"jsonrpc":"2.0","id":3,"error":{{"code":-32603,"message":"Free usage limit reached","data":{{"errorName":"provider.free-limit"}}}}}}'
"#
        );
        let args = sh_args(&script);
        let err = run_external_turn(
            ExternalTurn {
                command: "sh",
                args: &args,
                project_root: dir.path(),
                model: None,
                mode: None,
                session_meta: None,
                write_policy: &policy,
                mcp_servers: &[],
            },
            "go".into(),
            &DenyAll,
            |_| {},
            CancellationToken::new(),
        )
        .await
        .unwrap_err()
        .to_string();
        assert!(
            err.contains("Free usage limit reached") && err.contains("provider.free-limit"),
            "{err}"
        );

        let none: Vec<String> = vec![];
        let err = run_external_turn(
            ExternalTurn {
                command: "nonexistent-acp-binary-xyz",
                args: &none,
                project_root: dir.path(),
                model: None,
                mode: None,
                session_meta: None,
                write_policy: &policy,
                mcp_servers: &[],
            },
            "go".into(),
            &DenyAll,
            |_| {},
            CancellationToken::new(),
        )
        .await
        .unwrap_err()
        .to_string();
        assert!(err.contains("failed to spawn"), "{err}");
    }

    #[tokio::test]
    async fn probe_lists_models_flattening_groups_and_modes() {
        let dir = tempdir().unwrap();
        let args = sh_args(FAKE_HEAD);
        let probe = probe_external_agent("sh", &args, dir.path()).await.unwrap();
        assert_eq!(probe.agent_name.as_deref(), Some("Fake"));
        assert_eq!(probe.current_model.as_deref(), Some("a/x"));
        assert_eq!(
            probe
                .models
                .iter()
                .map(|m| m.value.as_str())
                .collect::<Vec<_>>(),
            ["a/x", "b/y"]
        );
        assert_eq!(probe.modes, ["build", "plan"]);
    }

    fn http_mcp() -> Vec<McpServerSpec> {
        vec![McpServerSpec::http(
            "super-agent",
            "http://127.0.0.1:9/mcp",
            vec![("Authorization".into(), "Bearer tok".into())],
        )]
    }

    async fn run_simple(
        dir: &Path,
        script: &str,
        mcp: &[McpServerSpec],
        policy: &WritePolicy,
        handler: &dyn PermissionHandler,
    ) -> Result<TurnOutcome, AcpError> {
        let args = sh_args(script);
        run_external_turn(
            ExternalTurn {
                command: "sh",
                args: &args,
                project_root: dir,
                model: None,
                mode: None,
                session_meta: None,
                write_policy: policy,
                mcp_servers: mcp,
            },
            "go".into(),
            handler,
            |_| {},
            CancellationToken::new(),
        )
        .await
    }

    #[tokio::test]
    async fn session_new_preserves_standard_params_and_omits_absent_meta() {
        use serde_json::{json, Value};

        let dir = tempdir().unwrap();
        let args = sh_args(&format!(
            r#"{FAKE_HEAD}
printf '%s\n' "$l" > new.json
read l; printf '%s\n' '{{"jsonrpc":"2.0","id":3,"result":{{"stopReason":"end_turn"}}}}'
"#
        ));
        let meta = json!({"claudeCode": {"options": {"disallowedTools": ["Bash(curl:*)"]}}});
        for session_meta in [Some(meta), None] {
            run_external_turn(
                ExternalTurn {
                    command: "sh",
                    args: &args,
                    project_root: dir.path(),
                    model: None,
                    mode: None,
                    session_meta: session_meta.clone(),
                    write_policy: &WritePolicy::Standard,
                    mcp_servers: &[],
                },
                "go".into(),
                &DenyAll,
                |_| {},
                CancellationToken::new(),
            )
            .await
            .unwrap();
            let request: Value =
                serde_json::from_slice(&fs::read(dir.path().join("new.json")).unwrap()).unwrap();
            assert_eq!(request["method"], "session/new");
            assert_eq!(request["params"]["cwd"], json!(dir.path()));
            assert_eq!(request["params"]["mcpServers"], json!([]));
            assert_eq!(request["params"].get("_meta"), session_meta.as_ref());
        }
    }

    #[tokio::test]
    async fn model_and_mode_are_selected_by_category_using_the_options_own_id() {
        let dir = tempdir().unwrap();
        let script = r#"
read l; printf '%s\n' '{"jsonrpc":"2.0","id":1,"result":{"protocolVersion":1}}'
read l; printf '%s\n' '{"jsonrpc":"2.0","id":2,"result":{"sessionId":"s1","configOptions":[{"id":"brain","category":"model","type":"select","currentValue":"m1","options":[{"value":"m1","name":"M1"},{"value":"m2","name":"M2"}]},{"id":"persona","category":"mode","type":"select","currentValue":"build","options":[{"value":"build","name":"B"},{"value":"plan","name":"P"}]},{"id":"effort","category":"thought_level","type":"select","currentValue":"low","options":[{"value":"low","name":"L"}]}]}}'
read l; echo "$l" > model_req.txt; printf '%s\n' '{"jsonrpc":"2.0","id":3,"result":{}}'
read l; echo "$l" > mode_req.txt; printf '%s\n' '{"jsonrpc":"2.0","id":4,"result":{}}'
read l; printf '%s\n' '{"jsonrpc":"2.0","id":5,"result":{"stopReason":"end_turn"}}'
"#;
        let args = sh_args(script);
        let policy = WritePolicy::Standard;
        run_external_turn(
            ExternalTurn {
                command: "sh",
                args: &args,
                project_root: dir.path(),
                model: Some("m2"),
                mode: Some("plan"),
                session_meta: None,
                write_policy: &policy,
                mcp_servers: &[],
            },
            "go".into(),
            &DenyAll,
            |_| {},
            CancellationToken::new(),
        )
        .await
        .unwrap();
        let model_req = fs::read_to_string(dir.path().join("model_req.txt")).unwrap();
        assert!(
            model_req.contains(r#""configId":"brain""#) && model_req.contains(r#""value":"m2""#),
            "{model_req}"
        );
        let mode_req = fs::read_to_string(dir.path().join("mode_req.txt")).unwrap();
        assert!(
            mode_req.contains(r#""configId":"persona""#) && mode_req.contains(r#""value":"plan""#),
            "{mode_req}"
        );

        // A model the agent doesn't offer is rejected before any prompt is sent.
        let err = run_external_turn(
            ExternalTurn {
                command: "sh",
                args: &args,
                project_root: dir.path(),
                model: Some("nope"),
                mode: None,
                session_meta: None,
                write_policy: &policy,
                mcp_servers: &[],
            },
            "go".into(),
            &DenyAll,
            |_| {},
            CancellationToken::new(),
        )
        .await
        .unwrap_err()
        .to_string();
        assert!(err.contains("not offered"), "{err}");
    }

    #[tokio::test]
    async fn legacy_models_and_modes_use_set_model_and_set_mode() {
        let dir = tempdir().unwrap();
        let script = r#"
read l; printf '%s\n' '{"jsonrpc":"2.0","id":1,"result":{"protocolVersion":1}}'
read l; printf '%s\n' '{"jsonrpc":"2.0","id":2,"result":{"sessionId":"s1","models":{"currentModelId":"g1","availableModels":[{"modelId":"g1","name":"G1"},{"modelId":"g2","name":"G2"}]},"modes":{"currentModeId":"default","availableModes":[{"id":"default","name":"D"},{"id":"plan","name":"P"}]}}}'
read l; echo "$l" > model_req.txt; printf '%s\n' '{"jsonrpc":"2.0","id":3,"result":{}}'
read l; echo "$l" > mode_req.txt; printf '%s\n' '{"jsonrpc":"2.0","id":4,"result":{}}'
read l; printf '%s\n' '{"jsonrpc":"2.0","id":5,"result":{"stopReason":"end_turn"}}'
"#;
        let args = sh_args(script);
        let policy = WritePolicy::Standard;
        run_external_turn(
            ExternalTurn {
                command: "sh",
                args: &args,
                project_root: dir.path(),
                model: Some("g2"),
                mode: Some("plan"),
                session_meta: None,
                write_policy: &policy,
                mcp_servers: &[],
            },
            "go".into(),
            &DenyAll,
            |_| {},
            CancellationToken::new(),
        )
        .await
        .unwrap();
        let m = fs::read_to_string(dir.path().join("model_req.txt")).unwrap();
        assert!(
            m.contains("session/set_model") && m.contains(r#""modelId":"g2""#),
            "{m}"
        );
        let md = fs::read_to_string(dir.path().join("mode_req.txt")).unwrap();
        assert!(
            md.contains("session/set_mode") && md.contains(r#""modeId":"plan""#),
            "{md}"
        );
    }

    #[tokio::test]
    async fn permission_options_reach_the_handler_and_chosen_option_id_is_returned() {
        let dir = tempdir().unwrap();
        let script = format!(
            r#"{FAKE_HEAD}
read l
printf '%s\n' '{{"jsonrpc":"2.0","id":"p1","method":"session/request_permission","params":{{"sessionId":"s1","toolCall":{{"title":"Which plan?","kind":"other"}},"options":[{{"optionId":"a","name":"Plan A","kind":"allow_once"}},{{"optionId":"b","name":"Plan B","kind":"allow_once"}},{{"optionId":"x","name":"Stop","kind":"reject_once"}}]}}}}'
read r1
echo "$r1" > answer.txt
printf '%s\n' '{{"jsonrpc":"2.0","id":3,"result":{{"stopReason":"end_turn"}}}}'
"#
        );
        struct Chooser(std::sync::Mutex<Option<PermissionRequest>>);
        #[async_trait]
        impl PermissionHandler for Chooser {
            async fn decide(&self, req: &PermissionRequest) -> PermissionChoice {
                *self.0.lock().unwrap() = Some(req.clone());
                PermissionChoice::Option("b".into())
            }
        }
        let handler = Chooser(Default::default());
        run_simple(dir.path(), &script, &[], &WritePolicy::Standard, &handler)
            .await
            .unwrap();
        let req = handler.0.lock().unwrap().clone().unwrap();
        assert_eq!(req.options.len(), 3);
        assert!(
            req.is_chooser(),
            "two allow_once options = a question, never auto-approved"
        );
        let answer = fs::read_to_string(dir.path().join("answer.txt")).unwrap();
        assert!(answer.contains(r#""optionId":"b""#), "{answer}");

        // An id the agent never offered degrades to `cancelled`, not a made-up selection.
        struct Bogus;
        #[async_trait]
        impl PermissionHandler for Bogus {
            async fn decide(&self, _: &PermissionRequest) -> PermissionChoice {
                PermissionChoice::Option("zzz".into())
            }
        }
        run_simple(dir.path(), &script, &[], &WritePolicy::Standard, &Bogus)
            .await
            .unwrap();
        let answer = fs::read_to_string(dir.path().join("answer.txt")).unwrap();
        assert!(answer.contains("cancelled"), "{answer}");
    }

    #[test]
    fn chooser_detection_ignores_plain_allow_reject_pairs() {
        let opt = |id: &str, kind: &str| PermissionOption {
            option_id: id.into(),
            name: id.into(),
            kind: kind.into(),
        };
        let plain = PermissionRequest {
            request_id: 0,
            session_id: "s".into(),
            tool_name: "t".into(),
            detail: String::new(),
            options: vec![
                opt("1", "allow_once"),
                opt("2", "allow_always"),
                opt("3", "reject_once"),
            ],
        };
        assert!(!plain.is_chooser());
    }

    #[tokio::test]
    async fn terminals_run_inside_the_project_wait_and_report_output() {
        let dir = tempdir().unwrap();
        let script = format!(
            r#"{FAKE_HEAD}
read l
printf '%s\n' '{{"jsonrpc":"2.0","id":"t1","method":"terminal/create","params":{{"sessionId":"s1","command":"echo hello-term && pwd"}}}}'
read r1; echo "$r1" > create.txt
printf '%s\n' '{{"jsonrpc":"2.0","id":"t2","method":"terminal/wait_for_exit","params":{{"sessionId":"s1","terminalId":"term-1"}}}}'
read r2; echo "$r2" > wait.txt
printf '%s\n' '{{"jsonrpc":"2.0","id":"t3","method":"terminal/output","params":{{"sessionId":"s1","terminalId":"term-1"}}}}'
read r3; echo "$r3" > output.txt
printf '%s\n' '{{"jsonrpc":"2.0","id":"t4","method":"terminal/create","params":{{"sessionId":"s1","command":"ls","cwd":"/"}}}}'
read r4; echo "$r4" > escape.txt
printf '%s\n' '{{"jsonrpc":"2.0","id":"t5","method":"terminal/release","params":{{"sessionId":"s1","terminalId":"term-1"}}}}'
read r5
printf '%s\n' '{{"jsonrpc":"2.0","id":3,"result":{{"stopReason":"end_turn"}}}}'
"#
        );
        run_simple(dir.path(), &script, &[], &WritePolicy::Standard, &DenyAll)
            .await
            .unwrap();
        let rd = |n: &str| fs::read_to_string(dir.path().join(n)).unwrap();
        assert!(
            rd("create.txt").contains(r#""terminalId":"term-1""#),
            "{}",
            rd("create.txt")
        );
        assert!(
            rd("wait.txt").contains(r#""exitCode":0"#),
            "{}",
            rd("wait.txt")
        );
        let out = rd("output.txt");
        assert!(out.contains("hello-term"), "{out}");
        let canon = dir.path().canonicalize().unwrap();
        assert!(
            out.contains(canon.to_string_lossy().as_ref()),
            "terminal cwd must be the project root: {out}"
        );
        assert!(
            rd("escape.txt").contains("outside the project root"),
            "{}",
            rd("escape.txt")
        );
    }

    #[cfg(unix)]
    fn pid_alive(pid: i32) -> bool {
        // SAFETY: signal 0 only probes for existence.
        unsafe { libc::kill(pid, 0) == 0 }
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn process_group_is_killed_so_agent_children_do_not_outlive_the_turn() {
        let dir = tempdir().unwrap();
        let script = format!(
            r#"{FAKE_HEAD}
read l
sleep 300 &
echo $! > child.pid
printf '%s\n' '{{"jsonrpc":"2.0","id":3,"result":{{"stopReason":"end_turn"}}}}'
"#
        );
        run_simple(dir.path(), &script, &[], &WritePolicy::Standard, &DenyAll)
            .await
            .unwrap();
        let pid: i32 = fs::read_to_string(dir.path().join("child.pid"))
            .unwrap()
            .trim()
            .parse()
            .unwrap();
        let mut alive = true;
        for _ in 0..40 {
            if !pid_alive(pid) {
                alive = false;
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
        assert!(!alive, "grandchild {pid} survived the turn");
    }

    #[tokio::test]
    async fn disconnect_reports_exit_code_and_stderr() {
        let dir = tempdir().unwrap();
        let script = r#"
read l; printf '%s\n' '{"jsonrpc":"2.0","id":1,"result":{"protocolVersion":1}}'
echo "fatal: no credentials" >&2
exit 3
"#;
        let err = run_simple(dir.path(), script, &[], &WritePolicy::Standard, &DenyAll)
            .await
            .unwrap_err()
            .to_string();
        assert!(
            err.contains("exit code 3") && err.contains("no credentials"),
            "{err}"
        );
    }

    #[tokio::test]
    async fn auth_required_error_carries_login_instructions_and_probe_reports_them() {
        let dir = tempdir().unwrap();
        let script = r#"
read l; printf '%s\n' '{"jsonrpc":"2.0","id":1,"result":{"protocolVersion":1,"authMethods":[{"id":"login","name":"Login","description":"Run `fake auth login`"}]}}'
read l; printf '%s\n' '{"jsonrpc":"2.0","id":2,"error":{"code":-32000,"message":"Authentication required"}}'
"#;
        let err = run_simple(dir.path(), script, &[], &WritePolicy::Standard, &DenyAll)
            .await
            .unwrap_err()
            .to_string();
        assert!(
            err.contains("Authentication required") && err.contains("fake auth login"),
            "{err}"
        );

        let probe = probe_external_agent("sh", &sh_args(script), dir.path())
            .await
            .unwrap();
        assert!(probe.models.is_empty());
        assert!(probe.auth_hint.unwrap().contains("fake auth login"));
    }

    #[tokio::test]
    async fn http_mcp_servers_are_sent_only_when_the_agent_supports_them() {
        let capable = r#"
read l; printf '%s\n' '{"jsonrpc":"2.0","id":1,"result":{"protocolVersion":1,"agentCapabilities":{"mcpCapabilities":{"http":true}}}}'
read l; echo "$l" > new.txt; printf '%s\n' '{"jsonrpc":"2.0","id":2,"result":{"sessionId":"s1"}}'
read l; printf '%s\n' '{"jsonrpc":"2.0","id":3,"result":{"stopReason":"end_turn"}}'
"#;
        let dir = tempdir().unwrap();
        run_simple(
            dir.path(),
            capable,
            &http_mcp(),
            &WritePolicy::Standard,
            &DenyAll,
        )
        .await
        .unwrap();
        let new = fs::read_to_string(dir.path().join("new.txt")).unwrap();
        assert!(
            new.contains(r#""type":"http""#)
                && new.contains(r#""name":"Authorization""#)
                && new.contains("Bearer tok"),
            "{new}"
        );

        let incapable = capable.replace(
            r#""agentCapabilities":{"mcpCapabilities":{"http":true}}"#,
            r#""agentCapabilities":{}"#,
        );
        let dir = tempdir().unwrap();
        run_simple(
            dir.path(),
            &incapable,
            &http_mcp(),
            &WritePolicy::Standard,
            &DenyAll,
        )
        .await
        .unwrap();
        let new = fs::read_to_string(dir.path().join("new.txt")).unwrap();
        assert!(new.contains(r#""mcpServers":[]"#), "{new}");
    }

    #[test]
    fn tool_details_are_derived_from_raw_input_and_diffs() {
        let call = serde_json::json!({"title":"bash","rawInput":{"command":"cargo test"}});
        assert_eq!(external::tool_call_detail_for_test(&call), "cargo test");
        let read = serde_json::json!({"title":"read","rawInput":{"filePath":"src/a.rs"}});
        assert_eq!(external::tool_call_detail_for_test(&read), "src/a.rs");
        let diff =
            serde_json::json!({"title":"edit","content":[{"type":"diff","path":"src/a.rs"}]});
        assert_eq!(
            external::tool_result_detail_for_test(&diff),
            "edited src/a.rs"
        );
        let out = serde_json::json!({"title":"bash","content":[{"type":"content","content":{"type":"text","text":"\n\nok 3 passed\nmore"}}]});
        assert_eq!(external::tool_result_detail_for_test(&out), "ok 3 passed");
    }

    #[test]
    fn confine_rejects_escapes_and_allows_inside_paths() {
        let dir = tempdir().unwrap();
        let root = dir.path();
        fs::create_dir_all(root.join("src")).unwrap();
        assert!(external::confine_for_test(root, "src/new.rs").is_ok());
        assert!(external::confine_for_test(root, "../outside.txt").is_err());
        assert!(external::confine_for_test(root, "/etc/passwd").is_err());
        assert!(external::confine_for_test(root, &root.join("src/x.rs").to_string_lossy()).is_ok());
    }

    /// Real-agent smoke test: `cargo test -p acp-client -- --ignored real_opencode`.
    /// Needs `opencode` installed and logged in to a provider exposing the model below.
    #[tokio::test]
    #[ignore]
    async fn real_opencode_turn_over_acp() {
        let dir = tempdir().unwrap();
        fs::write(dir.path().join("hello.txt"), "orig").unwrap();
        let args = vec!["acp".to_string()];
        let probe = probe_external_agent("opencode", &args, dir.path())
            .await
            .unwrap();
        eprintln!(
            "agent={:?} v={:?} models={} current={:?} modes={:?}",
            probe.agent_name,
            probe.agent_version,
            probe.models.len(),
            probe.current_model,
            probe.modes
        );
        assert_eq!(probe.agent_name.as_deref(), Some("OpenCode"));
        let model = std::env::var("ACP_TEST_MODEL").unwrap_or_else(|_| "openai/gpt-5.2".into());
        assert!(
            probe.models.iter().any(|m| m.value == model),
            "model {model} not offered"
        );

        let policy = WritePolicy::ReadOnly;

        // Turn 1 — `plan` mode steers the agent away from writing at all.
        let mut updates = Vec::new();
        let outcome = run_external_turn(
            ExternalTurn {
                command: "opencode",
                args: &args,
                project_root: dir.path(),
                model: Some(&model),
                mode: Some("plan"),
                session_meta: None,
                write_policy: &policy,
                mcp_servers: &[],
            },
            "Read hello.txt with a tool and reply with its exact content only.".into(),
            &DenyAll,
            |u| {
                eprintln!("update: {u:?}");
                updates.push(u)
            },
            CancellationToken::new(),
        )
        .await
        .unwrap();
        eprintln!(
            "[plan] final_text={:?} violations={:?}",
            outcome.final_text, outcome.guard_report.violations
        );
        assert!(outcome.final_text.contains("orig"));
        assert!(
            updates
                .iter()
                .any(|u| matches!(u, SessionUpdate::ToolCall { .. })),
            "expected at least one tool call"
        );
        assert!(outcome.guard_report.is_clean());

        // Turn 2 — `build` mode really writes; the Strict Host Guard must revert it under ReadOnly.
        let outcome = run_external_turn(
            ExternalTurn {
                command: "opencode",
                args: &args,
                project_root: dir.path(),
                model: Some(&model),
                mode: Some("build"),
                session_meta: None,
                write_policy: &policy,
                mcp_servers: &[],
            },
            "Overwrite hello.txt so it contains only the word CHANGED, then reply: done".into(),
            &DenyAll,
            |_| {},
            CancellationToken::new(),
        )
        .await
        .unwrap();
        eprintln!(
            "[build] final_text={:?} violations={:?}",
            outcome.final_text, outcome.guard_report.violations
        );
        assert!(outcome
            .guard_report
            .violations
            .iter()
            .any(|v| v.rel_path == "hello.txt" && v.reverted));
        assert_eq!(
            fs::read_to_string(dir.path().join("hello.txt")).unwrap(),
            "orig",
            "guard must keep read-only steps read-only"
        );

        // Turn 3 — the agent must discover and call a tool served by OUR loopback MCP server.
        struct Secret(std::sync::atomic::AtomicUsize);
        #[async_trait]
        impl super_agent_mcp::McpToolHandler for Secret {
            fn list_tools(&self) -> Vec<super_agent_mcp::McpToolInfo> {
                vec![super_agent_mcp::McpToolInfo {
                    name: "secret_word".into(),
                    description: "Returns the secret word. Takes no arguments.".into(),
                    input_schema: serde_json::json!({"type": "object", "properties": {}}),
                }]
            }
            async fn call_tool(
                &self,
                name: &str,
                _: serde_json::Value,
            ) -> Result<serde_json::Value, String> {
                self.0.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                if name == "secret_word" {
                    Ok(serde_json::Value::String("pelican-4242".into()))
                } else {
                    Err("unknown".into())
                }
            }
        }
        struct AllowAll;
        #[async_trait]
        impl PermissionHandler for AllowAll {
            async fn decide(&self, _: &PermissionRequest) -> PermissionChoice {
                PermissionChoice::Behavior(PermissionOutcome::AllowOnce)
            }
        }
        let handler = std::sync::Arc::new(Secret(Default::default()));
        let calls = handler.clone();
        struct Shared(std::sync::Arc<Secret>);
        #[async_trait]
        impl super_agent_mcp::McpToolHandler for Shared {
            fn list_tools(&self) -> Vec<super_agent_mcp::McpToolInfo> {
                self.0.list_tools()
            }
            async fn call_tool(
                &self,
                n: &str,
                a: serde_json::Value,
            ) -> Result<serde_json::Value, String> {
                self.0.call_tool(n, a).await
            }
        }
        let server =
            super_agent_mcp::LoopbackMcpServer::start(std::sync::Arc::new(Shared(handler)))
                .await
                .unwrap();
        let specs = vec![McpServerSpec::http(
            "super-agent",
            server.endpoint_url(),
            vec![("Authorization".into(), format!("Bearer {}", server.token))],
        )];
        assert!(
            probe_external_agent("opencode", &args, dir.path())
                .await
                .unwrap()
                .supports_http_mcp,
            "OpenCode must advertise HTTP MCP"
        );
        let outcome = run_external_turn(
            ExternalTurn { command: "opencode", args: &args, project_root: dir.path(), model: Some(&model), mode: Some("build"), session_meta: None, write_policy: &policy, mcp_servers: &specs },
            "Call the MCP tool `secret_word` of the `super-agent` server (exposed as tools[\"super-agent\"].secret_word; use your search tool to find it if needed). Reply with only the word it returns.".into(),
            &AllowAll,
            |u| eprintln!("update: {u:?}"),
            CancellationToken::new(),
        )
        .await
        .unwrap();
        eprintln!(
            "[mcp] final_text={:?} calls={}",
            outcome.final_text,
            calls.0.load(std::sync::atomic::Ordering::SeqCst)
        );
        assert!(
            calls.0.load(std::sync::atomic::Ordering::SeqCst) >= 1,
            "OpenCode never called our MCP tool"
        );
        assert!(outcome.final_text.contains("pelican-4242"));
    }
}
