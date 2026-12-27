//! The public `super-agent` command line: a thin client of the running daemon.
//!
//! Everything here goes through the same HTTP API as the desktop app and the TypeScript SDK, so
//! the daemon's project policy, approvals and audit log apply to CLI runs exactly as they do to
//! runs started from the UI.

use std::io::{BufRead, Write};
use std::path::PathBuf;
use std::time::Duration;

use daemon_core::paths::DaemonPaths;
use serde_json::{json, Value};

use crate::DaemonInfo;

pub const USAGE: &str = "\
super-agent: drive coding agents through the Super Agent daemon

USAGE
  super-agent status
  super-agent trace [--project DIR] [--feature SLUG] [--check | --accept] [--format md|csv] [--out FILE]
  super-agent run [--project DIR] [--agent ID] [--model M] [--mode ask|auto-edit|full-auto] [--isolate] PROMPT...
  super-agent runs [--project DIR]
  super-agent approvals
  super-agent approve ID | deny ID
  super-agent audit export [--format json|csv] [--since-ms N] [--project DIR] [--out FILE]
  super-agent audit verify
  super-agent policy show [--project DIR]
  super-agent policy init [--project DIR]
  super-agent automations list | run ID
  super-agent approver add NAME | list | revoke ID

The daemon must be running (`super-agentd serve`, or open the desktop app), except for `trace`,
which reads the project directly so that it works in CI.
`trace --check` fails when a functional requirement has no linked test or its code changed.
`run` streams the agent's reply; in `ask` mode it asks you to approve each risky action.
Exit code: 0 done, 1 failed or cancelled, 2 usage error.";

struct Client {
    http: reqwest::Client,
    base: String,
    token: String,
}

impl Client {
    fn connect() -> Result<Self, String> {
        let paths = DaemonPaths::resolve();
        let info = DaemonInfo::read(&paths.daemon_json_path())
            .ok_or("the daemon is not running (start it with `super-agentd serve` or open the desktop app)")?;
        Ok(Self {
            http: reqwest::Client::builder()
                .timeout(Duration::from_secs(120))
                .build()
                .map_err(|e| e.to_string())?,
            base: info.base_url(),
            token: info.token,
        })
    }

    async fn call(&self, method: &str, params: Value) -> Result<Value, String> {
        let resp = self
            .http
            .post(format!("{}/api/rpc/{method}", self.base))
            .bearer_auth(&self.token)
            .json(&params)
            .send()
            .await
            .map_err(|e| format!("cannot reach the daemon: {e}"))?;
        Self::unwrap(resp).await
    }

    async fn get(&self, path: &str) -> Result<Value, String> {
        let resp = self
            .http
            .get(format!("{}{path}", self.base))
            .bearer_auth(&self.token)
            .send()
            .await
            .map_err(|e| format!("cannot reach the daemon: {e}"))?;
        Self::unwrap(resp).await
    }

    async fn post(&self, path: &str, body: Value) -> Result<Value, String> {
        let resp = self
            .http
            .post(format!("{}{path}", self.base))
            .bearer_auth(&self.token)
            .json(&body)
            .send()
            .await
            .map_err(|e| format!("cannot reach the daemon: {e}"))?;
        Self::unwrap(resp).await
    }

    async fn unwrap(resp: reqwest::Response) -> Result<Value, String> {
        let status = resp.status();
        let body: Value = resp
            .json()
            .await
            .map_err(|e| format!("bad response ({status}): {e}"))?;
        if body["ok"].as_bool() == Some(true) {
            Ok(body["data"].clone())
        } else {
            Err(body["error"]
                .as_str()
                .map(String::from)
                .unwrap_or_else(|| format!("request failed ({status})")))
        }
    }
}

/// `--flag value` lookup; removes the pair from `args`.
fn take_opt(args: &mut Vec<String>, flag: &str) -> Option<String> {
    let i = args.iter().position(|a| a == flag)?;
    if i + 1 >= args.len() {
        return None;
    }
    let v = args.remove(i + 1);
    args.remove(i);
    Some(v)
}

fn take_flag(args: &mut Vec<String>, flag: &str) -> bool {
    match args.iter().position(|a| a == flag) {
        Some(i) => {
            args.remove(i);
            true
        }
        None => false,
    }
}

fn project_dir(args: &mut Vec<String>) -> Result<String, String> {
    let dir = take_opt(args, "--project")
        .map(PathBuf::from)
        .unwrap_or_else(|| std::env::current_dir().unwrap_or_default());
    dir.canonicalize()
        .map(|p| p.to_string_lossy().to_string())
        .map_err(|e| format!("{}: {e}", dir.display()))
}

