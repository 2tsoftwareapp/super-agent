#!/usr/bin/env node
/**
 * Zero-dependency mock `super-agentd` server (HTTP RPC + RFC6455 WebSocket)
 * with rich mock data covering every Super Agent view, workflow, approval,
 * diff, PR review, knowledge graph, and settings screen.
 *
 * Usage:
 *   node scripts/mock-daemon.mjs [--port 7499] [--token mock-token]
 */

import http from "node:http";
import crypto from "node:crypto";

const args = process.argv.slice(2);
function argVal(flag, fallback) {
  const idx = args.indexOf(flag);
  return idx >= 0 && args[idx + 1] ? args[idx + 1] : fallback;
}

const PORT = Number(argVal("--port", process.env.MOCK_DAEMON_PORT || "7499"));
const TOKEN = argVal("--token", process.env.MOCK_DAEMON_TOKEN || "mock-token");
const PROJECT_ROOT = "/mock/super-agent";

// --- Sequenced EventBus & Run Store ---
let nextSeq = 1;
const eventHistory = [];
const wsClients = new Set();
const rpcLog = [];
const pendingApprovals = new Map(); // approval_id -> { run_id, resolve }

function publishEvent(runId, kindObj) {
  const ev = {
    seq: nextSeq++,
    run_id: runId,
    ts_ms: Date.now(),
    ...kindObj,
  };
  eventHistory.push(ev);
  const run = runs.get(runId);
  if (run && ev.type === "step_stream") {
    run.events.push(ev);
  }
  const frame = encodeWsText(JSON.stringify(ev));
  for (const sock of wsClients) {
    try {
      sock.write(frame);
    } catch {
      wsClients.delete(sock);
    }
  }
  return ev;
}

function encodeWsText(text) {
  const payload = Buffer.from(text, "utf8");
  const len = payload.length;
  let header;
  if (len < 126) {
    header = Buffer.from([0x81, len]);
  } else if (len < 65536) {
    header = Buffer.alloc(4);
    header[0] = 0x81;
    header[1] = 126;
    header.writeUInt16BE(len, 2);
  } else {
    header = Buffer.alloc(10);
    header[0] = 0x81;
    header[1] = 127;
    header.writeBigUInt64BE(BigInt(len), 2);
  }
  return Buffer.concat([header, payload]);
}

// --- Rich Mock Fixtures ---
function buildLargeDiff(fileCount = 24) {
  const chunks = [];
  for (let i = 1; i <= fileCount; i++) {
    const file = `apps/desktop/src/modules/feature_${String(i).padStart(2, "0")}.ts`;
    chunks.push(
      `diff --git a/${file} b/${file}`,
      `index 1111111..2222222 100644`,
      `--- a/${file}`,
      `+++ b/${file}`,
      `@@ -1,6 +1,12 @@`,
      ` export interface Module${i}State {`,
      `-  legacyFlag: boolean;`,
      `+  daemonConnected: boolean;`,
      `+  lastSeq: number;`,
      `+  activeRunId: string | null;`,
      ` }`,
      ` export function initModule${i}() {`,
      `-  return { legacyFlag: true };`,
      `+  return { daemonConnected: true, lastSeq: ${i * 10}, activeRunId: null };`,
      ` }`,
    );
  }
  return chunks.join("\n") + "\n";
}

const MOCK_DIFF = buildLargeDiff(24);

const MOCK_PIPELINE = {
  project_root: PROJECT_ROOT,
  has_constitution: true,
  features: [
    {
      slug: "001-daemon-runtime",
      dir: `${PROJECT_ROOT}/specs/001-daemon-runtime`,
      artifacts: {
        spec: true,
        plan: true,
        tasks: true,
        checklists: [{ name: "release.md", total: 4, checked: 3 }],
        task_progress: [10, 8],
      },
    },
    {
      slug: "002-slash-commands",
      dir: `${PROJECT_ROOT}/specs/002-slash-commands`,
      artifacts: {
        spec: true,
        plan: true,
        tasks: false,
        checklists: [],
        task_progress: [0, 0],
      },
    },
    {
      slug: "003-live-review",
      dir: `${PROJECT_ROOT}/specs/003-live-review`,
      artifacts: {
        spec: true,
        plan: false,
        tasks: false,
        checklists: [],
        task_progress: [0, 0],
      },
    },
  ],
};

