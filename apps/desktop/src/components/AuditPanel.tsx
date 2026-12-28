import { useEffect, useState } from "react";
import { rpc as invoke } from "../lib/daemon";
import { auditRows, type AuditRow } from "../lib/audit";

const OUTCOME: Record<AuditRow["outcome"], { label: string; dot: string }> = {
  ran: { label: "Allowed", dot: "ok" },
  declined: { label: "Declined", dot: "muted" },
  blocked: { label: "Blocked by policy", dot: "danger" },
};

const REFRESH_MS = 3000;

/** What agents did in this project, from the daemon's audit log. */
export function AuditPanel({ projectRoot }: { projectRoot: string | null }) {
  const [rows, setRows] = useState<AuditRow[] | null>(null);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    setRows(null);
    setError(null);
    if (!projectRoot) return;
    let live = true;
    let timer: number | undefined;
    // The next read waits for this one, so a long log cannot pile up requests.
    const load = async () => {
      try {
        const json = await invoke<string>("export_audit_log", {
          format: "json",
          filter: { project_root: projectRoot },
        });
        if (!live) return;
        setRows(auditRows(json));
        setError(null);
      } catch (e) {
        if (live) setError(String(e));
      }
      if (live) timer = window.setTimeout(() => void load(), REFRESH_MS);
    };
    void load();
    return () => {
      live = false;
      window.clearTimeout(timer);
    };
  }, [projectRoot]);

  if (!projectRoot) {
    return <div className="sa-inspector-body sa-empty-note">Open a project to see what its agents ran.</div>;
  }

  return (
    <div className="sa-inspector-body">
      <span className="sa-muted">
        Tool calls and policy blocks, newest first. Files and network access inside a command are not tracked.
      </span>
      {error && (
        <div className="sa-empty-note sa-error-note" role="alert">
          Could not read the audit log — {error}
        </div>
      )}
      {!error && !rows && <div className="sa-empty-note">Reading the audit log…</div>}
      {rows?.length === 0 && <div className="sa-empty-note">No tool calls recorded for this project yet.</div>}
      {rows?.map((row) => (
        <div key={row.seq} className="sa-diff-card" style={{ padding: "8px 10px", display: "flex", flexDirection: "column", gap: 4 }}>
          <div style={{ display: "flex", justifyContent: "space-between", gap: 8 }}>
            <span className="sa-status-inline">
              <span className={`sa-dot ${OUTCOME[row.outcome].dot}`} />
              {OUTCOME[row.outcome].label} · <span className="sa-mono">{row.tool}</span>
            </span>
            <span className="sa-muted sa-tabular">{new Date(row.time).toLocaleString()}</span>
          </div>
          <div className="sa-mono" style={{ wordBreak: "break-all", whiteSpace: "pre-wrap", fontSize: 12.5 }}>
            {row.detail}
          </div>
          {row.sandbox && (
            <span className="sa-muted">
              {row.sandbox === "outside" ? "Outside the sandbox" : `In the sandbox, ${row.sandbox}`}
            </span>
          )}
        </div>
      ))}
    </div>
  );
}
