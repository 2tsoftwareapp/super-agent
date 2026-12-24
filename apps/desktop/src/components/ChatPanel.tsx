import { useEffect, useMemo, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { KeyRound } from "lucide-react";
import { CustomSelect, type SelectOption } from "./CustomSelect";
import { SimpleMarkdown } from "./SimpleMarkdown";
import { WorkflowStepper } from "./WorkflowStepper";
import { WorkBanners } from "./WorkBanners";
import { STEPS } from "../lib/steps";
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

type StreamPayload =
  | { kind: "run_context"; run_id: string; feature_slug: string | null }
  | { kind: "delta"; run_id: string; text: string }
  | { kind: "tool_start"; run_id: string; name: string; summary: string }
  | { kind: "tool_end"; run_id: string; name: string; is_error: boolean; preview: string }
  | { kind: "done"; run_id: string; iterations: number; feature_slug: string | null }
  | { kind: "error"; run_id: string; message: string }
  | { kind: "cancelled"; run_id: string };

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

function ApprovalCard({
  req,
  onAnswer,
}: {
  req: ApprovalReq;
  onAnswer: (id: string, decision: "allow" | "deny" | "allow-always") => void;
}) {
  return (
    <div className="sa-approval">
      <div style={{ display: "flex", alignItems: "center", justifyContent: "space-between", gap: 8, fontSize: 12 }}>
        <span className="sa-status-inline">
          <span className="sa-dot warn" />
          <strong style={{ color: "var(--sa-ink-primary)" }}>Permission required · {req.tool}</strong>
        </span>
        <span className="sa-mono sa-subnav-sub">approval pending</span>
      </div>
      <div className="sa-cmd-well">{req.detail}</div>
      <div style={{ display: "flex", gap: 8 }}>
        <button type="button" className="sa-btn-primary sa-btn-sm" onClick={() => onAnswer(req.approval_id, "allow")}>
          Approve &amp; Run
        </button>
        <button type="button" className="sa-btn-secondary sa-btn-sm" onClick={() => onAnswer(req.approval_id, "allow-always")}>
          Allow for session
        </button>
        <button type="button" className="sa-btn-ghost sa-btn-sm" onClick={() => onAnswer(req.approval_id, "deny")}>
          Deny
        </button>
      </div>
    </div>
  );
}

export function ChatPanel({
  step,
  pipeline,
  projectRoot,
  featureSlug,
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
  const [acpAgentId, setAcpAgentId] = useState(() => localStorage.getItem("super-agent-acp-agent") ?? "builtin");
  const [acpAgents, setAcpAgents] = useState<Array<{ id: string; display: string; detected: boolean }>>([
    { id: "builtin", display: "Built-in ACP", detected: true },
  ]);
  const keyStatus = useKeyStatus();
  const vendorConfigs = useVendorConfigs();
  const providerHasKey = !!keyStatus[providerId];
  const [gate, setGate] = useState<{ allowed: boolean; needs_confirmation: boolean; reason: string | null } | null>(null);
  const [liveModels, setLiveModels] = useState<Record<string, string[]>>({});
  const [catalog, setCatalog] = useState<CatalogEntry[]>([]);
  const streamEndRef = useRef<HTMLDivElement | null>(null);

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

  useEffect(() => {
    invoke<{ agents?: Array<{ id: string; display: string; detected: boolean }> }>("get_agents_config")
      .then((cfg) => {
        if (cfg?.agents && cfg.agents.length > 0) setAcpAgents(cfg.agents);
      })
      .catch(() => {});
  }, []);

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
    if (!providerHasKey) return;
    invoke<CatalogEntry[]>("list_models", { providerId })
      .then((entries) => {
        if (providerId === "openrouter") setCatalog(entries);
        setLiveModels((prev) => ({ ...prev, [providerId]: entries.map((e) => e.id) }));
      })
      .catch(() => {});
  }, [providerId, providerHasKey]);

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
      } else if (p.kind === "tool_start") {
        updateRunWorkspace(p.run_id, (current) =>
          appendMessage(current, { role: "system", variant: "tool", text: `${p.name}: ${p.summary}` }),
        );
      } else if (p.kind === "tool_end") {
        updateRunWorkspace(p.run_id, (current) =>
          appendMessage(current, {
            role: "system",
            variant: p.is_error ? "error" : "tool",
            text: `${p.name} → ${p.preview}`,
          }),
        );
      } else if (p.kind === "done") {
        const doneContext = workspaceContextForRun(p.run_id);
        updateRunWorkspace(p.run_id, (current) => ({
          ...current,
          running: false,
          activeRunId: null,
        }));
        onStepDone(doneContext, p.feature_slug);
      } else if (p.kind === "error") {
        updateRunWorkspace(p.run_id, (current) => ({
          ...appendMessage(current, { role: "system", variant: "error", text: p.message }),
          running: false,
          activeRunId: null,
          failedPrompt: current.lastPrompt,
        }));
      } else if (p.kind === "cancelled") {
        updateRunWorkspace(p.run_id, (current) => ({
          ...appendMessage(current, { role: "system", variant: "info", text: "Run cancelled." }),
          running: false,
          activeRunId: null,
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

  useEffect(() => {
    streamEndRef.current?.scrollIntoView({ behavior: "auto" });
  }, [messages.length, approvals.length]);

  const answerApproval = async (id: string, decision: "allow" | "deny" | "allow-always") => {
    const req = approvals.find((a) => a.approval_id === id);
    if (key && context) {
      updateWorkspace(key, context, (current) => ({
        ...current,
        approvals: current.approvals.filter((a) => a.approval_id !== id),
      }));
    }
    try {
      await invoke("respond_approval", { approvalId: id, decision });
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
    }));
    try {
      await invoke("run_step", {
        input: {
          step,
          project_root: projectRoot,
          feature_slug: featureSlug,
          user_input: userInput,
          provider_id: providerId,
          model,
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

  const ready = Boolean(projectRoot && providerHasKey);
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

  const acpOptions: SelectOption[] = acpAgents.map((a) => ({
    value: a.id,
    label: a.display,
    sub: a.detected ? "ready" : "not on PATH",
    dot: a.detected ? "ok" : "muted",
  }));

  const approvalOptions: SelectOption[] = [
    { value: "ask", label: "Ask shell", sub: "Confirm shell & out-of-scope writes" },
    { value: "auto-edit", label: "Auto edit", sub: "Auto file edits; confirm shell" },
    { value: "full-auto", label: "Full auto", sub: "Trusted workspace only" },
  ];

  const providerOptions: SelectOption[] = (
    vendorConfigs.length > 0
      ? vendorConfigs.map((v) => ({ id: v.id, display: v.display }))
      : Object.keys(PROVIDER_LABELS).map((id) => ({ id, display: PROVIDER_LABELS[id] }))
  ).map((v) => ({
    value: v.id,
    label: v.display,
    sub: keyStatus[v.id] ? "configured" : "no key",
    dot: keyStatus[v.id] ? "ok" : "muted",
  }));

  const activeStepWorkspace = Object.values(workspaces).find((ws) =>
    projectRoot ? stepWorkspaceMatches(ws, projectRoot, featureSlug, step) : false,
  );
  const starters = STARTER_PROMPTS[step] ?? [`Run /speckit.${step} for ${featureSlug ?? "the active project"}`];

  return (
    <div style={{ display: "flex", flexDirection: "column", height: "100%", width: "100%", minWidth: 0 }}>
      <WorkflowStepper projectRoot={projectRoot} activeStep={step} onSelectStep={onSelectStep} />
      <WorkBanners projectRoot={projectRoot} featureSlug={featureSlug} onResumeHandoff={setInput} />

      <div className="sa-stream">
        <div className="sa-session-meta">
          <div style={{ display: "flex", alignItems: "center", gap: 8, flexWrap: "wrap" }}>
            <span>
              ACP session: <code className="sa-mono">{featureSlug ?? "project"}/{step}</code>
            </span>
            <span>·</span>
            <span>{STEP_HINTS[step]}</span>
            {activeStepWorkspace && activeStepWorkspace.approvals.length > 0 && (
              <span className="sa-chip warn">approval pending</span>
            )}
          </div>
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
        </div>

        {messages.length === 0 && approvals.length === 0 ? (
          <div style={{ margin: "auto 0", display: "flex", flexDirection: "column", gap: 14, maxWidth: 560, alignSelf: "center", width: "100%" }}>
            <div style={{ display: "flex", flexDirection: "column", gap: 4 }}>
              <div className="sa-doc-h2">{STEPS.find((s) => s.id === step)?.label ?? step}</div>
              <div className="sa-setting-desc">{STEP_HINTS[step]}</div>
            </div>
            {!projectRoot ? (
              <div>
                <button type="button" className="sa-btn-primary sa-btn-sm" onClick={() => void onOpenProject()}>
                  Open project…
                </button>
              </div>
            ) : (
              <div style={{ display: "flex", flexDirection: "column", gap: 6 }}>
                {starters.map((prompt) => (
                  <button
                    key={prompt}
                    type="button"
                    className="sa-subnav-row"
                    style={{ border: "1px solid var(--sa-line-subtle)", padding: "9px 12px" }}
                    onClick={() => setInput(prompt)}
                  >
                    <span style={{ fontSize: 12.5 }}>{prompt}</span>
                  </button>
                ))}
              </div>
            )}
          </div>
        ) : (
          <>
            {messages.map((m: Msg, idx: number) => {
              if (m.role === "user") {
                return (
                  <div key={idx} className="sa-msg user">
                    <SimpleMarkdown>{m.text}</SimpleMarkdown>
                  </div>
                );
              }
              if (m.role === "system") {
                return (
                  <div key={idx} className="sa-tool-trace">
                    <span className="sa-mono" style={{ color: m.variant === "error" ? "var(--sa-danger)" : "var(--sa-ink-secondary)" }}>
                      {m.text}
                    </span>
                  </div>
                );
              }
              return (
                <div key={idx} className="sa-msg">
                  <div className="sa-msg-author">
                    <strong>{acpAgents.find((a) => a.id === acpAgentId)?.display ?? "Super Agent"}</strong>
                    <span>ACP · {model}</span>
                  </div>
                  <SimpleMarkdown>{m.text}</SimpleMarkdown>
                </div>
              );
            })}
            {approvals.map((a) => (
              <ApprovalCard key={a.approval_id} req={a} onAnswer={answerApproval} />
            ))}
            {running && (
              <div className="sa-status-inline">
                <span className="sa-dot accent" />
                <span>Running ACP turn…</span>
              </div>
            )}
          </>
        )}
        <div ref={streamEndRef} />
      </div>

      <div className="sa-composer-dock">
        {(gateBlocked || otherRun || failedPrompt) && (
          <div style={{ display: "flex", alignItems: "center", justifyContent: "space-between", marginBottom: 8, fontSize: 12 }}>
            <span style={{ color: gateBlocked ? "var(--sa-danger)" : "var(--sa-warn)" }}>
              {gateBlocked
                ? `${step} is blocked — ${gate?.reason}`
                : otherRun
                  ? `${otherRun.step} is running; output is kept with that step.`
                  : "Last run failed — restore your prompt below."}
            </span>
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
            value={input}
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
                  ? `Send instructions to ACP session (${step})… (⌘K for commands)`
                  : !projectRoot
                    ? "Open a project to begin"
                    : `Connect ${PROVIDER_LABELS[providerId] ?? providerId} to run agents`
            }
          />
          <div className="sa-composer-bar">
            <div style={{ display: "flex", alignItems: "center", gap: 6, flexWrap: "wrap" }}>
              <div aria-label="ACP Agent">
                <CustomSelect
                  ariaLabel="ACP Agent"
                  compact
                  dropUp
                  value={acpAgentId}
                  options={acpOptions}
                  onChange={(next) => {
                    setAcpAgentId(next);
                    localStorage.setItem("super-agent-acp-agent", next);
                  }}
                />
              </div>
              <CustomSelect
                ariaLabel="Approval mode"
                compact
                dropUp
                value={approvalMode}
                options={approvalOptions}
                onChange={setApprovalMode}
              />
              <CustomSelect
                ariaLabel="Provider"
                compact
                dropUp
                value={providerId}
                options={providerOptions}
                onChange={(p) => {
                  setProviderId(p);
                  setModel(staticModelsFor(p)[0] ?? MODEL_OPTIONS[p]?.[0] ?? "");
                }}
              />
              <CustomSelect
                ariaLabel="Model"
                compact
                dropUp
                hasSearch
                value={model}
                options={modelOptions.map((m) => ({ value: m.value, label: m.label, sub: m.description }))}
                onChange={(m) => {
                  if (m) setModel(m);
                }}
              />
            </div>

            {projectRoot && !providerHasKey && !running ? (
              <button type="button" className="sa-btn-primary sa-btn-sm" onClick={onOpenSetup}>
                <KeyRound size={13} /> Connect provider
              </button>
            ) : running ? (
              <button
                type="button"
                className="sa-btn-danger sa-btn-sm"
                onClick={() => invoke("cancel_run", { runId: activeRunId }).catch(() => {})}
              >
                Stop
              </button>
            ) : (
              <button
                type="button"
                className="sa-btn-primary sa-btn-sm"
                disabled={!ready || !input.trim() || gateBlocked || anyRunning}
                onClick={() => void run()}
              >
                Send
              </button>
            )}
          </div>
        </div>
      </div>
    </div>
  );
}