const MOCK_ARTIFACTS = new Map([
  [
    "constitution",
    "# Engineering Constitution\n\n- Keep daemon and UI decoupled over HTTP + WebSocket.\n- Every state transition must be verifiable.\n",
  ],
  [
    "001-daemon-runtime::spec.md",
    "# Spec: Detached Daemon Runtime\n\n## Goals\n- Runs survive UI restart.\n- Sequenced WebSocket replay via `after_seq`.\n- Pending approvals rehydrate across reconnects.\n",
  ],
  [
    "001-daemon-runtime::plan.md",
    "# Plan: Detached Daemon Runtime\n\n1. Extract `daemon-core`.\n2. Build `super-agentd` with Axum.\n3. Thin Tauri sidecar launcher.\n",
  ],
  [
    "001-daemon-runtime::tasks.md",
    "# Tasks\n\n- [x] Create `daemon-core`\n- [x] Implement `RunManager` + `.jsonl` journal\n- [ ] Add warm ACP session pooling\n",
  ],
  [
    "001-daemon-runtime::checklists/release.md",
    "# Release Checklist\n\n- [x] Unit tests pass\n- [x] WebSocket replay verified\n- [x] UI conventions pass\n- [ ] Sign macOS notarized build\n",
  ],
]);

const MOCK_PRS = [
  {
    number: 42,
    title: "feat(daemon): split detached super-agentd + WS replay",
    author: "truongdev",
    state: "open",
    is_draft: false,
    head_ref: "feat/daemon-split",
    base_ref: "main",
    url: "https://github.com/2tsoftwareapp/super-agent/pull/42",
    ci_status: "passing",
    review_decision: "APPROVED",
    forge: "github",
  },
  {
    number: 41,
    title: "fix(ui): unified chat thread + slash commands",
    author: "truongdev",
    state: "open",
    is_draft: true,
    head_ref: "fix/chat-slash-commands",
    base_ref: "main",
    url: "https://github.com/2tsoftwareapp/super-agent/pull/41",
    ci_status: "failed",
    review_decision: "REVIEW_REQUIRED",
    forge: "github",
  },
];

const MOCK_GRAPH = {
  nodes: [
    {
      id: "adr-001",
      title: "ADR-001: Detached Daemon Architecture",
      node_type: "ADR",
      rel_path: ".super-agent/memory/adr-001.md",
      summary: "Run super-agentd detached from Tauri so agent runs survive UI restarts.",
      body: "# ADR-001\nUse Axum HTTP + WS with bearer token and `.jsonl` run journal.",
      sha256: "aaa111",
      score: 0.96,
    },
    {
      id: "spec-001",
      title: "001-daemon-runtime Spec",
      node_type: "SPEC",
      rel_path: "specs/001-daemon-runtime/spec.md",
      summary: "Detached daemon runtime requirements and acceptance criteria.",
      body: "# Spec\nRuns survive UI restarts.",
      sha256: "bbb222",
      score: 0.91,
    },
    {
      id: "gotcha-001",
      title: "OpenCode MCP 3s startup delay",
      node_type: "GOTCHA",
      rel_path: ".super-agent/memory/opencode-mcp.md",
      summary: "OpenCode registers HTTP MCP tools asynchronously ~3s after session/new.",
      body: "# Gotcha\nWait up to 3s when attaching loopback MCP servers to OpenCode.",
      sha256: "ccc333",
      score: 0.88,
    },
    {
      id: "policy-001",
      title: "Strict Host Guard Policy",
      node_type: "POLICY",
      rel_path: ".specify/memory/constitution.md",
      summary: "Revert out-of-policy file edits after read-only or scoped-write turns.",
      body: "# Policy\nAlways enforce post-turn diff guard.",
      sha256: "ddd444",
      score: 0.84,
    },
    {
      id: "handoff-001",
      title: "Handoff: 001-daemon-runtime",
      node_type: "HANDOFF",
      rel_path: ".super-agent/handoffs/001.md",
      summary: "Phase 1-3 complete; next step is warm ACP session pooling.",
      body: "# Handoff\nDaemon + rehydration complete.",
      sha256: "eee555",
      score: 0.79,
    },
  ],
  edges: [
    { from: "adr-001", to: "spec-001", relation: "implements" },
    { from: "gotcha-001", to: "adr-001", relation: "informs" },
    { from: "policy-001", to: "spec-001", relation: "governs" },
    { from: "handoff-001", to: "spec-001", relation: "continues" },
  ],
};

