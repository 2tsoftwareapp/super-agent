import { useCallback, useEffect, useRef, useState } from "react";
import { rpc as invoke } from "../lib/daemon";
import { Check, ClipboardCheck, Copy, Eye, Pencil } from "lucide-react";
import { SimpleMarkdown } from "./SimpleMarkdown";
import { useAppToast } from "../lib/toast";
import { stripMarkdownComments } from "../lib/markdown";
import type { StepId } from "../types";

const ARTIFACT_FOR_STEP: Partial<Record<StepId, string>> = {
  constitution: ".specify/memory/constitution.md",
  specify: "spec.md",
  clarify: "spec.md",
  plan: "plan.md",
  tasks: "tasks.md",
  checklist: "checklists/requirements.md",
  analyze: "tasks.md",
  implement: "tasks.md",
  converge: "tasks.md",
};

const TABS = [
  { rel: "spec.md", label: "spec" },
  { rel: "plan.md", label: "plan" },
  { rel: "tasks.md", label: "tasks" },
];

interface ChecklistItem {
  line: number;
  checked: boolean;
  text: string;
}

interface ArtifactBuffer {
  key: string;
  projectRoot: string;
  featureSlug: string | null;
  relPath: string;
  content: string;
  dirty: boolean;
}

function parseChecklistLine(line: string, index: number): ChecklistItem | null {
  const match = line.match(/^(\s*[-*]\s*)\[( |x|X)\]\s*(.*)$/);
  if (!match) return null;
  return { line: index, checked: match[2].toLowerCase() === "x", text: match[3] };
}

