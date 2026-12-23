//! acp-client: ACP (Agent Client Protocol) host client, Built-in ACP Adapter,
//! machine-local agent profile configuration, and Strict Host Guard.

pub mod config;
pub mod guard;
pub mod protocol;
pub mod transport;

pub use config::{AcpAgentEntry, AgentKind, AgentsConfig, GuardPreferences, RoleProfileTarget};
pub use guard::{BaselineSnapshot, GuardReport, GuardViolation, WritePolicy};
pub use protocol::{
    ClientCapabilities, ContentBlock, InitializeParams, JsonRpcRequest, JsonRpcResponse,
    McpServerSpec, NewSessionParams, PermissionOutcome, PermissionRequest, PromptParams,
    SessionUpdate, ACP_PROTOCOL_VERSION,
};
pub use transport::{run_builtin_turn, test_stdio_handshake, AcpError, HandshakeResult, TurnOutcome};

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use tempfile::tempdir;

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
    }

    #[test]
    fn strict_guard_readonly_reverts_new_and_modified_but_preserves_preexisting_dirty() {
        let dir = tempdir().unwrap();
        let dirty_file = dir.path().join("src/dirty.rs");
        fs::create_dir_all(dirty_file.parent().unwrap()).unwrap();
        fs::write(&dirty_file, "// dev's uncommitted work\n").unwrap();

        let snap = BaselineSnapshot::capture(dir.path()).unwrap();

        // Simulate an agent modifying the dev's dirty file and creating an unauthorized file
        fs::write(&dirty_file, "// agent clobbered this!\n").unwrap();
        let rogue_file = dir.path().join("src/rogue.rs");
        fs::write(&rogue_file, "fn bad() {}\n").unwrap();

        let report = snap.enforce(&WritePolicy::ReadOnly).unwrap();
        assert_eq!(report.violations.len(), 2);
        assert!(report.violations.iter().all(|v| v.reverted));
        assert_eq!(
            fs::read_to_string(&dirty_file).unwrap(),
            "// dev's uncommitted work\n"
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

        // Agent writes both an allowed spec file and a forbidden src file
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
}