// Seed realistic hydrated runs (including a long feature thread + an old freeform chat)
const runs = new Map();

function seedHydratedRuns() {
  // 1. Long thread in 001-daemon-runtime (so scroll-to-top & scroll-to-bottom are immediately testable!)
  for (let i = 1; i <= 5; i++) {
    const runId = `hist-feat-${i}`;
    const events = [
      {
        seq: nextSeq++,
        run_id: runId,
        ts_ms: Date.now() - 60000 + i * 1000,
        type: "step_stream",
        payload: { kind: "tool_use", name: "read_file" },
      },
      {
        seq: nextSeq++,
        run_id: runId,
        ts_ms: Date.now() - 59000 + i * 1000,
        type: "step_stream",
        payload: { kind: "tool_result", name: "read_file", ok: true, detail: `read crates/daemon-core/src/runs.rs (turn ${i})` },
      },
      {
        seq: nextSeq++,
        run_id: runId,
        ts_ms: Date.now() - 58000 + i * 1000,
        type: "step_stream",
        payload: {
          kind: "delta",
          text: `### Turn ${i} — Daemon Checkpoint\n\nVerified **RunManager** multi-run concurrency, sequenced \`EventBus\`, and \`.jsonl\` persistence.\n\n- Event replay via \`after_seq\` avoids gaps and duplicates.\n- Pending approvals survive UI restarts and resolve cleanly.\n- Process group isolation cleans up child tools on cancel.\n`,
        },
      },
      {
        seq: nextSeq++,
        run_id: runId,
        ts_ms: Date.now() - 57000 + i * 1000,
        type: "step_stream",
        payload: { kind: "done", feature_slug: "001-daemon-runtime" },
      },
    ];
    runs.set(runId, {
      run_id: runId,
      project_root: PROJECT_ROOT,
      feature_slug: "001-daemon-runtime",
      chat_id: null,
      step: i === 1 ? "specify" : "chat",
      user_input: i === 1 ? "Build detached daemon runtime" : `Check daemon checkpoint #${i} and summarize status`,
      author: { name: "OpenCode", detail: "openai/chat-latest" },
      status: "done",
      started_at_ms: Date.now() - 60000 + i * 1000,
      finished_at_ms: Date.now() - 57000 + i * 1000,
      events,
      pending_approvals: [],
      latest_seq: nextSeq - 1,
    });
  }

  // 2. Old freeform chat (feature_slug: null, chat_id: "old-chat-1") — must NOT leak into New chat!
  const oldId = "hist-freeform-1";
  const oldEvents = [
    {
      seq: nextSeq++,
      run_id: oldId,
      ts_ms: Date.now() - 30000,
      type: "step_stream",
      payload: { kind: "delta", text: "OLD_CHAT_SENTINEL_CONTENT_MUST_NOT_LEAK" },
    },
    {
      seq: nextSeq++,
      run_id: oldId,
      ts_ms: Date.now() - 29000,
      type: "step_stream",
      payload: { kind: "done", feature_slug: null },
    },
  ];
  runs.set(oldId, {
    run_id: oldId,
    project_root: PROJECT_ROOT,
    feature_slug: null,
    chat_id: "old-chat-1",
    step: "chat",
    user_input: "Old freeform question",
    author: { name: "OpenCode", detail: "openai/chat-latest" },
    status: "done",
    started_at_ms: Date.now() - 30000,
    finished_at_ms: Date.now() - 29000,
    events: oldEvents,
    pending_approvals: [],
    latest_seq: nextSeq - 1,
  });
}

seedHydratedRuns();

function snapshotRun(run) {
  return {
    ...run,
    latest_seq: nextSeq - 1,
  };
}

