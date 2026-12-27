/**
 * Transport client for `super-agentd` (HTTP RPC + auto-reconnecting WebSocket event stream).
 *
 * In Tauri desktop mode, asks the thin shell for `{ baseUrl, token }` via `get_daemon_connection`.
 * In standalone browser mode, reads `VITE_DAEMON_URL` / `VITE_DAEMON_TOKEN` (or `window.__SUPER_AGENT_DAEMON__`).
 */

import { invoke } from "@tauri-apps/api/core";

export interface DaemonConnection {
  baseUrl: string;
  token: string;
  appVersion: string;
  daemonVersion: string;
  versionMismatch: boolean;
  pid: number;
  home: string;
}

export interface DaemonHealth {
  ok: boolean;
  version: string;
  pid: number;
  uptime_secs: number;
  active_runs: number;
  latest_seq: number;
}

export interface DaemonApprovalOption {
  option_id: string;
  name: string;
  kind: string;
}

export interface DaemonApprovalRequest {
  approval_id: string;
  run_id: string;
  tool: string;
  detail: string;
  preview: string | null;
  options?: DaemonApprovalOption[];
  chooser?: boolean;
}

export type DaemonStepStreamPayload =
  | { kind: "run_context"; feature_slug: string | null }
  | { kind: "delta"; text: string }
  | { kind: "tool_use"; name: string }
  | { kind: "tool_result"; name: string; ok: boolean; detail: string }
  | { kind: "artifact_written"; path: string }
  | { kind: "usage"; model: string; input_tokens: number; output_tokens: number }
  | { kind: "provider_notice"; message: string }
  | { kind: "gate_blocked"; reason: string }
  | { kind: "done"; feature_slug: string | null }
  | { kind: "error"; message: string };

export type DaemonEvent =
  | {
      seq: number;
      run_id: string;
      ts_ms: number;
      type: "step_stream";
      payload: DaemonStepStreamPayload;
    }
  | {
      seq: number;
      run_id: string;
      ts_ms: number;
      type: "approval_request";
      request: DaemonApprovalRequest;
    }
  | {
      seq: number;
      run_id: string;
      ts_ms: number;
      type: "approval_resolved";
      approval_id: string;
    };

export interface RunSnapshot {
  run_id: string;
  project_root: string;
  feature_slug: string | null;
  chat_id?: string | null;
  step: string;
  user_input: string;
  author?: { name: string; detail: string };
  status: "running" | "waiting_approval" | "done" | "error" | "cancelled";
  started_at_ms: number;
  finished_at_ms?: number | null;
  events: DaemonEvent[];
  pending_approvals: DaemonApprovalRequest[];
  latest_seq: number;
}

let cachedConn: Promise<DaemonConnection> | null = null;

function isTauriRuntime(): boolean {
  return typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;
}

export async function getDaemonConnection(forceRefresh = false): Promise<DaemonConnection> {
  if (!forceRefresh && cachedConn) {
    return cachedConn;
  }
  const loader = (async (): Promise<DaemonConnection> => {
    const win = typeof window !== "undefined"
      ? (window as unknown as { __SUPER_AGENT_DAEMON__?: DaemonConnection })
      : undefined;
    if (win?.__SUPER_AGENT_DAEMON__) {
      return win.__SUPER_AGENT_DAEMON__;
    }
    if (isTauriRuntime()) {
      return invoke<DaemonConnection>("get_daemon_connection");
    }
    const env = (import.meta as unknown as { env?: Record<string, string | undefined> }).env ?? {};
    const baseUrl = env.VITE_DAEMON_URL ?? "http://127.0.0.1:7474";
    const token = env.VITE_DAEMON_TOKEN ?? "";
    return {
      baseUrl,
      token,
      appVersion: "dev",
      daemonVersion: "dev",
      versionMismatch: false,
      pid: 0,
      home: "",
    };
  })();

  cachedConn = loader;
  try {
    return await loader;
  } catch (err) {
    if (cachedConn === loader) {
      cachedConn = null;
    }
    throw err;
  }
}

interface RpcEnvelope<T> {
  ok: boolean;
  data?: T;
  error?: string;
}