fn print_json(v: &Value) {
    println!("{}", serde_json::to_string_pretty(v).unwrap_or_default());
}

/// Entry point. Returns the process exit code.
pub async fn run(mut args: Vec<String>) -> i32 {
    if args.is_empty() || matches!(args[0].as_str(), "-h" | "--help" | "help") {
        println!("{USAGE}");
        return if args.is_empty() { 2 } else { 0 };
    }
    let cmd = args.remove(0);
    match dispatch(&cmd, args).await {
        Ok(code) => code,
        Err(e) => {
            eprintln!("error: {e}");
            if e.starts_with("usage:") {
                2
            } else {
                1
            }
        }
    }
}

/// `super-agent trace`: no daemon, so CI needs only the binary and the checkout.
fn trace(mut args: Vec<String>) -> Result<i32, String> {
    let project = PathBuf::from(project_dir(&mut args)?);
    let feature = take_opt(&mut args, "--feature");
    let format = take_opt(&mut args, "--format").unwrap_or_else(|| "md".into());
    let out = take_opt(&mut args, "--out");
    let check = take_flag(&mut args, "--check");
    let accept = take_flag(&mut args, "--accept");
    if !args.is_empty() || (check && accept) || !matches!(format.as_str(), "md" | "csv") {
        return Err("usage: super-agent trace [--project DIR] [--feature SLUG] [--check | --accept] [--format md|csv] [--out FILE]".into());
    }
    let build = || traceability::build(&project, feature.as_deref(), Default::default());
    let mut matrices = build()?;
    if matrices.iter().all(|m| m.rows.is_empty()) {
        return Err("no requirements found under specs/*/spec.md".into());
    }
    if accept {
        for matrix in &matrices {
            traceability::accept(&project, &matrix.feature, None)?;
        }
        matrices = build()?;
    }
    let report = if format == "csv" {
        traceability::to_csv(&matrices)
    } else {
        traceability::to_markdown(&matrices)
    };
    match &out {
        Some(path) => std::fs::write(path, &report).map_err(|e| format!("{path}: {e}"))?,
        None if !check => print!("{report}"),
        None => {}
    }
    if !check {
        return Ok(0);
    }
    let failures = traceability::check_failures(&matrices);
    for failure in &failures {
        println!("{failure}");
    }
    eprintln!("trace check: {} problem(s)", failures.len());
    Ok(i32::from(!failures.is_empty()))
}

