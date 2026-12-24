import { useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import {
  Brain,
  Check,
  ChevronDown,
  ChevronRight,
  Command,
  FolderGit2,
  FolderPlus,
  GitPullRequest,
  LayoutGrid,
  Moon,
  PanelLeftClose,
  PanelLeftOpen,
  Plus,
  Settings,
  Share2,
  Sun,
} from "lucide-react";
import { getRecents } from "../lib/recents";
import { ResizeHandle } from "./ResizeHandle";
import type { RepoInfo } from "../lib/repoInfo";
import { useWorkspaces } from "../lib/workspaceStore";
import type { KnowledgeGraph, PipelineState, PrimaryView } from "../types";

type Feature = PipelineState["features"][number];

const NAV: Array<{ id: PrimaryView; label: string; icon: typeof LayoutGrid; hint: string }> = [
  { id: "work", label: "Work", icon: LayoutGrid, hint: "Work · Author Workflows" },
  { id: "reviews", label: "Reviews", icon: GitPullRequest, hint: "Reviews · GitHub / GitLab PRs" },
  { id: "knowledge", label: "Knowledge", icon: Share2, hint: "Knowledge Base · Graph + Vector" },
];

function baseName(path: string) {
  return path.split(/[\\/]/).filter(Boolean).pop() ?? path;
}

export function Sidebar({
  projectRoot,
  repo,
  onOpenProject,
  onPickProject,
  pipeline,
  activeFeature,
  onSelectFeature,
  onOpenMemory,
  onNewWorkflow,
  activeView,
  onSelectView,
  reviewBadge = 0,
  collapsed,
  width,
  minWidth,
  maxWidth,
  defaultWidth,
  onResize,
  onToggleCollapsed,
  themeMode,
  onToggleTheme,
  onOpenCommandPalette,
}: {
  projectRoot: string | null;
  repo: RepoInfo;
  onOpenProject: (path: string) => void;
  onPickProject: () => void;
  pipeline: PipelineState | null;
  activeFeature: string | null;
  onSelectFeature: (slug: string) => void;
  onOpenMemory: () => void;
  onNewWorkflow: () => void;
  activeView: PrimaryView;
  onSelectView: (view: PrimaryView) => void;
  reviewBadge?: number;
  collapsed: boolean;
  width: number;
  minWidth: number;
  maxWidth: number;
  defaultWidth: number;
  onResize: (next: number) => void;
  onToggleCollapsed: () => void;
  themeMode: "dark" | "light";
  onToggleTheme: () => void;
  onOpenCommandPalette: () => void;
}) {
  const [handoffs, setHandoffs] = useState<Array<{ id: string; title: string; summary: string; rel_path: string }>>([]);
  const [handoffsOpen, setHandoffsOpen] = useState(false);
  const [switcherOpen, setSwitcherOpen] = useState(false);
  const switcherRef = useRef<HTMLDivElement | null>(null);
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

  useEffect(() => {
    if (!switcherOpen) return;
    const onDown = (e: MouseEvent) => {
      if (switcherRef.current && !switcherRef.current.contains(e.target as Node)) setSwitcherOpen(false);
    };
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") setSwitcherOpen(false);
    };
    document.addEventListener("mousedown", onDown);
    document.addEventListener("keydown", onKey);
    return () => {
      document.removeEventListener("mousedown", onDown);
      document.removeEventListener("keydown", onKey);
    };
  }, [switcherOpen]);

  const features: Feature[] = pipeline?.features ?? [];
  const ThemeIcon = themeMode === "dark" ? Sun : Moon;
  const themeLabel = themeMode === "dark" ? "Switch to light mode" : "Switch to dark mode";

  if (collapsed) {
    return (
      <nav className="sa-rail" aria-label="Primary navigation">
        {activeView === "work" && (
          <button
            type="button"
            className="sa-rail-btn"
            aria-label="Expand sidebar"
            title="Expand sidebar (⌘B)"
            onClick={onToggleCollapsed}
          >
            <PanelLeftOpen size={19.5} strokeWidth={1.75} />
          </button>
        )}
        <button type="button" className="sa-rail-btn" aria-label="New workflow" title="New workflow" onClick={onNewWorkflow}>
          <Plus size={20.5} strokeWidth={1.75} />
        </button>
        <div className="sa-rail-sep" />
        {NAV.map((item) => {
          const Icon = item.icon;
          const isActive = activeView === item.id;
          const badge = item.id === "reviews" ? reviewBadge : 0;
          return (
            <button
              key={item.id}
              type="button"
              className={`sa-rail-btn${isActive ? " active" : ""}`}
              aria-label={item.hint}
              title={item.hint}
              aria-current={isActive ? "page" : undefined}
              onClick={() => onSelectView(item.id)}
            >
              <Icon size={20.5} strokeWidth={1.75} />
              {badge > 0 && <span className="sa-rail-count">{badge}</span>}
            </button>
          );
        })}
        <div className="sa-rail-spacer" />
        <button type="button" className="sa-rail-btn" aria-label="Project memory" title="Project memory" disabled={!projectRoot} onClick={onOpenMemory}>
          <Brain size={19.5} strokeWidth={1.75} />
        </button>
        <button type="button" className="sa-rail-btn" aria-label={themeLabel} title={themeLabel} onClick={onToggleTheme}>
          <ThemeIcon size={19.5} strokeWidth={1.75} />
        </button>
        <button
          type="button"
          className={`sa-rail-btn${activeView === "settings" ? " active" : ""}`}
          aria-label="Settings · ACP, Forge, MCP, Guards"
          title="Settings"
          aria-current={activeView === "settings" ? "page" : undefined}
          onClick={() => onSelectView("settings")}
        >
          <Settings size={20.5} strokeWidth={1.75} />
        </button>
      </nav>
    );
  }

  const recents = getRecents().filter((p) => p !== projectRoot);

  return (
    <aside className="sa-sidebar" aria-label="Workspace navigation" style={{ width }}>
      <ResizeHandle
        edge="right"
        label="Resize sidebar"
        width={width}
        min={minWidth}
        max={maxWidth}
        defaultWidth={defaultWidth}
        onChange={onResize}
      />
      <div className="sa-sidebar-head">
        <div className="sa-brand">
          <span className="sa-brand-mark">SA</span>
          <span>Super Agent</span>
        </div>
        <button
          type="button"
          className="sa-icon-btn"
          aria-label="Collapse sidebar"
          title="Collapse sidebar (⌘B)"
          onClick={onToggleCollapsed}
        >
          <PanelLeftClose size={17} strokeWidth={1.75} />
        </button>
      </div>

      <div className="sa-sidebar-actions">
        <button type="button" className="sa-new-btn" onClick={onNewWorkflow}>
          <Plus size={17} strokeWidth={2} />
          <span>New workflow</span>
        </button>
        <button
          type="button"
          className="sa-icon-btn sa-icon-btn-boxed"
          aria-label="Open command palette"
          title="Command palette (⌘K)"
          onClick={onOpenCommandPalette}
        >
          <Command size={16} strokeWidth={1.75} />
        </button>
      </div>

      <nav className="sa-sidebar-nav" aria-label="Primary navigation">
        {NAV.map((item) => {
          const Icon = item.icon;
          const isActive = activeView === item.id;
          const badge = item.id === "reviews" ? reviewBadge : 0;
          return (
            <button
              key={item.id}
              type="button"
              className={`sa-nav-row${isActive ? " active" : ""}`}
              aria-label={item.hint}
              aria-current={isActive ? "page" : undefined}
              onClick={() => onSelectView(item.id)}
            >
              <Icon size={17} strokeWidth={1.75} />
              <span>{item.label}</span>
              {badge > 0 && <span className="sa-nav-badge sa-tabular">{badge}</span>}
            </button>
          );
        })}
      </nav>

      <div className="sa-sidebar-scroll">
        <div className="sa-project" ref={switcherRef}>
          <button
            type="button"
            className="sa-project-btn"
            aria-haspopup="menu"
            aria-expanded={switcherOpen}
            title={projectRoot ? `${repo.label}\n${projectRoot}` : "Open a project"}
            onClick={() => setSwitcherOpen((v) => !v)}
          >
            <FolderGit2 size={16} strokeWidth={1.75} />
            <span className="sa-project-name">{projectRoot ? repo.forge?.repo || repo.label : "No project open"}</span>
            <ChevronDown size={15} className="sa-project-chev" />
          </button>
          {switcherOpen && (
            <div className="sa-project-menu" role="menu">
              {repo.forge && repo.forge.kind !== "unknown" && (
                <div className="sa-menu-info" title={`${repo.forge.host} · ${repo.forge.owner}/${repo.forge.repo}`}>
                  <span className={`sa-dot ${repo.forge.cli_available ? "ok" : "warn"}`} />
                  <span>
                    {repo.forge.kind === "github" ? "GitHub" : "GitLab"}
                    {repo.forge.authenticated_user ? ` · @${repo.forge.authenticated_user}` : ""}
                  </span>
                </div>
              )}
              {projectRoot && (
                <div className="sa-menu-row current" role="menuitemradio" aria-checked="true" title={projectRoot}>
                  <FolderGit2 size={15} strokeWidth={1.75} />
                  <span>{repo.forge?.repo || repo.label}</span>
                  <Check size={15} strokeWidth={2} className="sa-menu-check" />
                </div>
              )}
              {recents.length > 0 && <div className="sa-menu-label">Recent</div>}
              {recents.map((path) => (
                <button
                  key={path}
                  type="button"
                  role="menuitem"
                  className="sa-menu-row"
                  title={path}
                  onClick={() => {
                    setSwitcherOpen(false);
                    onOpenProject(path);
                  }}
                >
                  <FolderGit2 size={15} strokeWidth={1.75} />
                  <span>{baseName(path)}</span>
                </button>
              ))}
              <div className="sa-menu-sep" role="separator" />
              <button
                type="button"
                role="menuitem"
                className="sa-menu-row"
                onClick={() => {
                  setSwitcherOpen(false);
                  onPickProject();
                }}
              >
                <FolderPlus size={15} strokeWidth={1.75} />
                <span>Open project…</span>
              </button>
            </div>
          )}
        </div>

        <div className="sa-nav-label">
          <span>Workflows</span>
          <span className="sa-tabular">{features.length}</span>
        </div>

        {!projectRoot && (
          <button type="button" className="sa-wf-row" onClick={onPickProject}>
            <FolderPlus size={16} strokeWidth={1.75} />
            <span className="sa-wf-title">Open project…</span>
          </button>
        )}
        {projectRoot && features.length === 0 && (
          <div className="sa-sidebar-empty">No features in specs/ yet. Click New workflow to specify one.</div>
        )}

        {features.map((f) => {
          const [total, done] = f.artifacts.task_progress;
          const docs = [f.artifacts.spec, f.artifacts.plan, f.artifacts.tasks].filter(Boolean).length;
          // The constitution step is project-level: surface its state on the active workflow only.
          const owns = (ws: (typeof workspaces)[string]) =>
            ws.projectRoot === projectRoot &&
            (ws.featureSlug === f.slug || (ws.step === "constitution" && f.slug === activeFeature));
          const isRunning = Object.values(workspaces).some((ws) => owns(ws) && ws.running);
          const hasApproval = Object.values(workspaces).some((ws) => owns(ws) && ws.approvals.length > 0);
          const complete = total > 0 && done === total;
          const dotClass = hasApproval ? "warn" : isRunning ? "accent pulse" : complete || docs === 3 ? "ok" : "muted";
          const meta = hasApproval
            ? "approval pending"
            : isRunning
              ? "running"
              : total > 0
                ? `${done}/${total}`
                : `${docs}/3`;
          const isActive = activeView === "work" && f.slug === activeFeature;
          return (
            <button
              key={f.slug}
              type="button"
              className={`sa-wf-row${isActive ? " active" : ""}`}
              title={`${docs}/3 docs${total > 0 ? ` · ${done}/${total} tasks` : ""}`}
              onClick={() => {
                onSelectFeature(f.slug);
                onSelectView("work");
              }}
            >
              <span className={`sa-dot ${dotClass}`} aria-label={hasApproval ? "approval pending" : isRunning ? "running" : "idle"} />
              <span className="sa-wf-title">{f.slug}</span>
              <span className={`sa-wf-meta sa-tabular${hasApproval ? " warn" : ""}`}>{meta}</span>
            </button>
          );
        })}

        {handoffs.length > 0 && (
          <>
            <button
              type="button"
              className="sa-nav-label sa-nav-label-btn"
              aria-expanded={handoffsOpen}
              onClick={() => setHandoffsOpen((v) => !v)}
            >
              <span className="sa-nav-label-lead">
                {handoffsOpen ? <ChevronDown size={14} /> : <ChevronRight size={14} />}
                Recent handoffs
              </span>
              <span className="sa-tabular">{handoffs.length}</span>
            </button>
            {handoffsOpen &&
              handoffs.map((h) => {
                const matched = features.find((f) => h.rel_path.includes(f.slug));
                return (
                  <button
                    key={h.id}
                    type="button"
                    className="sa-wf-row sa-wf-row-stack"
                    title={h.summary || h.rel_path}
                    onClick={() => {
                      if (matched) {
                        onSelectFeature(matched.slug);
                        onSelectView("work");
                      }
                    }}
                  >
                    <span className="sa-wf-title">{h.title}</span>
                    <span className="sa-wf-sub">{h.summary || h.rel_path}</span>
                  </button>
                );
              })}
          </>
        )}
      </div>

      <div className="sa-sidebar-foot">
        <button type="button" className="sa-nav-row" disabled={!projectRoot} onClick={onOpenMemory}>
          <Brain size={17} strokeWidth={1.75} />
          <span>Project memory</span>
        </button>
        <div className="sa-sidebar-foot-row">
          <button
            type="button"
            className={`sa-nav-row${activeView === "settings" ? " active" : ""}`}
            aria-label="Settings · ACP, Forge, MCP, Guards"
            aria-current={activeView === "settings" ? "page" : undefined}
            onClick={() => onSelectView("settings")}
          >
            <Settings size={17} strokeWidth={1.75} />
            <span>Settings</span>
          </button>
          <button type="button" className="sa-icon-btn" aria-label={themeLabel} title={themeLabel} onClick={onToggleTheme}>
            <ThemeIcon size={17} strokeWidth={1.75} />
          </button>
        </div>
      </div>
    </aside>
  );
}
