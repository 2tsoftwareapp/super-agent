import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { rpc as invoke } from "../lib/daemon";
import { ChevronDown, ChevronRight, GitPullRequest, RefreshCw } from "lucide-react";
import { ArtifactPanel } from "./ArtifactPanel";
import { TracePanel } from "./TracePanel";
import { AuditPanel } from "./AuditPanel";
import { ParallelPanel } from "./ParallelPanel";
import { WandField } from "./WandField";
import { ScrollJumpButtons } from "./ScrollJumpButtons";
import { parseUnifiedDiff } from "../lib/diffParser";
import { useAppToast } from "../lib/toast";
import type { ForgeInfo, PullRequestSummary, SpecDriftReport, StepId } from "../types";

const DIFF_LINE_CAP = 200;
const AUTO_EXPAND_LIMIT = 8;

export function WorkInspector({
  step,
  projectRoot,
  featureSlug,
  refreshToken,
  checklists,
  onOpenReviews,
}: {
  step: StepId;
  projectRoot: string | null;
  featureSlug: string | null;
  refreshToken: number;
  checklists: string[];
  onCollapse?: () => void;
  onOpenReviews: () => void;
}) {
  const toast = useAppToast();
  const [tab, setTab] = useState<"artifact" | "trace" | "parallel" | "diff" | "checks" | "audit">("artifact");
  const [rawDiff, setRawDiff] = useState("");
  const [diffError, setDiffError] = useState<string | null>(null);
  const [drift, setDrift] = useState<SpecDriftReport | null>(null);
  const [forge, setForge] = useState<ForgeInfo | null>(null);
  const [prs, setPrs] = useState<PullRequestSummary[]>([]);
  const [prError, setPrError] = useState<string | null>(null);
  const [refreshing, setRefreshing] = useState(false);
  const [traceReloads, setTraceReloads] = useState(0);
  const [collapsedFiles, setCollapsedFiles] = useState<Record<string, boolean>>({});
  const [handoffSummary, setHandoffSummary] = useState("");
  const [handoffNext, setHandoffNext] = useState("");
  const [writingHandoff, setWritingHandoff] = useState(false);
  const diffScrollRef = useRef<HTMLDivElement | null>(null);
  const checksScrollRef = useRef<HTMLDivElement | null>(null);

  const loadDiffAndChecks = useCallback(() => {
    if (!projectRoot) {
      setRawDiff("");
      setDiffError(null);
      setDrift(null);
      setForge(null);
      setPrs([]);
      setPrError(null);
      return;
    }
    setRefreshing(true);
    const jobs: Promise<unknown>[] = [
      invoke<string>("get_working_diff", { projectRoot })
        .then((diff) => {
          setRawDiff(diff);
          setDiffError(null);
        })
        .catch((e) => {
          setRawDiff("");
          setDiffError(String(e));
        }),
    ];

    if (featureSlug) {
      jobs.push(
        invoke<SpecDriftReport>("check_feature_spec_drift", { projectRoot, featureSlug })
          .then(setDrift)
          .catch(() => setDrift(null)),
      );
    } else {
      setDrift(null);
    }

    if (tab === "checks") {
      jobs.push(
        invoke<ForgeInfo>("detect_forge", { projectRoot })
          .then(setForge)
          .catch(() => setForge(null)),
        invoke<PullRequestSummary[]>("list_pull_requests", { projectRoot })
          .then((list) => {
            setPrs(Array.isArray(list) ? list : []);
            setPrError(null);
          })
          .catch((e) => {
            setPrs([]);
            setPrError(String(e));
          }),
      );
    }

    void Promise.allSettled(jobs).finally(() => setRefreshing(false));
  }, [projectRoot, featureSlug, tab]);

  useEffect(() => {
    loadDiffAndChecks();
  }, [loadDiffAndChecks, refreshToken]);

  const parsedDiff = useMemo(() => parseUnifiedDiff(rawDiff), [rawDiff]);
  const totalAdd = useMemo(() => parsedDiff.reduce((s, f) => s + f.additions, 0), [parsedDiff]);
  const totalDel = useMemo(() => parsedDiff.reduce((s, f) => s + f.deletions, 0), [parsedDiff]);

  const isFileCollapsed = (path: string, idx: number) => {
    if (path in collapsedFiles) return collapsedFiles[path];
    return parsedDiff.length > AUTO_EXPAND_LIMIT && idx >= 4;
  };

  const toggleFile = (path: string, idx: number) => {
    const currentlyCollapsed = isFileCollapsed(path, idx);
    setCollapsedFiles((prev) => ({ ...prev, [path]: !currentlyCollapsed }));
  };

  const setAllCollapsed = (collapsed: boolean) => {
    const next: Record<string, boolean> = {};
    for (const f of parsedDiff) next[f.path] = collapsed;
    setCollapsedFiles(next);
  };

  const anyExpanded = parsedDiff.some((f, i) => !isFileCollapsed(f.path, i));

  const handleWriteHandoff = async () => {
    if (!projectRoot || !handoffSummary.trim()) return;
    setWritingHandoff(true);
    try {
      const path = await invoke<string>("write_team_handoff", {
        projectRoot,
        feature: featureSlug ?? "general",
        author: "dev",
        summary: handoffSummary.trim(),
        nextStep: handoffNext.trim() || "Continue active workflow step",
      });
      toast.success("Handoff saved", path);
      setHandoffSummary("");
      setHandoffNext("");
    } catch (e) {
      toast.error("Handoff failed", String(e));
    } finally {
      setWritingHandoff(false);
    }
  };

  return (
    <div style={{ display: "flex", flexDirection: "column", height: "100%", width: "100%" }}>
      <div className="sa-inspector-tabs">
        <div style={{ display: "flex", gap: 4, minWidth: 0, overflowX: "auto" }}>
          <button
            type="button"
            className={`sa-tab${tab === "artifact" ? " active" : ""}`}
            onClick={() => setTab("artifact")}
          >
            Artifact
          </button>
          <button
            type="button"
            className={`sa-tab${tab === "trace" ? " active" : ""}`}
            onClick={() => setTab("trace")}
          >
            Trace
          </button>
          <button
            type="button"
            className={`sa-tab${tab === "parallel" ? " active" : ""}`}
            onClick={() => setTab("parallel")}
          >
            Parallel
          </button>
          <button
            type="button"
            className={`sa-tab${tab === "diff" ? " active" : ""}`}
            onClick={() => setTab("diff")}
          >
            <span>Diff</span>
            {parsedDiff.length > 0 && <span className="sa-muted sa-tabular">{parsedDiff.length}</span>}
          </button>
          <button
            type="button"
            className={`sa-tab${tab === "checks" ? " active" : ""}`}
            onClick={() => setTab("checks")}
          >
            <span>Checks &amp; PR</span>
            {prs.length > 0 && <span className="sa-muted sa-tabular">{prs.length}</span>}
          </button>
          <button
            type="button"
            className={`sa-tab${tab === "audit" ? " active" : ""}`}
            onClick={() => setTab("audit")}
          >
            Audit
          </button>
        </div>
        <button
          type="button"
          className="sa-icon-btn"
          aria-label="Refresh inspector"
          title="Refresh diff & checks"
          disabled={!projectRoot || refreshing}
          onClick={() => {
            setTraceReloads((n) => n + 1);
            loadDiffAndChecks();
          }}
        >
          <RefreshCw size={14.5} strokeWidth={1.85} />
        </button>
      </div>

      {tab === "artifact" && (
        <ArtifactPanel
          step={step}
          projectRoot={projectRoot}
          featureSlug={featureSlug}
          refreshToken={refreshToken}
          checklists={checklists}
        />
      )}

      {tab === "trace" && (
        <TracePanel projectRoot={projectRoot} featureSlug={featureSlug} refreshToken={refreshToken + traceReloads} />
      )}

      {tab === "parallel" && <ParallelPanel projectRoot={projectRoot} featureSlug={featureSlug} />}

      {tab === "audit" && <AuditPanel projectRoot={projectRoot} />}

      {tab === "diff" && (
        <div className="sa-scroll-wrap">
          <div className="sa-inspector-body" ref={diffScrollRef}>
            <div style={{ display: "flex", alignItems: "center", justifyContent: "space-between", gap: 8, fontSize: 13.5 }}>
              <span className="sa-muted">
                Working tree · {diffError ? "unavailable" : `${parsedDiff.length} file(s)`}
              </span>
              <div style={{ display: "flex", alignItems: "center", gap: 10 }}>
                <span className="sa-mono sa-tabular">
                  <span style={{ color: "var(--sa-ok)" }}>+{totalAdd}</span>{" "}
                  <span style={{ color: "var(--sa-danger)" }}>-{totalDel}</span>
                </span>
                {parsedDiff.length > 1 && (
                  <button
                    type="button"
                    className="sa-btn-ghost sa-btn-sm"
                    onClick={() => setAllCollapsed(anyExpanded)}
                  >
                    {anyExpanded ? "Collapse all" : "Expand all"}
                  </button>
                )}
              </div>
            </div>
            {diffError ? (
              <div className="sa-empty-note sa-error-note" role="alert">
                Could not read the working diff — {diffError}
              </div>
            ) : parsedDiff.length === 0 ? (
              <div className="sa-empty-note">Working tree is clean (no uncommitted diff against HEAD).</div>
            ) : (
              parsedDiff.map((file, idx) => {
                const collapsed = isFileCollapsed(file.path, idx);
                return (
                  <div key={file.path} className="sa-diff-card">
                    <button
                      type="button"
                      className="sa-diff-head"
                      style={{ width: "100%", border: "none", cursor: "pointer", textAlign: "left" }}
                      aria-expanded={!collapsed}
                      onClick={() => toggleFile(file.path, idx)}
                    >
                      <span style={{ display: "inline-flex", alignItems: "center", gap: 6, minWidth: 0 }}>
                        {collapsed ? <ChevronRight size={14} style={{ flexShrink: 0 }} /> : <ChevronDown size={14} style={{ flexShrink: 0 }} />}
                        <span style={{ overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap" }}>{file.path}</span>
                      </span>
                      <span>
                        <span style={{ color: "var(--sa-ok)" }}>+{file.additions}</span>{" "}
                        <span style={{ color: "var(--sa-danger)" }}>-{file.deletions}</span>
                      </span>
                    </button>
                    {!collapsed && (
                      <>
                        <div className="sa-diff-scroll">
                          <div className="sa-diff-lines">
                            {file.lines.slice(0, DIFF_LINE_CAP).map((line, i) => (
                              <div key={i} className={`sa-diff-row compact ${line.kind}`}>
                                <span className="sa-diff-ln">{line.oldLine ?? ""}</span>
                                <span className="sa-diff-ln">{line.newLine ?? ""}</span>
                                <span className="sa-diff-sign">{line.kind === "add" ? "+" : line.kind === "del" ? "-" : " "}</span>
                                <span className="sa-diff-text">{line.text}</span>
                              </div>
                            ))}
                          </div>
                        </div>
                        {file.lines.length > DIFF_LINE_CAP && (
                          <div className="sa-diff-more">
                            … {file.lines.length - DIFF_LINE_CAP} more lines · open in Reviews for the full diff
                          </div>
                        )}
                      </>
                    )}
                  </div>
                );
              })
            )}
          </div>
          <ScrollJumpButtons containerRef={diffScrollRef} />
        </div>
      )}

      {tab === "checks" && (
        <div className="sa-scroll-wrap">
          <div className="sa-inspector-body" ref={checksScrollRef}>
            <div>
              <div className="sa-section-h">Workspace checks</div>
              <div className="sa-kv-row">
                <span>Working tree</span>
                <span className="sa-status-inline">
                  <span className={`sa-dot ${diffError ? "warn" : parsedDiff.length > 0 ? "warn" : "ok"}`} />
                  {diffError ? (
                    <span>Unavailable</span>
                  ) : parsedDiff.length > 0 ? (
                    <span className="sa-mono sa-tabular">
                      {parsedDiff.length} modified ·{" "}
                      <span style={{ color: "var(--sa-ok)" }}>+{totalAdd}</span>{" "}
                      <span style={{ color: "var(--sa-danger)" }}>-{totalDel}</span>
                    </span>
                  ) : (
                    <span>Clean</span>
                  )}
                </span>
              </div>
              <div className="sa-kv-row">
                <span>Spec drift</span>
                <span className="sa-status-inline">
                  {!featureSlug || !drift ? (
                    <>
                      <span className="sa-dot muted" />
                      <span className="sa-muted">No active spec</span>
                    </>
                  ) : drift.drifted ? (
                    <>
                      <span className="sa-dot warn" />
                      <span>Drifted</span>
                    </>
                  ) : (
                    <>
                      <span className="sa-dot ok" />
                      <span>Aligned</span>
                    </>
                  )}
                </span>
              </div>
            </div>

            <div>
              <div style={{ display: "flex", alignItems: "center", justifyContent: "space-between", marginBottom: 7 }}>
                <div className="sa-section-h" style={{ marginBottom: 0 }}>Pull requests</div>
                {forge?.repo && <span className="sa-chip sa-mono">{forge.repo}</span>}
              </div>
              {prError ? (
                <div className="sa-empty-note">Could not load pull requests ({prError}).</div>
              ) : prs.length === 0 ? (
                <div className="sa-empty-note" style={{ display: "flex", alignItems: "center", justifyContent: "space-between", gap: 8 }}>
                  <span>No open pull requests</span>
                  <button type="button" className="sa-btn-ghost sa-btn-sm" onClick={onOpenReviews}>
                    Open Reviews
                  </button>
                </div>
              ) : (
                <div style={{ display: "flex", flexDirection: "column", gap: 6 }}>
                  {prs.slice(0, 5).map((pr) => (
                    <button
                      key={pr.number}
                      type="button"
                      className="sa-wf-row sa-wf-row-stack"
                      style={{ border: "1px solid var(--sa-line-subtle)", borderRadius: 9, padding: "8px 10px" }}
                      onClick={onOpenReviews}
                    >
                      <span style={{ display: "flex", alignItems: "center", justifyContent: "space-between", gap: 8, width: "100%" }}>
                        <span className="sa-wf-title" style={{ display: "inline-flex", alignItems: "center", gap: 6 }}>
                          <GitPullRequest size={13.5} style={{ flexShrink: 0, color: "var(--sa-ok)" }} />
                          <span>#{pr.number} {pr.title}</span>
                        </span>
                        <span className={`sa-dot ${pr.ci_status.toLowerCase().includes("fail") ? "danger" : "ok"}`} />
                      </span>
                      <span className="sa-wf-sub sa-mono">
                        {pr.head_ref} → {pr.base_ref}
                      </span>
                    </button>
                  ))}
                  <div style={{ display: "flex", justifyContent: "flex-end", marginTop: 2 }}>
                    <button type="button" className="sa-btn-ghost sa-btn-sm" onClick={onOpenReviews}>
                      Open all in Reviews
                    </button>
                  </div>
                </div>
              )}
            </div>

            <div style={{ display: "flex", flexDirection: "column", gap: 8 }}>
              <div className="sa-section-h">Team handoff</div>
              <WandField
                multiline
                field="Team handoff: summary of completed work and key decisions"
                value={handoffSummary}
                projectRoot={projectRoot}
                context={`Active feature: ${featureSlug ?? "none"}. Inspect the repository's uncommitted changes (git status/diff) to summarize what was done. Next step field currently: ${handoffNext || "(empty)"}`}
                onSuggest={setHandoffSummary}
              >
                <textarea
                  className="sa-textarea"
                  placeholder="Summary of completed work & key decisions…"
                  value={handoffSummary}
                  onChange={(e) => setHandoffSummary(e.target.value)}
                />
              </WandField>
              <WandField
                field="Team handoff: the next exact step for the teammate (one sentence)"
                value={handoffNext}
                projectRoot={projectRoot}
                context={`Active feature: ${featureSlug ?? "none"}. Summary written so far: ${handoffSummary || "(empty)"}`}
                onSuggest={setHandoffNext}
              >
                <input
                  className="sa-kb-input"
                  placeholder="Next exact step for teammate…"
                  value={handoffNext}
                  onChange={(e) => setHandoffNext(e.target.value)}
                />
              </WandField>
              <div style={{ display: "flex", gap: 8 }}>
                <button
                  type="button"
                  className="sa-btn-primary sa-btn-sm"
                  disabled={!projectRoot || writingHandoff || !handoffSummary.trim()}
                  onClick={() => void handleWriteHandoff()}
                >
                  {writingHandoff ? "Saving…" : "Save handoff"}
                </button>
                <button type="button" className="sa-btn-secondary sa-btn-sm" onClick={onOpenReviews}>
                  Open in Reviews
                </button>
              </div>
            </div>
          </div>
          <ScrollJumpButtons containerRef={checksScrollRef} />
        </div>
      )}
    </div>
  );
}
