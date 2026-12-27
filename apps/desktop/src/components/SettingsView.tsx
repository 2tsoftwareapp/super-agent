import { SecuritySection } from "./SecuritySection";
import { StorageSection } from "./StorageSection";
import { useEffect, useState } from "react";
import { rpc as invoke } from "../lib/daemon";
import { WAND_AGENT_KEY, WAND_FOLLOW_CHAT } from "./WandField";
import { CustomSelect, type SelectOption } from "./CustomSelect";
import { useAppToast } from "../lib/toast";
import { useKeyStatus } from "../lib/providerKeys";
import { StepPresets } from "./StepPresets";
import type {
  AgentsConfig,
  BuiltinMcpStatus,
  ExternalMcpStatus,
  ForgeInfo,
  ForgePreferences,
  HandshakeResult,
  KnowledgeGraph,
  McpPreferences,
  SkillDef,
  WorkflowDef,
  WorktreeInfo,
} from "../types";

const DEFAULT_MCP_PREFS: McpPreferences = {
  transport: "loopback-http-shim",
  enable_lsp_code_search: true,
  enable_knowledge_memory: true,
};

const DEFAULT_FORGE_PREFS: ForgePreferences = {
  gitlab_host: null,
  fetch_interval: "60s",
  auto_open_draft_pr: true,
  checklist_signoff_target: "pr-review-body",
};

type SettingsSection = "acp" | "providers" | "mcp" | "forge" | "guards" | "knowledge" | "workflows";

