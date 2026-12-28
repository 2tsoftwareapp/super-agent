import { useCallback, useEffect, useRef, useState } from "react";
import { rpc as invoke } from "../lib/daemon";
import { useAppToast } from "../lib/toast";
import { CustomSelect } from "./CustomSelect";
import type { ParallelPlan, ParallelStatus, ParallelTask, ParallelTaskState } from "../types";
import { DEFAULT_MODEL } from "../lib/modelIds";
import { estimateCost, sumUsage, type CatalogEntry } from "../lib/models";

const COLUMNS: { label: string; dot: string; states: ParallelTaskState[] }[] = [
  { label: "Running", dot: "accent pulse", states: ["running"] },
  { label: "Testing", dot: "warn pulse", states: ["testing", "merging"] },
  { label: "Needs review", dot: "danger", states: ["needs_review"] },
  { label: "Queued", dot: "muted", states: ["queued"] },
  { label: "Merged", dot: "ok", states: ["merged"] },
  { label: "Cancelled", dot: "muted", states: ["cancelled"] },
];

/** The composer's provider, agent and approval level, as Compare uses them. */
function composerSettings() {
  const agentId = localStorage.getItem("super-agent-acp-agent") ?? "builtin";
  let model = localStorage.getItem("super-agent-model") ?? DEFAULT_MODEL;
  if (agentId !== "builtin") {
    try {
      model = JSON.parse(localStorage.getItem("super-agent-acp-models") ?? "{}")[agentId] ?? "";
    } catch {
      model = "";
    }
  }
  return {
    agentId,
    model,
    providerId: localStorage.getItem("super-agent-provider") ?? "anthropic",
    approvalMode: localStorage.getItem("super-agent-approval-mode") ?? "ask",
  };
}

type Usage = NonNullable<ParallelStatus["usage"]>[string];

/** "12,300 tokens · $0.04"; the price is left out when a model's is unknown. */
function usageLabel(usage: Usage, catalog: CatalogEntry[]) {
  const tokens = Object.values(usage).reduce((sum, t) => sum + t.input + t.output, 0);
  const cost = estimateCost(usage, catalog);
  return `${tokens.toLocaleString()} tokens${cost == null ? "" : ` · $${cost.toFixed(2)}`}`;
}

function TaskCard({ task, usage }: { task: ParallelTask; usage: string | null }) {
  return (
    <div className="sa-diff-card" style={{ padding: "8px 10px", display: "flex", flexDirection: "column", gap: 4 }}>
      <div style={{ display: "flex", justifyContent: "space-between", gap: 8 }}>
        <span style={{ minWidth: 0, wordBreak: "break-word" }}>
          <span className="sa-mono">{task.id}</span> {task.title}
        </span>
        {task.attempts > 1 && <span className="sa-muted sa-tabular">try {task.attempts}</span>}
      </div>
      {usage && <span className="sa-muted sa-tabular">{usage}</span>}
      {task.note && (
        <pre className="sa-mono" style={{ overflow: "auto", maxHeight: 160, fontSize: 12, whiteSpace: "pre-wrap" }}>
          {task.note}
        </pre>
      )}
    </div>
  );
}