let currentBranch = "main";
let agentsConfig = {
  agents: [
    { id: "builtin", display: "Super Agent (built-in)", kind: "builtin", command: null, args: [], default_model: null, detected: true },
    { id: "opencode", display: "OpenCode", kind: "external-stdio", command: "opencode", args: ["acp"], default_model: "openai/chat-latest", detected: true },
    { id: "claude-code", display: "Claude Code", kind: "external-stdio", command: "claude", args: ["acp"], default_model: "claude-sonnet-5-6", detected: true },
  ],
  profiles: {
    coder: { agent_id: "opencode", model: "openai/chat-latest", mode: "build" },
    reasoning: { agent_id: "claude-code", model: "claude-sonnet-5-6", mode: "plan" },
  },
  guards: {
    acp_permission_intercept: true,
    post_turn_diff_guard: true,
    spec_drift_warning: true,
    require_distinct_reviewer: false,
    worktree_policy: "sibling",
    share_build_cache: true,
  },
  knowledge: {
    backend: "local",
    neo4j_uri: null,
    auto_index_on_pull: true,
    similarity_threshold_pct: 65,
  },
  mcp: {
    transport: "streamable-http",
    enable_lsp_code_search: true,
    enable_knowledge_memory: true,
  },
  forge: {
    gitlab_host: null,
    fetch_interval: "5m",
    auto_open_draft_pr: false,
    checklist_signoff_target: "pr_body",
  },
};