export function ArtifactPanel({
  step,
  projectRoot,
  featureSlug,
  refreshToken,
  checklists,
}: {
  step: StepId;
  projectRoot: string | null;
  featureSlug: string | null;
  refreshToken: number;
  checklists: string[];
}) {
  const toast = useAppToast();
  const [rel, setRel] = useState<string | null>(ARTIFACT_FOR_STEP[step] ?? "spec.md");
  const [buffer, setBuffer] = useState<ArtifactBuffer | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [saving, setSaving] = useState(false);
  const [editing, setEditing] = useState(false);
  const [copied, setCopied] = useState(false);
  const bufferRef = useRef<ArtifactBuffer | null>(null);
  const draftsRef = useRef(new Map<string, string>());
  const loadGenerationRef = useRef(0);

  useEffect(() => {
    bufferRef.current = buffer;
  }, [buffer]);

  useEffect(() => {
    const forStep = ARTIFACT_FOR_STEP[step];
    if (!forStep) return;
    setRel(step === "checklist" && checklists.length > 0 ? `checklists/${checklists[0]}` : forStep);
  }, [step, checklists]);

  const artifactOwner = useCallback(
    (path: string) => (path.startsWith(".specify") ? null : featureSlug),
    [featureSlug],
  );

  const owner = rel ? artifactOwner(rel) : null;
  const identityKey = projectRoot && rel ? JSON.stringify([projectRoot, owner, rel]) : null;
  const currentBuffer = buffer && buffer.key === identityKey ? buffer : null;
  const content = currentBuffer?.content ?? null;
  const dirty = currentBuffer?.dirty ?? false;

  const stashDirtyBuffer = useCallback(() => {
    const current = bufferRef.current;
    if (current?.dirty) draftsRef.current.set(current.key, current.content);
  }, []);

  useEffect(() => stashDirtyBuffer, [identityKey, stashDirtyBuffer]);

  const load = useCallback(async () => {
    if (!projectRoot || !rel || !identityKey) return;
    const generation = ++loadGenerationRef.current;
    const identity = {
      key: identityKey,
      projectRoot,
      featureSlug: owner,
      relPath: rel,
    };
    setError(null);

    const current = bufferRef.current;
    if (current?.key === identityKey && current.dirty) {
      draftsRef.current.set(current.key, current.content);
    }
    const draft = draftsRef.current.get(identityKey);
    if (draft !== undefined) {
      setBuffer({ ...identity, content: draft, dirty: true });
      return;
    }

    try {
      const text = await invoke<string>("read_artifact", {
        projectRoot,
        featureSlug: owner,
        relPath: rel,
      });
      if (loadGenerationRef.current !== generation) return;
      setBuffer({ ...identity, content: text, dirty: false });
    } catch (e) {
      if (loadGenerationRef.current !== generation) return;
      setBuffer(null);
      setError(String(e));
    }
  }, [projectRoot, owner, rel, identityKey]);

  useEffect(() => {
    void load();
  }, [load, refreshToken]);

  const save = useCallback(async () => {
    const target = bufferRef.current;
    if (!identityKey || !target || target.key !== identityKey || !target.dirty) return;
    setSaving(true);
    try {
      await invoke("write_artifact", {
        projectRoot: target.projectRoot,
        featureSlug: target.featureSlug,
        relPath: target.relPath,
        content: target.content,
      });
      draftsRef.current.delete(target.key);
      setBuffer((current) => {
        if (current?.key !== target.key) return current;
        const stillDirty = current.content !== target.content;
        if (stillDirty) draftsRef.current.set(current.key, current.content);
        return { ...current, dirty: stillDirty };
      });
      toast.success("Artifact saved", target.relPath);
    } catch (e) {
      setError(String(e));
      toast.error("Save failed", String(e));
    } finally {
      setSaving(false);
    }
  }, [identityKey, toast]);

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if ((e.metaKey || e.ctrlKey) && e.key === "s") {
        e.preventDefault();
        void save();
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [save]);

  const copyContent = async () => {
    if (content === null) return;
    try {
      await navigator.clipboard.writeText(content);
      setCopied(true);
      setTimeout(() => setCopied(false), 1500);
    } catch { /* clipboard unavailable */ }
  };

  const isChecklist = rel?.includes("checklists/") ?? false;
  const stepArtifact = ARTIFACT_FOR_STEP[step];
  const artifactTabs = stepArtifact && !TABS.some((tab) => tab.rel === stepArtifact)
    ? [{ rel: stepArtifact, label: step === "constitution" ? "constitution" : "checklist" }, ...TABS]
    : TABS;
  const lines = content?.split("\n") ?? [];
  const checkItems = isChecklist
    ? lines.map(parseChecklistLine).filter((item): item is ChecklistItem => item !== null)
    : [];
  const checkedCount = checkItems.filter((item) => item.checked).length;

  const displayPath = rel
    ? rel.startsWith(".specify")
      ? rel
      : featureSlug
        ? `specs/${featureSlug}/${rel}`
        : rel
    : "";

  return (
    <div className="sa-inspector-body">
      <div className="sa-art-head">
        <div className="sa-art-pathrow">
          <span className="sa-art-path sa-mono" title={displayPath || "Artifact"}>
            {displayPath || "Artifact"}
          </span>
          <div className="sa-art-actions">
            {editing && dirty && (
              <button
                type="button"
                className="sa-btn-primary sa-btn-sm"
                disabled={saving}
                onClick={() => void save()}
              >
                {saving ? "Saving…" : "Save"}
              </button>
            )}
            {content !== null && (
              <>
                <button
                  type="button"
                  className="sa-icon-btn"
                  aria-label="Copy content"
                  title="Copy content"
                  onClick={() => void copyContent()}
                >
                  {copied ? <Check size={15} /> : <Copy size={15} />}
                </button>
                {!isChecklist && (
                  <button
                    type="button"
                    className="sa-icon-btn"
                    aria-label={editing ? "Preview" : "Edit"}
                    title={editing ? "Preview" : "Edit"}
                    onClick={() => setEditing((v) => !v)}
                  >
                    {editing ? <Eye size={15} /> : <Pencil size={15} />}
                  </button>
                )}
              </>
            )}
          </div>
        </div>
        <div className="sa-art-pills" role="tablist" aria-label="Artifact files">
          {artifactTabs.map((tab) => (
            <button
              key={tab.rel}
              type="button"
              role="tab"
              aria-selected={rel === tab.rel}
              className={`sa-file-pill${rel === tab.rel ? " active" : ""}`}
              onClick={() => setRel(tab.rel)}
            >
              {tab.label}
            </button>
          ))}
        </div>
      </div>

      {!projectRoot ? (
        <div className="sa-empty-note">Open a repository to view specs, plans, tasks, and checklists.</div>
      ) : content !== null && isChecklist ? (
        <div style={{ display: "flex", flexDirection: "column", gap: 10 }}>
          <div style={{ display: "flex", alignItems: "center", justifyContent: "space-between" }}>
            <span className="sa-status-inline">
              <ClipboardCheck size={16} /> Reviewer checklist
            </span>
            <span className="sa-mono sa-subnav-sub">{checkedCount}/{checkItems.length}</span>
          </div>
          <div className="sa-task-list">
            {lines.map((line, index) => {
              const item = parseChecklistLine(line, index);
              if (!item) return null;
              return (
                <label key={index} className="sa-task-item" style={{ cursor: "pointer" }}>
                  <input
                    type="checkbox"
                    checked={item.checked}
                    onChange={async (e) => {
                      try {
                        await invoke("flip_checklist_item", {
                          projectRoot,
                          featureSlug,
                          relPath: rel,
                          lineIndex: index,
                          checked: e.target.checked,
                        });
                        await load();
                      } catch (err) {
                        toast.error("Flip failed", String(err));
                      }
                    }}
                  />
                  <span>{item.text}</span>
                </label>
              );
            })}
          </div>
        </div>
      ) : content !== null && editing ? (
        <textarea
          className="sa-textarea sa-mono"
          style={{ flex: 1, minHeight: 360 }}
          value={content}
          spellCheck={false}
          onChange={(e) => {
            const value = e.target.value;
            setBuffer((current) =>
              current?.key === identityKey ? { ...current, content: value, dirty: true } : current,
            );
          }}
        />
      ) : content !== null ? (
        <SimpleMarkdown>{stripMarkdownComments(content)}</SimpleMarkdown>
      ) : error ? (
        <div className="sa-empty-note">
          <strong className="sa-mono">{rel}</strong> doesn&apos;t exist yet — run the corresponding workflow step to generate it.
        </div>
      ) : (
        <div className="sa-empty-note">Loading artifact…</div>
      )}
    </div>
  );
}
