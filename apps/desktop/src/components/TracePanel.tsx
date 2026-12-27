import { useCallback, useEffect, useRef, useState } from "react";
import { ChevronDown, ChevronRight } from "lucide-react";
import { rpc as invoke } from "../lib/daemon";
import { useAppToast } from "../lib/toast";
import type { TraceMatrix, TraceRow, TraceTarget } from "../types";

const STATUS: Record<TraceRow["status"], { label: string; dot: string }> = {
  missing: { label: "Missing", dot: "danger" },
  implemented: { label: "Implemented", dot: "muted" },
  tested: { label: "Tested", dot: "ok" },
  drifted: { label: "Needs re-check", dot: "warn" },
};

/** A linked or suggested declaration; click to read its code. */
function Target({
  target,
  note,
  action,
  onAction,
}: {
  target: TraceTarget;
  note: string;
  action?: string;
  onAction?: () => void;
}) {
  const [open, setOpen] = useState(false);
  return (
    <div>
      <div style={{ display: "flex", alignItems: "center", justifyContent: "space-between", gap: 8 }}>
        <button
          type="button"
          className="sa-btn-ghost sa-btn-sm sa-mono"
          style={{ minWidth: 0, height: "auto", whiteSpace: "normal", wordBreak: "break-all", textAlign: "left" }}
          aria-expanded={open}
          title={`${target.file}:${target.line} ${target.symbol}`}
          onClick={() => setOpen((v) => !v)}
        >
          {target.file}
          {target.line > 0 ? `:${target.line}` : ""} {target.symbol}
        </button>
        <span style={{ display: "flex", alignItems: "center", gap: 6, flexShrink: 0 }}>
          <span className="sa-muted">{note}</span>
          {action && (
            <button type="button" className="sa-btn-secondary sa-btn-sm" onClick={onAction}>
              {action}
            </button>
          )}
        </span>
      </div>
      {open && (
        <pre className="sa-mono" style={{ overflow: "auto", maxHeight: 260, fontSize: 12.5 }}>
          {target.snippet || "The linked declaration no longer exists."}
        </pre>
      )}
    </div>
  );
}

export function TracePanel({
  projectRoot,
  featureSlug,
  refreshToken,
}: {
  projectRoot: string | null;
  featureSlug: string | null;
  refreshToken: number;
}) {
  const toast = useAppToast();
  const [matrix, setMatrix] = useState<TraceMatrix | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [expanded, setExpanded] = useState<string | null>(null);
  const generation = useRef(0);

  const load = useCallback(async () => {
    const current = ++generation.current;
    setError(null);
    if (!projectRoot || !featureSlug) {
      setMatrix(null);
      return;
    }
    try {
      const next = await invoke<TraceMatrix>("trace_matrix", { projectRoot, featureSlug });
      if (generation.current === current) setMatrix(next);
    } catch (e) {
      if (generation.current !== current) return;
      setMatrix(null);
      setError(String(e));
    }
  }, [projectRoot, featureSlug]);

  useEffect(() => {
    void load();
  }, [load, refreshToken]);

  const decide = async (decision: {
    action: "confirm" | "unlink" | "accept";
    requirement: string;
    file?: string;
    symbol?: string;
  }) => {
    try {
      await invoke("trace_decide", { projectRoot, featureSlug, decision });
      await load();
    } catch (e) {
      toast.error("Trace update failed", String(e));
    }
  };

  const copy = async (format: "md" | "csv") => {
    try {
      const text = await invoke<string>("trace_export", { projectRoot, featureSlug, format });
      await navigator.clipboard.writeText(text);
      toast.success("Matrix copied", format === "md" ? "Markdown" : "CSV");
    } catch (e) {
      toast.error("Export failed", String(e));
    }
  };

  if (!projectRoot || !featureSlug) {
    return <div className="sa-empty-note">Select a feature to trace its requirements.</div>;
  }
  if (error) {
    return (
      <div className="sa-empty-note sa-error-note" role="alert">
        Could not build the matrix — {error}
      </div>
    );
  }
  // A matrix of the previous feature must not take decisions for this one.
  if (!matrix || matrix.feature !== featureSlug) {
    return <div className="sa-empty-note">Reading the spec and code…</div>;
  }

  const tested = matrix.rows.filter((r) => r.status === "tested").length;
  const drifted = matrix.rows.filter((r) => r.status === "drifted").length;

  return (
    <div className="sa-inspector-body">
      <div style={{ display: "flex", flexWrap: "wrap", alignItems: "center", justifyContent: "space-between", gap: 8 }}>
        <span className="sa-muted sa-tabular">
          {matrix.rows.length} requirements · {tested} tested · {drifted} to re-check
        </span>
        <span style={{ display: "flex", gap: 6 }}>
          <button type="button" className="sa-btn-ghost sa-btn-sm" onClick={() => void copy("md")}>
            Copy Markdown
          </button>
          <button type="button" className="sa-btn-ghost sa-btn-sm" onClick={() => void copy("csv")}>
            Copy CSV
          </button>
        </span>
      </div>

      {matrix.rows.length === 0 && (
        <div className="sa-empty-note">spec.md has no FR, SC or user story entries.</div>
      )}

      {matrix.rows.map((row) => {
        const open = expanded === row.id;
        return (
          <div key={row.id} className="sa-diff-card">
            <button
              type="button"
              className="sa-diff-head"
              style={{ width: "100%", border: "none", cursor: "pointer", textAlign: "left" }}
              aria-expanded={open}
              onClick={() => setExpanded(open ? null : row.id)}
            >
              <span style={{ display: "inline-flex", alignItems: "center", gap: 6, minWidth: 0 }}>
                {open ? <ChevronDown size={14} style={{ flexShrink: 0 }} /> : <ChevronRight size={14} style={{ flexShrink: 0 }} />}
                <span className="sa-mono">{row.id}</span>
                <span style={{ overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap" }}>{row.text}</span>
              </span>
              <span className="sa-status-inline" style={{ flexShrink: 0 }}>
                <span className={`sa-dot ${STATUS[row.status].dot}`} />
                {STATUS[row.status].label}
              </span>
            </button>
            {open && (
              <div style={{ display: "flex", flexDirection: "column", gap: 8, padding: 10 }}>
                <div>{row.text}</div>
                {row.status === "drifted" && (
                  <button
                    type="button"
                    className="sa-btn-primary sa-btn-sm"
                    style={{ alignSelf: "flex-start" }}
                    onClick={() => void decide({ action: "accept", requirement: row.id })}
                  >
                    Mark as re-checked
                  </button>
                )}
                {row.links.map((link) => (
                  <Target
                    key={`${link.file}:${link.symbol}`}
                    target={link}
                    note={`${link.test ? "test" : "code"}${link.drifted ? ", changed" : ""}`}
                    // A tag would link it again, so only confirmed links can be removed.
                    action={link.source === "confirmed" ? "Unlink" : undefined}
                    onAction={() =>
                      void decide({ action: "unlink", requirement: row.id, file: link.file, symbol: link.symbol })
                    }
                  />
                ))}
                {row.suggestions.length > 0 && <div className="sa-section-h">Suggested links</div>}
                {row.suggestions.map((s) => (
                  <Target
                    key={`${s.file}:${s.symbol}`}
                    target={s}
                    note={s.test ? "test" : "code"}
                    action="Confirm"
                    onAction={() =>
                      void decide({ action: "confirm", requirement: row.id, file: s.file, symbol: s.symbol })
                    }
                  />
                ))}
              </div>
            )}
          </div>
        );
      })}
    </div>
  );
}
