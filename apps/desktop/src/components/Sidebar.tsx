import { useEffect, useRef, useState } from "react";
import { rpc as invoke } from "../lib/daemon";
import { ScrollJumpButtons } from "./ScrollJumpButtons";
import {
  Brain,
  ChevronDown,
  ChevronRight,
  Command,
  FolderGit2,
  FolderPlus,
  GitBranch,
  GitMerge,
  GitCompare,
  GitFork,
  MessageSquare,
  Pin,
  Timer,
  X,
  GitPullRequest,
  LayoutGrid,
  LayoutTemplate,
  Moon,
  PanelLeftClose,
  PanelLeftOpen,
  Plus,
  Settings,
  Share2,
  Sun,
} from "lucide-react";
import { addRecent, getRecents, removeRecent } from "../lib/recents";
import { parseAgentWorktree, worktreeSlug } from "../lib/worktrees";
import { Logo } from "./Logo";
import { ResizeHandle } from "./ResizeHandle";
import type { RepoInfo } from "../lib/repoInfo";
import { togglePin, usePins, useWorkspaces } from "../lib/workspaceStore";
import {
  isForkChatId,
  listSessions,
  parseSessionKey,
  sessionKey,
  type SessionRef,
} from "../lib/workspaceSessions";
import { useAppToast } from "../lib/toast";
import type { KnowledgeGraph, PipelineState, PrimaryView } from "../types";

const EXPANDED_KEY = "super-agent-projects-expanded";

type Feature = PipelineState["features"][number];

