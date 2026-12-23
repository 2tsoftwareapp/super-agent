import { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { Button } from "@astryxdesign/core/Button";
import { Text } from "@astryxdesign/core/Text";
import { VStack } from "@astryxdesign/core/VStack";
import { HStack } from "@astryxdesign/core/HStack";
import { CustomSelect, type SelectOption } from "./CustomSelect";
import { useAppToast } from "../lib/toast";
import type { AgentsConfig, HandshakeResult, SkillDef, WorkflowDef } from "../types";

type SettingsSection = "acp" | "providers" | "guards" | "workflows";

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

  const navItems: Array<{ id: SettingsSection; title: string; sub: string }> = [
    { id: "acp", title: "ACP Agents & Profiles", sub: "Claude, Codex, Gemini, Built-in" },
    { id: "providers", title: "Providers & Embeddings", sub: "API keys & vector model" },
    { id: "guards", title: "Guards, Gates & Worktrees", sub: "Host Guard, CODEOWNERS, cache" },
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
          {navItems.map((item) => (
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
                        label={testingId === agent.id ? "Testing..." : "Test ACP"}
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
