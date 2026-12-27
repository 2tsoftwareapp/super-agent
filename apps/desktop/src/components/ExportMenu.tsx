import { useState } from "react";
import { Share, X } from "lucide-react";
import { rpc as invoke } from "../lib/daemon";
import { githubDraft, markdownBundle, type BundleDoc, type DraftKind } from "../lib/deliverables";
import { htmlBundle } from "../lib/htmlBundle";
import { stripMarkdownComments } from "../lib/markdown";
import { useAppToast } from "../lib/toast";

interface Draft {
  kind: DraftKind;
  title: string;
  labels: string;
  body: string;
  /** "owner/repo" when publishing is possible. */
  target: string | null;
}

const BUNDLE_FILES = ["spec.md", "plan.md", "research.md", "data-model.md", "quickstart.md", "tasks.md"];

export function ExportMenu({
  projectRoot,
  featureSlug,
  checklists,
}: {
  projectRoot: string;
  featureSlug: string;
  checklists: string[];
}) {
  const toast = useAppToast();
  const [open, setOpen] = useState(false);
  const [draft, setDraft] = useState<Draft | null>(null);
  const [confirming, setConfirming] = useState(false);
  const [busy, setBusy] = useState(false);

  const read = (relPath: string) =>
    invoke<string>("read_artifact", { projectRoot, featureSlug, relPath })
      .then(stripMarkdownComments)
      .catch(() => null);

  const exportBundle = async (format: "md" | "html") => {
    setOpen(false);
    const files = [...BUNDLE_FILES, ...checklists.map((name) => `checklists/${name}`)];
    const contents = await Promise.all(files.map(read));
    const docs: BundleDoc[] = files.flatMap((file, i) => {
      const content = contents[i];
      if (!content) return [];
      const title = file.replace(/\.md$/, "");
      return [{ key: title.replace(/[^\w-]+/g, "-"), title, content }];
    });
    if (docs.length === 0) return toast.error("Nothing to export", "This feature has no artifacts yet.");
    try {
      const build = format === "md" ? markdownBundle : htmlBundle;
      const path = await invoke<string>("export_bundle", {
        projectRoot,
        featureSlug,
        format,
        content: build(featureSlug, docs),
      });
      toast.success("Bundle exported", path);
    } catch (e) {
      toast.error("Export failed", String(e));
    }
  };

  const preview = async (kind: DraftKind) => {
    setOpen(false);
    setConfirming(false);
    const [spec, tasks, forge] = await Promise.all([
      read("spec.md"),
      read("tasks.md"),
      invoke<{ kind: string; owner: string; repo: string; cli_available: boolean }>("detect_forge", {
        projectRoot,
      }).catch(() => null),
    ]);
    if (!spec && !tasks) return toast.error("Nothing to export", "Generate spec.md or tasks.md first.");
    setDraft({
      kind,
      ...githubDraft(kind, featureSlug, spec, tasks),
      labels: "",
      target: forge?.kind === "github" && forge.cli_available ? `${forge.owner}/${forge.repo}` : null,
    });
  };

  const edit = (patch: Partial<Draft>) => {
    setConfirming(false);
    setDraft((current) => (current ? { ...current, ...patch } : current));
  };

  const copy = async () => {
    if (!draft) return;
    try {
      await navigator.clipboard.writeText(`# ${draft.title}\n\n${draft.body}`);
      toast.success("Copied", "Title and body are on the clipboard.");
    } catch (e) {
      toast.error("Copy failed", String(e));
    }
  };

  const publish = async () => {
    if (!draft) return;
    if (!confirming) return setConfirming(true);
    setBusy(true);
    try {
      const url = await invoke<string>("publish_github_deliverable", {
        projectRoot,
        kind: draft.kind,
        title: draft.title,
        body: draft.body,
        labels: draft.labels.split(",").map((l) => l.trim()).filter(Boolean),
      });
      toast.success(draft.kind === "pr" ? "Pull request opened" : "Issue created", url);
      setDraft(null);
    } catch (e) {
      toast.error("Publish failed", String(e));
    } finally {
      setBusy(false);
      setConfirming(false);
    }
  };

  const items = [
    { label: "Markdown bundle", run: () => exportBundle("md") },
    { label: "HTML bundle", run: () => exportBundle("html") },
    { label: "GitHub issue…", run: () => preview("issue") },
    { label: "GitHub pull request…", run: () => preview("pr") },
  ];
  const noun = draft?.kind === "pr" ? "pull request" : "issue";

  return (
    <div
      style={{ position: "relative" }}
      onBlur={(e) => {
        if (!e.currentTarget.contains(e.relatedTarget)) setOpen(false);
      }}
    >
      <button
        type="button"
        className="sa-icon-btn"
        aria-label="Export"
        aria-haspopup="menu"
        aria-expanded={open}
        title="Export"
        onClick={() => setOpen((v) => !v)}
      >
        <Share size={15} />
      </button>
      {open && (
        <div className="sa-export-menu" role="menu">
          {items.map((item) => (
            <button
              key={item.label}
              type="button"
              role="menuitem"
              className="sa-btn-ghost sa-btn-sm"
              onClick={() => void item.run()}
            >
              {item.label}
            </button>
          ))}
        </div>
      )}
      {draft && (
        <div className="sa-modal-mask" role="dialog" aria-modal="true" aria-label={`Preview GitHub ${noun}`}>
          <div className="sa-modal-dialog" style={{ width: 720 }}>
            <div className="sa-subnav-head" style={{ padding: "0 16px" }}>
              <span className="sa-subnav-head-title">Preview GitHub {noun}</span>
              <button type="button" className="sa-btn-ghost sa-btn-sm" onClick={() => setDraft(null)} aria-label="Close">
                <X size={16} />
              </button>
            </div>
            <div style={{ padding: 18, overflowY: "auto", display: "flex", flexDirection: "column", gap: 10 }}>
              <input
                className="sa-kb-input"
                aria-label="Title"
                value={draft.title}
                onChange={(e) => edit({ title: e.target.value })}
              />
              <input
                className="sa-kb-input"
                aria-label="Labels"
                placeholder="Labels, comma separated (must already exist)"
                value={draft.labels}
                onChange={(e) => edit({ labels: e.target.value })}
              />
              <textarea
                className="sa-textarea sa-mono"
                style={{ minHeight: 320 }}
                aria-label="Body"
                value={draft.body}
                onChange={(e) => edit({ body: e.target.value })}
              />
              <div className="sa-setting-desc" role="status">
                {!draft.target
                  ? "Publishing needs a GitHub remote and the gh CLI. You can still copy the text."
                  : confirming
                    ? `This creates a ${noun} in ${draft.target}, visible to everyone with access to it.`
                    : draft.kind === "pr"
                      ? "The pull request is opened from the current branch, which must already be pushed."
                      : `Target: ${draft.target}`}
              </div>
              <div style={{ display: "flex", gap: 8, justifyContent: "flex-end" }}>
                <button type="button" className="sa-btn-ghost sa-btn-sm" onClick={() => void copy()}>
                  Copy
                </button>
                <button
                  type="button"
                  className="sa-btn-primary sa-btn-sm"
                  disabled={!draft.target || busy || !draft.title.trim()}
                  onClick={() => void publish()}
                >
                  {busy ? "Publishing…" : confirming ? "Confirm publish" : "Publish…"}
                </button>
              </div>
            </div>
          </div>
        </div>
      )}
    </div>
  );
}
