export interface Connection { url: string; token: string }
export interface ApprovalRequest {
  approval_id: string; run_id: string; tool: string; detail: string; preview?: string | null;
  options?: { option_id: string; name: string; kind: string }[]; chooser?: boolean;
}
export type RunMode = "ask" | "auto-edit" | "full-auto";
export type StreamEvent =
  | { type: "text"; text: string }
  | { type: "tool"; name: string }
  | { type: "error"; message: string }
  | { type: "approval"; approval: ApprovalRequest }
  | { type: "end"; status: "done" | "error" | "cancelled" };
export interface Policy {
  max_approval_mode: RunMode | null; allowed_agents: string[]; deny_commands: string[];
  protected_paths: string[]; allow_remote_approval: boolean;
  sandbox?: { enabled: boolean; network: "off" | "on" };
}
export interface AuditEntry {
  seq: number; ts_ms: number; kind: string; actor: string; project_root: string; run_id: string;
  detail: unknown; prev_hash: string; hash: string;
}
export interface AuditFilter { since_ms?: number; until_ms?: number; project_root?: string; kind?: string }

export class SuperAgentError extends Error { status: number }

export class SuperAgent {
  constructor(connection: Connection);
  rpc<T = unknown>(method: string, params?: object): Promise<T>;
  health(): Promise<{ ok: boolean; version: string; active_runs: number }>;
  run(opts: { prompt: string; projectRoot: string; agent?: string; model?: string; mode?: RunMode; provider?: string; chatId?: string }): Promise<{ runId: string }>;
  getRun(runId: string): Promise<unknown>;
  stream(runId: string, opts?: { pollMs?: number }): AsyncGenerator<StreamEvent>;
  wait(runId: string, opts?: { onApproval?: (a: ApprovalRequest) => boolean | void | Promise<boolean | void> }): Promise<{ status: string; text: string; errors: string[] }>;
  approvals(): Promise<ApprovalRequest[]>;
  answerApproval(id: string, approved: boolean, optionId?: string): Promise<unknown>;
  approve(id: string): Promise<unknown>;
  deny(id: string): Promise<unknown>;
  cancel(runId: string): Promise<unknown>;
  audit: {
    export(opts?: { format?: "json"; filter?: AuditFilter }): Promise<AuditEntry[]>;
    export(opts: { format: "csv"; filter?: AuditFilter }): Promise<string>;
    verify(): Promise<{ ok: boolean; entries: number; broken_at: number | null }>;
  };
  policy: { get(projectRoot: string): Promise<{ path: string; exists: boolean; policy: Policy }>; save(projectRoot: string, policy: Partial<Policy>): Promise<string> };
  automations: { list(): Promise<unknown[]>; run(id: string): Promise<{ run_id: string }> };
  approvers: {
    create(name: string): Promise<{ approver: { id: string; name: string }; token: string }>;
    list(): Promise<{ id: string; name: string; revoked: boolean }[]>;
    revoke(id: string): Promise<boolean>;
  };
}

export function discover(opts?: { home?: string }): Promise<Connection>;
export function connect(opts?: { home?: string } | Connection): Promise<SuperAgent>;