// --- RPC Dispatcher ---
async function handleRpc(method, params) {
  rpcLog.push({ ts: Date.now(), method, params });

  switch (method) {
    case "scan_pipeline":
      return MOCK_PIPELINE;
    case "is_git_repo":
      return true;
    case "get_git_branch":
      return currentBranch;
    case "list_git_branches":
      return ["main", "feat/daemon-split", "fix/chat-slash-commands"];
    case "checkout_git_branch":
      currentBranch = params.branch || "main";
      return currentBranch;
    case "get_working_diff":
      return MOCK_DIFF;
    case "check_gate":
    case "check_step_gate": {
      const step = String(params.step || "").toLowerCase();
      if (step === "chat" || step === "constitution" || step === "specify") {
        return { allowed: true, needs_confirmation: false, reason: null };
      }
      const slug = params.featureSlug ?? params.feature_slug;
      const feat = MOCK_PIPELINE.features.find((f) => f.slug === slug);
      if (!feat) {
        return { allowed: false, needs_confirmation: false, reason: "Requires specify (spec.md) first" };
      }
      if (step === "implement" && !feat.artifacts.tasks) {
        return { allowed: false, needs_confirmation: false, reason: "Requires tasks (tasks.md) before implement" };
      }
      if (step === "tasks" && !feat.artifacts.plan) {
        return { allowed: false, needs_confirmation: false, reason: "Requires plan (plan.md) before tasks" };
      }
      return { allowed: true, needs_confirmation: false, reason: null };
    }
    case "list_vendor_configs":
      return [
        { id: "anthropic", display: "Anthropic", kind: "anthropic", env: "ANTHROPIC_API_KEY", placeholder: "sk-ant-...", source: "built-in", note: null },
        { id: "openai", display: "OpenAI", kind: "openai_compat", env: "OPENAI_API_KEY", placeholder: "sk-...", source: "built-in", note: null },
        { id: "openrouter", display: "OpenRouter", kind: "openai_compat", env: "OPENROUTER_API_KEY", placeholder: "sk-or-...", source: "built-in", note: null },
      ];
    case "has_provider_key":
      return params.providerId === "anthropic" || params.provider_id === "anthropic";
    case "store_provider_key":
      return "stored";
    case "delete_provider_key":
      return null;
    case "list_models":
      return [
        { id: "claude-sonnet-5-6", name: "Claude Sonnet 5.6" },
        { id: "claude-opus-5-6", name: "Claude Opus 5.6" },
      ];
    case "get_agents_config":
      return agentsConfig;
    case "save_agents_config":
      agentsConfig = params.config;
      return null;
    case "probe_acp_agent":
      return {
        agent_name: params.agentId === "opencode" ? "OpenCode" : "Claude Code",
        agent_version: "1.4.0",
        models: [
          { value: "openai/chat-latest", name: "GPT-5 Chat Latest" },
          { value: "anthropic/claude-sonnet-5-6", name: "Claude Sonnet 5.6" },
        ],
        current_model: "openai/chat-latest",
        modes: ["build", "plan"],
      };
    case "test_acp_agent":
      return { ok: true, latency_ms: 42, detail: "ACP handshake OK (mock)" };
    case "get_embedding_settings":
      return { provider_id: "openai", model: "text-embedding-3-small" };
    case "save_embedding_settings":
      return { provider_id: params.providerId ?? null, model: params.model ?? null };
    case "list_skills":
      return [
        {
          id: "speckit-plan",
          version: 1,
          name: "Spec Kit Plan",
          description: "Generate technical implementation plan from spec.md",
          permission_profile: "scoped-write",
          allowed_write_globs: ["specs/**/plan.md"],
          required_capabilities: ["fs"],
          instructions: "Follow plan template.",
          source: "built-in",
        },
      ];
    case "list_workflows":
      return [
        {
          id: "feature-delivery",
          name: "Feature Delivery",
          version: 1,
          description: "Standard Spec Kit workflow",
          presets: { full: ["specify", "plan", "tasks", "implement"] },
          steps: [],
          source: "built-in",
        },
      ];
    case "get_mcp_status":
      return {
        running: true,
        endpoint: `http://127.0.0.1:${PORT}/mcp`,
        transport: "streamable-http",
        tool_groups: ["memory", "code_search", "lsp"],
      };
    case "list_external_mcp":
      return [
        { name: "github", transport: "stdio", policy: "read-auto-write-ask", missing_env: [], ready: true },
      ];
    case "detect_forge":
      return {
        kind: "github",
        host: "github.com",
        owner: "2tsoftwareapp",
        repo: "super-agent",
        cli_available: true,
        authenticated_user: "truongdev",
      };
    case "list_pull_requests":
      return MOCK_PRS;
    case "get_pull_request_detail": {
      const pr = MOCK_PRS.find((p) => p.number === params.number) || MOCK_PRS[0];
      return {
        summary: pr,
        body: "## Summary\nSplits detached `super-agentd` daemon and adds WS `after_seq` replay.",
        diff: buildLargeDiff(6),
        changed_files: [
          "apps/desktop/src/modules/feature_01.ts",
          "apps/desktop/src/modules/feature_02.ts",
          "apps/desktop/src/modules/feature_03.ts",
        ],
        comments: [
          {
            id: "c1",
            author: "reviewer",
            body: "Nice clean separation — please verify reconnect catch-up on slow networks.",
            path: "apps/desktop/src/modules/feature_01.ts",
            line: 4,
            created_at: "2026-12-24T12:00:00Z",
            resolved: false,
          },
        ],
        linked_spec: "specs/001-daemon-runtime/spec.md",
      };
    }
    case "submit_pr_review":
      return "Review submitted (mock)";
    case "list_worktrees":
      return [
        { path: PROJECT_ROOT, head: "e153bfe5", branch: currentBranch, is_main: true },
      ];
    case "create_pr_worktree":
      return `${PROJECT_ROOT}-wt-${params.slug}`;
    case "get_knowledge_graph":
      return MOCK_GRAPH;
    case "search_knowledge_graph": {
      const q = String(params.query || "").toLowerCase();
      if (!q) return MOCK_GRAPH;
      return {
        nodes: MOCK_GRAPH.nodes.filter(
          (n) => n.title.toLowerCase().includes(q) || n.summary.toLowerCase().includes(q),
        ),
        edges: MOCK_GRAPH.edges,
      };
    }
    case "promote_to_team_memory":
      return `.super-agent/memory/${params.slug}.md`;
    case "write_team_handoff":
      return `.super-agent/handoffs/${params.feature || "general"}.md`;
    case "get_latest_handoff":
      return {
        rel_path: ".super-agent/handoffs/001.md",
        feature: params.feature || "001-daemon-runtime",
        author: "truongdev",
        content: "Daemon split done; next step is warm ACP pooling.",
      };
    case "check_feature_spec_drift":
      return {
        drifted: params.featureSlug === "002-slash-commands",
        spec_sha256: "abc123",
        plan_recorded_sha256: params.featureSlug === "002-slash-commands" ? "old999" : "abc123",
        tasks_recorded_sha256: "abc123",
      };
    case "init_team_config":
      return [".super-agent/config.yaml"];
    case "read_artifact": {
      const rel = params.relPath ?? params.rel_path;
      const slug = params.featureSlug ?? params.feature_slug ?? "001-daemon-runtime";
      if (String(rel).includes("constitution")) return MOCK_ARTIFACTS.get("constitution");
      return MOCK_ARTIFACTS.get(`${slug}::${rel}`) || `# ${rel}\n\nMock artifact content for ${slug}.`;
    }
    case "write_artifact": {
      const rel = params.relPath ?? params.rel_path;
      const slug = params.featureSlug ?? params.feature_slug ?? "001-daemon-runtime";
      MOCK_ARTIFACTS.set(`${slug}::${rel}`, params.content);
      return null;
    }
    case "export_bundle":
      return `${params.projectRoot}/specs/${params.featureSlug}/export/${params.featureSlug}.${params.format}`;
    case "publish_github_deliverable":
      return "https://github.com/example/repo/issues/1";
    case "flip_checklist_item":
      return null;
    case "search_memory_pages":
      return [
        { path: "daemon-architecture.md", title: "Daemon Architecture", snippet: "super-agentd runs detached on 127.0.0.1:7474", score: 0.94 },
        { path: "opencode-mcp.md", title: "OpenCode MCP Delay", snippet: "Wait 3s for MCP registration after session/new", score: 0.87 },
      ];
    case "read_memory_page":
      return {
        path: params.path,
        title: "Daemon Architecture",
        body: "# Daemon Architecture\n\n`super-agentd` owns `MemoryBridge`, `LspManager`, and `RunManager`.\n",
      };
    case "close_project_lsp":
      return null;
    case "run_step": {
      const input = params.input || {};
      const runId = input.run_id || crypto.randomUUID();
      const run = {
        run_id: runId,
        project_root: input.project_root || PROJECT_ROOT,
        feature_slug: input.feature_slug ?? null,
        chat_id: input.chat_id ?? null,
        step: input.step || "chat",
        user_input: input.user_input || "",
        author: input.author || { name: "OpenCode", detail: "openai/chat-latest" },
        status: "running",
        started_at_ms: Date.now(),
        finished_at_ms: null,
        events: [],
        pending_approvals: [],
      };
      runs.set(runId, run);
      simulateRun(run);
      return { run_id: runId };
    }
    case "respond_approval": {
      const id = params.approvalId ?? params.approval_id;
      const entry = pendingApprovals.get(id);
      if (!entry) throw new Error(`no pending approval: ${id}`);
      pendingApprovals.delete(id);
      const run = runs.get(entry.runId);
      if (run) {
        run.pending_approvals = run.pending_approvals.filter((a) => a.approval_id !== id);
        run.status = "running";
      }
      publishEvent(entry.runId, { type: "approval_resolved", approval_id: id });
      entry.resolve({ approved: Boolean(params.approved), option_id: params.optionId ?? params.option_id ?? null });
      return null;
    }
    case "cancel_run": {
      const id = params.runId ?? params.run_id;
      const run = runs.get(id);
      if (run) {
        run.status = "cancelled";
        publishEvent(id, { type: "step_stream", payload: { kind: "error", message: "cancelled by user" } });
      }
      return null;
    }
    default:
      throw new Error(`unknown mock rpc method: ${method}`);
  }
}

