//! Machine-local ACP agent registry and role profile mapping (~/.config/super-agent/agents.yaml).
//! Repo workflows only reference abstract role profiles (`coder`, `reasoning`, `reviewer`, `handoff`);
//! each developer's machine maps those profiles to their preferred local ACP CLI or Built-in Adapter.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum AgentKind {
    Builtin,
    ExternalStdio,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AcpAgentEntry {
    pub id: String,
    pub display: String,
    pub kind: AgentKind,
    #[serde(default)]
    pub command: Option<String>,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default)]
    pub default_model: Option<String>,
    #[serde(default)]
    pub detected: bool,
    /// Extra command-line arguments per approval mode (`ask` | `auto-edit` | `full-auto`), appended
    /// to `args`. This is how the approval level reaches agents that take it as a flag.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub mode_args: BTreeMap<String, Vec<String>>,
}

impl AcpAgentEntry {
    /// `args` plus the flags configured for this approval mode.
    pub fn args_for(&self, approval_mode: &str) -> Vec<String> {
        let mut args = self.args.clone();
        if let Some(extra) = self.mode_args.get(approval_mode) {
            args.extend(extra.iter().cloned());
        }
        args
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RoleProfileTarget {
    pub agent_id: String,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub mode: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelRef {
    pub provider_id: String,
    pub model: String,
}

/// Built-in agent routing for one workflow step. Unset provider or model inherits the composer's.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct StepPreset {
    #[serde(default)]
    pub provider_id: Option<String>,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub fallbacks: Vec<ModelRef>,
}

impl StepPreset {
    /// Routes to try in order, starting from the preset or the inherited default.
    pub fn routes(&self, provider_id: &str, model: &str) -> Vec<ModelRef> {
        // A provider and its model only make sense together.
        let primary = match (&self.provider_id, &self.model) {
            (Some(p), Some(m)) if !p.is_empty() && !m.is_empty() => (p.as_str(), m.as_str()),
            _ => (provider_id, model),
        };
        let mut routes = vec![ModelRef {
            provider_id: primary.0.into(),
            model: primary.1.into(),
        }];
        for fallback in &self.fallbacks {
            if !routes.contains(fallback) {
                routes.push(fallback.clone());
            }
        }
        routes
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GuardPreferences {
    #[serde(default = "default_true")]
    pub acp_permission_intercept: bool,
    #[serde(default = "default_true")]
    pub post_turn_diff_guard: bool,
    #[serde(default = "default_true")]
    pub spec_drift_warning: bool,
    #[serde(default = "default_true")]
    pub require_distinct_reviewer: bool,
    #[serde(default = "default_worktree_policy")]
    pub worktree_policy: String,
    #[serde(default = "default_true")]
    pub share_build_cache: bool,
}

fn default_true() -> bool {
    true
}

fn default_worktree_policy() -> String {
    "on-demand".into()
}

impl Default for GuardPreferences {
    fn default() -> Self {
        Self {
            acp_permission_intercept: true,
            post_turn_diff_guard: true,
            spec_drift_warning: true,
            require_distinct_reviewer: true,
            worktree_policy: default_worktree_policy(),
            share_build_cache: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KnowledgePreferences {
    #[serde(default = "default_kb_backend")]
    pub backend: String,
    #[serde(default)]
    pub neo4j_uri: Option<String>,
    #[serde(default = "default_true")]
    pub auto_index_on_pull: bool,
    #[serde(default = "default_similarity_pct")]
    pub similarity_threshold_pct: u32,
}

fn default_kb_backend() -> String {
    "local".into()
}

fn default_similarity_pct() -> u32 {
    72
}

impl Default for KnowledgePreferences {
    fn default() -> Self {
        Self {
            backend: default_kb_backend(),
            neo4j_uri: None,
            auto_index_on_pull: true,
            similarity_threshold_pct: default_similarity_pct(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct McpPreferences {
    #[serde(default = "default_mcp_transport")]
    pub transport: String,
    #[serde(default = "default_true")]
    pub enable_lsp_code_search: bool,
    #[serde(default = "default_true")]
    pub enable_knowledge_memory: bool,
}

fn default_mcp_transport() -> String {
    "loopback-http-shim".into()
}

impl Default for McpPreferences {
    fn default() -> Self {
        Self {
            transport: default_mcp_transport(),
            enable_lsp_code_search: true,
            enable_knowledge_memory: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ForgePreferences {
    #[serde(default)]
    pub gitlab_host: Option<String>,
    #[serde(default = "default_fetch_interval")]
    pub fetch_interval: String,
    #[serde(default = "default_true")]
    pub auto_open_draft_pr: bool,
    #[serde(default = "default_checklist_target")]
    pub checklist_signoff_target: String,
}

fn default_fetch_interval() -> String {
    "60s".into()
}

fn default_checklist_target() -> String {
    "pr-review-body".into()
}

impl Default for ForgePreferences {
    fn default() -> Self {
        Self {
            gitlab_host: None,
            fetch_interval: default_fetch_interval(),
            auto_open_draft_pr: true,
            checklist_signoff_target: default_checklist_target(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentsConfig {
    pub agents: Vec<AcpAgentEntry>,
    pub profiles: BTreeMap<String, RoleProfileTarget>,
    /// Keyed by step id (`specify`, `plan`, ..., `chat`).
    #[serde(default)]
    pub steps: BTreeMap<String, StepPreset>,
    #[serde(default)]
    pub guards: GuardPreferences,
    #[serde(default)]
    pub knowledge: KnowledgePreferences,
    #[serde(default)]
    pub mcp: McpPreferences,
    #[serde(default)]
    pub forge: ForgePreferences,
}

impl Default for AgentsConfig {
    fn default() -> Self {
        let mut profiles = BTreeMap::new();
        profiles.insert(
            "coder".into(),
            RoleProfileTarget {
                agent_id: "builtin".into(),
                model: Some("claude-sonnet-5-6".into()),
                mode: Some("code".into()),
            },
        );
        profiles.insert(
            "reasoning".into(),
            RoleProfileTarget {
                agent_id: "builtin".into(),
                model: Some("claude-sonnet-5-6".into()),
                mode: Some("plan".into()),
            },
        );
        profiles.insert(
            "reviewer".into(),
            RoleProfileTarget {
                agent_id: "builtin".into(),
                model: Some("claude-sonnet-5-6".into()),
                mode: Some("read-only".into()),
            },
        );
        profiles.insert(
            "handoff".into(),
            RoleProfileTarget {
                agent_id: "builtin".into(),
                model: Some("claude-sonnet-5-6".into()),
                mode: Some("fast".into()),
            },
        );

        Self {
            agents: default_agents(),
            profiles,
            steps: BTreeMap::new(),
            guards: GuardPreferences::default(),
            knowledge: KnowledgePreferences::default(),
            mcp: McpPreferences::default(),
            forge: ForgePreferences::default(),
        }
    }
}

pub fn default_agents() -> Vec<AcpAgentEntry> {
    vec![
        AcpAgentEntry {
            id: "builtin".into(),
            display: "Built-in Super Agent Adapter".into(),
            kind: AgentKind::Builtin,
            command: None,
            args: vec![],
            default_model: Some("claude-sonnet-5-6".into()),
            detected: true,
            mode_args: BTreeMap::new(),
        },
        AcpAgentEntry {
            id: "claude-code".into(),
            display: "Claude Code".into(),
            kind: AgentKind::ExternalStdio,
            // The `claude` CLI has no ACP mode; Anthropic's adapter wraps the Agent SDK behind ACP.
            command: Some("npx".into()),
            args: vec!["-y".into(), "@agentclientprotocol/claude-agent-acp".into()],
            default_model: Some("claude-sonnet-5-6".into()),
            detected: false,
            mode_args: BTreeMap::new(),
        },
        AcpAgentEntry {
            id: "codex".into(),
            display: "Codex CLI".into(),
            kind: AgentKind::ExternalStdio,
            // The codex CLI has no ACP mode; the ACP project's adapter wraps it (replaces
            // `@zed-industries/codex-acp`, which cannot decode current model catalogs). Its start
            // mode is chosen with `session/set_mode`, not argv.
            command: Some("npx".into()),
            args: vec!["-y".into(), "@agentclientprotocol/codex-acp".into()],
            default_model: Some("gpt-5.4".into()),
            detected: false,
            mode_args: BTreeMap::new(),
        },
        AcpAgentEntry {
            id: "agy".into(),
            display: "Antigravity (agy)".into(),
            kind: AgentKind::ExternalStdio,
            command: Some("agy".into()),
            args: vec!["acp".into()],
            default_model: None,
            detected: false,
            // `--sandbox` was tried for ask/auto-edit but did not restrict anything on macOS, so it is
            // not offered as protection. Those levels rely on agy's own session modes.
            mode_args: BTreeMap::from([(
                "full-auto".to_string(),
                vec!["--dangerously-skip-permissions".to_string()],
            )]),
        },
        AcpAgentEntry {
            id: "opencode".into(),
            display: "OpenCode".into(),
            kind: AgentKind::ExternalStdio,
            command: Some("opencode".into()),
            args: vec!["acp".into()],
            default_model: None,
            detected: false,
            mode_args: BTreeMap::new(),
        },
    ]
}

pub fn config_path() -> PathBuf {
    let base = std::env::var("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|_| {
            let home = std::env::var("HOME").unwrap_or_else(|_| "/tmp".into());
            PathBuf::from(home).join(".config")
        });
    base.join("super-agent").join("agents.yaml")
}

/// Directories where agent CLIs are commonly installed. A GUI-launched app inherits a minimal
/// PATH, so these are searched in addition to it.
fn extra_bin_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Some(home) = std::env::var_os("HOME").map(PathBuf::from) {
        for rel in [
            ".opencode/bin",
            ".local/bin",
            ".cargo/bin",
            ".bun/bin",
            ".volta/bin",
            ".npm-global/bin",
        ] {
            dirs.push(home.join(rel));
        }
    }
    for abs in ["/opt/homebrew/bin", "/usr/local/bin"] {
        dirs.push(PathBuf::from(abs));
    }
    dirs
}

/// PATH for spawned agents: the inherited one plus the well-known install dirs.
pub fn augmented_path() -> std::ffi::OsString {
    let mut parts: Vec<PathBuf> = std::env::var_os("PATH")
        .map(|p| std::env::split_paths(&p).collect())
        .unwrap_or_default();
    for d in extra_bin_dirs() {
        if !parts.contains(&d) {
            parts.push(d);
        }
    }
    std::env::join_paths(parts).unwrap_or_default()
}

/// Resolve a bare command name to an absolute path using [`augmented_path`]; paths pass through.
pub fn resolve_command(cmd: &str) -> PathBuf {
    if cmd.contains('/') {
        return PathBuf::from(cmd);
    }
    for dir in std::env::split_paths(&augmented_path()) {
        let candidate = dir.join(cmd);
        if candidate.is_file() {
            return candidate;
        }
    }
    PathBuf::from(cmd)
}

pub fn is_command_on_path(cmd: &str) -> bool {
    resolve_command(cmd).is_file()
}

impl AgentsConfig {
    pub fn load_from(path: &Path) -> Self {
        let mut cfg = std::fs::read_to_string(path)
            .ok()
            .and_then(|s| serde_yaml::from_str::<AgentsConfig>(&s).ok())
            .unwrap_or_default();
        cfg.migrate_defaults();
        cfg.refresh_detected();
        cfg
    }

    /// Bring configs saved by older versions up to date: add default agents that did not exist
    /// yet, and replace the old `codex` entry (the codex CLI has no ACP mode).
    fn migrate_defaults(&mut self) {
        let claude = |id: &str| id == "builtin" || id == "claude-code";
        let saved_models = self
            .agents
            .iter_mut()
            .filter(|a| claude(&a.id))
            .map(|a| &mut a.default_model)
            .chain(
                self.profiles
                    .values_mut()
                    .filter(|p| claude(&p.agent_id))
                    .map(|p| &mut p.model),
            );
        for model in saved_models.flatten() {
            *model = providers::anthropic::replace_retired_model(model).to_string();
        }
        for preset in self.steps.values_mut() {
            let primary = preset.provider_id.as_deref().zip(preset.model.as_mut());
            let fallbacks = preset
                .fallbacks
                .iter_mut()
                .map(|f| (f.provider_id.as_str(), &mut f.model));
            for (provider, model) in primary.into_iter().chain(fallbacks) {
                if provider == "anthropic" {
                    *model = providers::anthropic::replace_retired_model(model).to_string();
                }
            }
        }
        for def in default_agents() {
            match self.agents.iter_mut().find(|a| a.id == def.id) {
                None => self.agents.push(def),
                Some(existing) => {
                    if def.id == "codex"
                        && (existing.command.as_deref() == Some("codex")
                            || existing
                                .args
                                .iter()
                                .any(|a| a == "@zed-industries/codex-acp"))
                    {
                        existing.command = def.command;
                        existing.args = def.args;
                        existing.mode_args.clear();
                    }
                    if existing.mode_args.is_empty() && !def.mode_args.is_empty() {
                        existing.mode_args = def.mode_args;
                    }
                }
            }
        }
    }

    pub fn load() -> Self {
        Self::load_from(&config_path())
    }

    pub fn save_to(&self, path: &Path) -> Result<(), String> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        let yaml = serde_yaml::to_string(self).map_err(|e| e.to_string())?;
        std::fs::write(path, yaml).map_err(|e| e.to_string())
    }

    pub fn save(&self) -> Result<(), String> {
        self.save_to(&config_path())
    }

    pub fn refresh_detected(&mut self) {
        for agent in &mut self.agents {
            agent.detected = match agent.kind {
                AgentKind::Builtin => true,
                AgentKind::ExternalStdio => agent
                    .command
                    .as_deref()
                    .map(is_command_on_path)
                    .unwrap_or(false),
            };
        }
    }
}

#[cfg(test)]
mod mode_args_tests {
    use super::*;

    #[test]
    fn step_preset_overrides_or_inherits_the_default() {
        let fallback = ModelRef {
            provider_id: "openai".into(),
            model: "gpt-5".into(),
        };
        let mut preset = StepPreset {
            fallbacks: vec![fallback.clone()],
            ..Default::default()
        };
        let inherited = preset.routes("anthropic", "claude-sonnet-5-6");
        assert_eq!(inherited[0].model, "claude-sonnet-5-6");
        assert_eq!(inherited[1], fallback);
        preset.provider_id = Some("ollama".into());
        preset.model = Some("llama3:8b".into());
        assert_eq!(preset.routes("anthropic", "x")[0].provider_id, "ollama");
    }

    #[test]
    fn retired_claude_models_in_saved_configs_migrate() {
        let mut old = AgentsConfig::default();
        old.profiles.get_mut("coder").unwrap().model = Some("claude-sonnet-4-5".into());
        old.migrate_defaults();
        assert_eq!(
            old.profiles["coder"].model.as_deref(),
            Some("claude-sonnet-5-6")
        );
    }

    #[test]
    fn codex_uses_acp_adapter_and_old_entries_migrate() {
        let codex = default_agents()
            .into_iter()
            .find(|a| a.id == "codex")
            .unwrap();
        assert_eq!(
            codex.args_for("full-auto"),
            vec!["-y", "@agentclientprotocol/codex-acp"]
        );

        for (command, args) in [
            ("codex", vec![]),
            (
                "npx",
                vec!["-y".to_string(), "@zed-industries/codex-acp".to_string()],
            ),
        ] {
            let mut old = AgentsConfig::default();
            let saved = old.agents.iter_mut().find(|a| a.id == "codex").unwrap();
            saved.command = Some(command.into());
            saved.args = args;
            old.migrate_defaults();
            let migrated = old.agents.iter().find(|a| a.id == "codex").unwrap();
            assert_eq!(migrated.command, codex.command);
            assert_eq!(migrated.args, codex.args);
        }
    }

    #[test]
    fn mode_args_are_appended_and_migrated_into_old_configs() {
        let agy = default_agents()
            .into_iter()
            .find(|a| a.id == "agy")
            .unwrap();
        assert_eq!(agy.args_for("ask"), vec!["acp"]);
        assert_eq!(
            agy.args_for("full-auto"),
            vec!["acp", "--dangerously-skip-permissions"]
        );

        let mut old = AgentsConfig {
            agents: vec![AcpAgentEntry {
                mode_args: BTreeMap::new(),
                ..agy
            }],
            ..AgentsConfig::default()
        };
        old.migrate_defaults();
        let migrated = old.agents.iter().find(|a| a.id == "agy").unwrap();
        assert!(migrated
            .args_for("full-auto")
            .contains(&"--dangerously-skip-permissions".to_string()));
    }
}
