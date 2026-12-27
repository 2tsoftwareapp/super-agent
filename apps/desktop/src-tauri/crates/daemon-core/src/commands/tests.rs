/// Process-unique suffix for temp dirs. Timestamps alone collide when tests start in the same
/// clock tick and then share one dir (flaky "table workspaces already exists").
fn unique_nonce() -> u64 {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

fn memory_bridge_in_tempdir() -> memory_bridge::MemoryBridge {
    let nonce = unique_nonce();
    let dir = std::env::temp_dir().join(format!(
        "super-agent-cmd-mem-{}-{nonce}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    memory_bridge::MemoryBridge::open(&dir).unwrap()
}

fn git_in(dir: &std::path::Path, args: &[&str]) {
    let ok = std::process::Command::new("git")
        .args(["-c", "user.email=t@t", "-c", "user.name=t"])
        .args(args)
        .current_dir(dir)
        .status()
        .unwrap()
        .success();
    assert!(ok, "git {args:?} failed");
}

fn temp_repo(tag: &str) -> std::path::PathBuf {
    let nonce = unique_nonce();
    let dir = std::env::temp_dir().join(format!(
        "super-agent-diff-{tag}-{}-{nonce}",
        std::process::id()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn working_diff_works_in_repo_without_commits() {
    let dir = temp_repo("unborn");
    git_in(&dir, &["init", "-q"]);
    std::fs::write(dir.join("staged.ts"), "const a = 1;\n").unwrap();
    git_in(&dir, &["add", "staged.ts"]);
    std::fs::write(dir.join("loose.ts"), "const b = 2;\n").unwrap();
    let diff =
        super::compute_working_diff(dir.to_str().unwrap()).expect("no-commit repo must not error");
    assert!(diff.contains("b/staged.ts"), "staged file missing: {diff}");
    assert!(
        diff.contains("b/loose.ts"),
        "untracked file missing: {diff}"
    );
    assert!(
        super::get_git_branch(dir.to_str().unwrap().into()).is_some(),
        "unborn branch name expected"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn working_diff_includes_modified_and_untracked_after_commit() {
    let dir = temp_repo("committed");
    git_in(&dir, &["init", "-q"]);
    std::fs::write(dir.join("a.ts"), "one\n").unwrap();
    git_in(&dir, &["add", "."]);
    git_in(&dir, &["commit", "-q", "-m", "init"]);
    std::fs::write(dir.join("a.ts"), "one\ntwo\n").unwrap();
    std::fs::write(dir.join("new.ts"), "fresh\n").unwrap();
    let diff = super::compute_working_diff(dir.to_str().unwrap()).unwrap();
    assert!(diff.contains("+two"), "modification missing: {diff}");
    assert!(
        diff.contains("b/new.ts") && diff.contains("+fresh"),
        "untracked file missing: {diff}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn working_diff_reports_non_repo_instead_of_empty() {
    let dir = temp_repo("plain");
    let err = super::compute_working_diff(dir.to_str().unwrap()).unwrap_err();
    assert!(err.contains("git"), "expected a git error, got: {err}");
    assert!(super::compute_working_diff("/definitely/not/here").is_err());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn branches_list_and_checkout_guard() {
    let dir = temp_repo("branches");
    let root = dir.to_str().unwrap().to_string();
    git_in(&dir, &["init", "-q", "-b", "main"]);
    std::fs::write(dir.join("a.txt"), "a\n").unwrap();
    git_in(&dir, &["add", "a.txt"]);
    git_in(&dir, &["commit", "-q", "-m", "init"]);
    git_in(&dir, &["branch", "feature/x"]);
    let mut names = super::list_git_branches(root.clone()).unwrap();
    names.sort();
    assert_eq!(names, vec!["feature/x".to_string(), "main".to_string()]);
    assert_eq!(
        super::checkout_git_branch(root.clone(), "feature/x".into()).unwrap(),
        "feature/x"
    );
    assert_eq!(
        super::get_git_branch(root.clone()).as_deref(),
        Some("feature/x")
    );
    assert!(super::checkout_git_branch(root.clone(), "--orphan".into()).is_err());
    assert!(super::checkout_git_branch(root.clone(), "nope".into()).is_err());
    assert!(super::list_git_branches("/definitely/not/here".into()).is_err());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn embedding_settings_roundtrip_through_app_data_file() {
    let nonce = format!("{}-{}", std::process::id(), unique_nonce());
    let dir = std::env::temp_dir().join(format!("super-agent-settings-{nonce}"));
    let settings = super::EmbeddingSettings {
        provider_id: Some("openrouter".into()),
        model: Some("openai/text-embedding-3-large".into()),
    };
    super::save_embedding_settings_to(&dir, &settings).unwrap();
    assert_eq!(super::load_embedding_settings_from(&dir).unwrap(), settings);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn embedding_settings_reject_non_embedding_provider() {
    assert!(super::validate_embedding_settings(Some("anthropic".into()), None).is_err());
}

#[test]
fn embedding_settings_read_errors_other_than_missing_file_are_visible() {
    let nonce = format!("{}-{}", std::process::id(), unique_nonce());
    let dir = std::env::temp_dir().join(format!("super-agent-settings-error-{nonce}"));
    std::fs::create_dir_all(dir.join("embedding-settings.json")).unwrap();
    assert!(super::load_embedding_settings_from(&dir).is_err());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn embedding_settings_normalize_blank_values_to_automatic() {
    let settings = super::validate_embedding_settings(Some("  ".into()), Some("".into())).unwrap();
    assert_eq!(settings, super::EmbeddingSettings::default());
}

#[tokio::test]
async fn memory_page_commands_search_and_read_written_page() {
    let bridge = memory_bridge_in_tempdir();
    bridge
        .write_page(
            "/proj/x",
            "decisions/search",
            "Search design",
            "hybrid retrieval uses RRF memory-token",
        )
        .await
        .unwrap();
    let hits = super::search_memory_page_hits(&bridge, "/proj/x", "memory-token", 10)
        .await
        .unwrap();
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].title, "Search design");
    let page = super::read_memory_page_detail(&bridge, "/proj/x", "decisions/search")
        .await
        .unwrap()
        .unwrap();
    assert!(page.body.contains("hybrid retrieval"));
    assert_eq!(page.path, "decisions/search");
}

#[tokio::test]
async fn memory_page_search_with_blank_query_returns_empty() {
    let bridge = memory_bridge_in_tempdir();
    let hits = super::search_memory_page_hits(&bridge, "/proj/x", "   ", 10)
        .await
        .unwrap();
    assert!(hits.is_empty());
}

#[tokio::test]
async fn memory_write_then_search_roundtrip_through_tool_surface() {
    let bridge = memory_bridge_in_tempdir();
    let write = super::execute_memory_tool(
        &bridge,
        "/proj/x",
        &providers::ToolCall {
            id: "1".into(),
            name: "memory_write_page".into(),
            input: serde_json::json!({
                "path": "decisions/gates",
                "title": "Gate policy",
                "body": "gates evaluate before every run zzq"
            }),
        },
    )
    .await;
    assert!(!write.is_error, "write must succeed: {}", write.content);
    let search = super::execute_memory_tool(
        &bridge,
        "/proj/x",
        &providers::ToolCall {
            id: "2".into(),
            name: "memory_search".into(),
            input: serde_json::json!({ "query": "zzq gates" }),
        },
    )
    .await;
    assert!(!search.is_error);
    assert!(
        search.content.contains("Gate policy"),
        "search must return the written page: {}",
        search.content
    );
}

#[tokio::test]
async fn memory_write_missing_fields_is_error_result_not_panic() {
    let bridge = memory_bridge_in_tempdir();
    let res = super::execute_memory_tool(
        &bridge,
        "/proj/x",
        &providers::ToolCall {
            id: "3".into(),
            name: "memory_write_page".into(),
            input: serde_json::json!({ "path": "only-path" }),
        },
    )
    .await;
    assert!(res.is_error);
}

async fn embedding_test_server() -> (String, tokio::task::JoinHandle<()>) {
    use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let handle = tokio::spawn(async move {
        loop {
            let (socket, _) = listener.accept().await.unwrap();
            tokio::spawn(async move {
                let (read_half, mut write_half) = socket.into_split();
                let mut reader = tokio::io::BufReader::new(read_half);
                let mut content_len = 0usize;
                loop {
                    let mut line = String::new();
                    reader.read_line(&mut line).await.unwrap();
                    if line == "\r\n" || line.is_empty() {
                        break;
                    }
                    if line.to_ascii_lowercase().starts_with("content-length:") {
                        content_len = line.split(':').nth(1).unwrap().trim().parse().unwrap();
                    }
                }
                let mut body = vec![0u8; content_len];
                reader.read_exact(&mut body).await.unwrap();
                let json: serde_json::Value = serde_json::from_slice(&body).unwrap();
                let data = json["input"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .enumerate()
                    .map(|(i, input)| {
                        let text = input.as_str().unwrap_or("");
                        let vector = if text.contains("adding") || text.contains("addition") {
                            vec![1.0, 0.0]
                        } else {
                            vec![0.0, 1.0]
                        };
                        serde_json::json!({"index": i, "embedding": vector})
                    })
                    .collect::<Vec<_>>();
                let response = serde_json::json!({"data": data}).to_string();
                write_half.write_all(format!(
                    "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{}",
                    response.len(), response
                ).as_bytes()).await.unwrap();
            });
        }
    });
    (format!("http://{addr}"), handle)
}

fn code_search_fixture() -> tempfile::TempDir {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("proj");
    std::fs::create_dir_all(root.join("src")).unwrap();
    std::fs::write(
        root.join("src/main.rs"),
        "fn main() { println!(\"hello\"); }
",
    )
    .unwrap();
    std::fs::write(
        root.join("src/math.rs"),
        "pub fn addition(a: i32, b: i32) -> i32 { a + b }
",
    )
    .unwrap();
    tmp
}

#[tokio::test]
async fn code_search_without_embedding_config_remains_lexical() {
    let tmp = code_search_fixture();
    let root = tmp.path().join("proj");
    let data = tmp.path().join("data");
    let service = crate::search_service::SearchService::new(&data);
    let result = super::execute_code_search_tool(
        &service,
        &root,
        &providers::ToolCall {
            id: "cs".into(),
            name: "code_search".into(),
            input: serde_json::json!({"query": "println"}),
        },
        None,
    )
    .await;
    assert!(!result.is_error, "{}", result.content);
    assert!(result.content.contains("src/main.rs"));
}

#[tokio::test]
async fn hybrid_code_search_includes_semantic_hit_without_lexical_match() {
    let tmp = code_search_fixture();
    let root = tmp.path().join("proj");
    let data = tmp.path().join("data");
    let (base_url, server) = embedding_test_server().await;
    let cfg = providers::embeddings::EmbeddingConfig {
        provider_id: "test".into(),
        model: "embed".into(),
        base_url,
        api_key: "key".into(),
        extra_headers: Default::default(),
    };
    let service = crate::search_service::SearchService::new(&data);
    let call = providers::ToolCall {
        id: "cs".into(),
        name: "code_search".into(),
        input: serde_json::json!({"query": "adding numbers"}),
    };
    // The first call starts the background embedding; wait for it to finish.
    super::execute_code_search_tool(&service, &root, &call, Some(&cfg)).await;
    for _ in 0..200 {
        if !service.embed_status(&root).is_some_and(|s| s.running) {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(25)).await;
    }
    let result = super::execute_code_search_tool(&service, &root, &call, Some(&cfg)).await;
    server.abort();
    assert!(!result.is_error, "{}", result.content);
    assert!(
        result.content.contains("src/math.rs"),
        "semantic hit must be present: {}",
        result.content
    );
}

#[test]
fn lsp_tools_present_in_surface() {
    let defs = super::memory_tool_defs();
    let names: Vec<_> = defs.iter().map(|d| d.name.as_str()).collect();
    assert!(names.contains(&"goto_definition"));
    assert!(names.contains(&"find_references"));
    assert!(names.contains(&"document_symbols"));
}

#[tokio::test]
async fn lsp_tool_rejects_files_without_a_supported_language() {
    let tmp = tempfile::tempdir().unwrap();
    std::fs::write(
        tmp.path().join("README.md"),
        "# docs
",
    )
    .unwrap();
    let manager = ::lsp::LspManager::default();
    let result = super::execute_lsp_tool(
        &manager,
        tmp.path(),
        &providers::ToolCall {
            id: "lsp1".into(),
            name: "document_symbols".into(),
            input: serde_json::json!({"path": "README.md"}),
        },
    )
    .await;
    assert!(result.is_error);
    assert!(result.content.contains("unsupported"), "{}", result.content);
}

#[test]
fn lsp_locations_are_rendered_relative_to_project_root() {
    let root = std::path::Path::new("/project");
    let locations = vec![::lsp::LspLocation {
        path: std::path::PathBuf::from("/project/src/main.rs"),
        line: 12,
        character: 4,
    }];
    assert_eq!(
        super::format_lsp_locations(root, &locations),
        "src/main.rs:12:4"
    );
}

#[test]
fn lsp_symbols_are_rendered_with_kind_and_container() {
    let symbols = vec![::lsp::LspSymbol {
        name: "inner".into(),
        kind: 6,
        line: 3,
        character: 6,
        container: Some("outer".into()),
    }];
    let rendered = super::format_lsp_symbols(&symbols);
    assert!(rendered.contains("inner"));
    assert!(rendered.contains("method"));
    assert!(rendered.contains("outer"));
    assert!(rendered.contains("3:6"));
}

#[test]
fn memory_tools_present_in_surface() {
    let defs = super::memory_tool_defs();
    let names: Vec<_> = defs.iter().map(|d| d.name.as_str()).collect();
    assert!(names.contains(&"memory_search"));
    assert!(names.contains(&"memory_write_page"));
}

#[test]
fn stream_payload_carries_run_id() {
    let value = super::payload_with_run_id(
        super::StepStreamPayload::Delta {
            text: "hello".into(),
        },
        &Some("run-1".into()),
    );
    assert_eq!(value["kind"], "delta");
    assert_eq!(value["text"], "hello");
    assert_eq!(value["run_id"], "run-1");
}

#[test]
fn stream_payload_done_serializes_feature_slug() {
    let value = super::payload_with_run_id(
        super::StepStreamPayload::Done {
            feature_slug: Some("001-alpha".into()),
        },
        &Some("run-1".into()),
    );
    assert_eq!(value["kind"], "done");
    assert_eq!(value["feature_slug"], "001-alpha");
    assert_eq!(value["run_id"], "run-1");
}

#[test]
fn stream_payload_run_context_serializes_feature_slug() {
    let value = super::payload_with_run_id(
        super::StepStreamPayload::RunContext {
            feature_slug: Some("001-alpha".into()),
        },
        &Some("run-1".into()),
    );
    assert_eq!(value["kind"], "run_context");
    assert_eq!(value["feature_slug"], "001-alpha");
    assert_eq!(value["run_id"], "run-1");
}

#[test]
fn test_strip_pseudo_tool_calls() {
    let input = "# Spec\n\n<tool_call> <function=Bash> <parameter=command>ls</parameter> </function> </tool_call>\n\nReal content here.";
    let out = super::strip_pseudo_tool_calls(input);
    assert!(!out.contains("tool_call"));
    assert!(out.contains("Real content here."));
    assert!(out.contains("# Spec"));
    // unterminated markup drops the tail
    let unterminated = "good\n<tool_call> never closed";
    assert_eq!(super::strip_pseudo_tool_calls(unterminated), "good\n");
}
