/** Isolated agent worktrees live under `<repo>/.super-agent/worktrees/<slug>` and open as their own project. */
const MARKER = "/.super-agent/worktrees/";

export interface AgentWorktreeRef {
  parent: string;
  slug: string;
}

export function parseAgentWorktree(path: string): AgentWorktreeRef | null {
  const norm = path.replace(/\\/g, "/");
  const i = norm.indexOf(MARKER);
  if (i < 0) return null;
  const slug = norm.slice(i + MARKER.length).split("/")[0];
  if (!slug) return null;
  return { parent: path.slice(0, i), slug };
}

/** Same rule as the daemon: keep [A-Za-z0-9_-], replace the rest with '-'. */
export function worktreeSlug(name: string): string {
  return name.trim().toLowerCase().replace(/[^A-Za-z0-9_-]/g, "-").replace(/-+/g, "-").replace(/^-|-$/g, "").slice(0, 48);
}
