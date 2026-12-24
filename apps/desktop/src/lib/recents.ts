const KEY = "super-agent.recentProjects";
const LAST_KEY = "super-agent.lastProject";

export function getRecents(): string[] {
  try {
    return JSON.parse(localStorage.getItem(KEY) ?? "[]");
  } catch {
    return [];
  }
}

export function addRecent(path: string) {
  const list = [path, ...getRecents().filter((p) => p !== path)].slice(0, 12);
  localStorage.setItem(KEY, JSON.stringify(list));
  localStorage.setItem(LAST_KEY, path);
}

export function getLastProject(): string | null {
  return localStorage.getItem(LAST_KEY);
}

export function removeRecent(path: string) {
  localStorage.setItem(KEY, JSON.stringify(getRecents().filter((p) => p !== path)));
}