export function SettingsView({
  projectRoot,
  onOpenProviderSetup,
}: {
  projectRoot: string | null;
  onOpenProviderSetup: () => void;
}) {
  const toast = useAppToast();
  const keyStatus = useKeyStatus();
  const [section, setSection] = useState<SettingsSection>("acp");
  const [config, setConfig] = useState<AgentsConfig | null>(null);
  const [wandAgent, setWandAgent] = useState(() => localStorage.getItem(WAND_AGENT_KEY) ?? WAND_FOLLOW_CHAT);
  const [skills, setSkills] = useState<SkillDef[]>([]);
  const [workflows, setWorkflows] = useState<WorkflowDef[]>([]);
  const [mcpStatus, setMcpStatus] = useState<BuiltinMcpStatus | null>(null);
  const [externalMcp, setExternalMcp] = useState<ExternalMcpStatus[]>([]);
  const [forgeInfo, setForgeInfo] = useState<ForgeInfo | null>(null);
  const [worktrees, setWorktrees] = useState<WorktreeInfo[]>([]);
  const [kbStats, setKbStats] = useState<{ nodes: number; edges: number } | null>(null);
  const [embedProvider, setEmbedProvider] = useState<string>("");
  const [embedModel, setEmbedModel] = useState<string>("text-embedding-3-small");
  const [testingId, setTestingId] = useState<string | null>(null);
  const [testResults, setTestResults] = useState<Record<string, HandshakeResult>>({});

  useEffect(() => {
    invoke<AgentsConfig>("get_agents_config")
      .then(setConfig)
      .catch((e) => toast.error("Failed to load agents.yaml", String(e)));
    invoke<SkillDef[]>("list_skills", { projectRoot })
      .then(setSkills)
      .catch(() => {});
    invoke<WorkflowDef[]>("list_workflows", { projectRoot })
      .then(setWorkflows)
      .catch(() => {});
    invoke<BuiltinMcpStatus>("get_mcp_status")
      .then(setMcpStatus)
      .catch(() => {});
    invoke<ExternalMcpStatus[]>("list_external_mcp", { projectRoot })
      .then(setExternalMcp)
      .catch(() => {});
    invoke<{ provider_id?: string | null; model?: string | null }>("get_embedding_settings")
      .then((s) => {
        setEmbedProvider(s?.provider_id ?? "");
        setEmbedModel(s?.model ?? "text-embedding-3-small");
      })
      .catch(() => {});
    if (projectRoot) {
      invoke<ForgeInfo>("detect_forge", { projectRoot })
        .then(setForgeInfo)
        .catch(() => {});
      invoke<WorktreeInfo[]>("list_worktrees", { projectRoot })
        .then(setWorktrees)
        .catch(() => {});
      invoke<KnowledgeGraph>("get_knowledge_graph", { projectRoot })
        .then((g) => setKbStats({ nodes: g.nodes.length, edges: g.edges.length }))
        .catch(() => setKbStats(null));
    }
  }, [projectRoot, toast]);

  const mcpPrefs = config?.mcp ?? DEFAULT_MCP_PREFS;
  const forgePrefs = config?.forge ?? DEFAULT_FORGE_PREFS;

  const persistConfig = async (next: AgentsConfig, msg: string) => {
    setConfig(next);
    try {
      await invoke("save_agents_config", { config: next });
      toast.success("Saved", msg);
    } catch (e) {
      toast.error("Save failed", String(e));
    }
  };

  const runHandshake = async (agentId: string) => {
    setTestingId(agentId);
    try {
      const res = await invoke<HandshakeResult>("test_acp_agent", { agentId });
      setTestResults((prev) => ({ ...prev, [agentId]: res }));
      if (res.ok) toast.success("ACP Ready", res.detail);
      else toast.error("ACP Handshake Failed", res.detail);
    } catch (e) {
      toast.error("ACP Test Error", String(e));
    } finally {
      setTestingId(null);
    }
  };

  const agentOptions: SelectOption[] = (config?.agents ?? []).map((a) => ({
    value: a.id,
    label: a.display,
    sub: a.kind === "builtin" ? "In-process ACP adapter" : `${a.command ?? ""} ${a.args.join(" ")}`.trim(),
    dot: a.detected ? "ok" : "muted",
  }));

  const worktreeOptions: SelectOption[] = [
    { value: "on-demand", label: "On-demand (Parallel & PR)", sub: "Saves disk & build time" },
    { value: "always", label: "Always per Task", sub: "Full isolation for every workflow" },
    { value: "disabled", label: "Disabled", sub: "Run directly on current checkout" },
  ];

  const kbBackendOptions: SelectOption[] = [
    { value: "local", label: "Embedded Local Graph (SQLite)", sub: "Zero-server · Vector + Graph + FTS5" },
    { value: "neo4j", label: "External Neo4j (Bolt + Vector)", sub: "Shared team Neo4j instance" },
  ];

  const embedProviderOptions: SelectOption[] = [
    { value: "", label: "Automatic", sub: "Uses first configured embedding-capable provider" },
    { value: "openai", label: "OpenAI", sub: "text-embedding-3-small" },
    { value: "openrouter", label: "OpenRouter", sub: "openai/text-embedding-3-small" },
    { value: "gemini", label: "Gemini", sub: "text-embedding-004" },
  ];

  const mcpTransportOptions: SelectOption[] = [
    { value: "loopback-http-shim", label: "Loopback HTTP + stdio shim", sub: "Shares warm LSP & SQLite (Recommended)" },
    { value: "loopback-http", label: "Loopback HTTP only", sub: "Streamable HTTP 127.0.0.1" },
  ];

  const fetchIntervalOptions: SelectOption[] = [
    { value: "60s", label: "Every 60s", sub: "Recommended for active teams" },
    { value: "180s", label: "Every 3m", sub: "Lower network usage" },
    { value: "manual", label: "Manual only", sub: "Only fetch on Sync click" },
  ];

  const checklistTargetOptions: SelectOption[] = [
    { value: "pr-review-body", label: "PR Review Body", sub: "Zero extra commits, no CI re-run" },
    { value: "pr-comment", label: "PR Comment", sub: "Appends structured sign-off comment" },
  ];

  const runtimeNav: Array<{ id: SettingsSection; title: string; sub: string }> = [
    { id: "acp", title: "ACP Agents & Profiles", sub: "Claude, Codex, Gemini, Built-in" },
    { id: "providers", title: "Providers & Embeddings", sub: "API keys & vector model" },
    { id: "mcp", title: "MCP Servers", sub: `Built-in + ${externalMcp.length} external` },
  ];

  const teamNav: Array<{ id: SettingsSection; title: string; sub: string }> = [
    { id: "forge", title: "GitHub & GitLab Forge", sub: forgeInfo ? `${forgeInfo.kind} · ${worktrees.length} worktree(s)` : "gh / glab CLI" },
    { id: "guards", title: "Guards, Gates & Worktrees", sub: "Host Guard, CODEOWNERS, cache" },
    { id: "knowledge", title: "Knowledge Graph & Vector", sub: config?.knowledge?.backend === "neo4j" ? "Neo4j Bolt" : "Embedded Local Graph" },
    { id: "workflows", title: "Skills & YAML Workflows", sub: `${skills.length} skills · ${workflows.length} workflows` },
  ];

  return (
    <div className="sa-settings-shell">
      <aside className="sa-subnav" aria-label="Settings sections">
        <div className="sa-subnav-head">
          <span className="sa-subnav-head-title">Settings</span>
          <span className="sa-subnav-sub">Machine-local</span>
        </div>
        <div className="sa-subnav-group">
          <div className="sa-nav-label"><span>Runtime</span></div>
          {runtimeNav.map((item) => (
            <button
              key={item.id}
              type="button"
              className={`sa-subnav-row${section === item.id ? " active" : ""}`}
              onClick={() => setSection(item.id)}
            >
              <span className="sa-subnav-title">{item.title}</span>
              <span className="sa-subnav-sub">{item.sub}</span>
            </button>
          ))}
          <div className="sa-nav-label" style={{ marginTop: 12 }}><span>Team &amp; Safety</span></div>
          {teamNav.map((item) => (
            <button
              key={item.id}
              type="button"
              className={`sa-subnav-row${section === item.id ? " active" : ""}`}
              onClick={() => setSection(item.id)}
            >
              <span className="sa-subnav-title">{item.title}</span>
              <span className="sa-subnav-sub">{item.sub}</span>
            </button>
          ))}
        </div>
      </aside>

      <main className="sa-settings-main">
        {section === "acp" && config && (
          <div className="sa-settings-inner">
            <div style={{ display: "flex", flexDirection: "column", gap: 4 }}>
              <h1 className="sa-doc-h1">ACP Agents & Profiles</h1>
              <p className="sa-setting-desc">
                Stored locally in ~/.config/super-agent/agents.yaml. Repo YAML workflows reference abstract role profiles.
              </p>
            </div>

            <section className="sa-settings-group">
              <div className="sa-settings-group-head">
                <h2 className="sa-doc-h2">Registered ACP Agents</h2>
                <button type="button" className={"sa-btn-secondary sa-btn-sm"} onClick={() => {
                    invoke<AgentsConfig>("get_agents_config").then((c) => {
                      setConfig(c);
                      toast.success("Refreshed", "Scanned PATH for installed ACP CLIs");
                    });
                  }}>Refresh CLIs</button>
              </div>
              <div className="sa-settings-surface">
                {config.agents.map((agent) => {
                  const res = testResults[agent.id];
                  return (
                    <div key={agent.id} className="sa-setting-row">
                      <div className="sa-setting-meta">
                        <span className="sa-setting-name">
                          <span className={`sa-dot ${agent.detected ? "ok" : "muted"}`} />
                          <span>{agent.display}</span>
                        </span>
                        <span className="sa-setting-desc">
                          {res
                            ? res.detail
                            : agent.kind === "builtin"
                              ? "In-process ACP adapter (wraps agent-loop + providers)"
                              : `${agent.command ?? ""} ${agent.args.join(" ")} · ${agent.detected ? "Detected on PATH" : "Not found on PATH"}`}
                        </span>
                      </div>
                      <button
                        type="button"
                        className="sa-btn-secondary sa-btn-sm"
                        disabled={testingId === agent.id}
                        onClick={() => void runHandshake(agent.id)}
                      >
                        {testingId === agent.id
                          ? "Testing..."
                          : res?.ok
                            ? `OK · ${res.latency_ms}ms`
                            : "Test ACP"}
                      </button>
                    </div>
                  );
                })}
              </div>
            </section>

            <section className="sa-settings-group">
              <div className="sa-settings-group-head">
                <h2 className="sa-doc-h2">Magic wand</h2>
                <span className="sa-subnav-sub">AI suggestions in inputs</span>
              </div>
              <div className="sa-settings-surface">
                <div className="sa-setting-row">
                  <div className="sa-setting-meta">
                    <span className="sa-setting-name">Suggestion agent</span>
                    <span className="sa-setting-desc">
                      Which agent drafts text when you press the wand. “Same as chat” follows the composer’s agent and model.
                    </span>
                  </div>
                  <CustomSelect
                    ariaLabel="Magic wand agent"
                    value={wandAgent}
                    options={[
                      { value: WAND_FOLLOW_CHAT, label: "Same as chat", sub: "Agent and model from the composer" },
                      ...agentOptions,
                    ]}
                    onChange={(id) => {
                      localStorage.setItem(WAND_AGENT_KEY, id);
                      setWandAgent(id);
                    }}
                  />
                </div>
              </div>
            </section>

            <section className="sa-settings-group">
              <div className="sa-settings-group-head">
                <h2 className="sa-doc-h2">Role Profile Mapping</h2>
                <span className="sa-subnav-sub">Repo YAML → Local ACP</span>
              </div>
              <div className="sa-settings-surface">
                {Object.entries(config.profiles).map(([role, target]) => (
                  <div key={role} className="sa-setting-row">
                    <div className="sa-setting-meta">
                      <span className="sa-setting-name sa-mono">{role}</span>
                      <span className="sa-setting-desc">Default mode: {target.mode ?? "standard"}</span>
                    </div>
                    <CustomSelect
                      ariaLabel={`ACP agent for ${role}`}
                      value={target.agent_id}
                      options={agentOptions}
                      onChange={(agentId) => {
                        const next: AgentsConfig = {
                          ...config,
                          profiles: {
                            ...config.profiles,
                            [role]: { ...target, agent_id: agentId },
                          },
                        };
                        void persistConfig(next, `Mapped profile "${role}" → ${agentId}`);
                      }}
                    />
                  </div>
                ))}
              </div>
            </section>

            <StepPresets config={config} onSave={(next, message) => void persistConfig(next, message)} />
          </div>
        )}

        {section === "providers" && (
          <div className="sa-settings-inner">
            <div style={{ display: "flex", flexDirection: "column", gap: 4 }}>
              <h1 className="sa-doc-h1">Providers & Embeddings</h1>
              <p className="sa-setting-desc">
                API keys stay local, in the OS keyring (or ~/.config/super-agent/credentials.json when no keyring is available), for the Built-in ACP Adapter and semantic vector embeddings.
              </p>
            </div>
            <section className="sa-settings-group">
              <div className="sa-settings-group-head">
                <h2 className="sa-doc-h2">Credentials</h2>
                <button type="button" className={"sa-btn-secondary sa-btn-sm"} onClick={onOpenProviderSetup}>Manage All Keys</button>
              </div>
              <div className="sa-settings-surface">
                {(
                  [
                    ["anthropic", "Anthropic", "Fallback env: ANTHROPIC_API_KEY"],
                    ["openai", "OpenAI", "Built-in ACP & Vector Embeddings"],
                    ["openrouter", "OpenRouter", "Meta-provider across all models"],
                    ["gemini", "Gemini", "Google AI Studio & Embeddings"],
                  ] as const
                ).map(([id, name, desc]) => {
                  const configured = Boolean(keyStatus[id]);
                  return (
                    <div key={id} className="sa-setting-row">
                      <div className="sa-setting-meta">
                        <span className="sa-setting-name">
                          <span className={`sa-dot ${configured ? "ok" : "muted"}`} />
                          <span>{name}</span>
                        </span>
                        <span className="sa-setting-desc">{desc}</span>
                      </div>
                      <div style={{ display: "flex", alignItems: "center", gap: 8 }}>
                        <span className="sa-chip">{configured ? "Configured" : "Not set"}</span>
                        <button type="button" className={`${configured ? "secondary" : "primary" === "primary" ? "sa-btn-primary" : "sa-btn-secondary"} sa-btn-sm`} onClick={onOpenProviderSetup}>{configured ? "Update" : "Add key"}</button>
                      </div>
                    </div>
                  );
                })}
              </div>
            </section>
            <section className="sa-settings-group">
              <h2 className="sa-doc-h2">Embedding Override</h2>
              <div className="sa-settings-surface">
                <div className="sa-setting-row">
                  <div className="sa-setting-meta">
                    <span className="sa-setting-name">Embedding Provider</span>
                    <span className="sa-setting-desc">Env SUPER_AGENT_EMBEDDING_PROVIDER takes highest precedence.</span>
                  </div>
                  <CustomSelect
                    ariaLabel="Embedding provider"
                    value={embedProvider}
                    options={embedProviderOptions}
                    onChange={(nextProvider) => {
                      setEmbedProvider(nextProvider);
                      invoke("save_embedding_settings", {
                        providerId: nextProvider || null,
                        model: embedModel.trim() || null,
                      })
                        .then(() => toast.success("Saved", "Updated embedding provider"))
                        .catch((err) => toast.error("Save failed", String(err)));
                    }}
                  />
                </div>
                <div className="sa-setting-row">
                  <div className="sa-setting-meta">
                    <span className="sa-setting-name">Embedding Model</span>
                    <span className="sa-setting-desc">Env SUPER_AGENT_EMBEDDING_MODEL override.</span>
                  </div>
                  <input
                    className="sa-kb-input sa-mono"
                    value={embedModel}
                    onChange={(e) => setEmbedModel(e.target.value)}
                    onBlur={() => {
                      invoke("save_embedding_settings", {
                        providerId: embedProvider || null,
                        model: embedModel.trim() || null,
                      })
                        .then(() => toast.success("Saved", "Updated embedding model"))
                        .catch((err) => toast.error("Save failed", String(err)));
                    }}
                  />
                </div>
              </div>
            </section>
          </div>
        )}

        {section === "mcp" && (
          <div className="sa-settings-inner">
            <div style={{ display: "flex", flexDirection: "column", gap: 4 }}>
              <h1 className="sa-doc-h1">MCP Servers</h1>
              <p className="sa-setting-desc">
                Injected automatically into ACP sessions. External servers are declared in .super-agent/mcp.json without secrets.
              </p>
            </div>
            <section className="sa-settings-group">
              <div className="sa-settings-group-head">
                <h2 className="sa-doc-h2">Built-in Super Agent MCP</h2>
                <span className="sa-status-inline">
                  <span className={`sa-dot ${mcpStatus?.running ? "ok" : "muted"}`} />
                  <span className="sa-mono">{mcpStatus?.endpoint ?? "127.0.0.1"}</span>
                </span>
              </div>
              <div className="sa-settings-surface">
                <div className="sa-setting-row">
                  <div className="sa-setting-meta">
                    <span className="sa-setting-name">Transport</span>
                    <span className="sa-setting-desc">In-process Loopback Streamable HTTP + per-session bearer token</span>
                  </div>
                  <CustomSelect
                    ariaLabel="Built-in MCP transport"
                    value={mcpPrefs.transport}
                    options={mcpTransportOptions}
                    onChange={(transport) => {
                      if (!config) return;
                      void persistConfig({ ...config, mcp: { ...mcpPrefs, transport } }, "Updated MCP transport");
                    }}
                  />
                </div>
                <div className="sa-setting-row">
                  <div className="sa-setting-meta">
                    <span className="sa-setting-name">LSP &amp; Hybrid Code Search</span>
                    <span className="sa-setting-desc">Share warm rust-analyzer / tsserver / pyright across ACP sessions.</span>
                  </div>
                  <label className="sa-switch">
                    <input
                      type="checkbox"
                      checked={mcpPrefs.enable_lsp_code_search}
                      onChange={(e) => {
                        if (!config) return;
                        void persistConfig(
                          { ...config, mcp: { ...mcpPrefs, enable_lsp_code_search: e.target.checked } },
                          "Updated LSP & Code Search MCP exposure",
                        );
                      }}
                    />
                    <span className="sa-slider" />
                  </label>
                </div>
                <div className="sa-setting-row">
                  <div className="sa-setting-meta">
                    <span className="sa-setting-name">Knowledge Graph &amp; Memory</span>
                    <span className="sa-setting-desc">Expose graph_search, memory_read, and memory_propose to ACP agents.</span>
                  </div>
                  <label className="sa-switch">
                    <input
                      type="checkbox"
                      checked={mcpPrefs.enable_knowledge_memory}
                      onChange={(e) => {
                        if (!config) return;
                        void persistConfig(
                          { ...config, mcp: { ...mcpPrefs, enable_knowledge_memory: e.target.checked } },
                          "Updated Knowledge & Memory MCP exposure",
                        );
                      }}
                    />
                    <span className="sa-slider" />
                  </label>
                </div>
              </div>
            </section>
            <section className="sa-settings-group">
              <div className="sa-settings-group-head">
                <h2 className="sa-doc-h2">External MCP (.super-agent/mcp.json)</h2>
                <button type="button" className={"sa-btn-secondary sa-btn-sm"} onClick={() => {
                    invoke<ExternalMcpStatus[]>("list_external_mcp", { projectRoot })
                      .then((list) => {
                        setExternalMcp(list);
                        toast.success("Reloaded", `Loaded ${list.length} external MCP server(s)`);
                      })
                      .catch((err) => toast.error("Reload failed", String(err)));
                  }}>Reload</button>
              </div>
              <div className="sa-settings-surface">
                {externalMcp.length === 0 ? (
                  <div className="sa-setting-row">
                    <span className="sa-setting-desc">No external MCP servers configured in .super-agent/mcp.json.</span>
                  </div>
                ) : (
                  externalMcp.map((srv) => (
                    <div key={srv.name} className="sa-setting-row">
                      <div className="sa-setting-meta">
                        <span className="sa-setting-name">
                          <span className={`sa-dot ${srv.ready ? "ok" : "warn"}`} />
                          <span>{srv.name}</span>
                        </span>
                        <span className="sa-setting-desc">
                          {srv.transport} · policy: {srv.policy}
                          {srv.missing_env.length > 0 ? ` · missing env: ${srv.missing_env.join(", ")}` : ""}
                        </span>
                      </div>
                      <button type="button" className={`${srv.ready ? "secondary" : "primary" === "primary" ? "sa-btn-primary" : "sa-btn-secondary"} sa-btn-sm`} onClick={() => {
                          if (srv.ready) {
                            toast.success(srv.name, `Transport: ${srv.transport} · Policy: ${srv.policy}`);
                          } else {
                            toast.info("Environment variable required", `Export ${srv.missing_env.join(", ")} in your local shell or keychain`);
                          }
                        }}>{srv.ready ? "Inspect" : "Set secret"}</button>
                    </div>
                  ))
                )}
              </div>
            </section>
          </div>
        )}

        {section === "forge" && (
          <div className="sa-settings-inner">
            <div style={{ display: "flex", flexDirection: "column", gap: 4 }}>
              <h1 className="sa-doc-h1">GitHub & GitLab Forge</h1>
              <p className="sa-setting-desc">
                Reuses local gh / glab CLI authentication (including SSO & self-hosted GitLab).
              </p>
            </div>
            <section className="sa-settings-group">
              <h2 className="sa-doc-h2">Connected Forges</h2>
              <div className="sa-settings-surface">
                <div className="sa-setting-row">
                  <div className="sa-setting-meta">
                    <span className="sa-setting-name">
                      <span className={`sa-dot ${forgeInfo?.cli_available ? "ok" : "warn"}`} />
                      <span>{forgeInfo ? `${forgeInfo.kind.toUpperCase()} (${forgeInfo.host || "no remote"})` : "No project opened"}</span>
                    </span>
                    <span className="sa-setting-desc">
                      {forgeInfo?.owner ? `${forgeInfo.owner}/${forgeInfo.repo}` : "Open a Git repository to detect origin"}
                      {forgeInfo?.authenticated_user ? ` · @${forgeInfo.authenticated_user}` : ""}
                    </span>
                  </div>
                  <span className="sa-chip">{forgeInfo?.cli_available ? "Authenticated" : "CLI Missing"}</span>
                </div>
                <div className="sa-setting-row">
                  <div className="sa-setting-meta">
                    <span className="sa-setting-name">GitLab Self-Hosted URL</span>
                    <span className="sa-setting-desc">Leave blank when using gitlab.com</span>
                  </div>
                  <input
                    className="sa-kb-input sa-mono"
                    placeholder="https://gitlab.company.com"
                    value={forgePrefs.gitlab_host ?? ""}
                    onChange={(e) => {
                      if (!config) return;
                      setConfig({
                        ...config,
                        forge: { ...forgePrefs, gitlab_host: e.target.value || null },
                      });
                    }}
                    onBlur={() => {
                      if (!config) return;
                      void persistConfig(config, "Saved GitLab host");
                    }}
                  />
                </div>
              </div>
            </section>
            <section className="sa-settings-group">
              <h2 className="sa-doc-h2">Sync &amp; PR Behavior</h2>
              <div className="sa-settings-surface">
                <div className="sa-setting-row">
                  <div className="sa-setting-meta">
                    <span className="sa-setting-name">Background git fetch</span>
                    <span className="sa-setting-desc">Read-only fetch to detect spec drift and new teammate handoffs.</span>
                  </div>
                  <CustomSelect
                    ariaLabel="Background git fetch interval"
                    value={forgePrefs.fetch_interval}
                    options={fetchIntervalOptions}
                    onChange={(fetch_interval) => {
                      if (!config) return;
                      void persistConfig({ ...config, forge: { ...forgePrefs, fetch_interval } }, "Updated git fetch interval");
                    }}
                  />
                </div>
                <div className="sa-setting-row">
                  <div className="sa-setting-meta">
                    <span className="sa-setting-name">Auto-open Draft PR/MR on task start</span>
                    <span className="sa-setting-desc">Git-first signal to prevent duplicate work across teammates.</span>
                  </div>
                  <label className="sa-switch">
                    <input
                      type="checkbox"
                      checked={forgePrefs.auto_open_draft_pr}
                      onChange={(e) => {
                        if (!config) return;
                        void persistConfig(
                          { ...config, forge: { ...forgePrefs, auto_open_draft_pr: e.target.checked } },
                          "Updated auto-open Draft PR preference",
                        );
                      }}
                    />
                    <span className="sa-slider" />
                  </label>
                </div>
                <div className="sa-setting-row">
                  <div className="sa-setting-meta">
                    <span className="sa-setting-name">Reviewer Checklist Sign-off target</span>
                    <span className="sa-setting-desc">Stores checklist sign-off on Forge without reverse commits to Author's branch.</span>
                  </div>
                  <CustomSelect
                    ariaLabel="Reviewer checklist sign-off target"
                    value={forgePrefs.checklist_signoff_target}
                    options={checklistTargetOptions}
                    onChange={(checklist_signoff_target) => {
                      if (!config) return;
                      void persistConfig(
                        { ...config, forge: { ...forgePrefs, checklist_signoff_target } },
                        "Updated checklist sign-off target",
                      );
                    }}
                  />
                </div>
              </div>
            </section>
            <section className="sa-settings-group">
              <h2 className="sa-doc-h2">Active Git Worktrees ({worktrees.length})</h2>
              <div className="sa-settings-surface">
                {worktrees.length === 0 ? (
                  <div className="sa-setting-row">
                    <span className="sa-setting-desc">No worktrees detected.</span>
                  </div>
                ) : (
                  worktrees.map((wt) => (
                    <div key={wt.path} className="sa-setting-row">
                      <div className="sa-setting-meta">
                        <span className="sa-setting-name sa-mono">{wt.branch ?? "detached"}</span>
                        <span className="sa-setting-desc sa-mono">{wt.path}</span>
                      </div>
                      <span className="sa-chip">{wt.is_main ? "Main" : "Worktree"}</span>
                    </div>
                  ))
                )}
              </div>
            </section>
          </div>
        )}

        {section === "guards" && config && (
          <div className="sa-settings-inner">
            <div style={{ display: "flex", flexDirection: "column", gap: 4 }}>
              <h1 className="sa-doc-h1">Guards, Gates & Worktrees</h1>
              <p className="sa-setting-desc">
                Structural guardrails enforced by the Rust ACP Host regardless of which external or built-in agent runs.
              </p>
            </div>
            <SecuritySection projectRoot={projectRoot} />
            <StorageSection />
            <section className="sa-settings-group">
              <h2 className="sa-doc-h2">Strict Host Guard</h2>
              <div className="sa-settings-surface">
                {(
                  [
                    ["acp_permission_intercept", "ACP Permission Intercept", "Require Approval UI for shell commands and out-of-scope writes."],
                    ["post_turn_diff_guard", "Post-turn Git Diff Guard (Baseline Snapshot)", "Revert unauthorized deltas created during a turn without touching pre-existing dirty edits."],
                    ["spec_drift_warning", "Spec-drift SHA256 Warning", "Warn when spec.md changes after plan.md or tasks.md were generated."],
                    ["require_distinct_reviewer", "Require Distinct Reviewer (CODEOWNERS)", "Prevent authors from self-approving Spec Gates or acceptance checklists."],
                  ] as const
                ).map(([field, title, desc]) => (
                  <div key={field} className="sa-setting-row">
                    <div className="sa-setting-meta">
                      <span className="sa-setting-name">{title}</span>
                      <span className="sa-setting-desc">{desc}</span>
                    </div>
                    <label className="sa-switch">
                      <input
                        type="checkbox"
                        checked={config.guards[field]}
                        onChange={(e) => {
                          const next: AgentsConfig = {
                            ...config,
                            guards: { ...config.guards, [field]: e.target.checked },
                          };
                          void persistConfig(next, `Updated ${title}`);
                        }}
                      />
                      <span className="sa-slider" />
                    </label>
                  </div>
                ))}
              </div>
            </section>

            <section className="sa-settings-group">
              <h2 className="sa-doc-h2">Git Worktrees</h2>
              <div className="sa-settings-surface">
                <div className="sa-setting-row">
                  <div className="sa-setting-meta">
                    <span className="sa-setting-name">Worktree Isolation Policy</span>
                    <span className="sa-setting-desc">Create isolated worktrees on-demand for parallel work and PR reviews.</span>
                  </div>
                  <CustomSelect
                    ariaLabel="Worktree isolation policy"
                    value={config.guards.worktree_policy}
                    options={worktreeOptions}
                    onChange={(worktree_policy) => {
                      const next: AgentsConfig = {
                        ...config,
                        guards: { ...config.guards, worktree_policy },
                      };
                      void persistConfig(next, `Worktree policy: ${worktree_policy}`);
                    }}
                  />
                </div>
                <div className="sa-setting-row">
                  <div className="sa-setting-meta">
                    <span className="sa-setting-name">Share Build Cache</span>
                    <span className="sa-setting-desc">Reuse CARGO_TARGET_DIR and pnpm store across worktrees of the same repo.</span>
                  </div>
                  <label className="sa-switch">
                    <input
                      type="checkbox"
                      checked={config.guards.share_build_cache}
                      onChange={(e) => {
                        const next: AgentsConfig = {
                          ...config,
                          guards: { ...config.guards, share_build_cache: e.target.checked },
                        };
                        void persistConfig(next, "Updated build cache sharing");
                      }}
                    />
                    <span className="sa-slider" />
                  </label>
                </div>
              </div>
            </section>
          </div>
        )}

        {section === "knowledge" && config && (
          <div className="sa-settings-inner">
            <div style={{ display: "flex", flexDirection: "column", gap: 4 }}>
              <h1 className="sa-doc-h1">Knowledge Graph & Vector Index</h1>
              <p className="sa-setting-desc">
                Indexes Git-first Markdown (.super-agent/memory/ and specs/) into a local entity graph with cosine vector search, or connects to an external Neo4j Bolt URI.
              </p>
            </div>
            <section className="sa-settings-group">
              <h2 className="sa-doc-h2">Storage & Retrieval</h2>
              <div className="sa-settings-surface">
                <div className="sa-setting-row">
                  <div className="sa-setting-meta">
                    <span className="sa-setting-name">Graph + Vector Backend</span>
                    <span className="sa-setting-desc">Zero-server local graph by default, or point to a shared Neo4j instance.</span>
                  </div>
                  <CustomSelect
                    ariaLabel="Knowledge graph backend"
                    value={config.knowledge.backend}
                    options={kbBackendOptions}
                    onChange={(backend) => {
                      const next: AgentsConfig = {
                        ...config,
                        knowledge: { ...config.knowledge, backend },
                      };
                      void persistConfig(next, `Knowledge backend: ${backend}`);
                    }}
                  />
                </div>
                {config.knowledge.backend === "neo4j" && (
                  <div className="sa-setting-row">
                    <div className="sa-setting-meta">
                      <span className="sa-setting-name">Neo4j Bolt URI</span>
                      <span className="sa-setting-desc">Credentials stay in machine-local storage.</span>
                    </div>
                    <div style={{ display: "flex", alignItems: "center", gap: 8 }}>
                      <input
                        className="sa-kb-input sa-mono"
                        placeholder="bolt://localhost:7687"
                        value={config.knowledge.neo4j_uri ?? ""}
                        onChange={(e) => {
                          const next: AgentsConfig = {
                            ...config,
                            knowledge: { ...config.knowledge, neo4j_uri: e.target.value || null },
                          };
                          setConfig(next);
                        }}
                        onBlur={() => void persistConfig(config, "Saved Neo4j URI")}
                      />
                      <button type="button" className={"sa-btn-secondary sa-btn-sm"} onClick={() => {
                          const uri = config.knowledge.neo4j_uri?.trim();
                          if (!uri || !/^bolt(\+s)?:\/\//.test(uri)) {
                            toast.error("Invalid Bolt URI", "Expected bolt://host:7687 or bolt+s://host:7687");
                          } else {
                            toast.success("Bolt URI Validated", `${uri} configured for Neo4j sync`);
                          }
                        }}>Test</button>
                    </div>
                  </div>
                )}
                <div className="sa-setting-row">
                  <div className="sa-setting-meta">
                    <span className="sa-setting-name">Auto-index on git pull</span>
                    <span className="sa-setting-desc">Rebuild nodes, edges, and vector chunks whenever HEAD advances.</span>
                  </div>
                    <label className="sa-switch">
                      <input
                        type="checkbox"
                        checked={config.knowledge.auto_index_on_pull}
                        onChange={(e) => {
                          const next: AgentsConfig = {
                            ...config,
                            knowledge: { ...config.knowledge, auto_index_on_pull: e.target.checked },
                          };
                          void persistConfig(next, "Updated auto-index on git pull");
                        }}
                      />
                      <span className="sa-slider" />
                    </label>
                  </div>
                <div className="sa-setting-row">
                  <div className="sa-setting-meta">
                    <span className="sa-setting-name">Vector Similarity Threshold (%)</span>
                    <span className="sa-setting-desc">Minimum cosine score (0–100) when agents call graph_search.</span>
                  </div>
                  <input
                    className="sa-kb-input sa-mono"
                    type="number"
                    min={10}
                    max={99}
                    style={{ flex: "0 0 97px", width: 97, textAlign: "right" }}
                    value={config.knowledge.similarity_threshold_pct}
                    onChange={(e) => {
                      const val = Math.min(99, Math.max(10, Number(e.target.value) || 72));
                      setConfig({
                        ...config,
                        knowledge: { ...config.knowledge, similarity_threshold_pct: val },
                      });
                    }}
                    onBlur={() => void persistConfig(config, "Saved similarity threshold")}
                  />
                </div>
                <div className="sa-setting-row">
                  <div className="sa-setting-meta">
                    <span className="sa-setting-name">Index Status</span>
                    <span className="sa-setting-desc">
                      {kbStats
                        ? `${kbStats.nodes} nodes · ${kbStats.edges} edges indexed from .super-agent/memory/ & specs/`
                        : "Re-scan .super-agent/memory/ and specs/ right now."}
                    </span>
                  </div>
                  <button type="button" className={"sa-btn-primary sa-btn-sm"} onClick={() => {
                      if (!projectRoot) return;
                      invoke<KnowledgeGraph>("get_knowledge_graph", { projectRoot })
                        .then((g) => {
                          setKbStats({ nodes: g.nodes.length, edges: g.edges.length });
                          toast.success("Index rebuilt", `${g.nodes.length} nodes · ${g.edges.length} edges indexed`);
                        })
                        .catch((err) => toast.error("Rebuild failed", String(err)));
                    }}>Rebuild Index</button>
                </div>
              </div>
            </section>
          </div>
        )}

        {section === "workflows" && (
          <div className="sa-settings-inner">
            <div style={{ display: "flex", flexDirection: "column", gap: 4 }}>
              <h1 className="sa-doc-h1">Skills & YAML Workflows</h1>
              <p className="sa-setting-desc">
                Loaded from built-ins + repo .super-agent/skills/ and .super-agent/workflows/ (zero-config by default).
              </p>
            </div>

            <section className="sa-settings-group">
              <h2 className="sa-doc-h2">YAML Workflows ({workflows.length})</h2>
              <div className="sa-settings-surface">
                {workflows.map((wf) => (
                  <div key={wf.id} className="sa-setting-row">
                    <div className="sa-setting-meta">
                      <span className="sa-setting-name">{wf.name} <span className="sa-chip">{wf.source}</span></span>
                      <span className="sa-setting-desc">{wf.description} ({wf.steps.length} steps)</span>
                    </div>
                    <div style={{ display: "flex", alignItems: "center", gap: 4 }}>
                      {Object.keys(wf.presets).map((p) => (
                        <span key={p} className="sa-chip">{p}</span>
                      ))}
                    </div>
                  </div>
                ))}
              </div>
            </section>

            <section className="sa-settings-group">
              <h2 className="sa-doc-h2">Core & Repo Skills ({skills.length})</h2>
              <div className="sa-settings-surface">
                {skills.map((sk) => (
                  <div key={sk.id} className="sa-setting-row">
                    <div className="sa-setting-meta">
                      <span className="sa-setting-name">{sk.name} <span className="sa-chip">{sk.source}</span></span>
                      <span className="sa-setting-desc">{sk.description}</span>
                    </div>
                    <span className="sa-chip">{sk.permission_profile}</span>
                  </div>
                ))}
              </div>
            </section>
          </div>
        )}
      </main>
    </div>
  );
}
