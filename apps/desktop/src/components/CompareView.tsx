import { useCallback, useEffect, useMemo, useState } from "react";
import { rpc as invoke } from "../lib/daemon";
import { parseUnifiedDiff } from "../lib/diffParser";
import { useKeyStatus } from "../lib/providerKeys";
import { useAppToast } from "../lib/toast";
import { registerRun, updateWorkspace, useWorkspaces } from "../lib/workspaceStore";
import { sessionKey, type ApprovalReq, type WorkspaceContext } from "../lib/workspaceSessions";
import { worktreeSlug } from "../lib/worktrees";
import { DEFAULT_MODEL } from "../lib/modelIds";

interface AgentEntry {
  id: string;
  display: string;
  kind: "builtin" | "external-stdio";
  detected: boolean;
}

interface Lane {
  agentId: string;
  display: string;
  path: string;
  slug: string;
  chatId: string;
  key: string;
  error?: string;
}

/** Survives switching views so running comparisons are not lost from the UI. */
const STORE_KEY = "super-agent-compare";
function loadSaved(): { prompt: string; lanes: Lane[] } {
  try {
    const v = JSON.parse(localStorage.getItem(STORE_KEY) ?? "null");
    if (v && typeof v.prompt === "string" && Array.isArray(v.lanes)) return v;
  } catch {
    /* ignore corrupt state */
  }
  return { prompt: "", lanes: [] };
}
const saved = loadSaved();

function modelFor(agentId: string): string {
  if (agentId === "builtin") return localStorage.getItem("super-agent-model") ?? DEFAULT_MODEL;
  try {
    return JSON.parse(localStorage.getItem("super-agent-acp-models") ?? "{}")[agentId] ?? "";
  } catch {
    return "";
  }
}

/**
 * Run one prompt on several agents at once, each in its own git worktree, then compare the
 * resulting diffs side by side and keep the one you like.
 */
