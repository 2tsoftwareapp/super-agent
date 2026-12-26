//! Axum HTTP RPC + WebSocket event router for `super-agentd`.

use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use daemon_core::{DaemonState, DAEMON_VERSION};
use futures_util::{SinkExt, StreamExt};
use serde::Deserialize;
use serde_json::{json, Value};
use std::sync::Arc;
use tokio::sync::watch;
use tower_http::cors::{AllowOrigin, CorsLayer};

#[derive(Clone)]
struct HttpState {
    daemon: Arc<DaemonState>,
    token: String,
    shutdown_tx: watch::Sender<bool>,
    /// Failed approver authentications in the current window: (window start ms, count).
    failures: Arc<std::sync::Mutex<(u64, u32)>>,
}

pub fn build_router(
    daemon: Arc<DaemonState>,
    token: String,
    shutdown_tx: watch::Sender<bool>,
) -> Router {
    let state = HttpState {
        daemon,
        token,
        shutdown_tx,
        failures: Arc::new(std::sync::Mutex::new((0, 0))),
    };

    let cors = CorsLayer::new()
        .allow_origin(AllowOrigin::predicate(|origin: &HeaderValue, _| {
            let Ok(s) = origin.to_str() else {
                return false;
            };
            s.starts_with("http://localhost:")
                || s.starts_with("http://127.0.0.1:")
                || s == "http://localhost"
                || s == "http://127.0.0.1"
                || s == "tauri://localhost"
                || s == "https://tauri.localhost"
        }))
        .allow_methods([Method::GET, Method::POST, Method::OPTIONS])
        .allow_headers([
            axum::http::header::AUTHORIZATION,
            axum::http::header::CONTENT_TYPE,
        ]);

    Router::new()
        .route("/api/health", get(health))
        .route("/api/daemon/stop", post(stop_daemon))
        .route("/api/rpc/{method}", post(handle_rpc))
        .route("/api/runs", get(list_runs))
        .route("/api/runs/{run_id}", get(get_run))
        .route("/api/events", get(events_ws))
        .route("/api/approvals", get(list_approvals))
        .route("/api/approvals/{approval_id}", post(answer_approval))
        .route("/approve", get(approve_page))
        .layer(cors)
        .with_state(state)
}

/// Constant-time comparison so response timing does not leak how much of a token matched.
fn token_eq(a: &str, b: &str) -> bool {
    let (a, b) = (a.as_bytes(), b.as_bytes());
    let mut diff = (a.len() ^ b.len()) as u8;
    for i in 0..a.len().max(b.len()) {
        diff |= a.get(i).copied().unwrap_or(0) ^ b.get(i).copied().unwrap_or(0);
    }
    diff == 0
}

fn bearer(headers: &HeaderMap) -> Option<&str> {
    headers
        .get(axum::http::header::AUTHORIZATION)?
        .to_str()
        .ok()?
        .strip_prefix("Bearer ")
}

fn is_authorized(headers: &HeaderMap, query_token: Option<&str>, expected: &str) -> bool {
    if let Some(b) = bearer(headers) {
        if token_eq(b, expected) {
            return true;
        }
    }
    if let Some(q) = query_token {
        if token_eq(q, expected) {
            return true;
        }
    }
    false
}

fn unauthorized() -> Response {
    (
        StatusCode::UNAUTHORIZED,
        Json(json!({ "ok": false, "error": "unauthorized" })),
    )
        .into_response()
}

async fn health(State(state): State<HttpState>) -> Json<Value> {
    Json(json!({
        "ok": true,
        "version": DAEMON_VERSION,
        "pid": std::process::id(),
        "uptime_secs": state.daemon.uptime_secs(),
        "active_runs": state.daemon.runs.active_run_count(),
        "latest_seq": state.daemon.events.latest_seq(),
    }))
}

async fn stop_daemon(State(state): State<HttpState>, headers: HeaderMap) -> Response {
    if !is_authorized(&headers, None, &state.token) {
        return unauthorized();
    }
    let _ = state.shutdown_tx.send(true);
    (StatusCode::ACCEPTED, Json(json!({ "ok": true }))).into_response()
}

