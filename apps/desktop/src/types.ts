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

export type PrimaryView = "work" | "reviews" | "compare" | "automations" | "templates" | "knowledge" | "settings";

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

export interface TraceTarget {
  file: string;
  symbol: string;
  /** 1-based; 0 when the declaration is gone. */
  line: number;
  test: boolean;
  snippet: string;
}

export interface TraceLink extends TraceTarget {
  source: "tag" | "confirmed";
  drifted: boolean;
}

export interface TraceRow {
  id: string;
  kind: "functional" | "success" | "story" | "scenario";
  text: string;
  status: "missing" | "implemented" | "tested" | "drifted";
  has_test: boolean;
  links: TraceLink[];
  suggestions: TraceTarget[];
}

export interface TraceMatrix {
  feature: string;
  rows: TraceRow[];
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

export interface KnowledgePreferences {
  backend: string;
  neo4j_uri: string | null;
  auto_index_on_pull: boolean;
  similarity_threshold_pct: number;
}

export interface McpPreferences {
  transport: string;
  enable_lsp_code_search: boolean;
  enable_knowledge_memory: boolean;
}

export interface ForgePreferences {
  gitlab_host: string | null;
  fetch_interval: string;
  auto_open_draft_pr: boolean;
  checklist_signoff_target: string;
}

export interface ModelRef {
  provider_id: string;
  model: string;
}

export interface StepPreset {
  provider_id?: string | null;
  model?: string | null;
  fallbacks: ModelRef[];
}

export interface AgentsConfig {
  agents: AcpAgentEntry[];
  profiles: Record<string, RoleProfileTarget>;
  steps?: Record<string, StepPreset>;
  guards: GuardPreferences;
  knowledge: KnowledgePreferences;
  mcp?: McpPreferences;
  forge?: ForgePreferences;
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

export interface BuiltinMcpStatus {
  running: boolean;
  endpoint: string;
  transport: string;
  tool_groups: string[];
}

export interface ExternalMcpStatus {
  name: string;
  transport: string;
  policy: "read-auto-write-ask" | "always-ask" | "read-only";
  missing_env: string[];
  ready: boolean;
}

export interface ForgeInfo {
  kind: "github" | "gitlab" | "unknown";
  host: string;
  owner: string;
  repo: string;
  cli_available: boolean;
  authenticated_user: string | null;
}

export interface PullRequestSummary {
  number: number;
  title: string;
  author: string;
  state: string;
  is_draft: boolean;
  head_ref: string;
  base_ref: string;
  url: string;
  ci_status: string;
  review_decision: string;
  forge: "github" | "gitlab" | "unknown";
}

export interface PrCommentThread {
  id: string;
  author: string;
  body: string;
  path: string | null;
  line: number | null;
  created_at: string;
  resolved: boolean;
}

export interface PullRequestDetail {
  summary: PullRequestSummary;
  body: string;
  diff: string;
  changed_files: string[];
  comments: PrCommentThread[];
  linked_spec: string | null;
}

export interface DraftInlineComment {
  path: string;
  line: number;
  body: string;
}

export interface ChecklistSignOffItem {
  label: string;
  checked: boolean;
}

export interface WorktreeInfo {
  path: string;
  head: string;
  branch: string | null;
  is_main: boolean;
}

export type KnowledgeNodeType = "ADR" | "SPEC" | "GOTCHA" | "POLICY" | "HANDOFF" | "DOC";

export interface KnowledgeNode {
  id: string;
  title: string;
  node_type: KnowledgeNodeType;
  rel_path: string;
  summary: string;
  body: string;
  sha256: string;
  score: number;
}

export interface KnowledgeEdge {
  from: string;
  to: string;
  relation: string;
}

export interface KnowledgeGraph {
  nodes: KnowledgeNode[];
  edges: KnowledgeEdge[];
}

export interface SpecDriftReport {
  drifted: boolean;
  spec_sha256: string | null;
  plan_recorded_sha256: string | null;
  tasks_recorded_sha256: string | null;
}

export interface HandoffEntry {
  rel_path: string;
  feature: string;
  author: string;
  content: string;
}

export type ParallelTaskState =
  | "queued"
  | "running"
  | "testing"
  | "merging"
  | "needs_review"
  | "merged"
  | "cancelled";

export interface ParallelPlanTask {
  id: string;
  title: string;
  parallel: boolean;
  done: boolean;
}

export interface ParallelPlan {
  tasks: ParallelPlanTask[];
  estimated_tokens: number;
  test_command: string;
}

export interface ParallelTask extends ParallelPlanTask {
  state: ParallelTaskState;
  attempts: number;
  note: string | null;
}

export interface ParallelStatus {
  branch: string;
  state: "running" | "done" | "incomplete" | "cancelled";
  tasks: ParallelTask[];
  message: string | null;
  pr_url: string | null;
  approvals: {
    approval: {
      approval_id: string;
      tool: string;
      detail: string;
      preview?: string | null;
      options?: { option_id: string; name: string; kind: string }[];
    };
  }[];
}
