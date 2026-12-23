export type StepId =
  | "constitution"
  | "specify"
  | "clarify"
  | "plan"
  | "checklist"
  | "tasks"
  | "analyze"
  | "implement"
  | "converge";

export type PrimaryView = "work" | "reviews" | "knowledge" | "settings";

export interface ChecklistState {
  name: string;
  total: number;
  checked: number;
}

export interface FeatureArtifacts {
  slug: string;
  dir: string;
  artifacts: {
    spec: boolean;
    plan: boolean;
    tasks: boolean;
    checklists: ChecklistState[];
    task_progress: [number, number];
  };
}

export interface PipelineState {
  project_root: string;
  has_constitution: boolean;
  features: FeatureArtifacts[];
}

export interface AcpAgentEntry {
  id: string;
  display: string;
  kind: "builtin" | "external-stdio";
  command: string | null;
  args: string[];
  default_model: string | null;
  detected: boolean;
}

export interface RoleProfileTarget {
  agent_id: string;
  model: string | null;
  mode: string | null;
}

export interface GuardPreferences {
  acp_permission_intercept: boolean;
  post_turn_diff_guard: boolean;
  spec_drift_warning: boolean;
  require_distinct_reviewer: boolean;
  worktree_policy: string;
  share_build_cache: boolean;
}

export interface AgentsConfig {
  agents: AcpAgentEntry[];
  profiles: Record<string, RoleProfileTarget>;
  guards: GuardPreferences;
}

export interface HandshakeResult {
  ok: boolean;
  latency_ms: number;
  detail: string;
}

export interface SkillDef {
  id: string;
  version: number;
  name: string;
  description: string;
  permission_profile: "read-only" | "scoped-write" | "standard";
  allowed_write_globs: string[];
  required_capabilities: string[];
  instructions: string;
  source: "built-in" | "repo" | "user-override";
}

export interface WorkflowStepDef {
  id: string;
  label: string;
  kind: "agent" | "human_gate";
  skill: string | null;
  speckit_step: StepId | null;
  agent_profile: string | null;
  workspace: string;
  require_distinct_reviewer: boolean;
  loop_back_to: string | null;
  max_iterations: number | null;
}

export interface WorkflowDef {
  id: string;
  name: string;
  version: number;
  description: string;
  presets: Record<string, string[]>;
  steps: WorkflowStepDef[];
  source: "built-in" | "repo";
}
