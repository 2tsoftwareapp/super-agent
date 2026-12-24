import { WandField } from "./WandField";
import { useCallback, useEffect, useMemo, useState } from "react";
import { rpc as invoke } from "../lib/daemon";
import { computeGraphBounds, layoutGraphNodes } from "../lib/graphLayout";
import { useAppToast } from "../lib/toast";
import type { KnowledgeGraph, KnowledgeNodeType } from "../types";

const NODE_TYPES: Array<{ id: "ALL" | KnowledgeNodeType; label: string }> = [
  { id: "ALL", label: "All" },
  { id: "ADR", label: "ADR" },
  { id: "SPEC", label: "Spec" },
  { id: "GOTCHA", label: "Gotcha" },
  { id: "POLICY", label: "Policy" },
  { id: "HANDOFF", label: "Handoff" },
];

export function KnowledgeView({
  projectRoot,
  onOpenLocalMemory,
  onCiteInChat,
}: {
  projectRoot: string | null;
  onOpenLocalMemory: () => void;
  onCiteInChat: (citation: string) => void;
}) {
  const toast = useAppToast();
  const [graph, setGraph] = useState<KnowledgeGraph>({ nodes: [], edges: [] });
  const [query, setQuery] = useState("");
  const [searchMode, setSearchMode] = useState<"hybrid" | "vector" | "cypher">("hybrid");
  const [typeFilter, setTypeFilter] = useState<"ALL" | KnowledgeNodeType>("ALL");
  const [displayMode, setDisplayMode] = useState<"graph" | "doc">("graph");
  const [selectedId, setSelectedId] = useState<string | null>(null);
  const [zoom, setZoom] = useState(1);
  const [showPromote, setShowPromote] = useState(false);
  const [promoteTitle, setPromoteTitle] = useState("");
  const [promoteSlug, setPromoteSlug] = useState("");
  const [promoteBody, setPromoteBody] = useState("");

  const refreshGraph = useCallback(async () => {
    if (!projectRoot) return;
    try {
      const result = await invoke<KnowledgeGraph>("search_knowledge_graph", {
        projectRoot,
        query,
        nodeType: typeFilter === "ALL" ? null : typeFilter,
        minScore: 0.15,
      });
      setGraph(result);
      setSelectedId((prev) =>
        prev && result.nodes.some((n) => n.id === prev) ? prev : result.nodes[0]?.id ?? null,
      );
    } catch (e) {
      toast.error("Knowledge graph load failed", String(e));
    }
  }, [projectRoot, query, typeFilter, toast]);

  useEffect(() => {
    void refreshGraph();
  }, [refreshGraph]);

  const positions = useMemo(
    () => layoutGraphNodes(graph.nodes.map((n) => n.id)),
    [graph.nodes],
  );

  const bounds = useMemo(() => computeGraphBounds(positions, 48), [positions]);

  const selectedNode = useMemo(
    () => graph.nodes.find((n) => n.id === selectedId) ?? graph.nodes[0] ?? null,
    [graph.nodes, selectedId],
  );

  const selectedEdges = useMemo(
    () =>
      selectedNode
        ? graph.edges.filter((e) => e.from === selectedNode.id || e.to === selectedNode.id)
        : [],
    [graph.edges, selectedNode],
  );

  const handleInitTeamConfig = async () => {
    if (!projectRoot) return;
    try {
      const created = await invoke<string[]>("init_team_config", { projectRoot });
      toast.success(
        "Team Config Ready",
        created.length > 0 ? `Created ${created.join(", ")}` : ".super-agent/ already initialized",
      );
      void refreshGraph();
    } catch (e) {
      toast.error("Init failed", String(e));
    }
  };

  const handlePromote = async () => {
    if (!projectRoot || !promoteTitle.trim() || !promoteSlug.trim()) return;
    try {
      const path = await invoke<string>("promote_to_team_memory", {
        projectRoot,
        category: "decisions",
        slug: promoteSlug.trim(),
        title: promoteTitle.trim(),
        body: promoteBody.trim() || promoteTitle.trim(),
      });
      toast.success("Promoted to Team Memory", path);
      setShowPromote(false);
      setPromoteTitle("");
      setPromoteSlug("");
      setPromoteBody("");
      void refreshGraph();
    } catch (e) {
      toast.error("Promote failed", String(e));
    }
  };

  if (!projectRoot) {
    return (
      <div className="sa-phase-placeholder">
        <div className="sa-settings-inner">
          <div className="sa-doc-h1">Knowledge Base · Graph + Vector</div>
          <div className="sa-setting-desc">Open a repository in Work to index .super-agent/memory/ and specs/.</div>
        </div>
      </div>
    );
  }

  return (
    <div className="sa-settings-shell">
      <aside className="sa-subnav" aria-label="Matched knowledge nodes">
        <div className="sa-subnav-head">
          <span className="sa-subnav-head-title">Knowledge Base</span>
          <button type="button" className="sa-btn-primary sa-btn-sm" onClick={() => setShowPromote((v) => !v)}>
            Promote
          </button>
        </div>
        <div className="sa-subnav-group" style={{ flex: 1 }}>
          <div className="sa-nav-label">
            <span>Semantic matches</span>
            <span>{graph.nodes.length}</span>
          </div>
          {graph.nodes.length === 0 && (
            <div style={{ padding: "8px 10px", display: "flex", flexDirection: "column", gap: 8 }}>
              <span className="sa-subnav-sub">No .super-agent/ memory or specs indexed yet.</span>
              <button type="button" className="sa-btn-secondary sa-btn-sm" onClick={() => void handleInitTeamConfig()}>
                Init Team Config
              </button>
            </div>
          )}
          {graph.nodes.map((node) => (
            <button
              key={node.id}
              type="button"
              className={`sa-subnav-row${selectedNode?.id === node.id ? " active" : ""}`}
              onClick={() => setSelectedId(node.id)}
            >
              <div className="sa-settings-group-head">
                <span className="sa-subnav-title">{node.title}</span>
                <span className="sa-sim-bar" title={`${node.score.toFixed(2)} cosine`}>
                  <span style={{ width: `${Math.round(node.score * 100)}%` }} />
                </span>
              </div>
              <span className="sa-subnav-sub">
                {node.node_type} · {node.score.toFixed(2)} sim
              </span>
            </button>
          ))}
        </div>
        <div style={{ padding: "8px 10px", borderTop: "1px solid var(--sa-line-subtle)" }}>
          <button type="button" className="sa-btn-ghost sa-btn-sm" style={{ width: "100%", justifyContent: "center" }} onClick={onOpenLocalMemory}>
            Local Memory
          </button>
        </div>
      </aside>

      <main className="sa-reviews-center">
        <div className="sa-kb-toolbar">
          <div style={{ display: "flex", gap: 8, alignItems: "center" }}>
            <input
              className="sa-kb-input"
              aria-label="Search knowledge graph"
              value={query}
              onChange={(e) => setQuery(e.target.value)}
              placeholder="Search semantic vector or entity (e.g. oauth, ADR, constitution, gotcha)..."
            />
            <div className="sa-seg-control" role="tablist" aria-label="Search mode">
              {(["hybrid", "vector", "cypher"] as const).map((m) => (
                <button
                  key={m}
                  type="button"
                  className={`sa-seg-btn${searchMode === m ? " active" : ""}`}
                  onClick={() => setSearchMode(m)}
                >
                  {m === "cypher" ? "Graph" : m[0].toUpperCase() + m.slice(1)}
                </button>
              ))}
            </div>
            <div className="sa-seg-control" role="tablist" aria-label="Knowledge display mode">
              <button
                type="button"
                className={`sa-seg-btn${displayMode === "graph" ? " active" : ""}`}
                onClick={() => setDisplayMode("graph")}
              >
                Graph
              </button>
              <button
                type="button"
                className={`sa-seg-btn${displayMode === "doc" ? " active" : ""}`}
                onClick={() => setDisplayMode("doc")}
              >
                Markdown
              </button>
            </div>
          </div>

          <div style={{ display: "flex", gap: 6, alignItems: "center", justifyContent: "space-between", flexWrap: "wrap" }}>
            <div style={{ display: "flex", gap: 4, alignItems: "center", flexWrap: "wrap" }}>
              {NODE_TYPES.map((t) => (
                <button
                  key={t.id}
                  type="button"
                  className={`sa-file-pill${typeFilter === t.id ? " active" : ""}`}
                  onClick={() => setTypeFilter(t.id)}
                >
                  {t.label}
                </button>
              ))}
            </div>
            <span className="sa-mono sa-subnav-sub">
              {searchMode === "hybrid"
                ? "MATCH (n)-[r]->(m) WHERE vec.sim >= 0.72"
                : searchMode === "vector"
                  ? 'CALL db.index.vector.queryNodes("kb_vec")'
                  : "MATCH p=(a:ADR)-[*1..2]-(b) RETURN p"}
            </span>
          </div>
        </div>

        {showPromote && (
          <div className="sa-promote-box">
            <div className="sa-settings-group-head">
              <span className="sa-doc-h2">Promote Note to .super-agent/memory/decisions/</span>
              <button type="button" className="sa-btn-ghost sa-btn-sm" onClick={() => setShowPromote(false)}>
                Cancel
              </button>
            </div>
            <div style={{ display: "flex", gap: 8 }}>
              <WandField
                field="Short kebab-case slug for a decision/gotcha note (e.g. adr-004-caching)"
                value={promoteSlug}
                projectRoot={projectRoot}
                context={`Title: ${promoteTitle || "(empty)"}\nBody: ${promoteBody || "(empty)"}`}
                onSuggest={setPromoteSlug}
              >
                <input
                  className="sa-kb-input"
                  placeholder="Slug (e.g. adr-004-caching)"
                  value={promoteSlug}
                  onChange={(e) => setPromoteSlug(e.target.value)}
                />
              </WandField>
              <WandField
                field="Title of a decision/gotcha note (e.g. ADR-004: Caching Policy)"
                value={promoteTitle}
                projectRoot={projectRoot}
                context={`Slug: ${promoteSlug || "(empty)"}\nBody: ${promoteBody || "(empty)"}`}
                onSuggest={setPromoteTitle}
              >
                <input
                  className="sa-kb-input"
                  placeholder="Title (e.g. ADR-004: Caching Policy)"
                  value={promoteTitle}
                  onChange={(e) => setPromoteTitle(e.target.value)}
                />
              </WandField>
            </div>
            <WandField
              multiline
              field="Markdown body of a project decision (ADR) or gotcha note"
              value={promoteBody}
              projectRoot={projectRoot}
              context={`Slug: ${promoteSlug || "(empty)"}\nTitle: ${promoteTitle || "(empty)"}`}
              onSuggest={setPromoteBody}
            >
              <textarea
                className="sa-textarea"
                placeholder="Markdown decision or gotcha..."
                value={promoteBody}
                onChange={(e) => setPromoteBody(e.target.value)}
              />
            </WandField>
            <div>
              <button type="button" className="sa-btn-primary sa-btn-sm" onClick={() => void handlePromote()}>
                Save Markdown to Repo
              </button>
            </div>
          </div>
        )}

        {displayMode === "graph" ? (
          <div className="sa-graph-canvas">
            <div className="sa-graph-overlay-top">
              <span className="sa-graph-pill">
                <span className="sa-dot ok" />
                <span>Git-synced · {graph.nodes.length} nodes · {graph.edges.length} edges</span>
              </span>
              <span className="sa-graph-pill sa-mono">Hybrid Vector + Graph · FTS5</span>
            </div>
            <svg
              className="sa-graph-svg"
              viewBox={bounds.viewBox}
              style={{ transform: `scale(${zoom})` }}
              aria-label="Knowledge Graph"
            >
              {graph.edges
                .map((edge, idx) => ({
                  edge,
                  idx,
                  hi: Boolean(selectedNode && (edge.from === selectedNode.id || edge.to === selectedNode.id)),
                }))
                .sort((a, b) => Number(a.hi) - Number(b.hi))
                .map(({ edge, idx, hi }) => {
                  const a = positions[edge.from];
                  const b = positions[edge.to];
                  if (!a || !b) return null;
                  const x1 = a.x + a.width / 2;
                  const y1 = a.y + a.height / 2;
                  const x2 = b.x + b.width / 2;
                  const y2 = b.y + b.height / 2;
                  const showLabel = hi || graph.edges.length <= 12;
                  return (
                    <g key={idx}>
                      <line x1={x1} y1={y1} x2={x2} y2={y2} className={`sa-g-edge${hi ? " hi" : ""}`} />
                      {showLabel && (
                        <text x={(x1 + x2) / 2} y={(y1 + y2) / 2 - 4} className={`sa-g-edge-label${hi ? " hi" : ""}`}>
                          {edge.relation}
                        </text>
                      )}
                    </g>
                  );
                })}
              {graph.nodes.map((node) => {
                const pos = positions[node.id];
                if (!pos) return null;
                const selected = selectedNode?.id === node.id;
                return (
                  <g
                    key={node.id}
                    className={`sa-g-node${selected ? " selected" : ""}`}
                    onClick={() => setSelectedId(node.id)}
                  >
                    <rect x={pos.x} y={pos.y} width={pos.width} height={pos.height} rx={9} />
                    <text x={pos.x + 10} y={pos.y + 17} className="sa-g-node-type">
                      {node.node_type} · {node.score.toFixed(2)}
                    </text>
                    <text x={pos.x + 10} y={pos.y + 33} className="sa-g-node-title">
                      {node.title.length > 20 ? `${node.title.slice(0, 19)}…` : node.title}
                    </text>
                  </g>
                );
              })}
            </svg>
            <div className="sa-graph-zoom">
              <button type="button" className="sa-btn-ghost sa-btn-sm" aria-label="Zoom in" onClick={() => setZoom((z) => Math.min(1.4, z + 0.1))}>+</button>
              <button type="button" className="sa-btn-ghost sa-btn-sm" aria-label="Zoom out" onClick={() => setZoom((z) => Math.max(0.7, z - 0.1))}>−</button>
              <button type="button" className="sa-btn-ghost sa-btn-sm" onClick={() => setZoom(1)}>Fit</button>
            </div>
          </div>
        ) : (
          <div className="sa-settings-main">
            {selectedNode ? (
              <div className="sa-settings-inner">
                <div className="sa-settings-group-head">
                  <div className="sa-doc-h1">{selectedNode.title}</div>
                  <span className="sa-chip ok">Vector + Graph indexed</span>
                </div>
                <span className="sa-setting-desc sa-mono">{selectedNode.rel_path}</span>
                <pre className="sa-code-pre">{selectedNode.body}</pre>
              </div>
            ) : (
              <div className="sa-setting-desc">Select a node to read its Markdown.</div>
            )}
          </div>
        )}
      </main>

      <aside className="sa-inspector">
        <div className="sa-inspector-tabs">
          <span className="sa-tab active">Node Inspector</span>
        </div>
        <div className="sa-inspector-body">
          {selectedNode ? (
            <>
              <div className="sa-settings-group-head">
                <strong style={{ fontSize: 13.5 }}>{selectedNode.title}</strong>
                <span className="sa-chip accent">{selectedNode.node_type}</span>
              </div>
              <div className="sa-setting-desc sa-mono">{selectedNode.rel_path}</div>
              <div className="sa-setting-desc">{selectedNode.summary}</div>
              <div>
                <div className="sa-subnav-sub" style={{ marginTop: 4, marginBottom: 6 }}>Graph Relations (1-hop · {selectedEdges.length})</div>
                {selectedEdges.map((e, i) => {
                  const targetId = e.from === selectedNode.id ? e.to : e.from;
                  const targetNode = graph.nodes.find((n) => n.id === targetId);
                  return (
                    <div key={i} className="sa-kv-row">
                      <span style={{ fontSize: 12, overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap" }}>
                        <code className="sa-mono" style={{ fontSize: 11, color: "var(--sa-ink-secondary)" }}>{e.relation}</code>{" "}
                        → {targetNode?.title ?? targetId}
                      </span>
                      {targetNode && (
                        <span className="sa-subnav-sub sa-mono" style={{ flexShrink: 0 }}>
                          {targetNode.score.toFixed(2)}
                        </span>
                      )}
                    </div>
                  );
                })}
              </div>
              <div style={{ display: "flex", gap: 8 }}>
                <button type="button" className="sa-btn-primary sa-btn-sm" onClick={() => setDisplayMode("doc")}>
                  Open Markdown
                </button>
                <button
                  type="button"
                  className="sa-btn-secondary sa-btn-sm"
                  onClick={() =>
                    onCiteInChat(`Reference ${selectedNode.node_type} (${selectedNode.rel_path}):\n${selectedNode.summary}`)
                  }
                >
                  Cite in Chat
                </button>
              </div>
            </>
          ) : (
            <div className="sa-subnav-sub">Select a node in the graph to inspect its relations.</div>
          )}
        </div>
      </aside>
    </div>
  );
}
