mod commands;

use commands::{
    delete_provider_key,
    get_embedding_settings,
    list_models,
    list_vendor_configs,
    get_agents_config,
    save_agents_config,
    test_acp_agent,
    probe_acp_agent,
    list_skills,
    list_workflows,
    get_mcp_status,
    list_external_mcp,
    detect_forge,
    list_pull_requests,
    get_pull_request_detail,
    submit_pr_review,
    list_worktrees,
    create_pr_worktree,
    get_knowledge_graph,
    search_knowledge_graph,
    promote_to_team_memory,
    write_team_handoff,
    get_latest_handoff,
    check_feature_spec_drift,
    init_team_config,
    get_git_branch,
    get_working_diff,
    list_git_branches,
    checkout_git_branch,
    cancel_run, check_gate, flip_checklist_item, has_provider_key, read_artifact, respond_approval,
    read_memory_page, run_step, scan_pipeline, save_embedding_settings, search_memory_pages,
    store_provider_key, write_artifact, ApprovalRegistry, RunCancellation,
    close_project_lsp,
};
use speckit_core::TemplateStore;
use tauri::Manager as _;

#[tauri::command]
fn template_count() -> Result<usize, String> {
    let root = if let Ok(p) = std::env::var("SUPER_AGENT_SPECKIT_CONTENT") {
        p.into()
    } else {
        std::path::PathBuf::from("../speckit-templates")
    };
    let store = TemplateStore::load_verified(&root).map_err(|e| e.to_string())?;
    Ok(store.len())
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_shell::init())
        .plugin(tauri_plugin_dialog::init())
        .setup(|app| {
            // Embedded ai-memory lives in the app-private data dir: it does not
            // share state with any machine-wide ai-memory service by design.
            let dir = app
                .path()
                .app_data_dir()
                .unwrap_or_else(|_| std::env::temp_dir().join("super-agent-memory-fallback"))
                .join("memory");
            std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
            let bridge = memory_bridge::MemoryBridge::open(&dir).map_err(|e| e.to_string())?;
            app.manage(std::sync::Arc::new(bridge));
            Ok(())
        })
        .manage(std::sync::Arc::new(lsp::LspManager::default()))
        .manage(ApprovalRegistry::default())
        .manage(RunCancellation::default())
        .invoke_handler(tauri::generate_handler![
            scan_pipeline,
            check_gate,
            run_step,
            respond_approval,
            cancel_run,
            store_provider_key,
            has_provider_key,
            read_artifact,
            read_memory_page,
            search_memory_pages,
            write_artifact,
            flip_checklist_item,
            template_count,
            delete_provider_key,
            get_embedding_settings,
            save_embedding_settings,
            list_models,
            list_vendor_configs,
            get_agents_config,
            save_agents_config,
            test_acp_agent,
            probe_acp_agent,
            list_skills,
            list_workflows,
            get_mcp_status,
            list_external_mcp,
            detect_forge,
            list_pull_requests,
            get_pull_request_detail,
            submit_pr_review,
            list_worktrees,
            create_pr_worktree,
            get_knowledge_graph,
            search_knowledge_graph,
            promote_to_team_memory,
            write_team_handoff,
            get_latest_handoff,
            check_feature_spec_drift,
            init_team_config,
            get_git_branch,
            get_working_diff,
            list_git_branches,
            checkout_git_branch,
            commands::is_git_repo,
            close_project_lsp,])
        .run(tauri::generate_context!())
        .expect("error while running super-agent desktop");
}
