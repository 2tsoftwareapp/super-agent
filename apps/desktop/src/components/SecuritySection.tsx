import { useCallback, useEffect, useState } from "react";
import { getDaemonConnection, rpc } from "../lib/daemon";
import { useAppToast } from "../lib/toast";
import { CustomSelect } from "./CustomSelect";

type Mode = "ask" | "auto-edit" | "full-auto";
interface Policy {
  max_approval_mode: Mode | null;
  allowed_agents: string[];
  deny_commands: string[];
  protected_paths: string[];
  allow_remote_approval: boolean;
  sandbox: { enabled: boolean; network: "off" | "on" };
}
interface PolicyView {
  path: string;
  exists: boolean;
  policy: Policy;
}
interface Approver {
  id: string;
  name: string;
  revoked: boolean;
  
}
interface VerifyReport {
  ok: boolean;
  entries: number;
  broken_at: number | null;
}

const MODE_OPTIONS = [
  { value: "", label: "No limit", sub: "Runs may use any approval mode" },
  { value: "ask", label: "Ask first", sub: "Only Ask first can be selected" },
  { value: "auto-edit", label: "Auto-edit", sub: "Allows Ask first and Auto-edit" },
  { value: "full-auto", label: "Full auto", sub: "Highest allowed" },
];

const NETWORK_OPTIONS = [
  { value: "off", label: "Off", sub: "Commands cannot reach the network" },
  { value: "on", label: "On", sub: "Unprompted commands can send project files out" },
];

const lines = (s: string) =>
  s
    .split("\n")
    .map((l) => l.trim())
    .filter(Boolean);

function download(name: string, text: string, type: string) {
  const url = URL.createObjectURL(new Blob([text], { type }));
  const a = document.createElement("a");
  a.href = url;
  a.download = name;
  a.click();
  URL.revokeObjectURL(url);
}

