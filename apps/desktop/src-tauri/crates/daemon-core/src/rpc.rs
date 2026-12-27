//! JSON-RPC dispatcher for all daemon commands.
//!
//! Accepts both Tauri-style `camelCase` and Rust-style `snake_case` argument names
//! via `serde(rename_all = "camelCase")` + explicit snake_case aliases so existing
//! frontend call sites work identically without argument mismatches.

use crate::commands;
use crate::DaemonState;
use serde::Deserialize;
use serde_json::{json, Value};
use std::sync::Arc;

fn decode<T: for<'de> Deserialize<'de>>(params: Value) -> Result<T, String> {
    let val = if params.is_null() {
        Value::Object(Default::default())
    } else {
        params
    };
    serde_json::from_value(val).map_err(|e| format!("invalid params: {e}"))
}

fn ok_json<T: serde::Serialize>(val: T) -> Result<Value, String> {
    serde_json::to_value(val).map_err(|e| e.to_string())
}

pub async fn dispatch_rpc(
    state: Arc<DaemonState>,
    method: &str,
    params: Value,
) -> Result<Value, String> {
    match method {
        "scan_pipeline" => {
            #[derive(Deserialize)]
            #[serde(rename_all = "camelCase")]
            struct A {
                #[serde(alias = "project_root")]
                project_root: String,
            }
            let a: A = decode(params)?;
            ok_json(commands::scan_pipeline(a.project_root)?)
        }
        "check_gate" | "check_step_gate" => {
            #[derive(Deserialize)]
            #[serde(rename_all = "camelCase")]
            struct A {
                step: String,
                #[serde(alias = "project_root")]
                project_root: String,
                #[serde(default, alias = "feature_slug")]
                feature_slug: Option<String>,
            }
            let a: A = decode(params)?;
            ok_json(commands::check_gate(
                a.step,
                a.project_root,
                a.feature_slug,
            )?)
        }
        "list_templates" => {
            #[derive(Deserialize)]
            #[serde(rename_all = "camelCase")]
            struct A {
                #[serde(alias = "project_root")]
                project_root: String,
            }
            let a: A = decode(params)?;
            ok_json(commands::list_templates(a.project_root)?)
        }
        "save_template" => {
            #[derive(Deserialize)]
            #[serde(rename_all = "camelCase")]
            struct A {
                #[serde(alias = "project_root")]
                project_root: String,
                name: String,
                content: String,
            }
            let a: A = decode(params)?;
            ok_json(commands::save_template(a.project_root, a.name, a.content)?)
        }
        "reset_template" => {
            #[derive(Deserialize)]
            #[serde(rename_all = "camelCase")]
            struct A {
                #[serde(alias = "project_root")]
                project_root: String,
                name: String,
            }
            let a: A = decode(params)?;
            ok_json(commands::reset_template(a.project_root, a.name)?)
        }
        "suggest_text" => {
            #[derive(Deserialize)]
            struct A {
                input: commands::SuggestTextInput,
            }
            let a: A = decode(params)?;
            Ok(json!({ "text": commands::suggest_text(a.input).await? }))
        }
        "list_automations" => ok_json(state.automations.list()),
        "save_automation" => {
            #[derive(Deserialize)]
            struct A {
                input: crate::automations::AutomationInput,
            }
            let a: A = decode(params)?;
            ok_json(state.automations.upsert(a.input, crate::events::now_ms())?)
        }
        "delete_automation" => {
            #[derive(Deserialize)]
            struct A {
                id: String,
            }
            let a: A = decode(params)?;
            ok_json(state.automations.delete(&a.id))
        }
        "run_automation_now" => {
            #[derive(Deserialize)]
            struct A {
                id: String,
            }
            let a: A = decode(params)?;
            let run_id = crate::automations::run_now(&state, &a.id)?;
            Ok(json!({ "run_id": run_id }))
        }
        "run_step" => {
            #[derive(Deserialize)]
            struct A {
                input: commands::RunStepInput,
            }
            let a: A = decode(params)?;
            let run_id = commands::start_run_step(state, a.input)?;
            Ok(json!({ "run_id": run_id }))
        }
        "list_runs" => {
            #[derive(Deserialize, Default)]
            #[serde(rename_all = "camelCase")]
            struct A {
                #[serde(default, alias = "project_root")]
                project_root: Option<String>,
            }
            let a: A = decode(params)?;
            ok_json(state.runs.list_runs(a.project_root.as_deref()))
        }
        "get_run" => {
            #[derive(Deserialize)]
            #[serde(rename_all = "camelCase")]
            struct A {
                #[serde(alias = "run_id")]
                run_id: String,
            }
            let a: A = decode(params)?;
            ok_json(state.runs.get_run(&a.run_id))
        }
        "respond_approval" => {
            #[derive(Deserialize)]
            #[serde(rename_all = "camelCase")]
            struct A {
                #[serde(alias = "approval_id")]
                approval_id: String,
                approved: bool,
                #[serde(default, alias = "option_id")]
                option_id: Option<String>,
            }
            let a: A = decode(params)?;
            commands::respond_approval(&state, a.approval_id, a.approved, a.option_id)?;
            Ok(Value::Null)
        }
        "get_policy" => {
            #[derive(Deserialize)]
            #[serde(rename_all = "camelCase")]
            struct A {
                #[serde(alias = "project_root")]
                project_root: String,
            }
            let a: A = decode(params)?;
            let path = crate::policy::Policy::path_for(std::path::Path::new(&a.project_root));
            ok_json(json!({
                "path": path,
                "exists": path.exists(),
                "policy": crate::policy::Policy::load(std::path::Path::new(&a.project_root))?,
            }))
        }
        "save_policy" => {
            #[derive(Deserialize)]
            #[serde(rename_all = "camelCase")]
            struct A {
                #[serde(alias = "project_root")]
                project_root: String,
                policy: crate::policy::Policy,
            }
            let a: A = decode(params)?;
            let json_text = serde_json::to_string(&a.policy).map_err(|e| e.to_string())?;
            crate::policy::Policy::parse(&json_text)?; // same validation as a hand-edited file
            let path = a.policy.save(std::path::Path::new(&a.project_root))?;
            state.runs.audit().record(
                "policy_changed",
                "user",
                &a.project_root,
                "",
                json!({ "policy": a.policy }),
            );
            ok_json(path)
        }
        "create_approver" => {
            #[derive(Deserialize)]
            struct A {
                name: String,
            }
            let a: A = decode(params)?;
            let (approver, token) = state.approvers.create(&a.name)?;
            state.runs.audit().record(
                "approver_created",
                "user",
                "",
                "",
                json!({ "approver": approver.id, "name": approver.name }),
            );
            ok_json(json!({ "approver": approver, "token": token }))
        }
        "list_approvers" => ok_json(state.approvers.list()),
        "revoke_approver" => {
            #[derive(Deserialize)]
            struct A {
                id: String,
            }
            let a: A = decode(params)?;
            let done = state.approvers.revoke(&a.id);
            if done {
                state.runs.audit().record(
                    "approver_revoked",
                    "user",
                    "",
                    "",
                    json!({ "approver": a.id }),
                );
            }
            ok_json(done)
        }
        "list_pending_approvals" => ok_json(state.runs.all_pending_approvals()),
        "export_audit_log" => {
            #[derive(Deserialize)]
            struct A {
                #[serde(default)]
                format: Option<String>,
                #[serde(default)]
                filter: crate::audit::AuditFilter,
            }
            let a: A = decode(params)?;
            ok_json(
                state
                    .runs
                    .audit()
                    .export(&a.filter, a.format.as_deref().unwrap_or("json"))?,
            )
        }
        "export_diagnostics" => ok_json(crate::logging::export_diagnostics(
            &state.paths,
            crate::DAEMON_VERSION,
        )),
        "get_startup_warnings" => ok_json(crate::persist::warnings()),
        "preflight" => ok_json(crate::health::preflight(&state.paths)),
        "get_storage_usage" => ok_json(crate::health::storage_usage(&state.paths)),
        "purge_storage" => {
            #[derive(Deserialize)]
            struct A {
                categories: Vec<String>,
                #[serde(default)]
                runs_older_than_days: Option<u64>,
            }
            let a: A = decode(params)?;
            if a.categories.iter().any(|c| c == "search") {
                state.search.clear();
            }
            let active: Vec<String> = state
                .runs
                .list_runs(None)
                .into_iter()
                .filter(|r| r.meta.status.is_active())
                .map(|r| r.meta.run_id)
                .collect();
            ok_json(crate::health::purge(
                &state.paths,
                &a.categories,
                &active,
                a.runs_older_than_days.unwrap_or(30),
            ))
        }
        "verify_audit_log" => ok_json(state.runs.audit().verify()),
        "cancel_run" => {
            #[derive(Deserialize, Default)]
            #[serde(rename_all = "camelCase")]
            struct A {
                #[serde(default, alias = "run_id")]
                run_id: Option<String>,
            }
            let a: A = decode(params)?;
            commands::cancel_run(&state, a.run_id)?;
            Ok(Value::Null)
        }
        "store_provider_key" => {
            #[derive(Deserialize)]
            #[serde(rename_all = "camelCase")]
            struct A {
                #[serde(alias = "provider_id")]
                provider_id: String,
                key: String,
            }
            let a: A = decode(params)?;
            ok_json(commands::store_provider_key(a.provider_id, a.key)?)
        }
        "delete_provider_key" => {
            #[derive(Deserialize)]
            #[serde(rename_all = "camelCase")]
            struct A {
                #[serde(alias = "provider_id")]
                provider_id: String,
            }
            let a: A = decode(params)?;
            commands::delete_provider_key(a.provider_id)?;
            Ok(Value::Null)
        }
        "has_provider_key" => {
            #[derive(Deserialize)]
            #[serde(rename_all = "camelCase")]
            struct A {
                #[serde(alias = "provider_id")]
                provider_id: String,
            }
            let a: A = decode(params)?;
            ok_json(commands::has_provider_key(a.provider_id))
        }
        "read_artifact" => {
            #[derive(Deserialize)]
            #[serde(rename_all = "camelCase")]
            struct A {
                #[serde(alias = "project_root")]
                project_root: String,
                #[serde(default, alias = "feature_slug")]
                feature_slug: Option<String>,
                #[serde(alias = "rel_path")]
                rel_path: String,
            }
            let a: A = decode(params)?;
            ok_json(commands::read_artifact(
                a.project_root,
                a.feature_slug,
                a.rel_path,
            )?)
        }
        "write_artifact" => {
            #[derive(Deserialize)]
            #[serde(rename_all = "camelCase")]
            struct A {
                #[serde(alias = "project_root")]
                project_root: String,
                #[serde(default, alias = "feature_slug")]
                feature_slug: Option<String>,
                #[serde(alias = "rel_path")]
                rel_path: String,
                content: String,
            }
            let a: A = decode(params)?;
            commands::write_artifact(a.project_root, a.feature_slug, a.rel_path, a.content)?;
            Ok(Value::Null)
        }
        "export_bundle" => {
            #[derive(Deserialize)]
            #[serde(rename_all = "camelCase")]
            struct A {
                project_root: String,
                feature_slug: String,
                format: String,
                content: String,
            }
            let a: A = decode(params)?;
            ok_json(commands::export_bundle(
                a.project_root,
                a.feature_slug,
                a.format,
                a.content,
            )?)
        }
        "publish_github_deliverable" => {
            #[derive(Deserialize)]
            #[serde(rename_all = "camelCase")]
            struct A {
                project_root: String,
                kind: String,
                title: String,
                body: String,
                #[serde(default)]
                labels: Vec<String>,
            }
            let a: A = decode(params)?;
            ok_json(commands::publish_github_deliverable(
                a.project_root,
                a.kind,
                a.title,
                a.body,
                a.labels,
            )?)
        }
        "flip_checklist_item" => {
            #[derive(Deserialize)]
            #[serde(rename_all = "camelCase")]
            struct A {
                #[serde(alias = "project_root")]
                project_root: String,
                #[serde(alias = "feature_slug")]
                feature_slug: String,
                #[serde(alias = "rel_path")]
                rel_path: String,
                #[serde(alias = "line_index")]
                line_index: usize,
                checked: bool,
            }
            let a: A = decode(params)?;
            commands::flip_checklist_item(
                a.project_root,
                a.feature_slug,
                a.rel_path,
                a.line_index,
                a.checked,
                state.runs.audit(),
            )?;
            Ok(Value::Null)
        }
        "parallel_start" => {
            #[derive(Deserialize)]
            struct A {
                input: commands::ParallelStartInput,
            }
            let a: A = decode(params)?;
            ok_json(commands::parallel_start(state, a.input)?)
        }
        "parallel_plan" | "parallel_status" | "parallel_cancel" | "parallel_discard"
        | "parallel_create_pr" => {
            #[derive(Deserialize)]
            #[serde(rename_all = "camelCase")]
            struct A {
                #[serde(alias = "project_root")]
                project_root: String,
                #[serde(alias = "feature_slug")]
                feature_slug: String,
            }
            let a: A = decode(params)?;
            let (root, slug) = (a.project_root, a.feature_slug);
            match method {
                "parallel_plan" => ok_json(commands::parallel_plan(root, slug)?),
                "parallel_status" => ok_json(commands::parallel_status(&state, root, slug)),
                "parallel_cancel" => {
                    commands::parallel_cancel(&state, root, slug)?;
                    ok_json(())
                }
                "parallel_discard" => {
                    commands::parallel_discard(&state, root, slug)?;
                    ok_json(())
                }
                // Pushes and calls the forge CLI: keep it off the async workers.
                _ => tokio::task::spawn_blocking(move || {
                    ok_json(commands::parallel_create_pr(&state, root, slug)?)
                })
                .await
                .map_err(|e| e.to_string())?,
            }
        }
        "trace_matrix" | "trace_export" | "trace_decide" => {
            #[derive(Deserialize)]
            #[serde(rename_all = "camelCase")]
            struct A {
                #[serde(alias = "project_root")]
                project_root: String,
                #[serde(alias = "feature_slug")]
                feature_slug: String,
                #[serde(default)]
                format: Option<String>,
                #[serde(default)]
                decision: Option<commands::TraceDecision>,
            }
            let a: A = decode(params)?;
            match method {
                "trace_matrix" => {
                    ok_json(commands::trace_matrix(a.project_root, a.feature_slug).await?)
                }
                "trace_export" => ok_json(
                    commands::trace_export(
                        a.project_root,
                        a.feature_slug,
                        a.format.unwrap_or_else(|| "md".into()),
                    )
                    .await?,
                ),
                _ => ok_json(
                    commands::trace_decide(
                        a.project_root,
                        a.feature_slug,
                        a.decision.ok_or("invalid params: missing decision")?,
                        state.runs.audit(),
                    )
                    .await?,
                ),
            }
        }
        "template_count" => ok_json(commands::template_count()?),
        "get_embedding_settings" => ok_json(commands::get_embedding_settings(&state)?),
        "get_search_index_status" => {
            #[derive(Deserialize)]
            #[serde(rename_all = "camelCase")]
            struct Args {
                project_root: String,
            }
            let a: Args = decode(params)?;
            ok_json(commands::get_search_index_status(&state, a.project_root))
        }
        "save_embedding_settings" => {
            #[derive(Deserialize, Default)]
            #[serde(rename_all = "camelCase")]
            struct A {
                #[serde(default, alias = "provider_id")]
                provider_id: Option<String>,
                #[serde(default)]
                model: Option<String>,
            }
            let a: A = decode(params)?;
            ok_json(commands::save_embedding_settings(
                &state,
                a.provider_id,
                a.model,
            )?)
        }
        "list_models" => {
            #[derive(Deserialize)]
            #[serde(rename_all = "camelCase")]
            struct A {
                #[serde(alias = "provider_id")]
                provider_id: String,
            }
            let a: A = decode(params)?;
            ok_json(commands::list_models(a.provider_id).await?)
        }
        "list_vendor_configs" => ok_json(commands::list_vendor_configs()),
        "get_agents_config" => ok_json(commands::get_agents_config()),
        "save_agents_config" => {
            #[derive(Deserialize)]
            struct A {
                config: acp_client::AgentsConfig,
            }
            let a: A = decode(params)?;
            commands::save_agents_config(a.config)?;
            Ok(Value::Null)
        }
        "test_acp_agent" => {
            #[derive(Deserialize)]
            #[serde(rename_all = "camelCase")]
            struct A {
                #[serde(alias = "agent_id")]
                agent_id: String,
            }
            let a: A = decode(params)?;
            ok_json(commands::test_acp_agent(a.agent_id).await)
        }
        "probe_acp_agent" => {
            #[derive(Deserialize)]
            #[serde(rename_all = "camelCase")]
            struct A {
                #[serde(alias = "agent_id")]
                agent_id: String,
                #[serde(alias = "project_root")]
                project_root: String,
            }
            let a: A = decode(params)?;
            ok_json(commands::probe_acp_agent(a.agent_id, a.project_root).await?)
        }
        "list_skills" => {
            #[derive(Deserialize, Default)]
            #[serde(rename_all = "camelCase")]
            struct A {
                #[serde(default, alias = "project_root")]
                project_root: Option<String>,
            }
            let a: A = decode(params)?;
            ok_json(commands::list_skills(a.project_root))
        }
        "list_workflows" => {
            #[derive(Deserialize, Default)]
            #[serde(rename_all = "camelCase")]
            struct A {
                #[serde(default, alias = "project_root")]
                project_root: Option<String>,
            }
            let a: A = decode(params)?;
            ok_json(commands::list_workflows(a.project_root))
        }
        "get_mcp_status" => ok_json(commands::get_mcp_status(&state)),
        "list_external_mcp" => {
            #[derive(Deserialize, Default)]
            #[serde(rename_all = "camelCase")]
            struct A {
                #[serde(default, alias = "project_root")]
                project_root: Option<String>,
            }
            let a: A = decode(params)?;
            ok_json(commands::list_external_mcp(a.project_root))
        }
        "search_memory_pages" => {
            #[derive(Deserialize)]
            #[serde(rename_all = "camelCase")]
            struct A {
                #[serde(alias = "project_root")]
                project_root: String,
                query: String,
                #[serde(default)]
                limit: Option<usize>,
            }
            let a: A = decode(params)?;
            ok_json(commands::search_memory_pages(&state, a.project_root, a.query, a.limit).await?)
        }
        "read_memory_page" => {
            #[derive(Deserialize)]
            #[serde(rename_all = "camelCase")]
            struct A {
                #[serde(alias = "project_root")]
                project_root: String,
                path: String,
            }
            let a: A = decode(params)?;
            ok_json(commands::read_memory_page(&state, a.project_root, a.path).await?)
        }
        "detect_forge" => {
            #[derive(Deserialize)]
            #[serde(rename_all = "camelCase")]
            struct A {
                #[serde(alias = "project_root")]
                project_root: String,
            }
            let a: A = decode(params)?;
            ok_json(commands::detect_forge(a.project_root))
        }
        "list_pull_requests" => {
            #[derive(Deserialize)]
            #[serde(rename_all = "camelCase")]
            struct A {
                #[serde(alias = "project_root")]
                project_root: String,
            }
            let a: A = decode(params)?;
            ok_json(commands::list_pull_requests(a.project_root)?)
        }
        "get_pull_request_detail" => {
            #[derive(Deserialize)]
            #[serde(rename_all = "camelCase")]
            struct A {
                #[serde(alias = "project_root")]
                project_root: String,
                number: u64,
            }
            let a: A = decode(params)?;
            ok_json(commands::get_pull_request_detail(a.project_root, a.number)?)
        }
        "submit_pr_review" => {
            #[derive(Deserialize)]
            #[serde(rename_all = "camelCase")]
            struct A {
                #[serde(alias = "project_root")]
                project_root: String,
                number: u64,
                verdict: team_sync::ReviewVerdict,
                summary: String,
                drafts: Vec<team_sync::DraftInlineComment>,
                checklist: Vec<team_sync::ChecklistSignOffItem>,
            }
            let a: A = decode(params)?;
            ok_json(commands::submit_pr_review(
                a.project_root,
                a.number,
                a.verdict,
                a.summary,
                a.drafts,
                a.checklist,
            )?)
        }
        "list_worktrees" => {
            #[derive(Deserialize)]
            #[serde(rename_all = "camelCase")]
            struct A {
                #[serde(alias = "project_root")]
                project_root: String,
            }
            let a: A = decode(params)?;
            ok_json(commands::list_worktrees(a.project_root)?)
        }
        "create_pr_worktree" => {
            #[derive(Deserialize)]
            #[serde(rename_all = "camelCase")]
            struct A {
                #[serde(alias = "project_root")]
                project_root: String,
                slug: String,
                #[serde(alias = "branch_name")]
                branch_name: String,
                #[serde(default, alias = "base_ref")]
                base_ref: Option<String>,
            }
            let a: A = decode(params)?;
            ok_json(commands::create_pr_worktree(
                a.project_root,
                a.slug,
                a.branch_name,
                a.base_ref,
            )?)
        }
        "remove_agent_worktree" => {
            #[derive(Deserialize)]
            #[serde(rename_all = "camelCase")]
            struct A {
                #[serde(alias = "project_root")]
                project_root: String,
                #[serde(alias = "worktree_path")]
                worktree_path: String,
            }
            let a: A = decode(params)?;
            commands::remove_agent_worktree(a.project_root.clone(), a.worktree_path.clone())?;
            state.runs.audit().record(
                "worktree_removed",
                "user",
                &a.project_root,
                "",
                json!({ "worktree": a.worktree_path }),
            );
            ok_json(())
        }
        "open_agent_pull_request" => {
            #[derive(Deserialize)]
            #[serde(rename_all = "camelCase")]
            struct A {
                #[serde(alias = "project_root")]
                project_root: String,
                #[serde(alias = "worktree_path")]
                worktree_path: String,
                title: String,
                #[serde(default)]
                body: String,
            }
            let a: A = decode(params)?;
            let url = commands::open_agent_pull_request(
                a.project_root.clone(),
                a.worktree_path.clone(),
                a.title.clone(),
                a.body,
            )?;
            state.runs.audit().record(
                "pull_request_opened",
                "user",
                &a.project_root,
                "",
                json!({ "worktree": a.worktree_path, "title": a.title, "url": url }),
            );
            ok_json(url)
        }
        "merge_agent_worktree" => {
            #[derive(Deserialize)]
            #[serde(rename_all = "camelCase")]
            struct A {
                #[serde(alias = "project_root")]
                project_root: String,
                #[serde(alias = "worktree_path")]
                worktree_path: String,
            }
            let a: A = decode(params)?;
            let res =
                commands::merge_agent_worktree(a.project_root.clone(), a.worktree_path.clone())?;
            state.runs.audit().record(
                "worktree_merged",
                "user",
                &a.project_root,
                "",
                json!({ "worktree": a.worktree_path, "merge": res }),
            );
            ok_json(res)
        }
        "get_knowledge_graph" => {
            #[derive(Deserialize)]
            #[serde(rename_all = "camelCase")]
            struct A {
                #[serde(alias = "project_root")]
                project_root: String,
            }
            let a: A = decode(params)?;
            ok_json(commands::get_knowledge_graph(a.project_root))
        }
        "search_knowledge_graph" => {
            #[derive(Deserialize)]
            #[serde(rename_all = "camelCase")]
            struct A {
                #[serde(alias = "project_root")]
                project_root: String,
                query: String,
                #[serde(default, alias = "node_type")]
                node_type: Option<team_sync::KnowledgeNodeType>,
                #[serde(default, alias = "min_score")]
                min_score: Option<f32>,
            }
            let a: A = decode(params)?;
            ok_json(commands::search_knowledge_graph(
                a.project_root,
                a.query,
                a.node_type,
                a.min_score,
            ))
        }
        "promote_to_team_memory" => {
            #[derive(Deserialize)]
            #[serde(rename_all = "camelCase")]
            struct A {
                #[serde(alias = "project_root")]
                project_root: String,
                category: String,
                slug: String,
                title: String,
                body: String,
            }
            let a: A = decode(params)?;
            ok_json(commands::promote_to_team_memory(
                a.project_root,
                a.category,
                a.slug,
                a.title,
                a.body,
            )?)
        }
        "write_team_handoff" => {
            #[derive(Deserialize)]
            #[serde(rename_all = "camelCase")]
            struct A {
                #[serde(alias = "project_root")]
                project_root: String,
                feature: String,
                author: String,
                summary: String,
                #[serde(alias = "next_step")]
                next_step: String,
            }
            let a: A = decode(params)?;
            ok_json(commands::write_team_handoff(
                a.project_root,
                a.feature,
                a.author,
                a.summary,
                a.next_step,
            )?)
        }
        "get_latest_handoff" => {
            #[derive(Deserialize)]
            #[serde(rename_all = "camelCase")]
            struct A {
                #[serde(alias = "project_root")]
                project_root: String,
                feature: String,
            }
            let a: A = decode(params)?;
            ok_json(commands::get_latest_handoff(a.project_root, a.feature))
        }
        "check_feature_spec_drift" => {
            #[derive(Deserialize)]
            #[serde(rename_all = "camelCase")]
            struct A {
                #[serde(alias = "project_root")]
                project_root: String,
                #[serde(alias = "feature_slug")]
                feature_slug: String,
            }
            let a: A = decode(params)?;
            ok_json(commands::check_feature_spec_drift(
                a.project_root,
                a.feature_slug,
            ))
        }
        "init_team_config" => {
            #[derive(Deserialize)]
            #[serde(rename_all = "camelCase")]
            struct A {
                #[serde(alias = "project_root")]
                project_root: String,
            }
            let a: A = decode(params)?;
            ok_json(commands::init_team_config(a.project_root)?)
        }
        "get_git_branch" => {
            #[derive(Deserialize)]
            #[serde(rename_all = "camelCase")]
            struct A {
                #[serde(alias = "project_root")]
                project_root: String,
            }
            let a: A = decode(params)?;
            ok_json(commands::get_git_branch(a.project_root))
        }
        "get_working_diff" => {
            #[derive(Deserialize)]
            #[serde(rename_all = "camelCase")]
            struct A {
                #[serde(alias = "project_root")]
                project_root: String,
            }
            let a: A = decode(params)?;
            ok_json(commands::get_working_diff(a.project_root)?)
        }
        "list_git_branches" => {
            #[derive(Deserialize)]
            #[serde(rename_all = "camelCase")]
            struct A {
                #[serde(alias = "project_root")]
                project_root: String,
            }
            let a: A = decode(params)?;
            ok_json(commands::list_git_branches(a.project_root)?)
        }
        "checkout_git_branch" => {
            #[derive(Deserialize)]
            #[serde(rename_all = "camelCase")]
            struct A {
                #[serde(alias = "project_root")]
                project_root: String,
                branch: String,
            }
            let a: A = decode(params)?;
            ok_json(commands::checkout_git_branch(a.project_root, a.branch)?)
        }
        "is_git_repo" => {
            #[derive(Deserialize)]
            #[serde(rename_all = "camelCase")]
            struct A {
                #[serde(alias = "project_root")]
                project_root: String,
            }
            let a: A = decode(params)?;
            ok_json(commands::is_git_repo(a.project_root))
        }
        "close_project_lsp" => {
            #[derive(Deserialize)]
            #[serde(rename_all = "camelCase")]
            struct A {
                #[serde(alias = "project_root")]
                project_root: String,
            }
            let a: A = decode(params)?;
            commands::close_project_lsp(&state, a.project_root).await?;
            Ok(Value::Null)
        }
        other => Err(format!("unknown rpc method: {other}")),
    }
}