export function CompareView({
  projectRoot,
  onKeepWorkspace,
}: {
  projectRoot: string | null;
  /** Open the chosen worktree as the active workspace. */
  onKeepWorkspace: (path: string) => void;
}) {
  const toast = useAppToast();
  const workspaces = useWorkspaces();
  const keyStatus = useKeyStatus();
  const [agents, setAgents] = useState<AgentEntry[]>([]);
  const [picked, setPicked] = useState<Record<string, boolean>>({});
  const [prompt, setPrompt] = useState(saved.prompt);
  const [lanes, setLanes] = useState<Lane[]>(saved.lanes);
  const [starting, setStarting] = useState(false);
  const [diffs, setDiffs] = useState<Record<string, string>>({});
  const [open, setOpen] = useState<Record<string, boolean>>({});

  useEffect(() => {
    saved.prompt = prompt;
    saved.lanes = lanes;
    try {
      localStorage.setItem(STORE_KEY, JSON.stringify(saved));
    } catch {
      /* storage full or unavailable */
    }
  }, [prompt, lanes]);

  // After an app reload, drop lanes whose worktree was removed in the meantime.
  useEffect(() => {
    if (!projectRoot || saved.lanes.length === 0) return;
    invoke<{ path: string }[]>("list_worktrees", { projectRoot })
      .then((list) => {
        const alive = new Set(list.map((w) => w.path.replace(/^\/private/, "")));
        setLanes((ls) => ls.filter((l) => !l.path || alive.has(l.path.replace(/^\/private/, ""))));
      })
      .catch(() => undefined);
  }, [projectRoot]);

  const providerId = localStorage.getItem("super-agent-provider") ?? "anthropic";
  const builtinReady = !!keyStatus[providerId];

  useEffect(() => {
    invoke<{ agents: AgentEntry[] }>("get_agents_config")
      .then((cfg) => setAgents((cfg?.agents ?? []).filter((a) => a.detected)))
      .catch(() => setAgents([]));
  }, []);

  const runnable = useMemo(
    () => agents.filter((a) => a.kind === "external-stdio" || builtinReady),
    [agents, builtinReady],
  );
  const chosen = runnable.filter((a) => picked[a.id]);

  const laneState = (lane: Lane) => workspaces[lane.key];
  const laneRunning = (lane: Lane) => !!laneState(lane)?.running;
  const anyRunning = lanes.some(laneRunning);

  const refreshDiff = useCallback(async (lane: Lane) => {
    try {
      const raw = await invoke<string>("get_working_diff", { projectRoot: lane.path });
      setDiffs((d) => ({ ...d, [lane.key]: raw }));
    } catch (e) {
      setDiffs((d) => ({ ...d, [lane.key]: `# diff unavailable: ${e}` }));
    }
  }, []);

  // Refresh a lane's diff whenever its run finishes.
  const runningSig = lanes.map((l) => `${l.key}:${laneRunning(l) ? 1 : 0}`).join("|");
  useEffect(() => {
    for (const lane of lanes) {
      if (!laneRunning(lane) && laneState(lane)) void refreshDiff(lane);
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [runningSig, refreshDiff]);

  const start = async () => {
    if (!projectRoot || !prompt.trim() || chosen.length < 2) return;
    setStarting(true);
    setDiffs({});
    const stamp = Date.now().toString(36);
    const created: Lane[] = [];
    for (const agent of chosen) {
      const slug = `cmp-${stamp}-${worktreeSlug(agent.id)}`;
      const chatId = crypto.randomUUID();
      try {
        const path = await invoke<string>("create_pr_worktree", {
          projectRoot,
          slug,
          branchName: `agent/${slug}`,
          baseRef: null,
        });
        created.push({
          agentId: agent.id,
          display: agent.display,
          path,
          slug,
          chatId,
          key: sessionKey(path, null, chatId),
        });
      } catch (e) {
        created.push({ agentId: agent.id, display: agent.display, path: "", slug, chatId, key: "", error: String(e) });
      }
    }
    setLanes(created);
    setStarting(false);

    const approvalMode = localStorage.getItem("super-agent-approval-mode") ?? "ask";
    for (const lane of created) {
      if (lane.error) continue;
      const context: WorkspaceContext = { projectRoot: lane.path, featureSlug: null, step: "specify" };
      const runId = crypto.randomUUID();
      registerRun(runId, lane.key);
      updateWorkspace(lane.key, context, (c) => ({
        ...c,
        messages: [...c.messages, { role: "user", text: prompt.trim() }],
        running: true,
        activeRunId: runId,
        activeRunStep: "chat",
        lastPrompt: prompt.trim(),
        authorTag: { name: lane.display, detail: modelFor(lane.agentId) },
      }));
      invoke("run_step", {
        input: {
          step: "chat",
          project_root: lane.path,
          feature_slug: null,
          chat_id: lane.chatId,
          user_input: prompt.trim(),
          agent_id: lane.agentId,
          provider_id: providerId,
          model: modelFor(lane.agentId),
          approval_mode: approvalMode,
          run_id: runId,
          author: { name: lane.display, detail: modelFor(lane.agentId) },
        },
      }).catch((e) => {
        updateWorkspace(lane.key, context, (c) => ({
          ...c,
          running: false,
          activeRunId: null,
          messages: [...c.messages, { role: "system", variant: "error", text: `invoke failed: ${e}` }],
        }));
      });
    }
  };

  const answer = async (lane: Lane, req: ApprovalReq, approved: boolean, optionId?: string) => {
    updateWorkspace(lane.key, { projectRoot: lane.path, featureSlug: null, step: "specify" }, (c) => ({
      ...c,
      approvals: c.approvals.filter((a) => a.approval_id !== req.approval_id),
    }));
    try {
      await invoke("respond_approval", { approvalId: req.approval_id, approved, optionId: optionId ?? null });
    } catch (e) {
      toast.error("Approval response failed", String(e));
    }
  };

  const stopAll = async () => {
    for (const lane of lanes) {
      const id = laneState(lane)?.activeRunId;
      if (id) await invoke("cancel_run", { runId: id }).catch(() => undefined);
    }
  };

  const keep = async (winner: Lane) => {
    const losers = lanes.filter((l) => l.path && l.key !== winner.key);
    if (!window.confirm(`Keep ${winner.display}'s result and remove the other ${losers.length} workspace(s)? Their branches (agent/cmp-…) are kept.`)) return;
    for (const l of losers) {
      await invoke("remove_agent_worktree", { projectRoot, worktreePath: l.path }).catch((e) =>
        toast.error("Couldn't remove a workspace", String(e)),
      );
    }
    setLanes([]);
    onKeepWorkspace(winner.path);
  };

  const mergeLane = async (winner: Lane) => {
    if (!window.confirm(`Commit ${winner.display}'s changes and merge them into your current branch? The other workspaces are removed (their branches are kept).`)) return;
    try {
      const res = await invoke<string>("merge_agent_worktree", { projectRoot, worktreePath: winner.path });
      for (const l of lanes) {
        if (l.path) await invoke("remove_agent_worktree", { projectRoot, worktreePath: l.path }).catch(() => undefined);
      }
      setLanes([]);
      setDiffs({});
      toast.success("Merged", String(res));
    } catch (e) {
      toast.error("Merge failed", String(e));
    }
  };

  const openPr = async (lane: Lane) => {
    const title = `${lane.display}: ${prompt.trim().split("\n")[0].slice(0, 70)}`;
    if (!window.confirm(`Push branch agent/${lane.slug} to the remote and open a pull request titled:\n\n${title}`)) return;
    try {
      const url = await invoke<string>("open_agent_pull_request", {
        projectRoot,
        worktreePath: lane.path,
        title,
        body: `${prompt.trim()}\n\nProduced by ${lane.display} in Super Agent's Compare view.`,
      });
      toast.success("Pull request opened", url);
    } catch (e) {
      toast.error("Couldn't open pull request", String(e));
    }
  };

  const discardAll = async () => {
    if (!window.confirm("Discard all comparison workspaces? Uncommitted changes are lost; branches are kept.")) return;
    for (const l of lanes) {
      if (l.path) await invoke("remove_agent_worktree", { projectRoot, worktreePath: l.path }).catch(() => undefined);
    }
    setLanes([]);
    setDiffs({});
  };

  if (!projectRoot) {
    return (
      <div className="sa-phase-placeholder">
        <div className="sa-settings-inner">
          <div className="sa-doc-h1">Compare agents</div>
          <div className="sa-setting-desc">Open a git repository in Work first.</div>
        </div>
      </div>
    );
  }

  return (
    <div className="sa-compare">
      <div className="sa-compare-head">
        <div className="sa-doc-h1">Compare agents</div>
        <div className="sa-setting-desc">
          Run one task on several agents at the same time. Each gets its own git worktree, so results never collide.
        </div>
      </div>

      {lanes.length === 0 && (
        <div className="sa-compare-form">
          <label className="sa-setting-label" htmlFor="cmp-prompt">Task</label>
          <textarea
            id="cmp-prompt"
            className="sa-compare-prompt"
            rows={4}
            placeholder="e.g. Add input validation to the signup form and a unit test for it"
            value={prompt}
            onChange={(e) => setPrompt(e.target.value)}
          />
          <div className="sa-setting-label">Agents (pick at least two)</div>
          <div className="sa-compare-agents">
            {runnable.length === 0 && <div className="sa-setting-desc">No runnable agents detected.</div>}
            {runnable.map((a) => (
              <label key={a.id} className="sa-compare-agent">
                <input
                  type="checkbox"
                  checked={!!picked[a.id]}
                  onChange={(e) => setPicked((p) => ({ ...p, [a.id]: e.target.checked }))}
                />
                <span>{a.display}</span>
                <span className="sa-wf-meta">{modelFor(a.id) || "default model"}</span>
              </label>
            ))}
          </div>
          <div>
            <button
              type="button"
              className="sa-btn-primary"
              disabled={starting || !prompt.trim() || chosen.length < 2}
              onClick={() => void start()}
            >
              {starting ? "Creating workspaces…" : `Run on ${chosen.length || "…"} agents`}
            </button>
          </div>
        </div>
      )}

      {lanes.length > 0 && (
        <>
          <div className="sa-compare-bar">
            <span className="sa-setting-desc">“{prompt.trim().slice(0, 120)}”</span>
            <span style={{ flex: 1 }} />
            {anyRunning && (
              <button type="button" className="sa-btn-ghost sa-btn-sm" onClick={() => void stopAll()}>Stop all</button>
            )}
            <button type="button" className="sa-btn-ghost sa-btn-sm" disabled={anyRunning} onClick={() => void discardAll()}>
              Discard all
            </button>
          </div>
          <div className="sa-compare-lanes" style={{ gridTemplateColumns: `repeat(${lanes.length}, minmax(0, 1fr))` }}>
            {lanes.map((lane) => {
              const ws = laneState(lane);
              const running = !!ws?.running;
              const raw = diffs[lane.key];
              const files = raw ? parseUnifiedDiff(raw) : [];
              const add = files.reduce((s, f) => s + f.additions, 0);
              const del = files.reduce((s, f) => s + f.deletions, 0);
              const lastReply = [...(ws?.messages ?? [])].reverse().find((m) => m.role === "assistant");
              const lastError = [...(ws?.messages ?? [])].reverse().find((m) => m.role === "system" && m.variant === "error");
              return (
                <section key={lane.key || lane.agentId} className="sa-compare-lane" aria-label={lane.display}>
                  <header className="sa-compare-lane-head">
                    <strong>{lane.display}</strong>
                    <span className="sa-wf-meta">
                      {lane.error ? "failed to start" : running ? "working…" : ws ? (lastError && !lastReply ? "failed" : "done") : "queued"}
                    </span>
                    {running && <span className="sa-dot accent pulse" aria-label="running" />}
                  </header>
                  {lane.error && <div className="sa-sidebar-empty" role="alert">{lane.error}</div>}
                  {!lane.error && (
                    <>
                      <div className="sa-compare-stats sa-tabular">
                        {files.length} {files.length === 1 ? "file" : "files"} · <span className="sa-cmp-add">+{add}</span> <span className="sa-cmp-del">−{del}</span>
                      </div>
                      {(ws?.approvals ?? []).map((req) => (
                        <div key={req.approval_id} className="sa-approval">
                          <div className="sa-status-inline"><span className="sa-dot warn" /> {req.tool}</div>
                          <div className="sa-cmd-well">{req.detail}</div>
                          <div style={{ display: "flex", gap: 6, flexWrap: "wrap" }}>
                            {(req.options?.length ? req.options : null)?.map((o) => (
                              <button
                                key={o.option_id}
                                type="button"
                                className="sa-btn-secondary sa-btn-sm"
                                onClick={() => void answer(lane, req, o.kind.startsWith("allow"), o.option_id)}
                              >
                                {o.name || o.kind}
                              </button>
                            )) ?? (
                              <>
                                <button type="button" className="sa-btn-primary sa-btn-sm" onClick={() => void answer(lane, req, true)}>Approve</button>
                                <button type="button" className="sa-btn-ghost sa-btn-sm" onClick={() => void answer(lane, req, false)}>Deny</button>
                              </>
                            )}
                          </div>
                        </div>
                      ))}
                      {lastError && !running && lastError.role === "system" && (
                        <div className="sa-sidebar-empty" role="alert">{lastError.text}</div>
                      )}
                      {lastReply && lastReply.role === "assistant" && (
                        <div className="sa-compare-reply">{lastReply.text.slice(-900)}</div>
                      )}
                      <ul className="sa-compare-files">
                        {files.map((f) => (
                          <li key={f.path}>
                            <span className="sa-mono">{f.path}</span>
                            <span className="sa-tabular"><span className="sa-cmp-add">+{f.additions}</span> <span className="sa-cmp-del">−{f.deletions}</span></span>
                          </li>
                        ))}
                      </ul>
                      <div style={{ display: "flex", gap: 6 }}>
                        <button
                          type="button"
                          className="sa-btn-ghost sa-btn-sm"
                          disabled={!raw}
                          onClick={() => setOpen((o) => ({ ...o, [lane.key]: !o[lane.key] }))}
                        >
                          {open[lane.key] ? "Hide diff" : "Show diff"}
                        </button>
                        <button type="button" className="sa-btn-ghost sa-btn-sm" onClick={() => void refreshDiff(lane)}>Refresh</button>
                        <span style={{ flex: 1 }} />
                        <button type="button" className="sa-btn-primary sa-btn-sm" disabled={running || files.length === 0} title={files.length === 0 ? "No changes to keep" : undefined} onClick={() => void keep(lane)}>
                          Use this
                        </button>
                        <button type="button" className="sa-btn-ghost sa-btn-sm" disabled={running || files.length === 0} title="Commit this result and merge it into your current branch" onClick={() => void mergeLane(lane)}>
                          Merge
                        </button>
                        <button type="button" className="sa-btn-ghost sa-btn-sm" disabled={running || files.length === 0} title="Push this branch and open a pull request" onClick={() => void openPr(lane)}>
                          Open PR
                        </button>
                      </div>
                      {open[lane.key] && raw && (
                        <pre className="sa-compare-diff">
                          {raw.split("\n").map((line, i) => (
                            <span
                              key={i}
                              className={line.startsWith("+") && !line.startsWith("+++") ? "sa-cmp-add" : line.startsWith("-") && !line.startsWith("---") ? "sa-cmp-del" : undefined}
                            >
                              {line + "\n"}
                            </span>
                          ))}
                        </pre>
                      )}
                    </>
                  )}
                </section>
              );
            })}
          </div>
        </>
      )}
    </div>
  );
}
