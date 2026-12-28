export interface AuditRow {
  seq: number;
  time: number;
  tool: string;
  detail: string;
  outcome: "ran" | "declined" | "blocked";
  /** Set for shell commands the daemon placed in, or let out of, a sandbox. */
  sandbox: "network off" | "network on" | "outside" | null;
  actor: string;
}

interface Entry {
  seq: number;
  ts_ms: number;
  kind: string;
  actor: string;
  detail?: { tool?: string; detail?: string; approved?: boolean; reason?: string; agent?: string } | null;
}

const SANDBOX = / \[(?:sandbox, (network (?:on|off))|(outside) the sandbox)\]$/;

/** Tool calls and policy blocks of an exported JSON audit log, newest first. */
export function auditRows(json: string, limit = 200): AuditRow[] {
  const entries = JSON.parse(json) as Entry[];
  return entries
    .filter((e) => e.kind === "tool_call" || e.kind === "policy_denied")
    .slice(-limit)
    .reverse()
    .map((e) => {
      const text = e.detail?.detail ?? e.detail?.reason ?? "";
      const mark = SANDBOX.exec(text);
      return {
        seq: e.seq,
        time: e.ts_ms,
        tool: e.detail?.tool ?? e.detail?.agent ?? "agent",
        detail: mark ? text.slice(0, mark.index) : text,
        outcome: e.kind === "policy_denied" ? "blocked" : e.detail?.approved ? "ran" : "declined",
        sandbox: (mark?.[1] ?? mark?.[2] ?? null) as AuditRow["sandbox"],
        actor: e.actor,
      };
    });
}
