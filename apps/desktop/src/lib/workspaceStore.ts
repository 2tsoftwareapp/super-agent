import { useSyncExternalStore } from "react";
import {
  appendMessage,
  forkSession,
  forkWorkspaceState,
  hydrateWorkspacesFromRuns,
  isForkChatId,
  parseSessionKey,
  mergeUsage,
  sessionKey,
  upsertWorkspace,
  workspaceKey,
  type ApprovalReq,
  type Msg,
  type SessionFork,
  type WorkspaceContext,
  type WorkspaceMap,
  type WorkspaceState,
} from "./workspaceSessions";
import type { RunSnapshot } from "./daemon";

const FORKS_KEY = "super-agent.sessionForks";
const PINS_KEY = "super-agent.pinnedSessions";

function readStored<T>(key: string, fallback: T): T {
  try {
    return (JSON.parse(localStorage.getItem(key) ?? "null") as T | null) ?? fallback;
  } catch {
    return fallback;
  }
}

/** False when storage is full or unavailable, so the caller can say so. */
function writeStored(key: string, value: unknown): boolean {
  try {
    localStorage.setItem(key, JSON.stringify(value));
    return true;
  } catch {
    return false;
  }
}

// The daemon journals runs, not forks or pins, so those are kept in the webview.
let forks = readStored<Record<string, SessionFork>>(FORKS_KEY, {});
/** Session key -> title at the time of pinning. */
let pins = readStored<Record<string, string>>(PINS_KEY, {});
let workspaces: WorkspaceMap = Object.fromEntries(
  Object.values(forks).map((fork) => [fork.key, forkWorkspaceState(fork)]),
);
const runContexts = new Map<string, string>();
const listeners = new Set<() => void>();

function emit() {
  for (const listener of listeners) listener();
}

function subscribe(listener: () => void) {
  listeners.add(listener);
  return () => listeners.delete(listener);
}

function getSnapshot() {
  return workspaces;
}

export function useWorkspaces(): WorkspaceMap {
  return useSyncExternalStore(subscribe, getSnapshot, getSnapshot);
}

const getPins = () => pins;

export function usePins(): Record<string, string> {
  return useSyncExternalStore(subscribe, getPins, getPins);
}

export function togglePin(key: string, title: string) {
  const { [key]: pinned, ...rest } = pins;
  pins = pinned === undefined ? { ...pins, [key]: title } : rest;
  writeStored(PINS_KEY, pins);
  emit();
}

/** Creates a linked branch of a session. `persisted` is false if it will not survive a restart. */
export function createFork(sourceKey: string, index: number): { fork: SessionFork; persisted: boolean } | null {
  const source = workspaces[sourceKey];
  if (!source) return null;
  const fork = forkSession(sourceKey, source, index, crypto.randomUUID());
  forks = { ...forks, [fork.key]: fork };
  workspaces = { ...workspaces, [fork.key]: forkWorkspaceState(fork) };
  const persisted = writeStored(FORKS_KEY, forks);
  emit();
  return { fork, persisted };
}

export function updateWorkspace(
  key: string,
  context: WorkspaceContext,
  updater: (workspace: WorkspaceState) => WorkspaceState,
) {
  workspaces = upsertWorkspace(workspaces, key, context, updater);
  emit();
}

export function registerRun(runId: string, key: string) {
  runContexts.set(runId, key);
}

export function updateRunWorkspace(
  runId: string | null | undefined,
  updater: (workspace: WorkspaceState) => WorkspaceState,
): boolean {
  const key = runId ? runContexts.get(runId) : undefined;
  if (!runId || !key) return false;
  const current = workspaces[key];
  if (!current) return false;
  updateWorkspace(key, current, updater);
  return true;
}

export function workspaceKeyForRun(runId: string | null | undefined): string | null {
  return runId ? runContexts.get(runId) ?? null : null;
}

export function workspaceContextForRun(runId: string | null | undefined): WorkspaceContext | null {
  const key = workspaceKeyForRun(runId);
  const workspace = key ? workspaces[key] : undefined;
  if (!workspace) return null;
  return {
    projectRoot: workspace.projectRoot,
    featureSlug: workspace.featureSlug,
    step: workspace.step,
  };
}

export function rekeyRunWorkspace(runId: string | null | undefined, featureSlug: string | null): boolean {
  const oldKey = runId ? runContexts.get(runId) : undefined;
  if (!runId || !oldKey) return false;
  const current = workspaces[oldKey];
  if (!current) return false;
  // A fork is its own session and stays under its own key.
  if (isForkChatId(parseSessionKey(oldKey).chatId)) return true;
  const context: WorkspaceContext = {
    projectRoot: current.projectRoot,
    featureSlug,
    step: current.step,
  };
  const newKey = sessionKey(context.projectRoot, context.featureSlug);
  if (newKey === oldKey) return true;
  const next = { ...current, ...context, key: newKey };
  workspaces = { ...workspaces };
  delete workspaces[oldKey];
  const existing = workspaces[newKey];
  workspaces[newKey] = existing
    ? {
        ...next,
        draft: existing.draft || next.draft,
        messages: [...existing.messages, ...next.messages],
        approvals: [...existing.approvals, ...next.approvals],
        usage: mergeUsage(existing.usage, next.usage),
      }
    : next;
  runContexts.set(runId, newKey);
  emit();
  return true;
}

export function addRunMessage(runId: string, message: Msg) {
  updateRunWorkspace(runId, (workspace) => appendMessage(workspace, message));
}

export function removeApprovalEverywhere(approvalId: string) {
  const key = Object.keys(workspaces).find((candidate) =>
    workspaces[candidate].approvals.some((approval) => approval.approval_id === approvalId)
  );
  if (!key) return;
  updateWorkspace(key, workspaces[key], (workspace) => ({
    ...workspace,
    approvals: workspace.approvals.filter((approval) => approval.approval_id !== approvalId),
  }));
}

/**
 * Hydrate workspace chat state, active runs, and pending approvals from daemon snapshots
 * (preserving any unsent draft text already typed by the user).
 */
export function hydrateFromRuns(runs: RunSnapshot[]): number {
  const hydrated = hydrateWorkspacesFromRuns(runs, Object.values(forks));
  const next: WorkspaceMap = { ...workspaces };
  for (const [k, ws] of Object.entries(hydrated.workspaces)) {
    const existing = next[k];
    next[k] = {
      ...ws,
      messages: forks[k] ? [...forks[k].base, ...ws.messages] : ws.messages,
      draft: existing?.draft ?? ws.draft,
    };
  }
  workspaces = next;
  for (const [runId, k] of Object.entries(hydrated.runWorkspaces)) {
    runContexts.set(runId, k);
  }
  emit();
  return hydrated.latestSeq;
}

export type { ApprovalReq, Msg, WorkspaceContext, WorkspaceState };


// Development-only handle used by native WebKit inspector regression tests.
// Production builds eliminate this branch, so it is not a runtime API surface.
if (import.meta.env.DEV) {
  (window as unknown as { __SUPER_AGENT_WORKSPACE_DEV__?: unknown }).__SUPER_AGENT_WORKSPACE_DEV__ = {
    workspaceKey,
    registerRun,
    rekeyRunWorkspace,
    workspaceContextForRun,
    updateWorkspace,
    updateRunWorkspace,
  };
}
