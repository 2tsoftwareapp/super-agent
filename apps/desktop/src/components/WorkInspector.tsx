import { useCallback, useEffect, useMemo, useState } from "react";
import { rpc as invoke } from "../lib/daemon";
import { PanelRightClose } from "lucide-react";
import { ArtifactPanel } from "./ArtifactPanel";
import { parseUnifiedDiff } from "../lib/diffParser";
import { useAppToast } from "../lib/toast";
import type { SpecDriftReport, StepId } from "../types";

const DIFF_LINE_CAP = 200;

export function WorkInspector({
  step,
  projectRoot,
  featureSlug,
  refreshToken,
  checklists,
  onCollapse,
  onOpenReviews,
}: {
  step: StepId;
  projectRoot: string | null;
  featureSlug: string | null;
  refreshToken: number;
  checklists: string[];
  onCollapse: () => void;
  onOpenReviews: () => void;
}) {
  const toast = useAppToast();
  const [tab, setTab] = useState<"artifact" | "diff" | "checks">("artifact");
  const [rawDiff, setRawDiff] = useState("");
  const [diffError, setDiffError] = useState<string | null>(null);
  const [drift, setDrift] = useState<SpecDriftReport | null>(null);
  const [handoffSummary, setHandoffSummary] = useState("");
  const [handoffNext, setHandoffNext] = useState("");
  const [writingHandoff, setWritingHandoff] = useState(false);

  const loadDiffAndChecks = useCallback(() => {
    if (!projectRoot) return;
    invoke<string>("get_working_diff", { projectRoot })
      .then((diff) => {
        setRawDiff(diff);
        setDiffError(null);
      })
      .catch((e) => {
        setRawDiff("");
        setDiffError(String(e));
      });
    if (featureSlug) {
      invoke<SpecDriftReport>("check_feature_spec_drift", { projectRoot, featureSlug })
        .then(setDrift)
        .catch(() => setDrift(null));
    }
  }, [projectRoot, featureSlug]);

  useEffect(() => {
    loadDiffAndChecks();
  }, [loadDiffAndChecks, refreshToken, tab]);

  const parsedDiff = useMemo(() => parseUnifiedDiff(rawDiff), [rawDiff]);
  const totalAdd = useMemo(() => parsedDiff.reduce((s, f) => s + f.additions, 0), [parsedDiff]);
  const totalDel = useMemo(() => parsedDiff.reduce((s, f) => s + f.deletions, 0), [parsedDiff]);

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
        <div style={{ display: "flex", gap: 4 }}>
          <button
            type="button"
            className={`sa-tab${tab === "artifact" ? " active" : ""}`}
            onClick={() => setTab("artifact")}
          >
            Artifact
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
            Checks &amp; PR
          </button>
        </div>
        <button
          type="button"
          className="sa-btn-ghost sa-btn-sm"
          style={{ padding: "0 6px" }}
          aria-label="Collapse inspector"
          onClick={onCollapse}
        >
          <PanelRightClose size={16} />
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

      {tab === "diff" && (
        <div className="sa-inspector-body">
          <div style={{ display: "flex", alignItems: "center", justifyContent: "space-between", fontSize: 14 }}>
            <span className="sa-muted">Working tree · {diffError ? "unavailable" : `${parsedDiff.length} file(s)`}</span>
            <span className="sa-mono sa-tabular">
              <span style={{ color: "var(--sa-ok)" }}>+{totalAdd}</span>{" "}
              <span style={{ color: "var(--sa-danger)" }}>-{totalDel}</span>
            </span>
          </div>
          {diffError ? (
            <div className="sa-empty-note sa-error-note" role="alert">
              Could not read the working diff — {diffError}
            </div>
          ) : parsedDiff.length === 0 ? (
            <div className="sa-empty-note">Working tree is clean (no uncommitted diff against HEAD).</div>
          ) : (
            parsedDiff.map((file) => (
              <div key={file.path} className="sa-diff-card">
                <div className="sa-diff-head">
                  <span>{file.path}</span>
                  <span>
                    <span style={{ color: "var(--sa-ok)" }}>+{file.additions}</span>{" "}
                    <span style={{ color: "var(--sa-danger)" }}>-{file.deletions}</span>
                  </span>
                </div>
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
              </div>
            ))
          )}
        </div>
      )}

      {tab === "checks" && (
        <div className="sa-inspector-body">
          <div>
            <div className="sa-section-h">Structural Gates</div>
            <div className="sa-kv-row">
              <span>post_turn_diff_guard</span>
              <span className="sa-status-inline">
                <span className={`sa-dot ${diffError || parsedDiff.length > 0 ? "warn" : "ok"}`} />
                {diffError ? "Diff unavailable" : parsedDiff.length > 0 ? "Changes pending" : "Clean"}
              </span>
            </div>
            <div className="sa-kv-row">
              <span>spec_hash_aligned</span>
              <span className="sa-status-inline">
                <span className={`sa-dot ${drift?.drifted ? "warn" : "ok"}`} />
                {drift?.drifted ? "Drifted" : "Pass"}
              </span>
            </div>
            <div className="sa-kv-row">
              <span>working_tree_files</span>
              <span className="sa-chip">{parsedDiff.length} modified</span>
            </div>
          </div>

          <div className="sa-settings-group">
            <div className="sa-section-h">Write Team Handoff (Git Markdown)</div>
            <textarea
              className="sa-textarea"
              placeholder="Summary of completed work & key decisions..."
              value={handoffSummary}
              onChange={(e) => setHandoffSummary(e.target.value)}
            />
            <input
              className="sa-kb-input"
              placeholder="Next exact step for teammate..."
              value={handoffNext}
              onChange={(e) => setHandoffNext(e.target.value)}
            />
            <div style={{ display: "flex", gap: 8 }}>
              <button
                type="button"
                className="sa-btn-primary sa-btn-sm"
                disabled={!projectRoot || writingHandoff || !handoffSummary.trim()}
                onClick={() => void handleWriteHandoff()}
              >
                {writingHandoff ? "Saving..." : "Write Handoff"}
              </button>
              <button type="button" className="sa-btn-secondary sa-btn-sm" onClick={onOpenReviews}>
                Open in Reviews
              </button>
            </div>
          </div>
        </div>
      )}
    </div>
  );
}