async fn dispatch(cmd: &str, mut args: Vec<String>) -> Result<i32, String> {
    if cmd == "trace" {
        return trace(args);
    }
    let client = Client::connect()?;
    match cmd {
        "status" => {
            let health = client
                .http
                .get(format!("{}/api/health", client.base))
                .send()
                .await
                .map_err(|e| e.to_string())?
                .json::<Value>()
                .await
                .map_err(|e| e.to_string())?;
            print_json(&health);
            Ok(0)
        }
        "run" => {
            let project = project_dir(&mut args)?;
            let agent = take_opt(&mut args, "--agent").unwrap_or_else(|| "builtin".into());
            let model = take_opt(&mut args, "--model").unwrap_or_default();
            let mode = take_opt(&mut args, "--mode").unwrap_or_else(|| "ask".into());
            let isolate = take_flag(&mut args, "--isolate");
            let prompt = args.join(" ");
            if prompt.trim().is_empty() {
                return Err("usage: super-agent run [options] PROMPT".into());
            }
            let mut root = project.clone();
            if isolate {
                let slug = format!(
                    "cli-{}",
                    std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .map(|d| d.as_secs())
                        .unwrap_or(0)
                );
                let path = client
                    .call("create_pr_worktree", json!({ "projectRoot": project, "slug": slug, "branchName": format!("agent/{slug}"), "baseRef": null }))
                    .await?;
                root = path.as_str().unwrap_or(&project).to_string();
                eprintln!("isolated worktree: {root}");
            }
            let started = client
                .call(
                    "run_step",
                    json!({ "input": {
                        "step": "chat", "project_root": root, "chat_id": format!("cli-{}", std::process::id()),
                        "user_input": prompt, "provider_id": "anthropic", "model": model,
                        "agent_id": agent, "approval_mode": mode
                    }}),
                )
                .await?;
            let run_id = started["run_id"]
                .as_str()
                .ok_or("daemon returned no run id")?
                .to_string();
            stream_run(&client, &run_id).await
        }
        "runs" => {
            let project = project_dir(&mut args)?;
            let runs = client
                .get(&format!("/api/runs?project_root={}", urlencode(&project)))
                .await?;
            for r in runs.as_array().cloned().unwrap_or_default() {
                println!(
                    "{}  {:<16} {:<12} {}",
                    r["run_id"].as_str().unwrap_or(""),
                    r["status"].as_str().unwrap_or(""),
                    r["author"]["name"].as_str().unwrap_or("builtin"),
                    r["user_input"]
                        .as_str()
                        .unwrap_or("")
                        .lines()
                        .next()
                        .unwrap_or("")
                );
            }
            Ok(0)
        }
        "approvals" => {
            for p in client
                .get("/api/approvals")
                .await?
                .as_array()
                .cloned()
                .unwrap_or_default()
            {
                println!(
                    "{}  {}  {}: {}",
                    p["approval_id"].as_str().unwrap_or(""),
                    p["agent"].as_str().unwrap_or(""),
                    p["tool"].as_str().unwrap_or(""),
                    p["detail"].as_str().unwrap_or("")
                );
            }
            Ok(0)
        }
        "approve" | "deny" => {
            let id = args.first().ok_or("usage: super-agent approve|deny ID")?;
            client
                .post(
                    &format!("/api/approvals/{id}"),
                    json!({ "approved": cmd == "approve" }),
                )
                .await?;
            println!("{cmd}d {id}");
            Ok(0)
        }
        "audit" => {
            let sub = if args.is_empty() {
                String::new()
            } else {
                args.remove(0)
            };
            match sub.as_str() {
                "export" => {
                    let format = take_opt(&mut args, "--format").unwrap_or_else(|| "json".into());
                    let out = take_opt(&mut args, "--out");
                    let mut filter = json!({});
                    if let Some(s) = take_opt(&mut args, "--since-ms") {
                        filter["since_ms"] = json!(s
                            .parse::<u64>()
                            .map_err(|_| "usage: --since-ms takes a number")?);
                    }
                    if args.iter().any(|a| a == "--project") {
                        filter["project_root"] = json!(project_dir(&mut args)?);
                    }
                    let text = client
                        .call(
                            "export_audit_log",
                            json!({ "format": format, "filter": filter }),
                        )
                        .await?;
                    let text = text.as_str().unwrap_or_default();
                    match out {
                        Some(path) => {
                            std::fs::write(&path, text).map_err(|e| format!("{path}: {e}"))?;
                            eprintln!("wrote {path}");
                        }
                        None => {
                            let _ = std::io::stdout().write_all(text.as_bytes());
                        }
                    }
                    Ok(0)
                }
                "verify" => {
                    let r = client.call("verify_audit_log", json!({})).await?;
                    print_json(&r);
                    Ok(if r["ok"].as_bool() == Some(true) {
                        0
                    } else {
                        1
                    })
                }
                _ => Err("usage: super-agent audit export|verify".into()),
            }
        }
        "policy" => {
            let sub = if args.is_empty() {
                String::new()
            } else {
                args.remove(0)
            };
            let project = project_dir(&mut args)?;
            match sub.as_str() {
                "show" => {
                    print_json(
                        &client
                            .call("get_policy", json!({ "projectRoot": project }))
                            .await?,
                    );
                    Ok(0)
                }
                "init" => {
                    let cur = client
                        .call("get_policy", json!({ "projectRoot": project }))
                        .await?;
                    if cur["exists"].as_bool() == Some(true) {
                        return Err(format!(
                            "{} already exists",
                            cur["path"].as_str().unwrap_or("policy.json")
                        ));
                    }
                    let template = json!({
                        "max_approval_mode": "auto-edit", "allowed_agents": [],
                        "deny_commands": ["npm publish", "git push --force"],
                        "protected_paths": [".github/", ".env"], "allow_remote_approval": true
                    });
                    let path = client
                        .call(
                            "save_policy",
                            json!({ "projectRoot": project, "policy": template }),
                        )
                        .await?;
                    println!("wrote {}", path.as_str().unwrap_or(""));
                    Ok(0)
                }
                _ => Err("usage: super-agent policy show|init".into()),
            }
        }
        "automations" => {
            let sub = if args.is_empty() {
                String::new()
            } else {
                args.remove(0)
            };
            match sub.as_str() {
                "list" => {
                    for a in client
                        .call("list_automations", json!({}))
                        .await?
                        .as_array()
                        .cloned()
                        .unwrap_or_default()
                    {
                        println!(
                            "{}  {:<24} {}",
                            a["id"].as_str().unwrap_or(""),
                            a["name"].as_str().unwrap_or(""),
                            a["schedule"]
                        );
                    }
                    Ok(0)
                }
                "run" => {
                    let id = args
                        .first()
                        .ok_or("usage: super-agent automations run ID")?;
                    let r = client
                        .call("run_automation_now", json!({ "id": id }))
                        .await?;
                    stream_run(&client, r["run_id"].as_str().unwrap_or("")).await
                }
                _ => Err("usage: super-agent automations list|run ID".into()),
            }
        }
        "approver" => {
            let sub = if args.is_empty() {
                String::new()
            } else {
                args.remove(0)
            };
            match sub.as_str() {
                "add" => {
                    let name = args.join(" ");
                    let r = client
                        .call("create_approver", json!({ "name": name }))
                        .await?;
                    let token = r["token"].as_str().unwrap_or("");
                    println!(
                        "Approver `{}` created. The token is shown once:\n\n  {token}\n",
                        name.trim()
                    );
                    println!("Open on the device (through a TLS tunnel you control, see design/remote-approval.md):");
                    println!("  <daemon-url>/approve#t={token}");
                    Ok(0)
                }
                "list" => {
                    print_json(&client.call("list_approvers", json!({})).await?);
                    Ok(0)
                }
                "revoke" => {
                    let id = args
                        .first()
                        .ok_or("usage: super-agent approver revoke ID")?;
                    let done = client.call("revoke_approver", json!({ "id": id })).await?;
                    println!(
                        "{}",
                        if done == json!(true) {
                            "revoked"
                        } else {
                            "no such active approver"
                        }
                    );
                    Ok(0)
                }
                _ => Err("usage: super-agent approver add NAME|list|revoke ID".into()),
            }
        }
        other => Err(format!(
            "usage: unknown command `{other}` (try `super-agent help`)"
        )),
    }
}

