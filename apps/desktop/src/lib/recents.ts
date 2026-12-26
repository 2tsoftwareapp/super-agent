const KEY = "super-agent.recentProjects";
const LAST_KEY = "super-agent.lastProject";

/**
 * Stored shape: `{ schemaVersion: 1, items: string[] }`. Version 0 was a bare `string[]`
 * and is still read (and rewritten as v1 on the next change). Unparseable data is kept under
 * `<key>.corrupt.<ts>` for inspection instead of being silently dropped.
 */
const SCHEMA_VERSION = 1;

function readList(): string[] {
  const raw = localStorage.getItem(KEY);
  if (raw === null) return [];
  try {
    const parsed: unknown = JSON.parse(raw);
    const items = Array.isArray(parsed)
      ? parsed
      : parsed && typeof parsed === "object" && Array.isArray((parsed as { items?: unknown }).items)
        ? (parsed as { items: unknown[] }).items
        : null;
    if (items === null) throw new Error("unexpected shape");
    return items.filter((p): p is string => typeof p === "string");
  } catch {
    try {
      localStorage.setItem(`${KEY}.corrupt.${Date.now()}`, raw);
      localStorage.removeItem(KEY);
    } catch {
      /* storage full or unavailable: nothing more we can do */
    }
    return [];
  }
}

function writeList(list: string[]) {
  localStorage.setItem(KEY, JSON.stringify({ schemaVersion: SCHEMA_VERSION, items: list }));
}

export function getRecents(): string[] {
  return readList();
}

export function addRecent(path: string) {
  const list = [path, ...readList().filter((p) => p !== path)].slice(0, 12);
  writeList(list);
  localStorage.setItem(LAST_KEY, path);
}

export function getLastProject(): string | null {
  return localStorage.getItem(LAST_KEY);
}

export function removeRecent(path: string) {
  writeList(readList().filter((p) => p !== path));
}
