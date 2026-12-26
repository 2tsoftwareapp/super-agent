import { useCallback, useEffect, useState } from "react";
import { rpc } from "../lib/daemon";
import { useAppToast } from "../lib/toast";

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
interface Category {
  id: string;
  label: string;
  bytes: number;
  purgeable: boolean;
  description: string;
}
interface Usage {
  total_bytes: number;
  categories: Category[];
}

export function formatBytes(n: number): string {
  if (n < 1024) return `${n} B`;
  const units = ["KB", "MB", "GB"];
  let v = n / 1024;
  let i = 0;
  while (v >= 1024 && i < units.length - 1) {
    v /= 1024;
    i += 1;
  }
  return `${v.toFixed(v >= 10 ? 0 : 1)} ${units[i]}`;
}

export function StorageSection() {
  const toast = useAppToast();
  const [pre, setPre] = useState<Preflight | null>(null);
  const [usage, setUsage] = useState<Usage | null>(null);
  const [selected, setSelected] = useState<Set<string>>(new Set());
  const [busy, setBusy] = useState(false);

  const load = useCallback(async () => {
    try {
      const [p, u] = await Promise.all([rpc<Preflight>("preflight"), rpc<Usage>("get_storage_usage")]);
      setPre(p);
      setUsage(u);
    } catch (e) {
      toast.error("Couldn't read storage status", String(e));
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  useEffect(() => {
    void load();
  }, [load]);

  const toggle = (id: string) =>
    setSelected((prev) => {
      const next = new Set(prev);
      if (next.has(id)) next.delete(id);
      else next.add(id);
      return next;
    });

  const purge = async () => {
    if (selected.size === 0) return;
    if (!window.confirm("Delete the selected caches? Your specs, memory and active runs are not affected.")) return;
    setBusy(true);
    try {
      const r = await rpc<{ freed_bytes: number; removed_files: number }>("purge_storage", {
        categories: [...selected],
      });
      toast.success("Cleanup done", `Freed ${formatBytes(r.freed_bytes)} (${r.removed_files} items)`);
      setSelected(new Set());
      await load();
    } catch (e) {
      toast.error("Cleanup failed", String(e));
    } finally {
      setBusy(false);
    }
  };

  return (
    <>
      <section className="sa-settings-group">
        <h2 className="sa-doc-h2">System health</h2>
        <div className="sa-settings-surface">
          {pre && !pre.healthy && (
            <p className="sa-setting-desc" role="alert">
              Some prerequisites are missing. Super Agent may not work correctly until they are fixed.
            </p>
          )}
          {pre?.checks.map((c) => (
            <div key={c.id} className="sa-setting-row">
              <div>
                <strong>{c.label}</strong>{" "}
                <span className={`sa-chip ${c.status === "ok" ? "ok" : c.status === "fail" ? "danger" : ""}`}>
                  {c.status === "ok" ? "OK" : c.status === "fail" ? "Problem" : "Warning"}
                </span>
                <p className="sa-setting-desc">{c.detail}</p>
                {c.fix && <p className="sa-setting-desc">How to fix: {c.fix}</p>}
              </div>
            </div>
          ))}
          <div className="sa-setting-row">
            <button type="button" className="sa-btn-ghost sa-btn-sm" onClick={() => void load()}>
              Re-check
            </button>
          </div>
        </div>
      </section>

      <section className="sa-settings-group">
        <h2 className="sa-doc-h2">Local storage</h2>
        <div className="sa-settings-surface">
          <p className="sa-setting-desc">
            Total used: {usage ? formatBytes(usage.total_bytes) : "…"}. Cleanup never removes memory, automations, the
            audit log or runs that are still active.
          </p>
          {usage?.categories.map((c) => (
            <label key={c.id} className="sa-setting-row">
              <input
                type="checkbox"
                disabled={!c.purgeable || busy}
                checked={selected.has(c.id)}
                onChange={() => toggle(c.id)}
              />
              <span>
                <strong>{c.label}</strong> · {formatBytes(c.bytes)}
                <span className="sa-setting-desc"> {c.description}</span>
              </span>
            </label>
          ))}
          <div className="sa-setting-row">
            <button
              type="button"
              className="sa-btn-ghost sa-btn-sm"
              disabled={selected.size === 0 || busy}
              onClick={() => void purge()}
            >
              Clean up selected
            </button>
          </div>
        </div>
      </section>
    </>
  );
}