function simulateRun(run) {
  const id = run.run_id;
  const text = run.user_input || "";

  setTimeout(() => {
    publishEvent(id, { type: "step_stream", payload: { kind: "tool_use", name: "code_search" } });
  }, 60);

  setTimeout(() => {
    publishEvent(id, {
      type: "step_stream",
      payload: { kind: "tool_result", name: "code_search", ok: true, detail: "matched 4 symbols in daemon-core" },
    });

    if (text.includes("APPROVE_CHOOSER")) {
      const apprId = `appr-chooser-${Date.now()}`;
      const req = {
        approval_id: apprId,
        run_id: id,
        tool: "ask_user",
        detail: "Choose the persistence backend for the event journal",
        preview: null,
        options: [
          { option_id: "approach-a", name: "Approach A (JSONL)", kind: "allow_once" },
          { option_id: "approach-b", name: "Approach B (SQLite)", kind: "allow_once" },
          { option_id: "cancel", name: "Cancel", kind: "reject_once" },
        ],
        chooser: true,
      };
      run.status = "waiting_approval";
      run.pending_approvals.push(req);
      publishEvent(id, { type: "approval_request", request: req });

      new Promise((resolve) => pendingApprovals.set(apprId, { runId: id, resolve })).then((ans) => {
        publishEvent(id, {
          type: "step_stream",
          payload: { kind: "delta", text: `User picked **${ans.option_id || (ans.approved ? "approved" : "denied")}**. Proceeding cleanly.` },
        });
        run.status = "done";
        run.finished_at_ms = Date.now();
        publishEvent(id, { type: "step_stream", payload: { kind: "done", feature_slug: run.feature_slug } });
      });
      return;
    }

    publishEvent(id, {
      type: "step_stream",
      payload: {
        kind: "delta",
        text: `Mock response for **${run.step}**: processed \`${text.slice(0, 60)}\` cleanly via \`super-agentd\`.`,
      },
    });
    run.status = "done";
    run.finished_at_ms = Date.now();
    publishEvent(id, { type: "step_stream", payload: { kind: "done", feature_slug: run.feature_slug } });
  }, 150);
}