async fn handle_rpc(
    State(state): State<HttpState>,
    headers: HeaderMap,
    Path(method): Path<String>,
    body: Option<Json<Value>>,
) -> Response {
    if !is_authorized(&headers, None, &state.token) {
        return unauthorized();
    }
    let params = body.map(|Json(v)| v).unwrap_or(Value::Null);
    match daemon_core::rpc::dispatch_rpc(Arc::clone(&state.daemon), &method, params).await {
        Ok(data) => (StatusCode::OK, Json(json!({ "ok": true, "data": data }))).into_response(),
        Err(error) => (
            StatusCode::BAD_REQUEST,
            Json(json!({ "ok": false, "error": error })),
        )
            .into_response(),
    }
}

#[derive(Deserialize, Default)]
struct ListRunsQuery {
    project_root: Option<String>,
}

async fn list_runs(
    State(state): State<HttpState>,
    headers: HeaderMap,
    Query(q): Query<ListRunsQuery>,
) -> Response {
    if !is_authorized(&headers, None, &state.token) {
        return unauthorized();
    }
    let runs = state.daemon.runs.list_runs(q.project_root.as_deref());
    (StatusCode::OK, Json(json!({ "ok": true, "data": runs }))).into_response()
}

async fn get_run(
    State(state): State<HttpState>,
    headers: HeaderMap,
    Path(run_id): Path<String>,
) -> Response {
    if !is_authorized(&headers, None, &state.token) {
        return unauthorized();
    }
    let run = state.daemon.runs.get_run(&run_id);
    (StatusCode::OK, Json(json!({ "ok": true, "data": run }))).into_response()
}

#[derive(Deserialize, Default)]
struct EventsQuery {
    token: Option<String>,
    after_seq: Option<u64>,
}

async fn events_ws(
    State(state): State<HttpState>,
    headers: HeaderMap,
    Query(q): Query<EventsQuery>,
    ws: WebSocketUpgrade,
) -> Response {
    if !is_authorized(&headers, q.token.as_deref(), &state.token) {
        return unauthorized();
    }
    let after_seq = q.after_seq.unwrap_or(0);
    let daemon = Arc::clone(&state.daemon);
    ws.on_upgrade(move |socket| handle_ws(socket, daemon, after_seq))
}

async fn handle_ws(socket: WebSocket, daemon: Arc<DaemonState>, after_seq: u64) {
    let (mut sender, mut receiver) = socket.split();

    // Subscribe BEFORE reading backlog so no event is missed between replay and live.
    let mut rx = daemon.events.subscribe();
    let mut last_seq = after_seq;

    for ev in daemon.events.events_after(after_seq) {
        last_seq = last_seq.max(ev.seq);
        let Ok(text) = serde_json::to_string(&ev) else {
            continue;
        };
        if sender.send(Message::Text(text.into())).await.is_err() {
            return;
        }
    }

    let mut ping_interval = tokio::time::interval(std::time::Duration::from_secs(25));
    ping_interval.tick().await;

    loop {
        tokio::select! {
            recv = rx.recv() => {
                match recv {
                    Ok(ev) => {
                        if ev.seq <= last_seq {
                            continue;
                        }
                        last_seq = ev.seq;
                        let Ok(text) = serde_json::to_string(&ev) else {
                            continue;
                        };
                        if sender.send(Message::Text(text.into())).await.is_err() {
                            break;
                        }
                    }
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {
                        for ev in daemon.events.events_after(last_seq) {
                            last_seq = last_seq.max(ev.seq);
                            if let Ok(text) = serde_json::to_string(&ev) {
                                if sender.send(Message::Text(text.into())).await.is_err() {
                                    return;
                                }
                            }
                        }
                    }
                    Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
                }
            }
            incoming = receiver.next() => {
                match incoming {
                    Some(Ok(Message::Close(_))) | None => break,
                    Some(Ok(Message::Ping(data))) => {
                        if sender.send(Message::Pong(data)).await.is_err() {
                            break;
                        }
                    }
                    Some(Ok(_)) => {}
                    Some(Err(_)) => break,
                }
            }
            _ = ping_interval.tick() => {
                if sender.send(Message::Ping(Vec::new().into())).await.is_err() {
                    break;
                }
            }
        }
    }
}

const MAX_FAILURES: u32 = 10;
const WINDOW_MS: u64 = 60_000;

