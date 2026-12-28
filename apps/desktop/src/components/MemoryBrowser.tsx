import { useCallback, useEffect, useRef, useState } from "react";
import { rpc as invoke } from "../lib/daemon";
import { FileText, X } from "lucide-react";
import { SimpleMarkdown } from "./SimpleMarkdown";
import { useAppToast } from "../lib/toast";

interface MemoryHit {
  path: string;
  title: string;
  snippet: string;
}

interface MemoryPage {
  path: string;
  title: string;
  body: string;
}

export function MemoryBrowser({
  isOpen,
  onClose,
  projectRoot,
  initialPath = null,
}: {
  isOpen: boolean;
  onClose: () => void;
  projectRoot: string | null;
  initialPath?: string | null;
}) {
  const toast = useAppToast();
  const [query, setQuery] = useState("");
  const [hits, setHits] = useState<MemoryHit[]>([]);
  const [selectedPath, setSelectedPath] = useState<string | null>(null);
  const [page, setPage] = useState<MemoryPage | null>(null);
  const [searching, setSearching] = useState(false);
  const [loadingPage, setLoadingPage] = useState(false);
  const generationRef = useRef(0);
  const pageGenerationRef = useRef(0);

  const search = useCallback(async (rawQuery: string) => {
    if (!projectRoot) return;
    const generation = ++generationRef.current;
    const trimmed = rawQuery.trim();
    if (!trimmed) {
      setHits([]);
      // A page opened from quick search stays visible without a query here.
      if (!initialPath) {
        setSelectedPath(null);
        setPage(null);
      }
      setSearching(false);
      return;
    }
    setSearching(true);
    try {
      const results = await invoke<MemoryHit[]>("search_memory_pages", {
        projectRoot,
        query: trimmed,
        limit: 20,
      });
      if (generationRef.current !== generation) return;
      setHits(results);
    } catch (error) {
      if (generationRef.current === generation) {
        toast.error("Memory search failed", String(error));
      }
    } finally {
      if (generationRef.current === generation) setSearching(false);
    }
  }, [projectRoot, toast, initialPath]);

  useEffect(() => {
    if (!isOpen) return;
    const timer = window.setTimeout(() => void search(query), 250);
    return () => window.clearTimeout(timer);
  }, [isOpen, query, search]);

  useEffect(() => {
    setHits([]);
    setSelectedPath(null);
    setPage(null);
  }, [projectRoot]);

  const openPage = useCallback(async (path: string) => {
    if (!projectRoot) return;
    const generation = ++pageGenerationRef.current;
    setSelectedPath(path);
    setLoadingPage(true);
    try {
      const result = await invoke<MemoryPage | null>("read_memory_page", { projectRoot, path });
      if (pageGenerationRef.current === generation) setPage(result);
    } catch (error) {
      if (pageGenerationRef.current === generation) {
        setPage(null);
        toast.error("Couldn't read memory page", String(error));
      }
    } finally {
      if (pageGenerationRef.current === generation) setLoadingPage(false);
    }
  }, [projectRoot, toast]);

  useEffect(() => {
    if (isOpen && initialPath) void openPage(initialPath);
  }, [isOpen, initialPath, openPage]);

  if (!isOpen) return null;

  return (
    <div
      className="sa-modal-mask"
      role="dialog"
      aria-modal="true"
      aria-label="Project memory"
      onClick={(e) => {
        if (e.target === e.currentTarget) onClose();
      }}
    >
      <div className="sa-modal-dialog" style={{ width: 943 }}>
        <div className="sa-subnav-head" style={{ padding: "0 16px" }}>
          <span className="sa-subnav-head-title">Project memory</span>
          <button type="button" className="sa-btn-ghost sa-btn-sm" onClick={onClose} aria-label="Close">
            <X size={16} />
          </button>
        </div>

        <div style={{ padding: "12px 16px", borderBottom: "1px solid var(--sa-line-subtle)" }}>
          <input
            className="sa-kb-input"
            style={{ width: "100%" }}
            aria-label="Search memory"
            value={query}
            onChange={(e) => setQuery(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === "Enter") void search(query);
            }}
            placeholder="Search decisions, lessons, gotchas..."
            disabled={!projectRoot}
          />
        </div>

        <div style={{ display: "flex", flex: 1, minHeight: 380, overflow: "hidden" }}>
          <div style={{ width: 322, borderRight: "1px solid var(--sa-line-subtle)", overflowY: "auto", padding: 8, display: "flex", flexDirection: "column", gap: 4 }}>
            {searching && <div className="sa-subnav-sub" style={{ padding: 8 }}>Searching…</div>}
            {!searching && hits.length === 0 && (
              <div className="sa-subnav-sub" style={{ padding: 10 }}>
                {!projectRoot
                  ? "Open a project first."
                  : query.trim()
                    ? "No memory page matches this query."
                    : "Type a query to search local project memory pages."}
              </div>
            )}
            {hits.map((hit) => (
              <button
                key={hit.path}
                type="button"
                aria-label={`Open memory page ${hit.title}`}
                className={`sa-subnav-row${selectedPath === hit.path ? " active" : ""}`}
                onClick={() => void openPage(hit.path)}
              >
                <span className="sa-subnav-title" style={{ display: "inline-flex", alignItems: "center", gap: 6 }}>
                  <FileText size={15} /> {hit.title}
                </span>
                <span className="sa-subnav-sub sa-mono">{hit.path}</span>
              </button>
            ))}
          </div>

          <div style={{ flex: 1, overflowY: "auto", padding: 16 }}>
            {loadingPage && <div className="sa-subnav-sub">Loading page…</div>}
            {!loadingPage && page && (
              <div style={{ display: "flex", flexDirection: "column", gap: 10 }}>
                <div className="sa-doc-h2">{page.title}</div>
                <div className="sa-subnav-sub sa-mono">{page.path}</div>
                <SimpleMarkdown>{page.body}</SimpleMarkdown>
              </div>
            )}
            {!loadingPage && !page && (
              <div className="sa-subnav-sub">Select a search result on the left to read its full Markdown.</div>
            )}
          </div>
        </div>

        <div className="sa-review-dock">
          <span className="sa-subnav-sub">Read-only local agent memory</span>
          <button type="button" className="sa-btn-secondary sa-btn-sm" onClick={onClose}>
            Close
          </button>
        </div>
      </div>
    </div>
  );
}
