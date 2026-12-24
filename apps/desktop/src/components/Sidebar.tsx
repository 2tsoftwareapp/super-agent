import { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { Brain, FolderPlus } from "lucide-react";
import { chooseProjectDirectory } from "../lib/projectDialog";
import type { KnowledgeGraph, PipelineState } from "../types";
import { useWorkspaces } from "../lib/workspaceStore";

type Feature = PipelineState["features"][number];

export function Sidebar({
  projectRoot,
  onOpenProject,
  pipeline,
  activeFeature,
  onSelectFeature,
  onOpenMemory,
  onNewWorkflow,
}: {
  projectRoot: string | null;
  onOpenProject: (path: string) => void;
  pipeline: PipelineState | null;
  activeFeature: string | null;
  onSelectFeature: (slug: string) => void;
  onOpenMemory: () => void;
  onNewWorkflow?: () => void;
}) {
  const [handoffs, setHandoffs] = useState<Array<{ id: string; title: string; summary: string; rel_path: string }>>([]);
  const workspaces = useWorkspaces();

  useEffect(() => {
    if (!projectRoot) {
      setHandoffs([]);
      return;
    }
    invoke<KnowledgeGraph>("search_knowledge_graph", {
      projectRoot,
      query: "",
      nodeType: "HANDOFF",
      minScore: 0,
    })
      .then((g) =>
        setHandoffs(
          g.nodes.slice(0, 4).map((n) => ({
            id: n.id,
            title: n.title.replace(/^Handoff:\s*/i, ""),
            summary: n.summary,
            rel_path: n.rel_path,
          })),
        ),
      )
      .catch(() => setHandoffs([]));
  }, [projectRoot]);

  const features: Feature[] = pipeline?.features ?? [];

  return (
    <aside className="sa-subnav" aria-label="Pipeline navigation">
      <div className="sa-subnav-head">
        <span className="sa-subnav-head-title">Work</span>
        {onNewWorkflow && (
          <button type="button" className="sa-btn-primary sa-btn-sm" onClick={onNewWorkflow}>
            New
          </button>
        )}
      </div>

      <div style={{ flex: 1, overflowY: "auto", overscrollBehavior: "contain" }}>
        {!projectRoot && (
          <div className="sa-subnav-group">
            <button
              type="button"
              className="sa-subnav-row"
              onClick={async () => {
                const dir = await chooseProjectDirectory().catch(() => null);
                if (dir) onOpenProject(dir);
              }}
            >
              <span className="sa-subnav-top">
                <span className="sa-subnav-title" style={{ display: "inline-flex", alignItems: "center", gap: 6 }}>
                  <FolderPlus size={14} /> Open project…
                </span>
              </span>
              <span className="sa-subnav-sub">Select a Git repository to start</span>
            </button>
          </div>
        )}

        <div className="sa-subnav-group">
          <div className="sa-nav-label">
            <span>Active workflows</span>
            <span className="sa-tabular">{features.length}</span>
          </div>
          {features.length === 0 && projectRoot && (
            <div className="sa-subnav-sub" style={{ padding: "4px 8px" }}>
              No features in specs/ yet. Click New to specify one.
            </div>
          )}
          {features.map((f) => {
            const [total, done] = f.artifacts.task_progress;
            const docs = [f.artifacts.spec, f.artifacts.plan, f.artifacts.tasks].filter(Boolean).length;
            const isRunning = Object.values(workspaces).some(
              (ws) => ws.projectRoot === projectRoot && (ws.step === "constitution" || ws.featureSlug === f.slug) && ws.running,
            );
            const hasApproval = Object.values(workspaces).some(
              (ws) => ws.projectRoot === projectRoot && (ws.step === "constitution" || ws.featureSlug === f.slug) && ws.approvals.length > 0,
            );
            const complete = total > 0 && done === total;
            const dotClass = hasApproval ? "warn" : isRunning ? "accent" : complete ? "ok" : docs === 3 ? "ok" : "accent";
            return (
              <button
                key={f.slug}
                type="button"
                className={`sa-subnav-row${f.slug === activeFeature ? " active" : ""}`}
                onClick={() => onSelectFeature(f.slug)}
              >
                <div className="sa-subnav-top">
                  <span className="sa-subnav-title">{f.slug}</span>
                  <span
                    className={`sa-dot ${dotClass}`}
                    aria-label={hasApproval ? "approval pending" : isRunning ? "running" : "active"}
                  />
                </div>
                <div className="sa-subnav-sub sa-tabular">
                  {docs}/3 docs{total > 0 ? ` · ${done}/${total} tasks` : ""}
                  {hasApproval ? " · approval pending" : ""}
                </div>
              </button>
            );
          })}
        </div>

        {handoffs.length > 0 && (
          <div className="sa-subnav-group">
            <div className="sa-nav-label">
              <span>Recent handoffs</span>
              <span className="sa-tabular">{handoffs.length}</span>
            </div>
            {handoffs.map((h) => {
              const matched = features.find((f) => h.rel_path.includes(f.slug));
              return (
                <button
                  key={h.id}
                  type="button"
                  className="sa-subnav-row"
                  onClick={() => {
                    if (matched) onSelectFeature(matched.slug);
                  }}
                >
                  <div className="sa-subnav-top">
                    <span className="sa-subnav-title">{h.title}</span>
                  </div>
                  <div className="sa-subnav-sub">{h.summary || h.rel_path}</div>
                </button>
              );
            })}
          </div>
        )}
      </div>

      <div style={{ padding: "8px 10px", borderTop: "1px solid var(--sa-line-subtle)" }}>
        <button
          type="button"
          className="sa-btn-ghost sa-btn-sm"
          style={{ width: "100%", justifyContent: "flex-start" }}
          disabled={!projectRoot}
          onClick={onOpenMemory}
        >
          <Brain size={14} />
          <span>Project memory</span>
        </button>
      </div>
    </aside>
  );
}
