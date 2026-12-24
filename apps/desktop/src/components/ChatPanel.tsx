import { useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import {
  ArrowUp,
  Bot,
  Check,
  ChevronDown,
  ChevronRight,
  FilePen,
  FileSearch,
  FileText,
  FolderOpen,
  GitBranch,
  KeyRound,
  Sparkles,
  Square,
  Terminal,
  Wrench,
  X,
} from "lucide-react";
import { CustomSelect, type SelectOption } from "./CustomSelect";
import { SimpleMarkdown } from "./SimpleMarkdown";
import { WorkflowStepper } from "./WorkflowStepper";
import { WorkBanners } from "./WorkBanners";
import { STEPS, STEP_ICONS } from "../lib/steps";
import type { CatalogEntry } from "../lib/models";
import { useKeyStatus, useVendorConfigs } from "../lib/providerKeys";
import { useStepGates, blockedTarget } from "../lib/stepGates";
import {
  appendMessage,
  appendStreamDelta,
  stepWorkspaceMatches,
  workspaceKey,
  type ApprovalReq,
  type Msg,
  type WorkspaceContext,
} from "../lib/workspaceSessions";
import {
  registerRun,
  rekeyRunWorkspace,
  updateRunWorkspace,
  updateWorkspace,
  useWorkspaces,
  workspaceContextForRun,
} from "../lib/workspaceStore";
import { useAppToast } from "../lib/toast";
import type { PipelineState, StepId } from "../types";

// Mirrors `StepStreamPayload` in src-tauri/src/commands.rs.
type StreamPayload =
  | { kind: "run_context"; run_id: string; feature_slug: string | null }
  | { kind: "delta"; run_id: string; text: string }
  | { kind: "tool_use"; run_id: string; name: string }
  | { kind: "tool_result"; run_id: string; name: string; ok: boolean; detail: string }
  | { kind: "artifact_written"; run_id: string; path: string }
  | { kind: "gate_blocked"; run_id: string; reason: string }
  | { kind: "done"; run_id: string; feature_slug: string | null }
  | { kind: "error"; run_id: string; message: string };

interface AcpAgent {
  id: string;
  display: string;
  kind: "builtin" | "external-stdio";
  command?: string | null;
  detected: boolean;
}

interface AcpProbe {
  agent_name: string | null;
  agent_version: string | null;
  models: { value: string; name: string }[];
  current_model: string | null;
  modes: string[];
}

type ProbeState =
  | { status: "loading" }
  | { status: "ok"; models: { value: string; name: string }[]; current: string | null }
  | { status: "error"; message: string };

const BUILTIN_AGENT_ID = "builtin";
/** Let the machine's role profiles (agents.yaml) pick the agent per step. */
const AUTO_AGENT_ID = "auto";
const CANCELLED_MESSAGE = "cancelled by user";

function shortAgentName(agent: AcpAgent): string {
  return agent.kind === "builtin" ? "Super Agent" : agent.display;
}

function shortPath(path: string): string {
  return path.split("/").slice(-3).join("/");
}

const PROVIDER_LABELS: Record<string, string> = {
  anthropic: "Anthropic",
  openai: "OpenAI",
  openrouter: "OpenRouter",
  gemini: "Gemini",
};

const MODEL_OPTIONS: Record<string, string[]> = {
  anthropic: ["claude-sonnet-4-5", "claude-opus-4-1", "claude-3-7-sonnet-latest"],
  openai: ["gpt-5", "gpt-4.1", "o3-mini"],
  openrouter: ["anthropic/claude-sonnet-4.5", "openai/gpt-5", "google/gemini-2.5-pro"],
  gemini: ["gemini-2.5-pro", "gemini-2.5-flash"],
};

function staticModelsFor(providerId: string): string[] {
  return MODEL_OPTIONS[providerId] ?? ["claude-sonnet-4-5"];
}

const STEP_HINTS: Record<StepId, string> = {
  constitution: "Define project principles and technical constraints",
  specify: "Create a numbered feature spec describing what to build and why",
  clarify: "Resolve ambiguities in the active feature spec",
  plan: "Turn the spec into a concrete technical architecture and data model",
  checklist: "Generate a reviewer acceptance checklist for the active spec",
  tasks: "Break the plan into an ordered, claimable task list",
  analyze: "Audit consistency across spec, plan, and tasks (read-only)",
  implement: "Execute tasks inside scoped workspace guardrails",
  converge: "Audit diff against spec & constitution before publishing PR",
};

const STARTER_PROMPTS: Partial<Record<StepId, string[]>> = {
  constitution: [
    "Draft a constitution from the codebase and existing docs",
    "Define strict security, audit logging, and testing principles",
  ],
  specify: [
    "Specify OAuth PKCE token refresh with 5s retry timeout and audit logging",
    "Spec out the next highest-value feature inferred from the codebase",
  ],
  implement: [
    "Implement the next unclaimed task and add locking unit tests",
  ],
};

interface ToolItem {
  name: string;
  summary: string;
  result?: string;
  error?: boolean;
}

type Block =
  | { kind: "msg"; msg: Msg; idx: number }
  | { kind: "tools"; items: ToolItem[]; idx: number };

function isToolResult(m: Msg) {
  return m.role === "system" && (m.variant === "tool" || m.variant === "error") && m.text.includes(" → ");
}

/** Collapse consecutive tool_start/tool_end messages into grouped tool-call blocks. */
function groupMessages(messages: Msg[]): Block[] {
  const blocks: Block[] = [];
  messages.forEach((m, idx) => {
    const last = blocks[blocks.length - 1];
    const isTool = m.role === "system" && m.variant === "tool";
    if (isTool || (last?.kind === "tools" && isToolResult(m))) {
      const text = (m as { text: string }).text;
      const group: Extract<Block, { kind: "tools" }> =
        last?.kind === "tools" ? last : { kind: "tools", items: [], idx };
      if (group !== last) blocks.push(group);
      const arrow = text.indexOf(" → ");
      if (arrow > -1) {
        const name = text.slice(0, arrow);
        const result = text.slice(arrow + 3);
        const open = [...group.items].reverse().find((it) => it.name === name && it.result === undefined);
        if (open) {
          open.result = result;
          open.error = m.role === "system" && m.variant === "error";
        } else {
          group.items.push({ name, summary: "", result, error: m.role === "system" && m.variant === "error" });
        }
      } else {
        const colon = text.indexOf(": ");
        group.items.push(
          colon > -1
            ? { name: text.slice(0, colon), summary: text.slice(colon + 2) }
            : { name: text, summary: "" },
        );
      }
      return;
    }
    blocks.push({ kind: "msg", msg: m, idx });
  });
  return blocks;
}

function toolIcon(name: string) {
  const n = name.toLowerCase();
  if (/bash|shell|exec|command|terminal|run/.test(n)) return Terminal;
  if (/write|edit|patch|create|apply/.test(n)) return FilePen;
  if (/grep|search|glob|find|list|ls/.test(n)) return FileSearch;
  if (/read|view|cat|open/.test(n)) return FileText;
  return Wrench;
}

function ToolGroup({ items, defaultOpen, live }: { items: ToolItem[]; defaultOpen: boolean; live: boolean }) {
  const [open, setOpen] = useState(defaultOpen);
  const pending = live && items.some((it) => it.result === undefined);
  const failed = items.filter((it) => it.error).length;
  const names = Array.from(new Set(items.map((it) => it.name))).slice(0, 3).join(", ");
  return (
    <div className="sa-tools">
      <button type="button" className="sa-tools-head" aria-expanded={open} onClick={() => setOpen((v) => !v)}>
        {open ? <ChevronDown size={15} /> : <ChevronRight size={15} />}
        <span className="sa-tools-count">
          {items.length} tool call{items.length === 1 ? "" : "s"}
        </span>
        <span className="sa-tools-names sa-mono">{names}</span>
        {pending && <span className="sa-dot accent pulse" aria-label="running" />}
        {failed > 0 && <span className="sa-chip danger">{failed} failed</span>}
      </button>
      {open && (
        <div className="sa-tools-list">
          {items.map((it, i) => {
            const Icon = toolIcon(it.name);
            const done = it.result !== undefined;
            const row = (
              <>
                <Icon size={15} strokeWidth={1.75} className="sa-tool-ico" />
                <span className="sa-tool-name sa-mono">{it.name}</span>
                <span className="sa-tool-sum sa-mono">{it.summary}</span>
                <span className="sa-tool-status">
                  {!done ? (
                    live ? <span className="sa-dot accent pulse" /> : null
                  ) : it.error ? (
                    <X size={15} style={{ color: "var(--sa-danger)" }} />
                  ) : (
                    <Check size={15} style={{ color: "var(--sa-ok)" }} />
                  )}
                </span>
              </>
            );
            return done && it.result ? (
              <details key={i} className="sa-tool-row">
                <summary>{row}</summary>
                <pre className={`sa-tool-result${it.error ? " error" : ""}`}>{it.result}</pre>
              </details>
            ) : (
              <div key={i} className="sa-tool-row">
                <div className="sa-tool-line">{row}</div>
              </div>
            );
          })}
        </div>
      )}
    </div>
  );
}

function ApprovalCard({
  req,
  onAnswer,
}: {
  req: ApprovalReq;
  onAnswer: (id: string, approved: boolean, optionId?: string) => void;
}) {
  const agentOptions = req.options ?? [];
  return (
    <div className="sa-approval">
      <div style={{ display: "flex", alignItems: "center", justifyContent: "space-between", gap: 8, fontSize: 14 }}>
        <span className="sa-status-inline">
          <span className="sa-dot warn" />
          <strong style={{ color: "var(--sa-ink-primary)" }}>Permission required · {req.tool}</strong>
        </span>
        <span className="sa-mono sa-subnav-sub">approval pending</span>
      </div>
      <div className="sa-cmd-well">{req.detail}</div>
      {req.chooser && (
        <div className="sa-subnav-sub">The agent is asking you to choose — it is never answered automatically.</div>
      )}
      <div style={{ display: "flex", gap: 8, flexWrap: "wrap" }}>
        {agentOptions.length > 0 ? (
          agentOptions.map((o, i) => {
            const allow = o.kind.startsWith("allow");
            const cls = !allow ? "sa-btn-ghost" : i === 0 || o.kind === "allow_once" ? "sa-btn-primary" : "sa-btn-secondary";
            return (
              <button
                key={o.option_id}
                type="button"
                className={`${cls} sa-btn-sm`}
                onClick={() => onAnswer(req.approval_id, allow, o.option_id)}
              >
                {o.name || o.kind}
              </button>
            );
          })
        ) : (
          <>
            <button type="button" className="sa-btn-primary sa-btn-sm" onClick={() => onAnswer(req.approval_id, true)}>
              Approve &amp; Run
            </button>
            <button type="button" className="sa-btn-ghost sa-btn-sm" onClick={() => onAnswer(req.approval_id, false)}>
              Deny
            </button>
          </>
        )}
      </div>
    </div>
  );
}

export function ChatPanel({
  step,
  pipeline,
  projectRoot,
  featureSlug,
  repoLabel,
  branch,
  onBranchChanged,
  injectedPrompt,
  onSelectStep,
  onStepDone,
  onOpenProject,
  onOpenSetup,
}: {
  step: StepId;
  pipeline: PipelineState | null;
  projectRoot: string | null;
  featureSlug: string | null;
  repoLabel: string;
  branch: string | null;
  onBranchChanged: () => void;
  injectedPrompt?: { id: number; text: string } | null;
  onSelectStep: (s: StepId) => void;
  onStepDone: (context: WorkspaceContext | null, completedFeatureSlug: string | null) => void;
  onOpenProject: () => Promise<void>;
  onOpenSetup: () => void;
}) {
  const toast = useAppToast();
  const workspaces = useWorkspaces();
  const stepGates = useStepGates(projectRoot, featureSlug, pipeline);
  const [providerId, setProviderId] = useState(() => localStorage.getItem("super-agent-provider") ?? "anthropic");
  const [model, setModel] = useState(() => localStorage.getItem("super-agent-model") ?? "claude-sonnet-4-5");
  const [approvalMode, setApprovalMode] = useState(() => localStorage.getItem("super-agent-approval-mode") ?? "ask");
  const keyStatus = useKeyStatus();
  const vendorConfigs = useVendorConfigs();
  const providerHasKey = !!keyStatus[providerId];
  const [agents, setAgents] = useState<AcpAgent[]>([]);
  const [hasRoleProfiles, setHasRoleProfiles] = useState(false);
  const [agentId, setAgentId] = useState(() => localStorage.getItem("super-agent-acp-agent") ?? BUILTIN_AGENT_ID);
  const [agentModels, setAgentModels] = useState<Record<string, string>>(() => {
    try {
      return JSON.parse(localStorage.getItem("super-agent-acp-models") ?? "{}");
    } catch {
      return {};
    }
  });
  const [probes, setProbes] = useState<Record<string, ProbeState>>({});
  const [gate, setGate] = useState<{ allowed: boolean; needs_confirmation: boolean; reason: string | null } | null>(null);
  const [liveModels, setLiveModels] = useState<Record<string, string[]>>({});
  const [catalog, setCatalog] = useState<CatalogEntry[]>([]);
  const streamEndRef = useRef<HTMLDivElement | null>(null);
  const inputRef = useRef<HTMLTextAreaElement | null>(null);

  const context: WorkspaceContext | null = projectRoot ? { projectRoot, featureSlug, step } : null;
  const key = context ? workspaceKey(context.projectRoot, context.featureSlug, context.step) : null;
  const workspace = key ? workspaces[key] : undefined;
  const input = workspace?.draft ?? "";
  const messages = workspace?.messages ?? [];
  const approvals = workspace?.approvals ?? [];
  const running = workspace?.running ?? false;
  const activeRunId = workspace?.activeRunId ?? null;
  const failedPrompt = workspace?.failedPrompt ?? null;
  const anyRunning = Object.values(workspaces).some((candidate) => candidate.running);
  const otherRun = Object.values(workspaces).find((candidate) => candidate.running && candidate.key !== key);
  const currentContextRef = useRef<{ key: string | null; context: WorkspaceContext | null }>({ key: null, context: null });

  useEffect(() => {
    currentContextRef.current = { key, context };
  }, [key, context]);

  const setInput = (value: string) => {
    if (!key || !context) return;
    updateWorkspace(key, context, (current) => ({ ...current, draft: value }));
  };

  useEffect(() => {
    if (!injectedPrompt || !key || !context) return;
    updateWorkspace(key, context, (current) => ({
      ...current,
      draft: current.draft ? `${current.draft}\n\n${injectedPrompt.text}` : injectedPrompt.text,
    }));
  }, [injectedPrompt?.id]);

  useEffect(() => {
    localStorage.setItem("super-agent-provider", providerId);
  }, [providerId]);
  useEffect(() => {
    localStorage.setItem("super-agent-model", model);
  }, [model]);
  useEffect(() => {
    localStorage.setItem("super-agent-approval-mode", approvalMode);
  }, [approvalMode]);
  useEffect(() => {
    localStorage.setItem("super-agent-acp-agent", agentId);
  }, [agentId]);
  useEffect(() => {
    localStorage.setItem("super-agent-acp-models", JSON.stringify(agentModels));
  }, [agentModels]);

  // Installed ACP agents (agents.yaml). Only detected ones can run.
  useEffect(() => {
    invoke<{ agents: AcpAgent[]; profiles?: Record<string, { agent_id: string }> }>("get_agents_config")
      .then((cfg) => {
        const detected = Array.isArray(cfg?.agents) ? cfg.agents.filter((a) => a.detected) : [];
        setAgents(detected);
        // "Auto" only makes sense once a role profile points at an installed external agent.
        setHasRoleProfiles(
          Object.values(cfg?.profiles ?? {}).some((p) =>
            detected.some((a) => a.id === p.agent_id && a.kind === "external-stdio"),
          ),
        );
      })
      .catch(() => setAgents([]));
  }, []);

  const isAuto = agentId === AUTO_AGENT_ID && hasRoleProfiles;
  const activeAgent = agents.find((a) => a.id === agentId) ?? null;
  const isExternal = activeAgent?.kind === "external-stdio";
  // A stored agent that is no longer installed falls back to the built-in adapter.
  useEffect(() => {
    if (agentId === AUTO_AGENT_ID) {
      if (agents.length > 0 && !hasRoleProfiles) setAgentId(BUILTIN_AGENT_ID);
    } else if (agents.length > 0 && !agents.some((a) => a.id === agentId)) {
      setAgentId(BUILTIN_AGENT_ID);
    }
  }, [agents, agentId, hasRoleProfiles]);

  const probe = activeAgent ? probes[activeAgent.id] : undefined;
  // The model sent to the backend: for ACP agents it is the agent-native id (e.g. `openai/gpt-5.2`).
  const externalModel = isExternal && probe?.status === "ok"
    ? (agentModels[activeAgent!.id] && probe.models.some((m) => m.value === agentModels[activeAgent!.id])
        ? agentModels[activeAgent!.id]
        : probe.current ?? "")
    : "";
  const runModel = isExternal ? externalModel : model;

  // External agents advertise their own models; ask the agent itself (session/new).
  const probeProject = projectRoot ?? "";
  useEffect(() => {
    if (!isExternal || !activeAgent || !projectRoot) return;
    if (probes[activeAgent.id]?.status === "ok" || probes[activeAgent.id]?.status === "loading") return;
    const id = activeAgent.id;
    setProbes((prev) => ({ ...prev, [id]: { status: "loading" } }));
    invoke<AcpProbe>("probe_acp_agent", { agentId: id, projectRoot })
      .then((probe) =>
        setProbes((prev) => ({
          ...prev,
          [id]: { status: "ok", models: probe.models ?? [], current: probe.current_model ?? null },
        })),
      )
      .catch((e) => setProbes((prev) => ({ ...prev, [id]: { status: "error", message: String(e) } })));
  }, [isExternal, activeAgent?.id, probeProject]);

  const configuredKey = Object.keys(keyStatus)
    .filter((id) => keyStatus[id])
    .sort()
    .join(",");
  useEffect(() => {
    for (const id of configuredKey ? configuredKey.split(",") : []) {
      invoke<CatalogEntry[]>("list_models", { providerId: id })
        .then((entries) => {
          if (id === "openrouter") setCatalog(entries);
          setLiveModels((prev) => ({ ...prev, [id]: entries.map((e) => e.id) }));
        })
        .catch(() => {});
    }
  }, [configuredKey]);

  const [branches, setBranches] = useState<string[]>([]);
  const [switchingBranch, setSwitchingBranch] = useState(false);
  useEffect(() => {
    if (!projectRoot || !branch) {
      setBranches([]);
      return;
    }
    invoke<string[]>("list_git_branches", { projectRoot })
      .then((list) => setBranches(Array.isArray(list) ? list : []))
      .catch(() => setBranches([]));
  }, [projectRoot, branch]);

  const switchBranch = async (next: string) => {
    if (!projectRoot || next === branch) return;
    setSwitchingBranch(true);
    try {
      await invoke<string>("checkout_git_branch", { projectRoot, branch: next });
      toast.success(`Switched to ${next}`);
    } catch (e) {
      toast.error("Could not switch branch", String(e));
    } finally {
      onBranchChanged();
      setSwitchingBranch(false);
    }
  };

  useEffect(() => {
    if (!projectRoot) {
      setGate(null);
      return;
    }
    invoke<{ allowed: boolean; needs_confirmation: boolean; reason: string | null }>("check_step_gate", {
      projectRoot,
      step,
      featureSlug,
    })
      .then(setGate)
      .catch(() => setGate(null));
  }, [projectRoot, step, featureSlug, pipeline]);

  useEffect(() => {
    const unlistenStream = listen<StreamPayload>("step-stream", (event) => {
      const p = event.payload;
      if (p.kind === "run_context") {
        if (p.feature_slug) rekeyRunWorkspace(p.run_id, p.feature_slug);
      } else if (p.kind === "delta") {
        updateRunWorkspace(p.run_id, (current) => appendStreamDelta(current, p.text));
      } else if (p.kind === "tool_use") {
        updateRunWorkspace(p.run_id, (current) =>
          appendMessage(current, { role: "system", variant: "tool", text: `${p.name}: ` }),
        );
      } else if (p.kind === "tool_result") {
        updateRunWorkspace(p.run_id, (current) =>
          appendMessage(current, {
            role: "system",
            variant: p.ok ? "tool" : "error",
            text: `${p.name} → ${p.detail.length > 240 ? `${p.detail.slice(0, 240)}…` : p.detail}`,
          }),
        );
      } else if (p.kind === "artifact_written") {
        updateRunWorkspace(p.run_id, (current) =>
          appendMessage(current, { role: "system", variant: "success", text: `Saved ${shortPath(p.path)}` }),
        );
      } else if (p.kind === "gate_blocked") {
        updateRunWorkspace(p.run_id, (current) => ({
          ...appendMessage(current, { role: "system", variant: "warning", text: p.reason }),
          running: false,
          activeRunId: null,
        }));
      } else if (p.kind === "done") {
        const doneContext = workspaceContextForRun(p.run_id);
        updateRunWorkspace(p.run_id, (current) => ({
          ...current,
          running: false,
          activeRunId: null,
        }));
        onStepDone(doneContext, p.feature_slug);
      } else if (p.kind === "error") {
        const cancelled = p.message === CANCELLED_MESSAGE;
        updateRunWorkspace(p.run_id, (current) => ({
          ...appendMessage(current, {
            role: "system",
            variant: cancelled ? "info" : "error",
            text: cancelled ? "Run cancelled." : p.message,
          }),
          running: false,
          activeRunId: null,
          failedPrompt: cancelled ? null : current.lastPrompt,
        }));
      }
    });

    const unlistenApproval = listen<ApprovalReq>("approval-request", (event) => {
      const req = event.payload;
      const runId = req.runId;
      if (runId) {
        updateRunWorkspace(runId, (current) => ({
          ...current,
          approvals: [...current.approvals, req],
        }));
      } else if (currentContextRef.current.key && currentContextRef.current.context) {
        updateWorkspace(currentContextRef.current.key, currentContextRef.current.context, (current) => ({
          ...current,
          approvals: [...current.approvals, req],
        }));
      }
    });

    return () => {
      void unlistenStream.then((fn) => fn());
      void unlistenApproval.then((fn) => fn());
    };
  }, [onStepDone]);

  useLayoutEffect(() => {
    const el = inputRef.current;
    if (!el) return;
    el.style.height = "auto";
    el.style.height = `${Math.min(el.scrollHeight, 208)}px`;
  }, [input]);

  useEffect(() => {
    streamEndRef.current?.scrollIntoView({ behavior: "auto" });
  }, [messages.length, approvals.length]);

  const answerApproval = async (id: string, approved: boolean, optionId?: string) => {
    const req = approvals.find((a) => a.approval_id === id);
    if (key && context) {
      updateWorkspace(key, context, (current) => ({
        ...current,
        approvals: current.approvals.filter((a) => a.approval_id !== id),
      }));
    }
    try {
      await invoke("respond_approval", { approvalId: id, approved, optionId: optionId ?? null });
    } catch (e) {
      toast.error("Approval response failed", String(e));
      if (req?.runId) {
        updateRunWorkspace(req.runId, (current) =>
          appendMessage(current, { role: "system", variant: "error", text: `approval failed: ${e}` }),
        );
      }
    }
  };

  const run = async (submitted = input) => {
    if (!projectRoot || !context || !key || !submitted.trim() || (gate && !gate.allowed) || running || anyRunning) return;
    const userInput = submitted;
    const runId = crypto.randomUUID();
    registerRun(runId, key);
    updateWorkspace(key, context, (current) => ({
      ...current,
      draft: "",
      messages: [...current.messages, { role: "user", text: userInput }],
      running: true,
      activeRunId: runId,
      failedPrompt: null,
      lastPrompt: userInput,
      authorTag: runAuthor,
    }));
    try {
      await invoke("run_step", {
        input: {
          step,
          project_root: projectRoot,
          feature_slug: featureSlug,
          user_input: userInput,
          agent_id: isAuto ? AUTO_AGENT_ID : activeAgent?.id ?? BUILTIN_AGENT_ID,
          provider_id: providerId,
          model: runModel,
          approval_mode: approvalMode,
          confirmed: gate?.needs_confirmation ? true : undefined,
          run_id: runId,
        },
      });
    } catch (e) {
      updateRunWorkspace(runId, (current) => ({
        ...appendMessage(current, { role: "system", variant: "error", text: `invoke failed: ${e}` }),
        running: false,
        activeRunId: null,
        failedPrompt: userInput,
      }));
    }
  };

  const ready = Boolean(projectRoot && (isAuto || (isExternal ? probe?.status === "ok" : providerHasKey)));
  const gateBlocked = gate != null && !gate.allowed;
  const target = blockedTarget(stepGates[step]?.reason ?? gate?.reason);

  const modelIds = useMemo(() => {
    const statics = staticModelsFor(providerId);
    return liveModels[providerId]?.length
      ? [...statics.filter((m) => liveModels[providerId].includes(m)), ...liveModels[providerId].filter((m) => !statics.includes(m))]
      : statics;
  }, [liveModels, providerId]);

  const modelOptions = useMemo(() => {
    const items =
      providerId === "openrouter" && catalog.length > 0
        ? catalog.map((e) => ({ value: e.id, label: e.name || e.id, description: e.id.split("/")[0] }))
        : modelIds.map((id) => ({ value: id, label: id, description: undefined as string | undefined }));
    if (model && !items.some((item) => item.value === model)) {
      return [{ value: model, label: model, description: "custom" }, ...items];
    }
    return items;
  }, [providerId, catalog, modelIds, model]);

  // One picker for provider + model: every model of every connected provider (plus the
  // active one), each tagged with the provider it belongs to.
  const providerName = (id: string) =>
    vendorConfigs.find((v) => v.id === id)?.display ?? PROVIDER_LABELS[id] ?? id;
  const modelChoices: SelectOption[] = useMemo(() => {
    const ids = Array.from(
      new Set([providerId, ...Object.keys(keyStatus).filter((id) => keyStatus[id])]),
    );
    const out: SelectOption[] = [];
    for (const id of ids) {
      const list =
        id === providerId
          ? modelOptions.map((m) => ({ id: m.value, label: m.label, description: m.description }))
          : (liveModels[id]?.length ? liveModels[id] : staticModelsFor(id)).map((m) => ({
              id: m,
              label: m,
              description: undefined as string | undefined,
            }));
      for (const m of list) {
        out.push({
          value: `${id}::${m.id}`,
          label: m.label,
          sub: [providerName(id), m.description === "custom" ? "custom" : null].filter(Boolean).join(" · "),
          dot: keyStatus[id] ? "ok" : "muted",
        });
      }
    }
    return out;
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [providerId, modelOptions, keyStatus, liveModels, vendorConfigs]);

  const agentOptions: SelectOption[] = [
    ...agents.map((a) => ({
      value: a.id,
      label: shortAgentName(a),
      sub: a.kind === "builtin" ? "In-process · uses your API keys" : `ACP · ${a.command ?? a.id}`,
      dot: "ok" as const,
    })),
    ...(hasRoleProfiles
      ? [{ value: AUTO_AGENT_ID, label: "Auto", sub: "Role profiles pick the agent per step", dot: "ok" as const }]
      : []),
  ];
  const externalModelOptions: SelectOption[] =
    probe?.status === "ok"
      ? probe.models.map((m) => ({ value: m.value, label: m.name, sub: m.value === m.name ? undefined : m.value }))
      : [];
  const runAuthor = isExternal && activeAgent
    ? { name: shortAgentName(activeAgent), detail: externalModel || "default model" }
    : { name: "Super Agent", detail: `${providerName(providerId)} · ${model}` };

  const approvalOptions: SelectOption[] = [
    { value: "ask", label: "Ask shell", sub: "Confirm shell & out-of-scope writes" },
    { value: "auto-edit", label: "Auto edit", sub: "Auto file edits; confirm shell" },
    { value: "full-auto", label: "Full auto", sub: "Trusted workspace only" },
  ];

  const activeStepWorkspace = Object.values(workspaces).find((ws) =>
    projectRoot ? stepWorkspaceMatches(ws, projectRoot, featureSlug, step) : false,
  );
  const starters = STARTER_PROMPTS[step] ?? [`Run /speckit.${step} for ${featureSlug ?? "the active project"}`];

  const blocks = groupMessages(messages);
  const StepIcon = STEP_ICONS[step];
  const stepLabel = STEPS.find((s) => s.id === step)?.label ?? step;
  const agentName = isAuto ? "Auto" : activeAgent ? shortAgentName(activeAgent) : "Super Agent";
  const canSend = ready && !!input.trim() && !gateBlocked && !anyRunning;

  return (
    <div className="sa-chat">
      <WorkflowStepper projectRoot={projectRoot} activeStep={step} onSelectStep={onSelectStep} />

      <div className="sa-stream">
        <div className="sa-stream-inner">
          <WorkBanners projectRoot={projectRoot} featureSlug={featureSlug} onResumeHandoff={setInput} />

          {messages.length === 0 && approvals.length === 0 ? (
            <div className="sa-hero">
              <div className="sa-hero-icon">
                <StepIcon size={23} strokeWidth={1.6} />
              </div>
              <h1 className="sa-hero-title">{stepLabel}</h1>
              <p className="sa-hero-sub">
                {STEP_HINTS[step]}
                {projectRoot && (
                  <>
                    {" "}
                    in <span className="sa-mono">{repoLabel}</span>
                  </>
                )}
              </p>
              {!projectRoot ? (
                <button type="button" className="sa-btn-primary" onClick={() => void onOpenProject()}>
                  <FolderOpen size={16} /> Open project…
                </button>
              ) : (
                <div className="sa-starters">
                  {starters.map((prompt) => (
                    <button key={prompt} type="button" className="sa-starter" onClick={() => setInput(prompt)}>
                      <Sparkles size={16} strokeWidth={1.75} />
                      <span>{prompt}</span>
                    </button>
                  ))}
                </div>
              )}
            </div>
          ) : (
            <>
              {blocks.map((b, bi) => {
                if (b.kind === "tools") {
                  const isLast = bi === blocks.length - 1;
                  return (
                    <ToolGroup
                      key={`t${b.idx}`}
                      items={b.items}
                      defaultOpen={isLast && running}
                      live={isLast && running}
                    />
                  );
                }
                const m = b.msg;
                if (m.role === "user") {
                  return (
                    <div key={b.idx} className="sa-msg user">
                      <SimpleMarkdown>{m.text}</SimpleMarkdown>
                    </div>
                  );
                }
                if (m.role === "system") {
                  return (
                    <div key={b.idx} className={`sa-notice ${m.variant}`}>
                      <span className="sa-mono">{m.text}</span>
                    </div>
                  );
                }
                return (
                  <div key={b.idx} className="sa-msg assistant">
                    <div className="sa-msg-author">
                      <span className="sa-avatar">
                        <Sparkles size={12.5} strokeWidth={2} />
                      </span>
                      <strong>{m.author?.name ?? agentName}</strong>
                      <span className="sa-muted">{m.author?.detail ?? `${providerName(providerId)} · ${model}`}</span>
                    </div>
                    <SimpleMarkdown>{m.text}</SimpleMarkdown>
                  </div>
                );
              })}
              {approvals.map((a) => (
                <ApprovalCard key={a.approval_id} req={a} onAnswer={answerApproval} />
              ))}
              {running && (
                <div className="sa-status-inline sa-working">
                  <span className="sa-dot accent pulse" />
                  <span>Working…</span>
                </div>
              )}
            </>
          )}
          <div ref={streamEndRef} />
        </div>
      </div>

      <div className="sa-composer-dock">
        <div className="sa-composer-col">
          {(gateBlocked || otherRun || failedPrompt || (activeStepWorkspace && activeStepWorkspace.approvals.length > 0)) && (
            <div className="sa-composer-notice">
              <span style={{ color: gateBlocked ? "var(--sa-danger)" : "var(--sa-warn)" }}>
                {gateBlocked
                  ? `${step} is blocked — ${gate?.reason}`
                  : otherRun
                    ? `${otherRun.step} is running; output is kept with that step.`
                    : failedPrompt
                      ? "Last run failed — restore your prompt below."
                      : "approval pending — answer the request above to continue."}
              </span>
              {gateBlocked && target && target !== step && (
                <button
                  type="button"
                  className="sa-btn-secondary sa-btn-sm"
                  aria-label={`Go to ${target}`}
                  onClick={() => onSelectStep(target)}
                >
                  Go to {STEPS.find((s) => s.id === target)?.label ?? target}
                </button>
              )}
              {failedPrompt && (
                <button
                  type="button"
                  className="sa-btn-ghost sa-btn-sm"
                  onClick={() => {
                    if (!key || !context) return;
                    updateWorkspace(key, context, (current) => ({ ...current, draft: failedPrompt, failedPrompt: null }));
                  }}
                >
                  Restore prompt
                </button>
              )}
            </div>
          )}

          <div className="sa-composer">
            <textarea
              ref={inputRef}
              value={input}
              rows={2}
              onChange={(e) => setInput(e.target.value)}
              onKeyDown={(e) => {
                if (e.key === "Enter" && !e.shiftKey) {
                  e.preventDefault();
                  void run();
                }
              }}
              disabled={!ready || gateBlocked}
              placeholder={
                gateBlocked
                  ? `${step} is blocked — resolve the prerequisite first`
                  : ready
                    ? `Ask ${agentName} to work on ${stepLabel.toLowerCase()}…`
                    : !projectRoot
                      ? "Open a project to begin"
                      : isExternal
                        ? probe?.status === "error"
                          ? `${agentName} could not start: ${probe.message}`
                          : `Connecting to ${agentName}…`
                        : `Connect ${PROVIDER_LABELS[providerId] ?? providerId} to run agents`
              }
            />
            <div className="sa-composer-bar">
              <div className="sa-composer-tools">
                {agents.length > 1 && (
                  <CustomSelect
                    ariaLabel="ACP agent"
                    compact
                    ghost
                    dropUp
                    icon={<Bot size={14} />}
                    title={running ? "Stop the run before switching agent" : `Agent · ${agentName}`}
                    value={agentId}
                    options={agentOptions}
                    disabled={running || anyRunning}
                    onChange={setAgentId}
                  />
                )}
                {isExternal && activeAgent ? (
                  <CustomSelect
                    ariaLabel="Model"
                    compact
                    ghost
                    dropUp
                    hasSearch
                    title={
                      probe?.status === "error"
                        ? probe.message
                        : probe?.status === "ok"
                          ? `${agentName} · ${externalModel || "default model"}`
                          : `Reading models from ${agentName}…`
                    }
                    value={externalModel}
                    options={
                      externalModelOptions.length > 0
                        ? externalModelOptions
                        : [{ value: "", label: probe?.status === "error" ? "Unavailable" : probe?.status === "ok" ? "Agent default" : "Loading models…" }]
                    }
                    disabled={probe?.status !== "ok" || externalModelOptions.length === 0 || running}
                    onChange={(next) => setAgentModels((prev) => ({ ...prev, [activeAgent.id]: next }))}
                  />
                ) : (
                  <CustomSelect
                    ariaLabel="Model"
                    compact
                    ghost
                    dropUp
                    hasSearch
                    title={`${providerName(providerId)} · ${model}`}
                    value={`${providerId}::${model}`}
                    options={modelChoices}
                    onChange={(next) => {
                      const at = next.indexOf("::");
                      if (at < 0) return;
                      setProviderId(next.slice(0, at));
                      setModel(next.slice(at + 2));
                    }}
                  />
                )}
                <CustomSelect
                  ariaLabel="Approval mode"
                  compact
                  ghost
                  dropUp
                  value={approvalMode}
                  options={approvalOptions}
                  onChange={setApprovalMode}
                />
                {branch && (
                  <CustomSelect
                    ariaLabel="Git branch"
                    compact
                    ghost
                    dropUp
                    hasSearch={branches.length > 8}
                    icon={<GitBranch size={14} />}
                    title={running ? "Stop the run before switching branch" : `Git branch · ${repoLabel}`}
                    value={branch}
                    options={(branches.includes(branch) ? branches : [branch, ...branches]).map((b) => ({
                      value: b,
                      label: b,
                    }))}
                    disabled={running || anyRunning || switchingBranch}
                    onChange={(next) => void switchBranch(next)}
                  />
                )}
              </div>

              <div className="sa-composer-send">
                {projectRoot && !providerHasKey && !running ? (
                  <button type="button" className="sa-btn-primary sa-btn-sm" onClick={onOpenSetup}>
                    <KeyRound size={15} /> Connect provider
                  </button>
                ) : running ? (
                  <button
                    type="button"
                    className="sa-send-btn stop"
                    aria-label="Stop"
                    title="Stop run"
                    onClick={() => invoke("cancel_run", { runId: activeRunId }).catch(() => {})}
                  >
                    <Square size={12.5} fill="currentColor" />
                  </button>
                ) : (
                  <button
                    type="button"
                    className="sa-send-btn"
                    aria-label="Send"
                    title="Send (⏎)"
                    disabled={!canSend}
                    onClick={() => void run()}
                  >
                    <ArrowUp size={17} strokeWidth={2.25} />
                  </button>
                )}
              </div>
            </div>
          </div>
          <div className="sa-composer-hint">
            <span>⏎ send · ⇧⏎ newline · ⌘K commands</span>
            <span className="sa-mono">{featureSlug ?? "project"}/{step}</span>
          </div>
        </div>
      </div>
    </div>
  );
}