fn urlencode(s: &str) -> String {
    s.bytes()
        .map(|b| {
            if b.is_ascii_alphanumeric() || b"-_.~/".contains(&b) {
                (b as char).to_string()
            } else {
                format!("%{b:02X}")
            }
        })
        .collect()
}

/// Print a run's reply as it arrives; ask for approvals on the terminal. Returns the exit code.
async fn stream_run(client: &Client, run_id: &str) -> Result<i32, String> {
    let mut seen = 0u64;
    let mut asked = std::collections::HashSet::new();
    loop {
        let snap = client.get(&format!("/api/runs/{run_id}")).await?;
        for ev in snap["events"].as_array().cloned().unwrap_or_default() {
            let seq = ev["seq"].as_u64().unwrap_or(0);
            if seq <= seen {
                continue;
            }
            seen = seq;
            if ev["type"] == "step_stream" {
                let p = &ev["payload"];
                match p["kind"].as_str() {
                    Some("delta") => {
                        print!("{}", p["text"].as_str().unwrap_or(""));
                        let _ = std::io::stdout().flush();
                    }
                    Some("tool_use") => eprintln!("\n[tool] {}", p["name"].as_str().unwrap_or("")),
                    Some("error") => eprintln!("\n[error] {}", p["message"].as_str().unwrap_or("")),
                    _ => {}
                }
            }
        }
        for p in snap["pending_approvals"]
            .as_array()
            .cloned()
            .unwrap_or_default()
        {
            let id = p["approval_id"].as_str().unwrap_or("").to_string();
            if !asked.insert(id.clone()) {
                continue;
            }
            eprintln!(
                "\n[approval] {}: {}",
                p["tool"].as_str().unwrap_or(""),
                p["detail"].as_str().unwrap_or("")
            );
            eprint!("Allow? [y/N] ");
            let mut line = String::new();
            let _ = std::io::stdin().lock().read_line(&mut line);
            let yes = line.trim().eq_ignore_ascii_case("y");
            client
                .post(&format!("/api/approvals/{id}"), json!({ "approved": yes }))
                .await?;
        }
        match snap["status"].as_str() {
            Some("done") => {
                println!();
                return Ok(0);
            }
            Some("error") | Some("cancelled") => {
                println!();
                return Ok(1);
            }
            _ => tokio::time::sleep(Duration::from_millis(400)).await,
        }
    }
}
