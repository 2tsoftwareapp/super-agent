import { useCallback, useEffect, useRef, useState } from "react";
import { getRun, rpc as invoke, type RunSnapshot } from "../lib/daemon";
import { useAppToast } from "../lib/toast";
import { CustomSelect } from "./CustomSelect";
import { WandField } from "./WandField";

type Schedule =
  | { kind: "interval"; minutes: number }
  | { kind: "daily"; hour: number; minute: number; utc_offset_minutes: number }
  | { kind: "on_commit" };

interface Automation {
  id: string;
  name: string;
  project_root: string;
  prompt: string;
  agent_id: string;
  model: string;
  provider_id: string;
  approval_mode: "ask" | "auto-edit" | "full-auto";
  isolate: boolean;
  isolate_keep: number;
  schedule: Schedule;
  enabled: boolean;
  next_run_at_ms: number;
  last_run_at_ms: number | null;
  last_run_id: string | null;
  last_error: string | null;
}

interface AgentEntry {
  id: string;
  display: string;
  detected: boolean;
}

const APPROVAL_OPTIONS = [
  { value: "ask", label: "Ask first", sub: "Anything risky waits for you (rejected after 10 min)" },
  { value: "auto-edit", label: "Auto-edit", sub: "File edits go through; commands still ask" },
  { value: "full-auto", label: "Full auto", sub: "No prompts. Use with isolation" },
];

function baseName(p: string) {
  return p.split(/[\\/]/).filter(Boolean).pop() ?? p;
}

function describeSchedule(s: Schedule): string {
  if (s.kind === "on_commit") return "On every new commit";
  if (s.kind === "interval") return s.minutes % 60 === 0 ? `Every ${s.minutes / 60} h` : `Every ${s.minutes} min`;
  // Stored as the creator's local time; show it as entered.
  return `Daily at ${String(s.hour).padStart(2, "0")}:${String(s.minute).padStart(2, "0")}`;
}

function when(ms: number | null | undefined): string {
  if (!ms) return "never";
  return new Date(ms).toLocaleString([], { month: "short", day: "numeric", hour: "2-digit", minute: "2-digit" });
}

function resultText(run: RunSnapshot): string {
  let out = "";
  for (const ev of run.events) {
    if (ev.type === "step_stream") {
      if (ev.payload.kind === "delta") out += ev.payload.text;
      if (ev.payload.kind === "error") out += `\n[error] ${ev.payload.message}`;
    }
  }
  return out.trim();
}

