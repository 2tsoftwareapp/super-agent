//! workflow-engine: declarative YAML workflow registry and gate evaluator.
//! Wraps `speckit-core` as the default `feature-delivery` workflow and supports zero-config
//! built-in workflows plus team overrides in `.super-agent/workflows/*.yaml`.

use serde::{Deserialize, Serialize};
use speckit_core::gates::{evaluate as evaluate_speckit, GateVerdict};
use speckit_core::state::FeatureArtifacts;
use speckit_core::Step;
use std::collections::BTreeMap;
use std::path::Path;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum WorkflowError {
    #[error("invalid workflow YAML: {0}")]
    InvalidYaml(#[from] serde_yaml::Error),
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StepKind {
    Agent,
    HumanGate,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum WorkflowSource {
    BuiltIn,
    Repo,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkflowStepDef {
    pub id: String,
    pub label: String,
    #[serde(default = "default_step_kind")]
    pub kind: StepKind,
    #[serde(default)]
    pub skill: Option<String>,
    #[serde(default)]
    pub speckit_step: Option<Step>,
    #[serde(default)]
    pub agent_profile: Option<String>,
    #[serde(default = "default_workspace")]
    pub workspace: String,
    #[serde(default)]
    pub require_distinct_reviewer: bool,
    #[serde(default)]
    pub loop_back_to: Option<String>,
    #[serde(default)]
    pub max_iterations: Option<u32>,
}

fn default_step_kind() -> StepKind {
    StepKind::Agent
}

fn default_workspace() -> String {
    "current".into()
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkflowDef {
    pub id: String,
    pub name: String,
    #[serde(default = "default_version")]
    pub version: u32,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub presets: BTreeMap<String, Vec<String>>,
    pub steps: Vec<WorkflowStepDef>,
    #[serde(default = "default_source")]
    pub source: WorkflowSource,
}

fn default_version() -> u32 {
    1
}

fn default_source() -> WorkflowSource {
    WorkflowSource::BuiltIn
}

const BUILTIN_WORKFLOWS: [&str; 4] = [
    include_str!("../workflows/feature-delivery.yaml"),
    include_str!("../workflows/bugfix-triage.yaml"),
    include_str!("../workflows/pr-review-assist.yaml"),
    include_str!("../workflows/team-handoff-sync.yaml"),
];

pub fn parse_workflow_yaml(
    raw: &str,
    source: WorkflowSource,
) -> Result<WorkflowDef, WorkflowError> {
    let mut def: WorkflowDef = serde_yaml::from_str(raw)?;
    def.source = source;
    Ok(def)
}

#[derive(Debug, Clone, Default)]
pub struct WorkflowRegistry {
    workflows: BTreeMap<String, WorkflowDef>,
}

impl WorkflowRegistry {
    pub fn load(project_root: Option<&Path>) -> Self {
        let mut workflows = BTreeMap::new();

        for raw in BUILTIN_WORKFLOWS {
            if let Ok(def) = parse_workflow_yaml(raw, WorkflowSource::BuiltIn) {
                workflows.insert(def.id.clone(), def);
            }
        }

        if let Some(root) = project_root {
            let dir = root.join(".super-agent").join("workflows");
            if let Ok(entries) = std::fs::read_dir(&dir) {
                for entry in entries.flatten() {
                    let path = entry.path();
                    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("");
                    if ext == "yaml" || ext == "yml" {
                        if let Ok(raw) = std::fs::read_to_string(&path) {
                            if let Ok(def) = parse_workflow_yaml(&raw, WorkflowSource::Repo) {
                                workflows.insert(def.id.clone(), def);
                            }
                        }
                    }
                }
            }
        }

        Self { workflows }
    }

    pub fn list(&self) -> Vec<WorkflowDef> {
        self.workflows.values().cloned().collect()
    }

    pub fn get(&self, id: &str) -> Option<&WorkflowDef> {
        self.workflows.get(id)
    }
}

/// Evaluate structural gates for a workflow step.
/// Delegates SpecKit steps directly to `speckit_core::gates::evaluate`.
pub fn evaluate_workflow_step(
    step: &WorkflowStepDef,
    feature: Option<&FeatureArtifacts>,
    has_constitution: bool,
) -> GateVerdict {
    if step.kind == StepKind::HumanGate {
        if step.require_distinct_reviewer {
            return GateVerdict::RequireConfirmation {
                reason: "Team gate: requires distinct reviewer sign-off (CODEOWNERS / PR approval)"
                    .into(),
            };
        }
        return GateVerdict::RequireConfirmation {
            reason: format!(
                "Human gate `{}`: confirm evidence before proceeding",
                step.label
            ),
        };
    }

    if let Some(speckit_step) = step.speckit_step {
        return evaluate_speckit(speckit_step, feature, has_constitution);
    }

    GateVerdict::Allow
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use tempfile::tempdir;

    #[test]
    fn loads_all_four_builtin_core_workflows() {
        let reg = WorkflowRegistry::load(None);
        assert_eq!(reg.list().len(), 4);
        assert!(reg.get("pr-review-assist").is_some());
        assert!(reg.get("team-handoff-sync").is_some());
        let fd = reg.get("feature-delivery").unwrap();
        assert!(fd.presets.contains_key("full"));
        assert!(fd.presets.contains_key("lite"));
        let impl_step = fd.steps.iter().find(|s| s.id == "implement").unwrap();
        assert_eq!(impl_step.speckit_step, Some(Step::Implement));
        assert_eq!(impl_step.workspace, "worktree");
    }

    #[test]
    fn loads_custom_repo_workflow_yaml() {
        let dir = tempdir().unwrap();
        let wf_dir = dir.path().join(".super-agent/workflows");
        fs::create_dir_all(&wf_dir).unwrap();
        fs::write(
            wf_dir.join("hotfix.yaml"),
            "id: hotfix\nname: Emergency Hotfix\nsteps:\n  - id: patch\n    label: Patch\n    skill: task-implementer\n    agent_profile: coder\n",
        )
        .unwrap();

        let reg = WorkflowRegistry::load(Some(dir.path()));
        assert_eq!(reg.list().len(), 5);
        assert_eq!(reg.get("hotfix").unwrap().source, WorkflowSource::Repo);
    }

    #[test]
    fn all_presets_reference_valid_steps_and_all_skills_exist_in_registry() {
        let wf_reg = WorkflowRegistry::load(None);
        let skill_reg = skill_registry::SkillRegistry::load(None, None);

        for wf in wf_reg.list() {
            let step_ids: std::collections::HashSet<&str> =
                wf.steps.iter().map(|s| s.id.as_str()).collect();
            for (preset_name, preset_steps) in &wf.presets {
                assert!(
                    !preset_steps.is_empty(),
                    "preset {preset_name} must not be empty"
                );
                for sid in preset_steps {
                    assert!(
                        step_ids.contains(sid.as_str()),
                        "workflow {} preset {} references missing step {}",
                        wf.id,
                        preset_name,
                        sid
                    );
                }
            }
            for step in &wf.steps {
                if step.kind == StepKind::Agent {
                    let skill_id = step
                        .skill
                        .as_deref()
                        .expect("agent workflow step must declare a skill");
                    assert!(
                        skill_reg.get(skill_id).is_some(),
                        "workflow {} step {} references unknown skill {}",
                        wf.id,
                        step.id,
                        skill_id
                    );
                }
            }
        }
    }

    #[test]
    fn implement_step_delegates_hard_block_to_speckit_gate_engine() {
        let reg = WorkflowRegistry::load(None);
        let fd = reg.get("feature-delivery").unwrap();
        let impl_step = fd.steps.iter().find(|s| s.id == "implement").unwrap();
        let verdict = evaluate_workflow_step(impl_step, None, true);
        assert!(
            verdict.is_blocked(),
            "implement without feature/tasks must hard-block"
        );
    }

    #[test]
    fn human_gate_requires_confirmation() {
        let reg = WorkflowRegistry::load(None);
        let fd = reg.get("feature-delivery").unwrap();
        let gate = fd.steps.iter().find(|s| s.id == "spec_gate").unwrap();
        let verdict = evaluate_workflow_step(gate, None, true);
        assert!(matches!(verdict, GateVerdict::RequireConfirmation { .. }));
    }
}
