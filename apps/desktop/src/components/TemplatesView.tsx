import { useCallback, useEffect, useState } from "react";
import { rpc as invoke } from "../lib/daemon";
import { useAppToast } from "../lib/toast";

interface TemplateInfo {
  name: string;
  builtin: string;
  custom: string | null;
  error: string | null;
  warnings: string[];
}

const label = (name: string) => name.replace("-template", "");

export function TemplatesView({ projectRoot }: { projectRoot: string | null }) {
  const toast = useAppToast();
  const [items, setItems] = useState<TemplateInfo[]>([]);
  const [selected, setSelected] = useState("spec-template");
  // Unsaved edits per template, so switching templates never drops them.
  const [drafts, setDrafts] = useState<Record<string, string>>({});
  const [busy, setBusy] = useState(false);

  const load = useCallback(async () => {
    if (!projectRoot) return;
    try {
      setItems(await invoke<TemplateInfo[]>("list_templates", { projectRoot }));
    } catch (e) {
      toast.error("Couldn't load templates", String(e));
    }
  }, [projectRoot, toast]);

  useEffect(() => { void load(); }, [load]);

  const current = items.find((t) => t.name === selected);
  const custom = current?.custom ?? null;
  const draft = current ? drafts[current.name] ?? custom : null;
  const dirty = draft !== null && draft !== custom;

  const run = async (method: "save_template" | "reset_template", done: string, content?: string) => {
    if (!current || !projectRoot) return;
    setBusy(true);
    try {
      await invoke(method, { projectRoot, name: current.name, content });
      await load();
      setDrafts(({ [current.name]: _saved, ...rest }) => rest);
      toast.success(done, current.name);
    } catch (e) {
      toast.error("Couldn't update template", String(e));
    } finally {
      setBusy(false);
    }
  };

  return (
    <div className="sa-auto">
      <div className="sa-compare-head">
        <div className="sa-doc-h1">Templates</div>
        <div className="sa-setting-desc">
          Customize the Spec Kit templates for this workspace. Overrides are saved in{" "}
          <span className="sa-mono">.aix/templates/</span>; built-in templates are never modified.
        </div>
      </div>

      {!projectRoot && <div className="sa-setting-desc">Open a project first.</div>}

      <div className="sa-auto-row" role="tablist" aria-label="Templates">
        {items.map((t) => (
          <button
            key={t.name}
            type="button"
            role="tab"
            aria-selected={t.name === selected}
            className={t.name === selected ? "sa-btn-primary" : "sa-btn-ghost"}
            onClick={() => setSelected(t.name)}
          >
            {label(t.name)}
            {t.error || t.warnings.length > 0 ? " · check" : t.custom !== null ? " · custom" : ""}
          </button>
        ))}
      </div>

      {current && (
        <section className="sa-compare-lane" aria-label={current.name}>
          <header className="sa-compare-lane-head">
            <strong>{current.name}.md</strong>
            <span className="sa-wf-meta">{custom !== null ? "workspace override" : "built-in"}</span>
            <span style={{ flex: 1 }} />
            {custom === null ? (
              <button type="button" className="sa-btn-primary sa-btn-sm" disabled={busy || !!current.error} onClick={() => void run("save_template", "Template cloned", current.builtin)}>
                Customize
              </button>
            ) : (
              <>
                <button type="button" className="sa-btn-ghost sa-btn-sm" disabled={busy} title="The override is kept as a .bak file" onClick={() => void run("reset_template", "Reset to built-in")}>
                  Reset to default
                </button>
                <button type="button" className="sa-btn-primary sa-btn-sm" disabled={busy || !dirty} onClick={() => void run("save_template", "Template saved", draft ?? "")}>
                  Save
                </button>
              </>
            )}
          </header>
          {current.error && <div className="sa-sidebar-empty" role="alert">{current.error}</div>}
          {current.warnings.length > 0 && (
            <div className="sa-sidebar-empty" role="alert">
              Saved template: {current.warnings.join("; ")}.
            </div>
          )}
          {draft === null ? (
            <pre className="sa-compare-diff" style={{ maxHeight: "60vh" }}>{current.builtin}</pre>
          ) : (
            <textarea
              className="sa-compare-prompt sa-mono"
              aria-label={`${current.name} content`}
              rows={24}
              spellCheck={false}
              value={draft}
              onChange={(e) => setDrafts((d) => ({ ...d, [current.name]: e.target.value }))}
            />
          )}
        </section>
      )}
    </div>
  );
}