export function AutomationsView({ projectRoot }: { projectRoot: string | null }) {
  const toast = useAppToast();
  const [items, setItems] = useState<Automation[]>([]);
  const [agents, setAgents] = useState<AgentEntry[]>([]);
  const [runs, setRuns] = useState<Record<string, RunSnapshot | null>>({});
  const [openId, setOpenId] = useState<string | null>(null);
  const [creating, setCreating] = useState(false);

  const [name, setName] = useState("");
  const [prompt, setPrompt] = useState("");
  const [agentId, setAgentId] = useState("builtin");
  const [kind, setKind] = useState<"interval" | "daily" | "on_commit">("daily");
  const [minutes, setMinutes] = useState(60);
  const [time, setTime] = useState("09:00");
  const [approval, setApproval] = useState<Automation["approval_mode"]>("ask");
  const [isolate, setIsolate] = useState(true);
  const [keep, setKeep] = useState(5);
  const synced = useRef(new Set<string>());

  const load = useCallback(async () => {
    try {
      const list = await invoke<Automation[]>("list_automations", {});
      setItems(list);
      // Daily times are stored with a UTC offset. If DST (or a new timezone) changes the offset in
      // effect at the next fire, re-save so the automation still fires at the same wall-clock time.
      for (const a of list) {
        if (a.schedule.kind !== "daily" || !a.enabled) continue;
        const want = -new Date(a.next_run_at_ms).getTimezoneOffset();
        const tag = `${a.id}:${a.next_run_at_ms}:${want}`;
        if (want !== a.schedule.utc_offset_minutes && !synced.current.has(tag)) {
          synced.current.add(tag);
          void invoke("save_automation", { input: { ...a, schedule: { ...a.schedule, utc_offset_minutes: want } } }).catch(() => {});
        }
      }
      const next: Record<string, RunSnapshot | null> = {};
      await Promise.all(
        list
          .filter((a) => a.last_run_id)
          .map(async (a) => {
            next[a.id] = await getRun(a.last_run_id as string).catch(() => null);
          }),
      );
      setRuns(next);
    } catch (e) {
      toast.error("Couldn't load automations", String(e));
    }
  }, [toast]);

  useEffect(() => {
    void load();
    const t = setInterval(() => void load(), 10_000);
    return () => clearInterval(t);
  }, [load]);

  useEffect(() => {
    invoke<{ agents: AgentEntry[] }>("get_agents_config")
      .then((cfg) => setAgents((cfg?.agents ?? []).filter((a) => a.detected)))
      .catch(() => setAgents([]));
  }, []);

  const modelFor = (id: string) => {
    if (id === "builtin") return localStorage.getItem("super-agent-model") ?? "";
    try {
      return JSON.parse(localStorage.getItem("super-agent-acp-models") ?? "{}")[id] ?? "";
    } catch {
      return "";
    }
  };

  const save = async (input: Record<string, unknown>) => {
    try {
      await invoke("save_automation", { input });
      await load();
      return true;
    } catch (e) {
      toast.error("Couldn't save automation", String(e));
      return false;
    }
  };

  const toInput = (a: Automation, patch: Partial<Automation> = {}) => ({ ...a, ...patch });

  const create = async () => {
    if (!projectRoot) return;
    const [h, m] = time.split(":").map((n) => parseInt(n, 10));
    const schedule: Schedule =
      kind === "on_commit"
        ? { kind: "on_commit" }
        : kind === "interval"
        ? { kind: "interval", minutes }
        : { kind: "daily", hour: h || 0, minute: m || 0, utc_offset_minutes: -new Date().getTimezoneOffset() };
    const ok = await save({
      name,
      project_root: projectRoot,
      prompt,
      agent_id: agentId,
      model: modelFor(agentId),
      provider_id: localStorage.getItem("super-agent-provider") ?? "anthropic",
      approval_mode: approval,
      isolate,
      isolate_keep: keep,
      schedule,
      enabled: true,
    });
    if (ok) {
      setCreating(false);
      setName("");
      setPrompt("");
      toast.success("Automation saved", name);
    }
  };

  const runNow = async (a: Automation) => {
    try {
      await invoke("run_automation_now", { id: a.id });
      toast.success("Started", a.name);
      setTimeout(() => void load(), 800);
    } catch (e) {
      toast.error("Couldn't start", String(e));
    }
  };

  const remove = async (a: Automation) => {
    if (!window.confirm(`Delete automation "${a.name}"? Past runs and worktrees are kept.`)) return;
    await invoke("delete_automation", { id: a.id }).catch((e) => toast.error("Delete failed", String(e)));
    await load();
  };

  const agentOptions = [
    ...agents.map((a) => ({ value: a.id, label: a.display })),
    ...(agents.some((a) => a.id === "builtin") ? [] : [{ value: "builtin", label: "Built-in Super Agent" }]),
  ];
  const canCreate = !!projectRoot && name.trim() && prompt.trim() && (kind !== "interval" || minutes >= 5);

  return (
    <div className="sa-auto">
      <div className="sa-compare-head">
        <div className="sa-doc-h1">Automations</div>
        <div className="sa-setting-desc">
          Run a prompt on a schedule, such as a daily review of recent commits. The daemon runs them even when the app is closed.
        </div>
      </div>

      <div>
        <button type="button" className="sa-btn-primary" disabled={!projectRoot} onClick={() => setCreating((v) => !v)}>
          {creating ? "Cancel" : "New automation"}
        </button>
        {!projectRoot && <span className="sa-setting-desc"> Open a project first.</span>}
      </div>

      {creating && projectRoot && (
        <div className="sa-compare-form">
          <div className="sa-setting-desc">Project: <span className="sa-mono">{projectRoot}</span></div>
          <label className="sa-setting-label" htmlFor="auto-name">Name</label>
          <input id="auto-name" className="sa-wt-input" style={{ height: 34 }} value={name} onChange={(e) => setName(e.target.value)} placeholder="Morning commit review" />
          <label className="sa-setting-label" htmlFor="auto-prompt">Prompt</label>
          <WandField
            multiline
            field="Automation prompt: a task an AI coding agent runs unattended on a schedule"
            value={prompt}
            projectRoot={projectRoot}
            context={`Automation name: ${name || "(unnamed)"}. It runs ${kind === "on_commit" ? "after every new commit" : kind === "daily" ? "daily" : "on an interval"} with no human present, so the prompt must be self-contained and say what to report.`}
            onSuggest={setPrompt}
          >
            <textarea id="auto-prompt" className="sa-compare-prompt" rows={4} value={prompt} onChange={(e) => setPrompt(e.target.value)} placeholder="Review commits from the last 24 hours and list risky changes." />
          </WandField>
          <div className="sa-auto-row">
            <div>
              <div className="sa-setting-label">Agent</div>
              <CustomSelect ariaLabel="Agent" value={agentId} options={agentOptions} onChange={setAgentId} />
            </div>
            <div>
              <div className="sa-setting-label">Schedule</div>
              <CustomSelect
                ariaLabel="Schedule type"
                value={kind}
                options={[
                  { value: "daily", label: "Daily" },
                  { value: "interval", label: "Every N minutes" },
                  { value: "on_commit", label: "On new commit", sub: "When HEAD changes in this project" },
                ]}
                onChange={(v) => setKind(v as "daily" | "interval" | "on_commit")}
              />
            </div>
            <div>
              {kind === "on_commit" ? null : kind === "daily" ? (
                <>
                  <label className="sa-setting-label" htmlFor="auto-time">Time (local)</label>
                  <input id="auto-time" type="time" className="sa-wt-input" style={{ height: 34 }} value={time} onChange={(e) => setTime(e.target.value)} />
                </>
              ) : (
                <>
                  <label className="sa-setting-label" htmlFor="auto-min">Minutes (min 5)</label>
                  <input id="auto-min" type="number" min={5} className="sa-wt-input" style={{ height: 34, width: 100 }} value={minutes} onChange={(e) => setMinutes(parseInt(e.target.value, 10) || 0)} />
                </>
              )}
            </div>
            <div>
              <div className="sa-setting-label">Permissions</div>
              <CustomSelect ariaLabel="Approval mode" value={approval} options={APPROVAL_OPTIONS} onChange={(v) => setApproval(v as Automation["approval_mode"])} />
            </div>
          </div>
          <label className="sa-compare-agent" style={{ width: "fit-content" }}>
            <input type="checkbox" checked={isolate} onChange={(e) => setIsolate(e.target.checked)} />
            <span>Run in an isolated git worktree each time</span>
          </label>
          {isolate && (
            <div>
              <label className="sa-setting-label" htmlFor="auto-keep">Keep last N worktrees (clean ones older than that are removed; branches stay)</label>
              <input id="auto-keep" type="number" min={1} className="sa-wt-input" style={{ height: 34, width: 100 }} value={keep} onChange={(e) => setKeep(Math.max(1, parseInt(e.target.value, 10) || 1))} />
            </div>
          )}
          {kind === "on_commit" && !isolate && (
            <div className="sa-sidebar-empty" role="alert">Without isolation, commits the agent makes in your checkout are ignored while it runs, but later ones trigger it again.</div>
          )}
          {approval === "full-auto" && !isolate && (
            <div className="sa-sidebar-empty" role="alert">Full auto without isolation edits your live checkout with no prompts.</div>
          )}
          <div>
            <button type="button" className="sa-btn-primary" disabled={!canCreate} onClick={() => void create()}>Save automation</button>
          </div>
        </div>
      )}

      {items.length === 0 && !creating && <div className="sa-setting-desc">No automations yet.</div>}

      <div className="sa-auto-list">
        {items.map((a) => {
          const run = runs[a.id];
          const status = run ? run.status : a.last_error ? "skipped" : "—";
          const text = run ? resultText(run) : "";
          return (
            <section key={a.id} className="sa-compare-lane" aria-label={a.name}>
              <header className="sa-compare-lane-head">
                <strong>{a.name}</strong>
                <span className="sa-wf-meta">{a.enabled ? "active" : "paused"}</span>
                <span style={{ flex: 1 }} />
                <button type="button" className="sa-btn-ghost sa-btn-sm" onClick={() => void runNow(a)}>Run now</button>
                <button type="button" className="sa-btn-ghost sa-btn-sm" onClick={() => void save(toInput(a, { enabled: !a.enabled }))}>
                  {a.enabled ? "Pause" : "Resume"}
                </button>
                <button type="button" className="sa-btn-ghost sa-btn-sm" onClick={() => void remove(a)}>Delete</button>
              </header>
              <div className="sa-compare-stats sa-tabular">
                {describeSchedule(a.schedule)} · {baseName(a.project_root)} · {a.agent_id} · {a.approval_mode}{a.isolate ? " · isolated" : ""}
              </div>
              <div className="sa-compare-stats sa-tabular">
                Next: {!a.enabled ? "paused" : a.schedule.kind === "on_commit" ? "on the next commit" : when(a.next_run_at_ms)} · Last: {when(a.last_run_at_ms)} ({status})
              </div>
              {a.last_error && <div className="sa-sidebar-empty" role="alert">{a.last_error}</div>}
              <div className="sa-compare-reply" style={{ maxHeight: 60 }}>{a.prompt}</div>
              {run && (
                <div>
                  <button type="button" className="sa-btn-ghost sa-btn-sm" onClick={() => setOpenId(openId === a.id ? null : a.id)}>
                    {openId === a.id ? "Hide last result" : "Show last result"}
                  </button>
                  {openId === a.id && <pre className="sa-compare-diff">{text || "(no output yet)"}</pre>}
                </div>
              )}
            </section>
          );
        })}
      </div>
    </div>
  );
}
