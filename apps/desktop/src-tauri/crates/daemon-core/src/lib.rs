//! Tauri-free core engine for `super-agentd`.
//!
//! Owns `MemoryBridge`, `LspManager`, `RunManager`, `EventBus`, and all RPC handlers
//! so the daemon can run detached from the desktop UI.

pub mod approvers;
pub mod audit;
pub mod automations;
pub mod commands;
pub mod events;
pub mod health;
pub mod logging;
pub mod parallel;
pub mod paths;
pub mod persist;
pub mod policy;
pub mod rpc;
pub mod runs;
pub mod search_service;

use std::sync::Arc;
use std::time::Instant;

use events::EventBus;
use paths::DaemonPaths;
use runs::RunManager;

pub const DAEMON_VERSION: &str = env!("CARGO_PKG_VERSION");

pub struct DaemonState {
    pub paths: DaemonPaths,
    pub memory: Arc<memory_bridge::MemoryBridge>,
    pub lsp: Arc<lsp::LspManager>,
    pub events: Arc<EventBus>,
    pub runs: Arc<RunManager>,
    pub automations: Arc<automations::AutomationStore>,
    pub approvers: Arc<approvers::ApproverStore>,
    pub search: Arc<search_service::SearchService>,
    pub parallel: parallel::Jobs,
    pub started_at: Instant,
}

impl DaemonState {
    pub fn open(paths: DaemonPaths) -> Result<Arc<Self>, String> {
        paths.ensure_dirs().map_err(|e| e.to_string())?;
        paths.migrate_legacy_memory_if_needed();
        let memory =
            memory_bridge::MemoryBridge::open(&paths.memory_dir()).map_err(|e| e.to_string())?;
        let events = Arc::new(EventBus::default());
        let runs = Arc::new(RunManager::new(paths.runs_dir(), Arc::clone(&events)));
        let automations = Arc::new(automations::AutomationStore::open(
            paths.home.join("automations.json"),
        ));
        let approvers = Arc::new(approvers::ApproverStore::open(
            paths.home.join("approvers.json"),
        ));
        let search = Arc::new(search_service::SearchService::new(paths.data_dir()));
        Ok(Arc::new(Self {
            paths,
            memory: Arc::new(memory),
            lsp: Arc::new(lsp::LspManager::default()),
            events,
            runs,
            automations,
            approvers,
            search,
            parallel: Default::default(),
            started_at: Instant::now(),
        }))
    }

    pub fn uptime_secs(&self) -> u64 {
        self.started_at.elapsed().as_secs()
    }
}
