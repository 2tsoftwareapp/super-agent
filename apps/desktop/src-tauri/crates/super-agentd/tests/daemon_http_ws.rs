//! Integration tests for `super-agentd`:
//! - Health & bearer auth enforcement
//! - RPC dispatch (`scan_pipeline`, `is_git_repo`, `list_runs`)
//! - Detached background `run_step` + WebSocket `after_seq` replay after reconnect
//! - Pending approval persistence across client disconnect & HTTP `respond_approval`

use daemon_core::events::{now_ms, ApprovalRequestInfo, DaemonEvent, StepStreamPayload};
use daemon_core::paths::DaemonPaths;
use daemon_core::runs::{RunMeta, RunStatus};
use daemon_core::DaemonState;
use futures_util::StreamExt;
use serde_json::{json, Value};
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use super_agentd::start_server;
use tokio_tungstenite::connect_async;

#[tokio::test]
async fn health_auth_and_rpc_work() {
    let tmp = tempfile::tempdir().unwrap();
    let state = DaemonState::open(DaemonPaths::with_home(tmp.path())).unwrap();
    let server = start_server(
        state,
        SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0),
        "test-token-123".into(),
    )
    .await
    .unwrap();
    let base = format!("http://{}", server.addr);
    let client = reqwest::Client::new();

    // 1. Health does not require auth
    let health: Value = client
        .get(format!("{base}/api/health"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(health["ok"], true);
    assert_eq!(health["active_runs"], 0);

    // 2. RPC without token is rejected with 401
    let unauth = client
        .post(format!("{base}/api/rpc/is_git_repo"))
        .json(&json!({ "projectRoot": tmp.path().to_string_lossy() }))
        .send()
        .await
        .unwrap();
    assert_eq!(unauth.status(), reqwest::StatusCode::UNAUTHORIZED);

    // 3. RPC with Bearer token succeeds (accepts camelCase)
    let resp: Value = client
        .post(format!("{base}/api/rpc/is_git_repo"))
        .bearer_auth("test-token-123")
        .json(&json!({ "projectRoot": tmp.path().to_string_lossy() }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(resp["ok"], true);
    assert_eq!(resp["data"], false);

    let _ = server.shutdown_tx.send(true);
    let _ = server.join.await;
}

#[tokio::test]
async fn websocket_replays_missed_events_and_approval_survives_reconnect() {
    let tmp = tempfile::tempdir().unwrap();
    let state = DaemonState::open(DaemonPaths::with_home(tmp.path())).unwrap();
    let server = start_server(
        state.clone(),
        SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0),
        "ws-secret".into(),
    )
    .await
    .unwrap();
    let base = format!("http://{}", server.addr);
    let client = reqwest::Client::new();

    // Register a run and emit 2 events while NO client is connected (simulating UI closed).
    let run_id = "run-survives-restart".to_string();
    let _cancel = state.runs.register_run(RunMeta {
        run_id: run_id.clone(),
        project_root: tmp.path().to_string_lossy().to_string(),
        feature_slug: None,
        chat_id: None,
        step: "specify".into(),
        user_input: "hello".into(),
        author: None,
        status: RunStatus::Running,
        started_at_ms: now_ms(),
        finished_at_ms: None,
    });
    let ev1 = state.runs.emit_stream(
        &run_id,
        StepStreamPayload::Delta {
            text: "part-1 ".into(),
        },
    );
    let ev2 = state.runs.emit_stream(
        &run_id,
        StepStreamPayload::Delta {
            text: "part-2".into(),
        },
    );

    // Park a pending approval while UI is closed.
    let approval_rx = state
        .runs
        .request_approval(
            &run_id,
            ApprovalRequestInfo {
                approval_id: "appr-1".into(),
                run_id: run_id.clone(),
                tool: "run_shell".into(),
                detail: "echo hi".into(),
                preview: None,
                options: vec![],
                chooser: false,
            },
        )
        .unwrap();

    // UI "reopens": fetches GET /api/runs and sees both deltas + pending approval!
    let runs_resp: Value = client
        .get(format!("{base}/api/runs"))
        .bearer_auth("ws-secret")
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(runs_resp["ok"], true);
    let runs = runs_resp["data"].as_array().unwrap();
    assert_eq!(runs.len(), 1);
    assert_eq!(runs[0]["status"], "waiting_approval");
    assert_eq!(runs[0]["pending_approvals"].as_array().unwrap().len(), 1);
    assert_eq!(runs[0]["pending_approvals"][0]["approval_id"], "appr-1");

    // UI connects WS with after_seq = ev1.seq -> must receive ev2 + approval_request, NOT ev1.
    let ws_url = format!(
        "ws://{}/api/events?token=ws-secret&after_seq={}",
        server.addr, ev1.seq
    );
    let (mut ws, _) = connect_async(&ws_url).await.unwrap();
    let msg1 = ws.next().await.unwrap().unwrap().into_text().unwrap();
    let parsed1: DaemonEvent = serde_json::from_str(&msg1).unwrap();
    assert_eq!(parsed1.seq, ev2.seq);

    let msg2 = ws.next().await.unwrap().unwrap().into_text().unwrap();
    let parsed2: DaemonEvent = serde_json::from_str(&msg2).unwrap();
    assert!(parsed2.seq > ev2.seq);

    // UI approves via HTTP RPC -> unblocks the parked oneshot & broadcasts ApprovalResolved!
    let approve_resp: Value = client
        .post(format!("{base}/api/rpc/respond_approval"))
        .bearer_auth("ws-secret")
        .json(&json!({
            "approvalId": "appr-1",
            "approved": true,
            "optionId": null
        }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(approve_resp["ok"], true);

    let answer = approval_rx.await.unwrap();
    assert!(answer.approved);

    // WS receives ApprovalResolved live
    let msg3 = ws.next().await.unwrap().unwrap().into_text().unwrap();
    assert!(msg3.contains("approval_resolved"));

    let _ = server.shutdown_tx.send(true);
    let _ = server.join.await;
}

#[tokio::test]
async fn remote_approver_is_scoped_policy_checked_throttled_and_audited() {
    let tmp = tempfile::tempdir().unwrap();
    let project = tmp.path().join("proj");
    std::fs::create_dir_all(project.join(".super-agent")).unwrap();
    let state = DaemonState::open(DaemonPaths::with_home(tmp.path().join("home"))).unwrap();
    let server = start_server(
        state.clone(),
        SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0),
        "owner-token".into(),
    )
    .await
    .unwrap();
    let base = format!("http://{}", server.addr);
    let c = reqwest::Client::new();

    // Pair a device with the owner token.
    let created: Value = c
        .post(format!("{base}/api/rpc/create_approver"))
        .bearer_auth("owner-token")
        .json(&json!({ "name": "phone" }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let token = created["data"]["token"].as_str().unwrap().to_string();
    assert!(token.starts_with("sa_appr_"));

    // The approver token is useless for everything but approvals.
    for path in ["/api/rpc/list_automations", "/api/runs"] {
        let r = if path.starts_with("/api/rpc") {
            c.post(format!("{base}{path}"))
                .bearer_auth(&token)
                .json(&json!({}))
                .send()
                .await
                .unwrap()
        } else {
            c.get(format!("{base}{path}"))
                .bearer_auth(&token)
                .send()
                .await
                .unwrap()
        };
        assert_eq!(r.status(), reqwest::StatusCode::UNAUTHORIZED, "{path}");
    }

    // A pending approval in a project that allows remote answers.
    let run_id = "run-remote".to_string();
    let _cancel = state.runs.register_run(RunMeta {
        run_id: run_id.clone(),
        project_root: project.to_string_lossy().to_string(),
        feature_slug: None,
        chat_id: None,
        step: "chat".into(),
        user_input: "x".into(),
        author: None,
        status: RunStatus::Running,
        started_at_ms: now_ms(),
        finished_at_ms: None,
    });
    let ask = |id: &str| ApprovalRequestInfo {
        approval_id: id.into(),
        run_id: run_id.clone(),
        tool: "run_shell".into(),
        detail: "cargo test".into(),
        preview: None,
        options: vec![],
        chooser: false,
    };
    let rx = state.runs.request_approval(&run_id, ask("a1")).unwrap();

    let list: Value = c
        .get(format!("{base}/api/approvals"))
        .bearer_auth(&token)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let item = &list["data"][0];
    assert_eq!(item["approval_id"], "a1");
    assert_eq!(
        item["project_root"], "proj",
        "remote devices never see absolute paths"
    );

    let ok = c
        .post(format!("{base}/api/approvals/a1"))
        .bearer_auth(&token)
        .json(&json!({ "approved": true }))
        .send()
        .await
        .unwrap();
    assert_eq!(ok.status(), reqwest::StatusCode::OK);
    assert!(rx.await.unwrap().approved);

    // Project policy can forbid remote answers.
    std::fs::write(
        project.join(".super-agent/policy.json"),
        r#"{"allow_remote_approval":false}"#,
    )
    .unwrap();
    let _rx2 = state.runs.request_approval(&run_id, ask("a2")).unwrap();
    let list: Value = c
        .get(format!("{base}/api/approvals"))
        .bearer_auth(&token)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(
        list["data"].as_array().unwrap().len(),
        0,
        "hidden from remote devices"
    );
    let denied = c
        .post(format!("{base}/api/approvals/a2"))
        .bearer_auth(&token)
        .json(&json!({ "approved": true }))
        .send()
        .await
        .unwrap();
    assert_eq!(denied.status(), reqwest::StatusCode::FORBIDDEN);
    // The owner (local) can still answer.
    let own = c
        .post(format!("{base}/api/approvals/a2"))
        .bearer_auth("owner-token")
        .json(&json!({ "approved": false }))
        .send()
        .await
        .unwrap();
    assert_eq!(own.status(), reqwest::StatusCode::OK);

    // Revocation is immediate.
    let id = created["data"]["approver"]["id"].as_str().unwrap();
    c.post(format!("{base}/api/rpc/revoke_approver"))
        .bearer_auth("owner-token")
        .json(&json!({ "id": id }))
        .send()
        .await
        .unwrap();
    let after = c
        .get(format!("{base}/api/approvals"))
        .bearer_auth(&token)
        .send()
        .await
        .unwrap();
    assert_eq!(after.status(), reqwest::StatusCode::UNAUTHORIZED);

    // The audit log names who decided, and its chain is intact.
    let audit = state.runs.audit().query(&Default::default());
    assert!(audit
        .iter()
        .any(|e| e.kind == "approval_resolved" && e.actor == "remote:phone"));
    assert!(audit
        .iter()
        .any(|e| e.kind == "approval_resolved" && e.actor == "user"));
    assert!(audit.iter().any(|e| e.kind == "approver_revoked"));
    assert!(state.runs.audit().verify().ok);

    // Guessing tokens gets throttled.
    for _ in 0..10 {
        c.get(format!("{base}/api/approvals"))
            .bearer_auth("sa_appr_guess")
            .send()
            .await
            .unwrap();
    }
    let blocked = c
        .get(format!("{base}/api/approvals"))
        .bearer_auth("owner-token")
        .send()
        .await
        .unwrap();
    assert_eq!(blocked.status(), reqwest::StatusCode::TOO_MANY_REQUESTS);

    let _ = server.shutdown_tx.send(true);
    let _ = server.join.await;
}
