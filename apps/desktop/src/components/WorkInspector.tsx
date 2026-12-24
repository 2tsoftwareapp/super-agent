import { useCallback, useEffect, useMemo, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { PanelRightClose } from "lucide-react";
import { Button } from "@astryxdesign/core/Button";
import { IconButton } from "@astryxdesign/core/IconButton";
import { ArtifactPanel } from "./ArtifactPanel";
import { parseUnifiedDiff } from "../lib/diffParser";
import { useAppToast } from "../lib/toast";
import type { SpecDriftReport, StepId } from "../types";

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
  const [drift, setDrift] = useState<SpecDriftReport | null>(null);
  const [handoffSummary, setHandoffSummary] = useState("");
  const [handoffNext, setHandoffNext] = useState("");
  const [writingHandoff, setWritingHandoff] = useState(false);

  const loadDiffAndChecks = useCallback(() => {
    if (!projectRoot) return;
    invoke<string>("get_working_diff", { projectRoot })
      .then(setRawDiff)
      .catch(() => setRawDiff(""));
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
    <div className="sa-inspector-wrap">
      <div className="sa-inspector-tabs">
        <div style={{ display: "flex", gap: 4 }}>
          <button
            type="button"
            className={`sa-file-pill${tab === "artifact" ? " active" : ""}`}
            onClick={() => setTab("artifact")}
          >
            Artifact
          </button>
          <button
            type="button"
            className={`sa-file-pill${tab === "diff" ? " active" : ""}`}
            onClick={() => setTab("diff")}
          >
            <span>Diff</span>
            {parsedDiff.length > 0 && <span className="sa-subnav-sub">{parsedDiff.length}</span>}
          </button>
          <button
            type="button"
            className={`sa-file-pill${tab === "checks" ? " active" : ""}`}
            onClick={() => setTab("checks")}
          >
            Checks &amp; PR
          </button>
        </div>
        <IconButton
          label="Collapse inspector"
          variant="ghost"
          size="sm"
          icon={<PanelRightClose size={14} />}
          onClick={onCollapse}
        />
      </div>

      {tab === "artifact" && (
        <div className="sa-inspector-fill">
          <ArtifactPanel
            step={step}
            projectRoot={projectRoot}
            featureSlug={featureSlug}
            refreshToken={refreshToken}
            checklists={checklists}
          />
        </div>
      )}

      {tab === "diff" && (
        <div className="sa-inspector-scroll">
          {parsedDiff.length === 0 ? (
            <div className="sa-subnav-sub">Working tree is clean (no uncommitted diff against HEAD).</div>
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
                {file.lines.slice(0, 60).map((line, i) => (
                  <div key={i} className={`sa-diff-row ${line.kind}`}>
                    <span className="sa-diff-ln">{line.oldLine ?? ""}</span>
                    <span className="sa-diff-ln">{line.newLine ?? ""}</span>
                    <span />
                    <span className="sa-diff-sign">{line.kind === "add" ? "+" : line.kind === "del" ? "-" : " "}</span>
                    <span className="sa-diff-text">{line.text}</span>
                  </div>
                ))}
              </div>
            ))
          )}
        </div>
      )}

      {tab === "checks" && (
        <div className="sa-inspector-scroll">
          <div className="sa-settings-surface">
            <div className="sa-setting-row">
              <span className="sa-setting-name">Strict Host Guard</span>
              <span className="sa-status-inline"><span className="sa-dot ok" />Active</span>
            </div>
            <div className="sa-setting-row">
              <span className="sa-setting-name">Spec Alignment</span>
              <span className="sa-status-inline">
                <span className={`sa-dot ${drift?.drifted ? "warn" : "ok"}`} />
                {drift?.drifted ? "Spec drifted" : "Synced"}
              </span>
            </div>
            <div className="sa-setting-row">
              <span className="sa-setting-name">Working Tree Files</span>
              <span className="sa-chip">{parsedDiff.length} modified</span>
            </div>
          </div>

          <div className="sa-settings-group">
            <span className="sa-setting-name">Write Team Handoff (Git Markdown)</span>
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
              <Button
                label="Write Handoff"
                size="sm"
                variant="primary"
                isLoading={writingHandoff}
                clickAction={() => void handleWriteHandoff()}
              />
              <Button label="Open Reviews" size="sm" variant="secondary" clickAction={onOpenReviews} />
            </div>
          </div>
        </div>
      )}
    </div>
  );
}