const NAV: Array<{ id: PrimaryView; label: string; icon: typeof LayoutGrid; hint: string }> = [
  { id: "work", label: "Work", icon: LayoutGrid, hint: "Work · Author Workflows" },
  { id: "reviews", label: "Reviews", icon: GitPullRequest, hint: "Reviews · GitHub / GitLab PRs" },
  { id: "compare", label: "Compare", icon: GitCompare, hint: "Compare · Run one task on several agents" },
  { id: "automations", label: "Automations", icon: Timer, hint: "Automations · Scheduled agent runs" },
  { id: "templates", label: "Templates", icon: LayoutTemplate, hint: "Templates · Spec Kit templates for this workspace" },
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
  onNewChat,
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
  activeChatId,
  onOpenSession,
}: {
  projectRoot: string | null;
  repo: RepoInfo;
  onOpenProject: (path: string, featureSlug?: string) => void;
  onPickProject: () => void;
  pipeline: PipelineState | null;
  activeFeature: string | null;
  onSelectFeature: (slug: string) => void;
  onOpenMemory: () => void;
  onNewChat: () => void;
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
  activeChatId: string | null;
  onOpenSession: (session: SessionRef) => void;
}) {
  const [handoffs, setHandoffs] = useState<Array<{ id: string; title: string; summary: string; rel_path: string }>>([]);
  const [handoffsOpen, setHandoffsOpen] = useState(false);
  const sidebarScrollRef = useRef<HTMLDivElement | null>(null);
  const [expanded, setExpanded] = useState<Record<string, boolean>>(() => {
    try {
      return JSON.parse(localStorage.getItem(EXPANDED_KEY) ?? "{}");
    } catch {
      return {};
    }
  });
  const [otherFeatures, setOtherFeatures] = useState<Record<string, Feature[] | "error">>({});
  const [, bumpRecents] = useState(0);
  const workspaces = useWorkspaces();
  const pins = usePins();
  const [wtDraft, setWtDraft] = useState<string | null>(null);
  const [wtBusy, setWtBusy] = useState(false);
  const [wtError, setWtError] = useState<string | null>(null);
  const toast = useAppToast();

  const createIsolated = async () => {
    if (!projectRoot || wtDraft === null) return;
    const slug = worktreeSlug(wtDraft);
    if (!slug) {
      setWtError("Enter a short name, e.g. fix-login");
      return;
    }
    setWtBusy(true);
    setWtError(null);
    try {
      const path = await invoke<string>("create_pr_worktree", {
        projectRoot,
        slug,
        branchName: `agent/${slug}`,
        baseRef: null,
      });
      addRecent(path);
      setWtDraft(null);
      onOpenProject(path);
    } catch (e) {
      setWtError(String(e));
    } finally {
      setWtBusy(false);
    }
  };

  const removeIsolated = async (path: string) => {
    const ref = parseAgentWorktree(path);
    if (!ref) return;
    const running = Object.values(workspaces).some((ws) => ws.projectRoot === path && ws.running);
    if (running) {
      toast.error("Can't remove yet", "This workspace has a running agent. Stop it first.");
      return;
    }
    if (!window.confirm(`Remove isolated workspace "${ref.slug}"? Uncommitted changes in it will be lost. The branch agent/${ref.slug} is kept.`)) return;
    try {
      await invoke("remove_agent_worktree", { projectRoot: ref.parent, worktreePath: path });
      removeRecent(path);
      bumpRecents((n) => n + 1);
      if (path === projectRoot) onOpenProject(ref.parent);
    } catch (e) {
      toast.error("Couldn't remove workspace", String(e));
    }
  };

  const mergeIsolated = async (path: string) => {
    const ref = parseAgentWorktree(path);
    if (!ref) return;
    const running = Object.values(workspaces).some((ws) => ws.projectRoot === path && ws.running);
    if (running) {
      toast.error("Can't merge yet", "This workspace has a running agent. Stop it first.");
      return;
    }
    if (!window.confirm(`Commit the changes in "${ref.slug}" and merge branch agent/${ref.slug} into the current branch of ${ref.parent}?`)) return;
    try {
      const res = await invoke<string>("merge_agent_worktree", { projectRoot: ref.parent, worktreePath: path });
      toast.success("Merged", `${res}. You can now remove the workspace.`);
    } catch (e) {
      toast.error("Merge failed", String(e));
    }
  };

  const openPrIsolated = async (path: string) => {
    const ref = parseAgentWorktree(path);
    if (!ref) return;
    const running = Object.values(workspaces).some((ws) => ws.projectRoot === path && ws.running);
    if (running) {
      toast.error("Can't open a PR yet", "This workspace has a running agent. Stop it first.");
      return;
    }
    const title = `Agent changes: ${ref.slug}`;
    if (!window.confirm(`Commit the changes in "${ref.slug}", push branch agent/${ref.slug} to the remote and open a pull request titled "${title}"?`)) return;
    try {
      const url = await invoke<string>("open_agent_pull_request", { projectRoot: ref.parent, worktreePath: path, title, body: "" });
      toast.success("Pull request opened", url);
    } catch (e) {
      toast.error("Couldn't open pull request", String(e));
    }
  };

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

  const isExpanded = (path: string) => expanded[path] ?? path === projectRoot;
  const toggleProject = (path: string) =>
    setExpanded((prev) => {
      const next = { ...prev, [path]: !(prev[path] ?? path === projectRoot) };
      localStorage.setItem(EXPANDED_KEY, JSON.stringify(next));
      return next;
    });

  // Sessions of the *other* projects are scanned lazily when their row is expanded.
  const expandedOthers = Object.keys(expanded)
    .filter((path) => expanded[path] && path !== projectRoot)
    .sort()
    .join("\n");
  useEffect(() => {
    for (const path of expandedOthers ? expandedOthers.split("\n") : []) {
      invoke<PipelineState>("scan_pipeline", { projectRoot: path })
        .then((state) => setOtherFeatures((prev) => ({ ...prev, [path]: state.features })))
        .catch(() => setOtherFeatures((prev) => ({ ...prev, [path]: "error" })));
    }
  }, [expandedOthers]);

  const features: Feature[] = pipeline?.features ?? [];
  const ThemeIcon = themeMode === "dark" ? Sun : Moon;
  const themeLabel = themeMode === "dark" ? "Switch to light mode" : "Switch to dark mode";

  const sessions = listSessions(workspaces);
  const activeKey = projectRoot ? sessionKey(projectRoot, activeFeature, activeChatId) : null;

  const pinButton = (key: string, title: string) => (
    <button
      type="button"
      className={`sa-icon-btn sa-proj-act${key in pins ? " pinned" : ""}`}
      aria-label={`${key in pins ? "Unpin" : "Pin"} ${title}`}
      aria-pressed={key in pins}
      title={key in pins ? "Unpin session" : "Pin session"}
      onClick={() => togglePin(key, title)}
    >
      <Pin size={14} strokeWidth={1.75} />
    </button>
  );

  const sessionRow = (key: string, title: string, hint: string) => {
    const ref = parseSessionKey(key);
    const Icon = isForkChatId(ref.chatId) ? GitFork : MessageSquare;
    const running = workspaces[key]?.running;
    return (
      <div key={key} className="sa-session-row">
        <button
          type="button"
          className={`sa-wf-row${activeView === "work" && key === activeKey ? " active" : ""}`}
          title={hint}
          onClick={() => onOpenSession(ref)}
        >
          {running ? <span className="sa-dot accent pulse" aria-label="running" /> : <Icon size={13} strokeWidth={1.75} />}
          <span className="sa-wf-title">{title}</span>
        </button>
        {pinButton(key, title)}
      </div>
    );
  };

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
        <button type="button" className="sa-rail-btn" aria-label="New chat" title="New chat" disabled={!projectRoot} onClick={onNewChat}>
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

  const projects = Array.from(new Set([...(projectRoot ? [projectRoot] : []), ...getRecents()]));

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
          <Logo size={22} />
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
        <button type="button" className="sa-new-btn" disabled={!projectRoot} title={projectRoot ? undefined : "Open a project first"} onClick={onNewChat}>
          <Plus size={17} strokeWidth={2} />
          <span>New chat</span>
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

      <div className="sa-scroll-wrap">
      <div className="sa-sidebar-scroll" ref={sidebarScrollRef}>
        {Object.keys(pins).length > 0 && (
          <>
            <div className="sa-nav-label">
              <span>Pinned</span>
            </div>
            {Object.entries(pins).map(([key, title]) => {
              const root = parseSessionKey(key).projectRoot;
              return sessionRow(key, title, `${title}\n${root}`);
            })}
          </>
        )}

        <div className="sa-nav-label">
          <span>Projects</span>
          <button
            type="button"
            className="sa-icon-btn sa-nav-label-add"
            aria-label="Open project…"
            title="Open project…"
            onClick={onPickProject}
          >
            <FolderPlus size={16} strokeWidth={1.75} />
          </button>
        </div>

        {projects.length === 0 && (
          <button type="button" className="sa-wf-row" onClick={onPickProject}>
            <FolderPlus size={16} strokeWidth={1.75} />
            <span className="sa-wf-title">Open project…</span>
          </button>
        )}

        {projects.map((path) => {
          const isCurrent = path === projectRoot;
          const open = isExpanded(path);
          const wtRef = parseAgentWorktree(path);
          const name = wtRef ? `${baseName(wtRef.parent)} · ${wtRef.slug}` : isCurrent ? repo.forge?.repo || repo.label : baseName(path);
          const list: Feature[] | "error" | undefined = isCurrent ? features : otherFeatures[path];
          const count = Array.isArray(list) ? list.length : null;
          const anyRunning = Object.values(workspaces).some((ws) => ws.projectRoot === path && ws.running);
          return (
            <div key={path} className={`sa-proj${isCurrent ? " current" : ""}`}>
              <div className="sa-proj-head">
                <button
                  type="button"
                  className="sa-proj-btn"
                  aria-expanded={open}
                  title={`${name}\n${path}`}
                  onClick={() => toggleProject(path)}
                >
                  {open ? <ChevronDown size={14} strokeWidth={2} /> : <ChevronRight size={14} strokeWidth={2} />}
                  {wtRef ? <GitBranch size={16} strokeWidth={1.75} /> : <FolderGit2 size={16} strokeWidth={1.75} />}
                  <span className="sa-proj-name">{name}</span>
                  {wtRef && <span className="sa-wf-meta">isolated</span>}
                  {anyRunning && <span className="sa-dot accent pulse" aria-label="running" />}
                  {count !== null && <span className="sa-wf-meta sa-tabular">{count}</span>}
                </button>
                {isCurrent && !wtRef && (
                  <button
                    type="button"
                    className="sa-icon-btn sa-proj-act"
                    aria-label={`New isolated workspace in ${name}`}
                    title="New isolated workspace (git worktree)"
                    onClick={() => {
                      setWtError(null);
                      setWtDraft(wtDraft === null ? "" : null);
                    }}
                  >
                    <GitBranch size={15} strokeWidth={1.75} />
                  </button>
                )}
                {isCurrent ? (
                  <button
                    type="button"
                    className="sa-icon-btn sa-proj-act"
                    aria-label={`New chat in ${name}`}
                    title="New chat"
                    onClick={onNewChat}
                  >
                    <Plus size={16} strokeWidth={1.75} />
                  </button>
                ) : null}
                {wtRef ? (
                  <button
                    type="button"
                    className="sa-icon-btn sa-proj-act"
                    aria-label={`Open pull request for ${wtRef.slug}`}
                    title="Push and open a pull request"
                    onClick={() => void openPrIsolated(path)}
                  >
                    <GitPullRequest size={15} strokeWidth={1.75} />
                  </button>
                ) : null}
                {wtRef ? (
                  <button
                    type="button"
                    className="sa-icon-btn sa-proj-act"
                    aria-label={`Merge isolated workspace ${wtRef.slug}`}
                    title="Commit and merge into the current branch"
                    onClick={() => void mergeIsolated(path)}
                  >
                    <GitMerge size={15} strokeWidth={1.75} />
                  </button>
                ) : null}
                {wtRef ? (
                  <button
                    type="button"
                    className="sa-icon-btn sa-proj-act"
                    aria-label={`Remove isolated workspace ${wtRef.slug}`}
                    title="Remove isolated workspace"
                    onClick={() => void removeIsolated(path)}
                  >
                    <X size={15} strokeWidth={1.75} />
                  </button>
                ) : !isCurrent ? (
                  <button
                    type="button"
                    className="sa-icon-btn sa-proj-act"
                    aria-label={`Remove ${name} from list`}
                    title="Remove from list"
                    onClick={() => {
                      removeRecent(path);
                      bumpRecents((n) => n + 1);
                    }}
                  >
                    <X size={15} strokeWidth={1.75} />
                  </button>
                ) : null}
              </div>

              {isCurrent && !wtRef && wtDraft !== null && (
                <form
                  className="sa-wt-form"
                  onSubmit={(e) => {
                    e.preventDefault();
                    void createIsolated();
                  }}
                >
                  <input
                    autoFocus
                    className="sa-wt-input"
                    placeholder="workspace name, e.g. fix-login"
                    aria-label="Isolated workspace name"
                    value={wtDraft}
                    disabled={wtBusy}
                    onChange={(e) => setWtDraft(e.target.value)}
                    onKeyDown={(e) => e.key === "Escape" && setWtDraft(null)}
                  />
                  <button type="submit" className="sa-btn-ghost sa-btn-sm" disabled={wtBusy}>
                    {wtBusy ? "…" : "Create"}
                  </button>
                  <div className="sa-sidebar-empty">New branch agent/&lt;name&gt; in its own folder, so parallel agents never collide.</div>
                </form>
              )}
              {isCurrent && wtError && <div className="sa-sidebar-empty" role="alert">{wtError}</div>}

              {open && (
                <div className="sa-proj-sessions">
                  {list === undefined && <div className="sa-sidebar-empty">Loading…</div>}
                  {list === "error" && <div className="sa-sidebar-empty">Couldn't read this project.</div>}
                  {Array.isArray(list) && list.length === 0 && !sessions.some((s) => s.projectRoot === path) && (
                    <div className="sa-sidebar-empty">
                      No features in specs/ yet.{" "}
                      {isCurrent ? "Click + to specify one." : (
                        <button type="button" className="sa-link" onClick={() => onOpenProject(path)}>
                          Open project
                        </button>
                      )}
                    </div>
                  )}
                  {Array.isArray(list) &&
                    list.map((f) => {
                      const [total, done] = f.artifacts.task_progress;
                      const docs = [f.artifacts.spec, f.artifacts.plan, f.artifacts.tasks].filter(Boolean).length;
                      // The constitution step is project-level: surface its state on the active workflow only.
                      const owns = (ws: (typeof workspaces)[string]) =>
                        ws.projectRoot === path &&
                        (ws.featureSlug === f.slug || (isCurrent && ws.step === "constitution" && f.slug === activeFeature));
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
                      const isActive = isCurrent && activeView === "work" && f.slug === activeFeature && !activeChatId;
                      return (
                        <div key={f.slug} className="sa-session-row">
                        <button
                          type="button"
                          className={`sa-wf-row${isActive ? " active" : ""}`}
                          title={`${docs}/3 docs${total > 0 ? ` · ${done}/${total} tasks` : ""}`}
                          onClick={() => {
                            if (isCurrent) onSelectFeature(f.slug);
                            else onOpenProject(path, f.slug);
                            onSelectView("work");
                          }}
                        >
                          <span className={`sa-dot ${dotClass}`} aria-label={hasApproval ? "approval pending" : isRunning ? "running" : "idle"} />
                          <span className="sa-wf-title">{f.slug}</span>
                          <span className={`sa-wf-meta sa-tabular${hasApproval ? " warn" : ""}`}>{meta}</span>
                        </button>
                        {pinButton(sessionKey(path, f.slug), f.slug)}
                        </div>
                      );
                    })}
                  {sessions
                    .filter((s) => s.projectRoot === path && (s.chatId !== null || s.featureSlug === null))
                    .map((s) => sessionRow(s.key, s.title, s.featureSlug ? `Fork of ${s.featureSlug}` : s.title))}
                </div>
              )}
            </div>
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
      <ScrollJumpButtons containerRef={sidebarScrollRef} />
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
