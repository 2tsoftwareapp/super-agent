import { Fragment, useEffect, useMemo, useRef, useState } from "react";
import { rpc as invoke } from "../lib/daemon";
import { searchDocs, type SearchDoc } from "../lib/quickSearch";
import { listSessions, type SessionRef } from "../lib/workspaceSessions";
import { useWorkspaces } from "../lib/workspaceStore";
import type { PipelineState, PrimaryView, StepId } from "../types";

interface ArtifactRef {
  featureSlug: string | null;
  step: StepId;
}

type Target = { session: SessionRef } | { artifact: ArtifactRef };

interface PaletteRow {
  id: string;
  group?: string;
  label: string;
  detail?: string;
  shortcut?: string;
  run: () => void;
}

interface MemoryHit {
  path: string;
  title: string;
  snippet: string;
}

const GROUPS = { session: "Sessions", message: "Messages", artifact: "Artifacts" } as const;

/** Reads the workflow documents of every feature; missing files are skipped. */
async function loadArtifacts(projectRoot: string, pipeline: PipelineState | null): Promise<SearchDoc<Target>[]> {
  const files: Array<{ featureSlug: string | null; relPath: string; step: StepId }> = [];
  if (pipeline?.has_constitution) {
    files.push({ featureSlug: null, relPath: ".specify/memory/constitution.md", step: "constitution" });
  }
  for (const { slug, artifacts } of pipeline?.features ?? []) {
    if (artifacts.spec) files.push({ featureSlug: slug, relPath: "spec.md", step: "specify" });
    if (artifacts.plan) files.push({ featureSlug: slug, relPath: "plan.md", step: "plan" });
    if (artifacts.tasks) files.push({ featureSlug: slug, relPath: "tasks.md", step: "tasks" });
    for (const { name } of artifacts.checklists) {
      files.push({ featureSlug: slug, relPath: `checklists/${name}`, step: "checklist" });
    }
  }
  const loaded = await Promise.allSettled(
    files.map(async ({ featureSlug, relPath, step }): Promise<SearchDoc<Target>> => ({
      id: `artifact:${featureSlug}:${relPath}`,
      kind: "artifact",
      title: featureSlug ? `${featureSlug} / ${relPath}` : "constitution.md",
      body: await invoke<string>("read_artifact", { projectRoot, featureSlug, relPath }),
      target: { artifact: { featureSlug, step } },
    })),
  );
  return loaded.flatMap((r) => (r.status === "fulfilled" ? [r.value] : []));
}

