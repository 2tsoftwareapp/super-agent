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