// --- HTTP + WebSocket Server ---
const server = http.createServer(async (req, res) => {
  const url = new URL(req.url || "/", `http://${req.headers.host}`);
  res.setHeader("Access-Control-Allow-Origin", req.headers.origin || "*");
  res.setHeader("Access-Control-Allow-Methods", "GET, POST, OPTIONS");
  res.setHeader("Access-Control-Allow-Headers", "Authorization, Content-Type");

  if (req.method === "OPTIONS") {
    res.writeHead(204);
    res.end();
    return;
  }

  const sendJson = (code, obj) => {
    res.writeHead(code, { "Content-Type": "application/json" });
    res.end(JSON.stringify(obj));
  };

  if (url.pathname === "/api/health") {
    sendJson(200, {
      ok: true,
      version: "0.1.0-mock",
      pid: process.pid,
      uptime_secs: Math.floor(process.uptime()),
      active_runs: [...runs.values()].filter((r) => r.status === "running" || r.status === "waiting_approval").length,
      latest_seq: nextSeq - 1,
    });
    return;
  }

  if (url.pathname === "/api/_debug/calls") {
    sendJson(200, { ok: true, calls: rpcLog });
    return;
  }

  const auth = req.headers.authorization || "";
  if (auth !== `Bearer ${TOKEN}`) {
    sendJson(401, { ok: false, error: "unauthorized" });
    return;
  }

  if (url.pathname === "/api/runs" && req.method === "GET") {
    const root = url.searchParams.get("project_root");
    const list = [...runs.values()]
      .filter((r) => !root || r.project_root === root)
      .sort((a, b) => a.started_at_ms - b.started_at_ms)
      .map(snapshotRun);
    sendJson(200, { ok: true, data: list });
    return;
  }

  if (url.pathname.startsWith("/api/runs/") && req.method === "GET") {
    const id = decodeURIComponent(url.pathname.slice("/api/runs/".length));
    const run = runs.get(id);
    sendJson(200, { ok: true, data: run ? snapshotRun(run) : null });
    return;
  }

  if (url.pathname.startsWith("/api/rpc/") && req.method === "POST") {
    const method = decodeURIComponent(url.pathname.slice("/api/rpc/".length));
    let raw = "";
    for await (const chunk of req) raw += chunk;
    const body = raw ? JSON.parse(raw) : {};
    try {
      const data = await handleRpc(method, body);
      sendJson(200, { ok: true, data });
    } catch (err) {
      sendJson(400, { ok: false, error: String(err.message || err) });
    }
    return;
  }

  sendJson(404, { ok: false, error: "not found" });
});

server.on("upgrade", (req, socket) => {
  const url = new URL(req.url || "/", `http://${req.headers.host}`);
  if (url.pathname !== "/api/events" || url.searchParams.get("token") !== TOKEN) {
    socket.write("HTTP/1.1 401 Unauthorized\r\n\r\n");
    socket.destroy();
    return;
  }
  const key = req.headers["sec-websocket-key"];
  const accept = crypto
    .createHash("sha1")
    .update(key + "258EAFA5-E914-47DA-95CA-C5AB0DC85B11")
    .digest("base64");
  socket.write(
    "HTTP/1.1 101 Switching Protocols\r\n" +
      "Upgrade: websocket\r\n" +
      "Connection: Upgrade\r\n" +
      `Sec-WebSocket-Accept: ${accept}\r\n\r\n`,
  );

  wsClients.add(socket);
  const afterSeq = Number(url.searchParams.get("after_seq") || "0");
  for (const ev of eventHistory) {
    if (ev.seq > afterSeq) {
      socket.write(encodeWsText(JSON.stringify(ev)));
    }
  }
  socket.on("close", () => wsClients.delete(socket));
  socket.on("error", () => wsClients.delete(socket));
});

server.listen(PORT, "127.0.0.1", () => {
  console.log(`mock-daemon listening on http://127.0.0.1:${PORT} (token=${TOKEN})`);
});
