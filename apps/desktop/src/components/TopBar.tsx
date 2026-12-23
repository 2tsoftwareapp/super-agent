import { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import type { ForgeInfo } from "../types";

export function TopBar({
  projectRoot,
  themeMode,
  onToggleTheme,
  onOpenProject,
  onOpenCommandPalette,
}: {
  projectRoot: string | null;
  themeMode: "dark" | "light";
  onToggleTheme: () => void;
  onOpenProject: () => void;
  onOpenCommandPalette: () => void;
}) {
  const [branch, setBranch] = useState<string | null>(null);
  const [forge, setForge] = useState<ForgeInfo | null>(null);

  useEffect(() => {
    if (!projectRoot) {
      setBranch(null);
      setForge(null);
      return;
    }
    invoke<string | null>("get_git_branch", { projectRoot })
      .then(setBranch)
      .catch(() => setBranch(null));
    invoke<ForgeInfo>("detect_forge", { projectRoot })
      .then(setForge)
      .catch(() => setForge(null));
  }, [projectRoot]);

  const repoLabel = forge?.owner && forge?.repo
    ? `${forge.owner}/${forge.repo}`
    : projectRoot
      ? projectRoot.split(/[\\/]/).filter(Boolean).pop() ?? projectRoot
      : "No project open";

  return (
    <header className="sa-topbar">
      <div className="sa-topbar-group">
        <div className="sa-brand">
          <span className="sa-brand-mark">SA</span>
          <span>Super Agent</span>
        </div>
        <span className="sa-sep-v" />
        <button type="button" className="sa-repo-crumb" onClick={onOpenProject} title={projectRoot ?? "Open project"}>
          <strong>{repoLabel}</strong>
          {branch && <span className="sa-mono sa-crumb-branch">{branch}</span>}
        </button>
        {forge && forge.kind !== "unknown" && (
          <span className="sa-status-inline">
            <span className={`sa-dot ${forge.cli_available ? "ok" : "warn"}`} />
            <span>{forge.kind === "github" ? "GitHub" : "GitLab"}{forge.authenticated_user ? ` · @${forge.authenticated_user}` : ""}</span>
          </span>
        )}
      </div>

      <div className="sa-topbar-group">
        <span className="sa-status-inline">
          <span className="sa-dot accent" />
          <span>ACP · Graph + Vector</span>
        </span>
        <button
          type="button"
          className="sa-btn-ghost"
          onClick={onToggleTheme}
          aria-label="Toggle light or dark theme"
        >
          {themeMode === "dark" ? "Light mode" : "Dark mode"}
        </button>
        <button
          type="button"
          className="sa-btn-secondary sa-cmd-trigger"
          onClick={onOpenCommandPalette}
          aria-label="Open command palette"
        >
          <span>Command</span>
          <span className="sa-kbd">⌘K</span>
        </button>
      </div>
    </header>
  );
}