/** Per-project policy, tamper-evident audit log, and remote approvers (phone approvals). */
export function SecuritySection({ projectRoot }: { projectRoot: string | null }) {
  const toast = useAppToast();
  const [policy, setPolicy] = useState<PolicyView | null>(null);
  const [agents, setAgents] = useState("");
  const [deny, setDeny] = useState("");
  const [paths, setPaths] = useState("");
  const [report, setReport] = useState<VerifyReport | null>(null);
  const [approvers, setApprovers] = useState<Approver[]>([]);
  const [newName, setNewName] = useState("");
  const [tunnel, setTunnel] = useState("");
  const [pairing, setPairing] = useState<{ name: string; token: string } | null>(null);

  const loadApprovers = useCallback(() => {
    rpc<Approver[]>("list_approvers").then(setApprovers).catch((e) => toast.error("Couldn't load approvers", String(e)));
  }, [toast]);

  useEffect(() => {
    loadApprovers();
    getDaemonConnection()
      .then((c) => setTunnel((t) => t || c.baseUrl))
      .catch(() => {});
  }, [loadApprovers]);

  useEffect(() => {
    if (!projectRoot) {
      setPolicy(null);
      return;
    }
    rpc<PolicyView>("get_policy", { projectRoot })
      .then((v) => {
        setPolicy(v);
        setAgents(v.policy.allowed_agents.join("\n"));
        setDeny(v.policy.deny_commands.join("\n"));
        setPaths(v.policy.protected_paths.join("\n"));
      })
      .catch((e) => toast.error("Couldn't load policy", String(e)));
  }, [projectRoot, toast]);

  const savePolicy = async () => {
    if (!projectRoot || !policy) return;
    const next: Policy = {
      ...policy.policy,
      allowed_agents: lines(agents),
      deny_commands: lines(deny),
      protected_paths: lines(paths),
    };
    try {
      await rpc("save_policy", { projectRoot, policy: next });
      setPolicy({ ...policy, exists: true, policy: next });
      toast.success("Policy saved", ".super-agent/policy.json");
    } catch (e) {
      toast.error("Couldn't save policy", String(e));
    }
  };

  const exportLog = async (format: "json" | "csv") => {
    try {
      const text = await rpc<string>("export_audit_log", { format, filter: {} });
      download(`super-agent-audit.${format}`, text, format === "csv" ? "text/csv" : "application/json");
    } catch (e) {
      toast.error("Couldn't export the audit log", String(e));
    }
  };

  const exportDiagnostics = async () => {
    try {
      const text = await rpc<string>("export_diagnostics");
      download("super-agent-diagnostics.json", text, "application/json");
    } catch (e) {
      toast.error("Couldn't export diagnostics", String(e));
    }
  };

  const verify = async () => {
    try {
      setReport(await rpc<VerifyReport>("verify_audit_log"));
    } catch (e) {
      toast.error("Couldn't verify the audit log", String(e));
    }
  };

  const addApprover = async () => {
    try {
      const r = await rpc<{ approver: Approver; token: string }>("create_approver", { name: newName.trim() });
      setPairing({ name: r.approver.name, token: r.token });
      setNewName("");
      loadApprovers();
    } catch (e) {
      toast.error("Couldn't add the approver", String(e));
    }
  };

  const revoke = async (a: Approver) => {
    if (!window.confirm(`Revoke "${a.name}"? That device can no longer answer approvals.`)) return;
    try {
      await rpc("revoke_approver", { id: a.id });
      loadApprovers();
      toast.success("Approver revoked", a.name);
    } catch (e) {
      toast.error("Couldn't revoke", String(e));
    }
  };

  const link = pairing ? `${tunnel.replace(/\/$/, "")}/approve#t=${pairing.token}` : "";

  return (
    <>
      <section className="sa-settings-group">
        <h2 className="sa-doc-h2">Project policy</h2>
        <div className="sa-settings-surface">
          {!projectRoot || !policy ? (
            <p className="sa-setting-desc">Open a project to edit its policy.</p>
          ) : (
            <>
              <p className="sa-setting-desc">
                Project rules are stored in <code>.super-agent/policy.json</code>
                {policy.exists ? "" : " (not created yet)"}. An invalid file blocks runs. The mode cap limits which
                approval levels you can select. Whether an action prompts for approval depends on the agent.
              </p>
              <div className="sa-setting-row">
                <div className="sa-setting-meta">
                  <span className="sa-setting-name">Highest approval mode</span>
                </div>
                <CustomSelect
                  ariaLabel="Highest approval mode"
                  value={policy.policy.max_approval_mode ?? ""}
                  options={MODE_OPTIONS}
                  onChange={(v) =>
                    setPolicy({ ...policy, policy: { ...policy.policy, max_approval_mode: (v || null) as Mode | null } })
                  }
                />
              </div>
              {(
                [
                  ["Allowed agents (one id per line; empty = any)", agents, setAgents],
                  ["Blocked command fragments (built-in agent and Claude Code)", deny, setDeny],
                  ["Protected paths (built-in agent and Claude Code)", paths, setPaths],
                ] as const
              ).map(([label, value, set]) => (
                <label key={label} className="sa-setting-meta">
                  <span className="sa-setting-name">{label}</span>
                  <textarea className="sa-input" rows={3} value={value} onChange={(e) => set(e.target.value)} />
                </label>
              ))}
              <div className="sa-setting-row">
                <div className="sa-setting-meta">
                  <span className="sa-setting-name">Sandbox shell commands (built-in agent)</span>
                  <span className="sa-setting-desc">
                    Full auto runs them without asking. They can write only inside the project and cannot read the rest
                    of your home folder. Needs bubblewrap on Linux; not available on Windows.
                  </span>
                </div>
                <label className="sa-switch">
                  <input
                    type="checkbox"
                    checked={policy.policy.sandbox.enabled}
                    onChange={(e) =>
                      setPolicy({
                        ...policy,
                        policy: { ...policy.policy, sandbox: { ...policy.policy.sandbox, enabled: e.target.checked } },
                      })
                    }
                  />
                  <span className="sa-slider" />
                </label>
              </div>
              <div className="sa-setting-row">
                <div className="sa-setting-meta">
                  <span className="sa-setting-name">Network inside the sandbox</span>
                </div>
                <CustomSelect
                  ariaLabel="Network inside the sandbox"
                  value={policy.policy.sandbox.network}
                  options={NETWORK_OPTIONS}
                  onChange={(v) =>
                    setPolicy({
                      ...policy,
                      policy: { ...policy.policy, sandbox: { ...policy.policy.sandbox, network: v as "off" | "on" } },
                    })
                  }
                />
              </div>
              <div className="sa-setting-row">
                <div className="sa-setting-meta">
                  <span className="sa-setting-name">Allow answering approvals from a paired phone</span>
                  <span className="sa-setting-desc">Off hides this project's approvals from remote approvers.</span>
                </div>
                <label className="sa-switch">
                  <input
                    type="checkbox"
                    checked={policy.policy.allow_remote_approval}
                    onChange={(e) =>
                      setPolicy({ ...policy, policy: { ...policy.policy, allow_remote_approval: e.target.checked } })
                    }
                  />
                  <span className="sa-slider" />
                </label>
              </div>
              <button type="button" className="sa-btn-primary" onClick={() => void savePolicy()}>
                Save policy
              </button>
            </>
          )}
        </div>
      </section>

      <section className="sa-settings-group">
        <h2 className="sa-doc-h2">What is enforced per agent</h2>
        <div className="sa-settings-surface" role="list">
          {[
            ["Built-in", "Super Agent enforces all project rules, including blocked commands and protected paths."],
            ["Claude Code", "The adapter sets default, acceptEdits or bypassPermissions. Blocked commands and protected paths are enforced through disallowedTools, even in full auto."],
            ["Codex", "Uses read-only, workspace-write or agent-full-access session modes via the codex-acp adapter."],
            ["agy", "Ask first is unreliable. In local tests, default ran shell commands without prompting; --sandbox and an ask rule in agy's settings had no effect (a deny rule in settings.json does block, but it is global). Auto-edit uses accept-edits. Full auto uses auto with --dangerously-skip-permissions."],
            ["opencode", "Only the mode cap and allowed agents list apply. No permission mode or flag enforces the selected level."],
          ].map(([agent, detail]) => (
            <div key={agent} className="sa-setting-row" role="listitem">
              <div className="sa-setting-meta">
                <span className="sa-setting-name">{agent}</span>
                <span className="sa-setting-desc">{detail}</span>
              </div>
            </div>
          ))}
        </div>
      </section>

      <section className="sa-settings-group">
        <h2 className="sa-doc-h2">Audit log</h2>
        <div className="sa-settings-surface">
          <p className="sa-setting-desc">
            Every run, approval (and who decided), merge, pull request and policy change is recorded in a hash-chained
            log. Verify detects edits or deletions in the middle of the log; it cannot detect the whole file being
            replaced, so keep exports somewhere else for stronger guarantees.
          </p>
          <div className="sa-setting-row">
            <button type="button" className="sa-btn-ghost sa-btn-sm" onClick={() => void exportLog("json")}>
              Export JSON
            </button>
            <button type="button" className="sa-btn-ghost sa-btn-sm" onClick={() => void exportLog("csv")}>
              Export CSV
            </button>
            <button type="button" className="sa-btn-ghost sa-btn-sm" onClick={() => void verify()}>
              Verify integrity
            </button>
          </div>
          {report && (
            <p className="sa-setting-desc" role="status">
              {report.ok
                ? `Intact: ${report.entries} entries, chain verified.`
                : `Broken at entry ${report.broken_at}: the log was modified.`}
            </p>
          )}
        </div>
      </section>

      <section className="sa-settings-group">
        <h2 className="sa-doc-h2">Diagnostics</h2>
        <div className="sa-settings-surface">
          <p className="sa-setting-desc">
            Logs rotate daily (7 files, 20 MB max). API keys and tokens are redacted. The export bundles recent logs, the
            app version, your OS and which providers are configured. It never includes keys or project files.
          </p>
          <div className="sa-setting-row">
            <button type="button" className="sa-btn-ghost sa-btn-sm" onClick={() => void exportDiagnostics()}>
              Export diagnostics
            </button>
          </div>
        </div>
      </section>

      <section className="sa-settings-group">
        <h2 className="sa-doc-h2">Remote approvers</h2>
        <div className="sa-settings-surface">
          <p className="sa-setting-desc">
            Pair a phone that can <em>only</em> answer pending approvals (no runs, no output, no settings). Reach the
            daemon through a TLS tunnel you control (Tailscale, SSH, cloudflared); never expose its port directly. See
            design/remote-approval.md.
          </p>
          <div className="sa-setting-row">
            <input
              className="sa-input"
              aria-label="Approver name"
              placeholder="Device name, e.g. my phone"
              value={newName}
              onChange={(e) => setNewName(e.target.value)}
            />
            <button type="button" className="sa-btn-primary" disabled={!newName.trim()} onClick={() => void addApprover()}>
              Pair device
            </button>
          </div>
          {pairing && (
            <div role="status">
              <p className="sa-setting-desc">
                Token for <strong>{pairing.name}</strong>. It is shown once; open the link on the device, then close this.
              </p>
              <input
                className="sa-input"
                aria-label="Public address of the daemon (your tunnel)"
                value={tunnel}
                onChange={(e) => setTunnel(e.target.value)}
              />
              <input className="sa-input" readOnly aria-label="Pairing link" value={link} onFocus={(e) => e.target.select()} />
              <button type="button" className="sa-btn-ghost sa-btn-sm" onClick={() => setPairing(null)}>
                Done
              </button>
            </div>
          )}
          {approvers.map((a) => (
            <div key={a.id} className="sa-setting-row">
              <span className="sa-setting-name">
                {a.name}
                {a.revoked ? " (revoked)" : ""}
              </span>
              {!a.revoked && (
                <button type="button" className="sa-btn-ghost sa-btn-sm" onClick={() => void revoke(a)}>
                  Revoke
                </button>
              )}
            </div>
          ))}
        </div>
      </section>
    </>
  );
}