export function CommandPalette({
  isOpen,
  onClose,
  onSelectView,
  onToggleTheme,
  onOpenProject,
  onInitTeamConfig,
  pendingReviews,
  projectRoot,
  pipeline,
  onOpenSession,
  onOpenArtifact,
  onOpenMemory,
}: {
  isOpen: boolean;
  onClose: () => void;
  onSelectView: (view: PrimaryView) => void;
  onToggleTheme: () => void;
  onOpenProject: () => void;
  onInitTeamConfig: () => void;
  pendingReviews: number;
  projectRoot: string | null;
  pipeline: PipelineState | null;
  onOpenSession: (session: SessionRef) => void;
  onOpenArtifact: (featureSlug: string | null, step: StepId) => void;
  onOpenMemory: (path: string) => void;
}) {
  const [query, setQuery] = useState("");
  const [activeIdx, setActiveIdx] = useState(0);
  const inputRef = useRef<HTMLInputElement | null>(null);

  const listRef = useRef<HTMLDivElement | null>(null);
  const workspaces = useWorkspaces();
  const [artifacts, setArtifacts] = useState<SearchDoc<Target>[]>([]);
  const [memory, setMemory] = useState<{ query: string; hits: MemoryHit[] }>({ query: "", hits: [] });

  const actions = useMemo<PaletteRow[]>(
    () => [
      { id: "work", label: "Go to Work (Author Workflows)", shortcut: "G W", run: () => onSelectView("work") },
      {
        id: "reviews",
        label: `Go to Team Reviews${pendingReviews > 0 ? ` (${pendingReviews} open)` : ""}`,
        shortcut: "G R",
        run: () => onSelectView("reviews"),
      },
      { id: "templates", label: "Manage Spec Kit Templates", run: () => onSelectView("templates") },
      { id: "knowledge", label: "Search Knowledge Graph & Vector", shortcut: "G K", run: () => onSelectView("knowledge") },
      { id: "settings", label: "Open Settings (ACP, Forge, MCP, Graph)", shortcut: "G S", run: () => onSelectView("settings") },
      { id: "open-project", label: "Open Project Directory…", shortcut: "⌘O", run: onOpenProject },
      { id: "init-team", label: "Init Team Config (.super-agent/)", run: onInitTeamConfig },
      { id: "theme", label: "Toggle Light / Dark Theme", shortcut: "T", run: onToggleTheme },
    ],
    [onSelectView, onToggleTheme, onOpenProject, onInitTeamConfig, pendingReviews],
  );

  const sessionDocs = useMemo(() => {
    if (!isOpen) return [];
    return listSessions(workspaces).flatMap((session): SearchDoc<Target>[] => {
      const where = `${session.projectRoot.split(/[\\/]/).pop()}${session.featureSlug ? ` · ${session.featureSlug}` : ""}`;
      const target = { session };
      return [
        { id: `session:${session.key}`, kind: "session", title: session.title, body: where, target },
        ...workspaces[session.key].messages.flatMap((m, i): SearchDoc<Target>[] =>
          m.role === "system" ? [] : [{ id: `message:${session.key}:${i}`, kind: "message", title: session.title, body: m.text, target }],
        ),
      ];
    });
  }, [isOpen, workspaces]);

  useEffect(() => {
    setArtifacts([]);
    if (!isOpen || !projectRoot) return;
    let cancelled = false;
    void loadArtifacts(projectRoot, pipeline).then((docs) => {
      if (!cancelled) setArtifacts(docs);
    });
    return () => {
      cancelled = true;
    };
  }, [isOpen, projectRoot, pipeline]);

  const q = query.trim();

  useEffect(() => {
    if (!isOpen || !projectRoot || !q) return;
    let cancelled = false;
    invoke<MemoryHit[]>("search_memory_pages", { projectRoot, query: q, limit: 5 })
      .then((hits) => {
        if (!cancelled) setMemory({ query: q, hits });
      })
      .catch(() => {
        if (!cancelled) setMemory({ query: q, hits: [] });
      });
    return () => {
      cancelled = true;
    };
  }, [isOpen, projectRoot, q]);

  const rows = useMemo<PaletteRow[]>(() => {
    if (!q) return actions;
    const found = searchDocs([...sessionDocs, ...artifacts], q).map((hit): PaletteRow => ({
      id: hit.id,
      group: GROUPS[hit.kind],
      label: hit.title,
      detail: hit.snippet,
      run: () => {
        if ("session" in hit.target) onOpenSession(hit.target.session);
        else onOpenArtifact(hit.target.artifact.featureSlug, hit.target.artifact.step);
      },
    }));
    const notes = memory.query === q ? memory.hits : [];
    return [
      ...actions.filter((a) => a.label.toLowerCase().includes(q.toLowerCase())),
      ...found,
      ...notes.map((hit): PaletteRow => ({
        id: `memory:${hit.path}`,
        group: "Memory",
        label: hit.title,
        detail: hit.snippet,
        run: () => onOpenMemory(hit.path),
      })),
    ];
  }, [q, actions, sessionDocs, artifacts, memory, onOpenSession, onOpenArtifact, onOpenMemory]);

  useEffect(() => {
    setActiveIdx(0);
  }, [query, isOpen]);

  useEffect(() => {
    if (!isOpen) return;
    setQuery("");
    inputRef.current?.focus();
  }, [isOpen]);

  useEffect(() => {
    listRef.current?.querySelector(".sa-cmd-row.active")?.scrollIntoView({ block: "nearest" });
  }, [activeIdx]);

  useEffect(() => {
    if (!isOpen) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        e.preventDefault();
        onClose();
      } else if (e.key === "ArrowDown") {
        e.preventDefault();
        setActiveIdx((prev) => (rows.length === 0 ? 0 : (prev + 1) % rows.length));
      } else if (e.key === "ArrowUp") {
        e.preventDefault();
        setActiveIdx((prev) => (rows.length === 0 ? 0 : (prev - 1 + rows.length) % rows.length));
      } else if (e.key === "Enter" && rows[activeIdx]) {
        e.preventDefault();
        rows[activeIdx].run();
        onClose();
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [isOpen, onClose, rows, activeIdx]);

  if (!isOpen) return null;

  return (
    <div
      className="sa-modal-mask"
      role="dialog"
      aria-modal="true"
      aria-label="Command palette and search"
      onClick={(e) => {
        if (e.target === e.currentTarget) onClose();
      }}
    >
      <div className="sa-cmd-dialog">
        <input
          ref={inputRef}
          className="sa-cmd-input"
          value={query}
          onChange={(e) => setQuery(e.target.value)}
          placeholder="Search sessions, artifacts, memory, or jump to a view..."
        />
        <div className="sa-cmd-list" ref={listRef}>
          {rows.map((row, idx) => (
            <Fragment key={row.id}>
              {row.group && row.group !== rows[idx - 1]?.group && <div className="sa-nav-label">{row.group}</div>}
              <button
                type="button"
                className={`sa-cmd-row${idx === activeIdx ? " active" : ""}`}
                onMouseEnter={() => setActiveIdx(idx)}
                onClick={() => {
                  row.run();
                  onClose();
                }}
              >
                <span className="sa-cmd-text">
                  <span>{row.label}</span>
                  {row.detail && <span className="sa-subnav-sub">{row.detail}</span>}
                </span>
                {row.shortcut && <span className="sa-kbd">{row.shortcut}</span>}
              </button>
            </Fragment>
          ))}
          {rows.length === 0 && (
            <div className="sa-subnav-sub" style={{ padding: "10px 12px" }}>
              No matches.
            </div>
          )}
        </div>
      </div>
    </div>
  );
}
