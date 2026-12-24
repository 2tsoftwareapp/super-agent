mod daemon_launcher;

use daemon_launcher::DaemonConnection;

#[tauri::command]
async fn get_daemon_connection() -> Result<DaemonConnection, String> {
    daemon_launcher::ensure_daemon().await
}

#[tauri::command]
async fn stop_daemon() -> Result<(), String> {
    daemon_launcher::stop_daemon().await
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_shell::init())
        .plugin(tauri_plugin_dialog::init())
        .setup(|_app| {
            // Warm up / attach to the detached `super-agentd` daemon immediately on launch.
            tauri::async_runtime::spawn(async {
                if let Err(e) = daemon_launcher::ensure_daemon().await {
                    eprintln!("[super-agent desktop] daemon warm-up failed: {e}");
                }
            });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            get_daemon_connection,
            stop_daemon,
        ])
        .run(tauri::generate_context!())
        .expect("error while running super-agent desktop");
}
