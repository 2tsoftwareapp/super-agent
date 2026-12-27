import { useEffect, useMemo, useRef, useState } from "react";
import type { PrimaryView } from "../types";

export interface PaletteAction {
  id: string;
  label: string;
  shortcut?: string;
  run: () => void;
}

export function CommandPalette({
  isOpen,
  onClose,
  onSelectView,
  onToggleTheme,
  onOpenProject,
  onInitTeamConfig,
  pendingReviews,
}: {
  isOpen: boolean;
  onClose: () => void;
  onSelectView: (view: PrimaryView) => void;
  onToggleTheme: () => void;
  onOpenProject: () => void;
  onInitTeamConfig: () => void;
  pendingReviews: number;
}) {
  const [query, setQuery] = useState("");
  const [activeIdx, setActiveIdx] = useState(0);
  const inputRef = useRef<HTMLInputElement | null>(null);

  const actions = useMemo<PaletteAction[]>(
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

  const filtered = useMemo(() => {
    const q = query.trim().toLowerCase();
    if (!q) return actions;
    return actions.filter((a) => a.label.toLowerCase().includes(q));
  }, [actions, query]);

  useEffect(() => {
    setActiveIdx(0);
  }, [query, isOpen]);

  useEffect(() => {
    if (!isOpen) return;
    setQuery("");
    inputRef.current?.focus();
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        e.preventDefault();
        onClose();
      } else if (e.key === "ArrowDown") {
        e.preventDefault();
        setActiveIdx((prev) => (filtered.length === 0 ? 0 : (prev + 1) % filtered.length));
      } else if (e.key === "ArrowUp") {
        e.preventDefault();
        setActiveIdx((prev) => (filtered.length === 0 ? 0 : (prev - 1 + filtered.length) % filtered.length));
      } else if (e.key === "Enter" && filtered[activeIdx]) {
        e.preventDefault();
        filtered[activeIdx].run();
        onClose();
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [isOpen, onClose, filtered, activeIdx]);

  if (!isOpen) return null;

  return (
    <div
      className="sa-modal-mask"
      role="dialog"
      aria-modal="true"
      aria-label="Command palette"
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
          placeholder="Jump to view, workflow, knowledge graph, or settings..."
        />
        <div className="sa-cmd-list">
          {filtered.map((a, idx) => (
            <button
              key={a.id}
              type="button"
              className={`sa-cmd-row${idx === activeIdx ? " active" : ""}`}
              onMouseEnter={() => setActiveIdx(idx)}
              onClick={() => {
                a.run();
                onClose();
              }}
            >
              <span>{a.label}</span>
              {a.shortcut && <span className="sa-kbd">{a.shortcut}</span>}
            </button>
          ))}
          {filtered.length === 0 && (
            <div className="sa-subnav-sub" style={{ padding: "10px 12px" }}>
              No matching commands.
            </div>
          )}
        </div>
      </div>
    </div>
  );
}
