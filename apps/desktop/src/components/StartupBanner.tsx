import { useEffect, useState } from "react";
import { rpc } from "../lib/daemon";

interface Check {
  id: string;
  label: string;
  status: "ok" | "warn" | "fail";
  detail: string;
  fix?: string;
}
interface Preflight {
  healthy: boolean;
  checks: Check[];
}

export interface StartupIssue {
  key: string;
  level: "warn" | "fail";
  title: string;
  detail: string;
  fix?: string;
}

export function collectStartupIssues(warnings: string[], pre: Preflight | null): StartupIssue[] {
  const issues: StartupIssue[] = warnings.map((w, i) => ({
    key: `warning-${i}`,
    level: "warn",
    title: "Saved data was recovered",
    detail: w,
  }));
  for (const c of pre?.checks ?? []) {
    if (c.status === "ok") continue;
    issues.push({ key: `check-${c.id}`, level: c.status, title: c.label, detail: c.detail, fix: c.fix });
  }
  return issues;
}

export function StartupBanner() {
  const [issues, setIssues] = useState<StartupIssue[]>([]);
  const [dismissed, setDismissed] = useState(false);

  useEffect(() => {
    let alive = true;
    Promise.all([
      rpc<string[]>("get_startup_warnings").catch(() => [] as string[]),
      rpc<Preflight>("preflight").catch(() => null),
    ]).then(([warnings, pre]) => {
      if (alive) setIssues(collectStartupIssues(warnings, pre));
    });
    return () => {
      alive = false;
    };
  }, []);

  if (dismissed || issues.length === 0) return null;
  const hasFail = issues.some((i) => i.level === "fail");

  return (
    <div className="sa-startup-banner" role="alert">
      <div className="sa-startup-head">
        <span className={`sa-dot ${hasFail ? "danger" : "warn"}`} />
        <strong>{hasFail ? "Super Agent started with problems" : "Super Agent started with warnings"}</strong>
        <button type="button" className="sa-btn-ghost sa-btn-sm" onClick={() => setDismissed(true)}>
          Dismiss
        </button>
      </div>
      <ul>
        {issues.map((i) => (
          <li key={i.key}>
            <strong>{i.title}</strong> — {i.detail}
            {i.fix && <div className="sa-startup-fix">{i.fix}</div>}
          </li>
        ))}
      </ul>
    </div>
  );
}