async function fetchJson<T>(
  path: string,
  init: RequestInit,
  allowRetry = true,
): Promise<T> {
  const conn = await getDaemonConnection();
  let resp: Response;
  try {
    resp = await fetch(`${conn.baseUrl}${path}`, {
      ...init,
      headers: {
        "Content-Type": "application/json",
        ...(conn.token ? { Authorization: `Bearer ${conn.token}` } : {}),
        ...(init.headers ?? {}),
      },
    });
  } catch (err) {
    if (allowRetry) {
      cachedConn = null;
      await getDaemonConnection(true);
      return fetchJson<T>(path, init, false);
    }
    throw err;
  }

  if (resp.status === 401 && allowRetry) {
    cachedConn = null;
    await getDaemonConnection(true);
    return fetchJson<T>(path, init, false);
  }

  const body = (await resp.json().catch(() => null)) as RpcEnvelope<T> | null;
  if (!resp.ok || !body?.ok) {
    throw new Error(body?.error ?? `daemon HTTP ${resp.status}`);
  }
  return body.data as T;
}

/** Invoke a daemon RPC method (drop-in replacement for Tauri `invoke`). */
export function rpc<T>(method: string, params?: Record<string, unknown>): Promise<T> {
  return fetchJson<T>(`/api/rpc/${encodeURIComponent(method)}`, {
    method: "POST",
    body: JSON.stringify(params ?? {}),
  });
}

export function listRuns(projectRoot?: string): Promise<RunSnapshot[]> {
  const query = projectRoot ? `?project_root=${encodeURIComponent(projectRoot)}` : "";
  return fetchJson<RunSnapshot[]>(`/api/runs${query}`, { method: "GET" });
}

export function getRun(runId: string): Promise<RunSnapshot | null> {
  return fetchJson<RunSnapshot | null>(`/api/runs/${encodeURIComponent(runId)}`, {
    method: "GET",
  });
}

export async function getDaemonHealth(): Promise<DaemonHealth> {
  const conn = await getDaemonConnection();
  const resp = await fetch(`${conn.baseUrl}/api/health`);
  if (!resp.ok) {
    throw new Error(`daemon health HTTP ${resp.status}`);
  }
  return resp.json() as Promise<DaemonHealth>;
}

export interface SubscribeOptions {
  afterSeq?: number;
  onReconnect?: () => void;
}

/**
 * Subscribe to the daemon's sequenced WebSocket event stream.
 * Automatically reconnects with `after_seq` so no events are missed or duplicated.
 */
export function subscribeDaemonEvents(
  onEvent: (event: DaemonEvent) => void,
  options: SubscribeOptions = {},
): () => void {
  let closed = false;
  let ws: WebSocket | null = null;
  let reconnectTimer: ReturnType<typeof setTimeout> | null = null;
  let lastSeq = options.afterSeq ?? 0;
  let backoffMs = 300;
  let hasConnectedOnce = false;

  const connect = async (refreshConn = false) => {
    if (closed) return;
    try {
      const conn = await getDaemonConnection(refreshConn);
      if (closed) return;
      const wsBase = conn.baseUrl.replace(/^http/, "ws");
      const url = `${wsBase}/api/events?token=${encodeURIComponent(conn.token)}&after_seq=${lastSeq}`;
      const socket = new WebSocket(url);
      ws = socket;

      socket.onopen = () => {
        backoffMs = 300;
        if (hasConnectedOnce) {
          options.onReconnect?.();
        }
        hasConnectedOnce = true;
      };

      socket.onmessage = (msg) => {
        try {
          const ev = JSON.parse(String(msg.data)) as DaemonEvent;
          if (typeof ev.seq === "number" && ev.seq <= lastSeq) {
            return;
          }
          if (typeof ev.seq === "number") {
            lastSeq = ev.seq;
          }
          onEvent(ev);
        } catch {
          // Ignore malformed frame
        }
      };

      socket.onclose = () => {
        if (ws === socket) ws = null;
        if (closed) return;
        const delay = backoffMs;
        backoffMs = Math.min(backoffMs * 2, 3000);
        reconnectTimer = setTimeout(() => {
          void connect(true);
        }, delay);
      };

      socket.onerror = () => {
        try {
          socket.close();
        } catch {
          // ignore
        }
      };
    } catch {
      if (closed) return;
      const delay = backoffMs;
      backoffMs = Math.min(backoffMs * 2, 3000);
      reconnectTimer = setTimeout(() => {
        void connect(true);
      }, delay);
    }
  };

  void connect(false);

  return () => {
    closed = true;
    if (reconnectTimer) clearTimeout(reconnectTimer);
    if (ws) {
      try {
        ws.close();
      } catch {
        // ignore
      }
      ws = null;
    }
  };
}