fn throttled(state: &HttpState) -> bool {
    let now = daemon_core::events::now_ms();
    let Ok(mut f) = state.failures.lock() else {
        return true;
    };
    if now.saturating_sub(f.0) > WINDOW_MS {
        *f = (now, 0);
    }
    f.1 >= MAX_FAILURES
}

fn note_failure(state: &HttpState) {
    if let Ok(mut f) = state.failures.lock() {
        f.1 += 1;
    }
}

/// Who is calling an approval endpoint.
enum Caller {
    /// The daemon's own token (the desktop app, the CLI).
    Local,
    /// A paired remote device.
    Remote(String),
}

#[allow(clippy::result_large_err)]
fn approval_caller(state: &HttpState, headers: &HeaderMap) -> Result<Caller, Response> {
    if throttled(state) {
        return Err((
            StatusCode::TOO_MANY_REQUESTS,
            Json(json!({ "ok": false, "error": "too many failed attempts, retry in a minute" })),
        )
            .into_response());
    }
    let Some(b) = bearer(headers) else {
        note_failure(state);
        return Err(unauthorized());
    };
    if token_eq(b, &state.token) {
        return Ok(Caller::Local);
    }
    match state.daemon.approvers.authenticate(b) {
        Some(a) => Ok(Caller::Remote(a.name)),
        None => {
            note_failure(state);
            Err(unauthorized())
        }
    }
}

async fn list_approvals(State(state): State<HttpState>, headers: HeaderMap) -> Response {
    let caller = match approval_caller(&state, &headers) {
        Ok(c) => c,
        Err(r) => return r,
    };
    let mut pending = state.daemon.runs.all_pending_approvals();
    if matches!(caller, Caller::Remote(_)) {
        // A remote device only sees approvals its project's policy lets it answer, and never
        // the absolute project path.
        pending.retain(|p| {
            daemon_core::policy::Policy::load(std::path::Path::new(&p.project_root))
                .map(|pol| pol.allow_remote_approval)
                .unwrap_or(false)
        });
        for p in &mut pending {
            p.project_root = p.project_root.rsplit('/').next().unwrap_or("").to_string();
        }
    }
    (StatusCode::OK, Json(json!({ "ok": true, "data": pending }))).into_response()
}

#[derive(Deserialize)]
struct AnswerBody {
    approved: bool,
    #[serde(default)]
    option_id: Option<String>,
}

async fn answer_approval(
    State(state): State<HttpState>,
    headers: HeaderMap,
    Path(approval_id): Path<String>,
    Json(body): Json<AnswerBody>,
) -> Response {
    let caller = match approval_caller(&state, &headers) {
        Ok(c) => c,
        Err(r) => return r,
    };
    let decider = match &caller {
        Caller::Local => "user".to_string(),
        Caller::Remote(name) => {
            let allowed = state
                .daemon
                .runs
                .project_for_approval(&approval_id)
                .map(|p| {
                    daemon_core::policy::Policy::load(std::path::Path::new(&p))
                        .map(|pol| pol.allow_remote_approval)
                        .unwrap_or(false)
                })
                .unwrap_or(false);
            if !allowed {
                return (StatusCode::FORBIDDEN, Json(json!({ "ok": false, "error": "remote approval is not allowed for this project" }))).into_response();
            }
            format!("remote:{name}")
        }
    };
    match state.daemon.runs.respond_approval_as(
        &approval_id,
        body.approved,
        body.option_id,
        &decider,
    ) {
        Ok(()) => (StatusCode::OK, Json(json!({ "ok": true }))).into_response(),
        Err(e) => (
            StatusCode::NOT_FOUND,
            Json(json!({ "ok": false, "error": e })),
        )
            .into_response(),
    }
}

/// Single-file phone-friendly page. The token comes from the URL fragment (`#t=...`), which
/// browsers never send to the server, and is kept only in memory.
async fn approve_page() -> Response {
    (
        [
            (axum::http::header::CONTENT_TYPE, "text/html; charset=utf-8"),
            (axum::http::header::CACHE_CONTROL, "no-store"),
            (axum::http::header::CONTENT_SECURITY_POLICY, "default-src 'none'; style-src 'unsafe-inline'; script-src 'unsafe-inline'; connect-src 'self'"),
            (axum::http::header::REFERRER_POLICY, "no-referrer"),
        ],
        include_str!("approve.html"),
    )
        .into_response()
}
