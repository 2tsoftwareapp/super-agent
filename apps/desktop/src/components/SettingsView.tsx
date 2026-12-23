import { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { Button } from "@astryxdesign/core/Button";
import { Text } from "@astryxdesign/core/Text";
import { VStack } from "@astryxdesign/core/VStack";
import { HStack } from "@astryxdesign/core/HStack";
import { CustomSelect, type SelectOption } from "./CustomSelect";
import { useAppToast } from "../lib/toast";
import type {
  AgentsConfig,
  BuiltinMcpStatus,
  ExternalMcpStatus,
  ForgeInfo,
  HandshakeResult,
  SkillDef,
  WorkflowDef,
  WorktreeInfo,
} from "../types";

type SettingsSection = "acp" | "providers" | "mcp" | "forge" | "guards" | "knowledge" | "workflows";

export function SettingsView({
  projectRoot,
  onOpenProviderSetup,
}: {
  projectRoot: string | null;
  onOpenProviderSetup: () => void;
}) {
  const toast = useAppToast();
  const [section, setSection] = useState<SettingsSection>("acp");
  const [config, setConfig] = useState<AgentsConfig | null>(null);
  const [skills, setSkills] = useState<SkillDef[]>([]);
  const [workflows, setWorkflows] = useState<WorkflowDef[]>([]);
  const [mcpStatus, setMcpStatus] = useState<BuiltinMcpStatus | null>(null);
  const [externalMcp, setExternalMcp] = useState<ExternalMcpStatus[]>([]);
  const [forgeInfo, setForgeInfo] = useState<ForgeInfo | null>(null);
  const [worktrees, setWorktrees] = useState<WorktreeInfo[]>([]);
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
    if (projectRoot) {
      invoke<ForgeInfo>("detect_forge", { projectRoot })
        .then(setForgeInfo)
        .catch(() => {});
      invoke<WorktreeInfo[]>("list_worktrees", { projectRoot })
        .then(setWorktrees)
        .catch(() => {});
    }
  }, [projectRoot, toast]);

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
          <Text type="body" weight="semibold">Settings</Text>
          <Text type="supporting" size="xsm" color="secondary">Local</Text>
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
            <VStack gap={1}>
              <Text type="large" weight="semibold">ACP Agents & Profiles</Text>
              <Text type="supporting" size="sm" color="secondary">
                Stored locally in ~/.config/super-agent/agents.yaml. Repo YAML workflows reference abstract role profiles.
              </Text>
            </VStack>

            <section className="sa-settings-group">
              <div className="sa-settings-group-head">
                <Text type="body" weight="semibold">Registered ACP Agents</Text>
                <Button
                  label="Refresh CLIs"
                  size="sm"
                  variant="secondary"
                  clickAction={() => {
                    invoke<AgentsConfig>("get_agents_config").then((c) => {
                      setConfig(c);
                      toast.success("Refreshed", "Scanned PATH for installed ACP CLIs");
                    });
                  }}
                />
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
                      <Button
                        label={
                          testingId === agent.id
                            ? "Testing..."
                            : res?.ok
                              ? `OK · ${res.latency_ms}ms`
                              : "Test ACP"
                        }
                        size="sm"
                        variant="secondary"
                        isLoading={testingId === agent.id}
                        clickAction={() => void runHandshake(agent.id)}
                      />
                    </div>
                  );
                })}
              </div>
            </section>

            <section className="sa-settings-group">
              <div className="sa-settings-group-head">
                <Text type="body" weight="semibold">Role Profile Mapping</Text>
                <Text type="supporting" size="xsm" color="secondary">Repo YAML → Local ACP</Text>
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
          </div>
        )}

        {section === "providers" && (
          <div className="sa-settings-inner">
            <VStack gap={1}>
              <Text type="large" weight="semibold">Providers & Embeddings</Text>
              <Text type="supporting" size="sm" color="secondary">
                API keys stay local in ~/.config/super-agent/credentials.json for the Built-in ACP Adapter and semantic vector embeddings.
              </Text>
            </VStack>
            <section className="sa-settings-group">
              <div className="sa-settings-surface">
                <div className="sa-setting-row">
                  <div className="sa-setting-meta">
                    <span className="sa-setting-name">Provider Credentials & Embedding Overrides</span>
                    <span className="sa-setting-desc">Configure Anthropic, OpenAI, OpenRouter, Gemini and embedding model overrides.</span>
                  </div>
                  <Button label="Open Provider Setup" size="sm" variant="primary" clickAction={onOpenProviderSetup} />
                </div>
              </div>
            </section>
          </div>
        )}

        {section === "mcp" && (
          <div className="sa-settings-inner">
            <VStack gap={1}>
              <Text type="large" weight="semibold">MCP Servers</Text>
              <Text type="supporting" size="sm" color="secondary">
                Injected automatically into ACP sessions. External servers are declared in .super-agent/mcp.json without secrets.
              </Text>
            </VStack>
            <section className="sa-settings-group">
              <Text type="body" weight="semibold">Built-in Super Agent MCP</Text>
              <div className="sa-settings-surface">
                <div className="sa-setting-row">
                  <div className="sa-setting-meta">
                    <span className="sa-setting-name">
                      <span className={`sa-dot ${mcpStatus?.running ? "ok" : "muted"}`} />
                      <span>{mcpStatus?.transport ?? "Loopback Streamable HTTP"}</span>
                    </span>
                    <span className="sa-setting-desc sa-mono">{mcpStatus?.endpoint ?? "127.0.0.1"}</span>
                  </div>
                  <HStack gap={1}>
                    {(mcpStatus?.tool_groups ?? []).map((g) => (
                      <span key={g} className="sa-chip">{g}</span>
                    ))}
                  </HStack>
                </div>
              </div>
            </section>
            <section className="sa-settings-group">
              <Text type="body" weight="semibold">External MCP (.super-agent/mcp.json)</Text>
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
                      <span className="sa-chip">{srv.ready ? "Ready" : "Missing env"}</span>
                    </div>
                  ))
                )}
              </div>
            </section>
          </div>
        )}

        {section === "forge" && (
          <div className="sa-settings-inner">
            <VStack gap={1}>
              <Text type="large" weight="semibold">GitHub & GitLab Forge</Text>
              <Text type="supporting" size="sm" color="secondary">
                Reuses local gh / glab CLI authentication (including SSO & self-hosted GitLab).
              </Text>
            </VStack>
            <section className="sa-settings-group">
              <Text type="body" weight="semibold">Detected Remote</Text>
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
                  <span className="sa-chip">{forgeInfo?.cli_available ? "CLI Ready" : "CLI Missing"}</span>
                </div>
              </div>
            </section>
            <section className="sa-settings-group">
              <Text type="body" weight="semibold">Active Git Worktrees ({worktrees.length})</Text>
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
            <VStack gap={1}>
              <Text type="large" weight="semibold">Guards, Gates & Worktrees</Text>
              <Text type="supporting" size="sm" color="secondary">
                Structural guardrails enforced by the Rust ACP Host regardless of which external or built-in agent runs.
              </Text>
            </VStack>
            <section className="sa-settings-group">
              <Text type="body" weight="semibold">Strict Host Guard</Text>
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
              <Text type="body" weight="semibold">Git Worktrees</Text>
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
            <VStack gap={1}>
              <Text type="large" weight="semibold">Knowledge Graph & Vector Index</Text>
              <Text type="supporting" size="sm" color="secondary">
                Indexes Git-first Markdown (.super-agent/memory/ and specs/) into a local entity graph with cosine vector search, or connects to an external Neo4j Bolt URI.
              </Text>
            </VStack>
            <section className="sa-settings-group">
              <Text type="body" weight="semibold">Storage & Retrieval</Text>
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
                    <input
                      className="sa-kb-input sa-mono"
                      style={{ flex: "0 0 220px", width: 220 }}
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
                    style={{ flex: "0 0 84px", width: 84, textAlign: "right" }}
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
                    <span className="sa-setting-name">Rebuild Knowledge Index</span>
                    <span className="sa-setting-desc">Re-scan .super-agent/memory/ and specs/ right now.</span>
                  </div>
                  <Button
                    label="Rebuild Index"
                    size="sm"
                    variant="primary"
                    clickAction={() => {
                      if (!projectRoot) return;
                      invoke("get_knowledge_graph", { projectRoot })
                        .then(() => toast.success("Index rebuilt", "Knowledge graph & vector index updated"))
                        .catch((err) => toast.error("Rebuild failed", String(err)));
                    }}
                  />
                </div>
              </div>
            </section>
          </div>
        )}

        {section === "workflows" && (
          <div className="sa-settings-inner">
            <VStack gap={1}>
              <Text type="large" weight="semibold">Skills & YAML Workflows</Text>
              <Text type="supporting" size="sm" color="secondary">
                Loaded from built-ins + repo .super-agent/skills/ and .super-agent/workflows/ (zero-config by default).
              </Text>
            </VStack>

            <section className="sa-settings-group">
              <Text type="body" weight="semibold">YAML Workflows ({workflows.length})</Text>
              <div className="sa-settings-surface">
                {workflows.map((wf) => (
                  <div key={wf.id} className="sa-setting-row">
                    <div className="sa-setting-meta">
                      <span className="sa-setting-name">{wf.name} <span className="sa-chip">{wf.source}</span></span>
                      <span className="sa-setting-desc">{wf.description} ({wf.steps.length} steps)</span>
                    </div>
                    <HStack gap={1}>
                      {Object.keys(wf.presets).map((p) => (
                        <span key={p} className="sa-chip">{p}</span>
                      ))}
                    </HStack>
                  </div>
                ))}
              </div>
            </section>

            <section className="sa-settings-group">
              <Text type="body" weight="semibold">Core & Repo Skills ({skills.length})</Text>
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