export function ParallelPanel({
  projectRoot,
  featureSlug,
}: {
  projectRoot: string | null;
  featureSlug: string | null;
}) {
  const toast = useAppToast();
  const [plan, setPlan] = useState<ParallelPlan | null>(null);
  const [job, setJob] = useState<ParallelStatus | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [testCommand, setTestCommand] = useState("");
  const [maxAgents, setMaxAgents] = useState("3");
  const [busy, setBusy] = useState(false);
  const generation = useRef(0);
  const [catalog, setCatalog] = useState<CatalogEntry[]>([]);

  const poll = useCallback(async () => {
    if (!projectRoot || !featureSlug) return;
    const current = generation.current;
    const status = await invoke<ParallelStatus | null>("parallel_status", { projectRoot, featureSlug });
    if (current === generation.current) setJob(status);
  }, [projectRoot, featureSlug]);

  useEffect(() => {
    const current = ++generation.current;
    setPlan(null);
    setJob(null);
    setError(null);
    setTestCommand("");
    if (!projectRoot || !featureSlug) return;
    invoke<ParallelPlan>("parallel_plan", { projectRoot, featureSlug })
      .then((next) => {
        if (current !== generation.current) return;
        setPlan(next);
        setTestCommand(next.test_command);
      })
      .catch((e) => current === generation.current && setError(String(e)));
    void poll().catch(() => undefined);
  }, [projectRoot, featureSlug, poll]);

  const running = job?.state === "running";
  useEffect(() => {
    if (!running) return;
    const timer = window.setInterval(() => void poll().catch(() => undefined), 1500);
    return () => window.clearInterval(timer);
  }, [running, poll]);

  // Only OpenRouter ids ("vendor/model") need the live catalog for prices.
  const needsCatalog = Object.values(job?.usage ?? {}).some((u) => Object.keys(u).some((m) => m.includes("/")));
  useEffect(() => {
    if (!needsCatalog) return;
    invoke<CatalogEntry[]>("list_models", { providerId: "openrouter" })
      .then(setCatalog)
      .catch(() => undefined);
  }, [needsCatalog]);

  const act = async (title: string, action: () => Promise<unknown>) => {
    setBusy(true);
    try {
      await action();
      await poll();
    } catch (e) {
      toast.error(title, String(e));
    } finally {
      setBusy(false);
    }
  };

  if (!projectRoot || !featureSlug) {
    return <div className="sa-inspector-body sa-empty-note">Select a feature to run its tasks in parallel.</div>;
  }

  const target = { projectRoot, featureSlug };
  const pending = plan?.tasks.filter((t) => !t.done).length ?? 0;
  const taskUsage = Object.values(job?.usage ?? {});

  return (
    <div className="sa-inspector-body">
      {!job && error && (
        <div className="sa-empty-note sa-error-note" role="alert">
          {error}
        </div>
      )}

      {!job && plan && (
        <div style={{ display: "flex", flexDirection: "column", gap: 8 }}>
          <div>
            {pending} unfinished task(s), {plan.tasks.filter((t) => t.parallel && !t.done).length} marked [P].
          </div>
          <div className="sa-muted">
            Roughly {plan.estimated_tokens.toLocaleString()} tokens. Each task runs in its own worktree with the
            composer's agent, model and approval level.
          </div>
          <input
            className="sa-kb-input sa-mono"
            aria-label="Test command"
            placeholder="Test command, e.g. npm test"
            value={testCommand}
            onChange={(e) => setTestCommand(e.target.value)}
          />
          <div style={{ display: "flex", alignItems: "center", gap: 8 }}>
            <CustomSelect
              compact
              ariaLabel="Agents at once"
              value={maxAgents}
              onChange={setMaxAgents}
              options={["2", "3", "4"].map((n) => ({ value: n, label: `${n} agents` }))}
            />
            <button
              type="button"
              className="sa-btn-primary sa-btn-sm"
              disabled={busy || pending === 0 || !testCommand.trim()}
              onClick={() =>
                void act("Could not start", () =>
                  invoke("parallel_start", {
                    input: { ...target, ...composerSettings(), testCommand, maxAgents: Number(maxAgents) },
                  }),
                )
              }
            >
              Run in parallel
            </button>
            {/* Branches of a run from before a daemon restart block a new one. */}
            <button
              type="button"
              className="sa-btn-ghost sa-btn-sm"
              disabled={busy}
              onClick={() => void act("Could not discard", () => invoke("parallel_discard", target))}
            >
              Discard leftovers
            </button>
          </div>
        </div>
      )}

      {job && (
        <>
          <div style={{ display: "flex", flexDirection: "column", gap: 6 }}>
            <div>
              <span className="sa-mono">{job.branch}</span> · {job.state}
              {taskUsage.length > 0 && (
                <span className="sa-muted sa-tabular"> · {usageLabel(sumUsage(taskUsage), catalog)}</span>
              )}
            </div>
            {job.message && (
              <pre className="sa-mono" style={{ overflow: "auto", maxHeight: 160, fontSize: 12, whiteSpace: "pre-wrap" }}>
                {job.message}
              </pre>
            )}
            <div style={{ display: "flex", gap: 8 }}>
              {running ? (
                <button
                  type="button"
                  className="sa-btn-danger sa-btn-sm"
                  disabled={busy}
                  onClick={() => void act("Could not cancel", () => invoke("parallel_cancel", target))}
                >
                  Cancel run
                </button>
              ) : (
                <>
                  {job.pr_url ? (
                    <span className="sa-mono" style={{ wordBreak: "break-all" }}>
                      {job.pr_url}
                    </span>
                  ) : (
                    job.state !== "cancelled" &&
                    job.tasks.some((t) => t.state === "merged" && !t.done) && (
                      <button
                        type="button"
                        className="sa-btn-primary sa-btn-sm"
                        disabled={busy}
                        onClick={() => void act("Pull request failed", () => invoke("parallel_create_pr", target))}
                      >
                        Push and open pull request
                      </button>
                    )
                  )}
                  <button
                    type="button"
                    className="sa-btn-ghost sa-btn-sm"
                    disabled={busy}
                    title="Delete this run's branches and worktrees"
                    onClick={() => void act("Could not discard", () => invoke("parallel_discard", target))}
                  >
                    Discard
                  </button>
                </>
              )}
            </div>
          </div>

          {job.approvals.map(({ approval }) => (
            <div key={approval.approval_id} className="sa-diff-card" style={{ padding: 10 }}>
              <div style={{ wordBreak: "break-word" }}>
                {approval.tool}: {approval.detail}
              </div>
              {approval.preview && (
                <pre className="sa-mono" style={{ overflow: "auto", maxHeight: 240, fontSize: 12 }}>
                  {approval.preview}
                </pre>
              )}
              <div style={{ display: "flex", flexWrap: "wrap", gap: 8, marginTop: 6 }}>
                {approval.options?.length ? (
                  approval.options.map((option) => (
                    <button
                      key={option.option_id}
                      type="button"
                      className="sa-btn-secondary sa-btn-sm"
                      onClick={() =>
                        void act("Approval failed", () =>
                          invoke("respond_approval", {
                            approvalId: approval.approval_id,
                            approved: option.kind.startsWith("allow"),
                            optionId: option.option_id,
                          }),
                        )
                      }
                    >
                      {option.name}
                    </button>
                  ))
                ) : (
                  [true, false].map((approved) => (
                    <button
                      key={String(approved)}
                      type="button"
                      className={approved ? "sa-btn-primary sa-btn-sm" : "sa-btn-secondary sa-btn-sm"}
                      onClick={() =>
                        void act("Approval failed", () =>
                          invoke("respond_approval", { approvalId: approval.approval_id, approved }),
                        )
                      }
                    >
                      {approved ? "Approve" : "Reject"}
                    </button>
                  ))
                )}
              </div>
            </div>
          ))}

          {COLUMNS.map((column) => {
            const tasks = job.tasks.filter((t) => column.states.includes(t.state));
            if (tasks.length === 0) return null;
            return (
              <div key={column.label} style={{ display: "flex", flexDirection: "column", gap: 6 }}>
                <div className="sa-section-h" style={{ display: "flex", alignItems: "center", gap: 6, marginBottom: 0 }}>
                  <span className={`sa-dot ${column.dot}`} />
                  {column.label} · {tasks.length}
                </div>
                {tasks.map((task) => (
                  <TaskCard
                    key={task.id}
                    task={task}
                    usage={job.usage?.[task.id] ? usageLabel(job.usage[task.id], catalog) : null}
                  />
                ))}
              </div>
            );
          })}
        </>
      )}
    </div>
  );
}
