// @super-agent/sdk: a small client for the Super Agent daemon (zero dependencies, Node 22+).
// It speaks the same HTTP API as the desktop app and the `super-agent` CLI, so the project's
// policy, approvals and audit log apply to everything started here.

import { readFile } from "node:fs/promises";
import { homedir } from "node:os";
import { join } from "node:path";

/** Read the running daemon's address and token from `daemon.json`. */
export async function discover({ home } = {}) {
  const dir = home ?? process.env.SUPER_AGENT_HOME ?? join(homedir(), ".super-agent");
  let info;
  try {
    info = JSON.parse(await readFile(join(dir, "daemon.json"), "utf8"));
  } catch {
    throw new Error(`No running Super Agent daemon found in ${dir}. Open the desktop app or run \`super-agentd serve\`.`);
  }
  return { url: `http://${info.host}:${info.port}`, token: info.token };
}

export class SuperAgentError extends Error {
  constructor(message, status) {
    super(message);
    this.name = "SuperAgentError";
    this.status = status;
  }
}

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

export class SuperAgent {
  constructor({ url, token }) {
    this.url = url.replace(/\/$/, "");
    this.token = token;
  }

  async #request(method, path, body) {
    const res = await fetch(`${this.url}${path}`, {
      method,
      headers: { Authorization: `Bearer ${this.token}`, ...(body !== undefined ? { "content-type": "application/json" } : {}) },
      body: body !== undefined ? JSON.stringify(body) : undefined,
    });
    const json = await res.json().catch(() => ({}));
    if (!res.ok || json.ok === false) throw new SuperAgentError(json.error ?? `request failed (${res.status})`, res.status);
    return json.data;
  }

  /** Call any daemon RPC method. */
  rpc(method, params = {}) {
    return this.#request("POST", `/api/rpc/${method}`, params);
  }

  async health() {
    const res = await fetch(`${this.url}/api/health`);
    return res.json();
  }

  /**
   * Start an agent run. Resolves with the run id as soon as it has started.
   * `mode`: "ask" (default) | "auto-edit" | "full-auto". The project's policy may lower it.
   */
  async run({ prompt, projectRoot, agent = "builtin", model = "", mode = "ask", provider = "anthropic", chatId } = {}) {
    if (!prompt || !projectRoot) throw new TypeError("run() needs `prompt` and `projectRoot`");
    const { run_id } = await this.rpc("run_step", {
      input: {
        step: "chat",
        project_root: projectRoot,
        chat_id: chatId ?? `sdk-${Date.now().toString(36)}`,
        user_input: prompt,
        provider_id: provider,
        model,
        agent_id: agent,
        approval_mode: mode,
      },
    });
    return { runId: run_id };
  }

  getRun(runId) {
    return this.#request("GET", `/api/runs/${encodeURIComponent(runId)}`);
  }

  /**
   * Async iterator over a run's events until it finishes. Yields `{type: "text", text}`,
   * `{type: "tool", name}`, `{type: "error", message}`, `{type: "approval", approval}` and a
   * final `{type: "end", status}`.
   */
  async *stream(runId, { pollMs = 400 } = {}) {
    let seen = 0;
    const announced = new Set();
    for (;;) {
      const snap = await this.getRun(runId);
      if (!snap) throw new SuperAgentError(`unknown run ${runId}`, 404);
      for (const ev of snap.events ?? []) {
        if (ev.seq <= seen) continue;
        seen = ev.seq;
        if (ev.type !== "step_stream") continue;
        const p = ev.payload;
        if (p.kind === "delta") yield { type: "text", text: p.text };
        else if (p.kind === "tool_use") yield { type: "tool", name: p.name };
        else if (p.kind === "error") yield { type: "error", message: p.message };
      }
      for (const a of snap.pending_approvals ?? []) {
        if (!announced.has(a.approval_id)) {
          announced.add(a.approval_id);
          yield { type: "approval", approval: a };
        }
      }
      if (!["running", "waiting_approval"].includes(snap.status)) {
        yield { type: "end", status: snap.status };
        return;
      }
      await sleep(pollMs);
    }
  }

  /** Wait for a run to finish. `onApproval(approval)` may return true/false to answer it. */
  async wait(runId, { onApproval } = {}) {
    let text = "";
    let status = "done";
    const errors = [];
    for await (const ev of this.stream(runId)) {
      if (ev.type === "text") text += ev.text;
      else if (ev.type === "error") errors.push(ev.message);
      else if (ev.type === "approval" && onApproval) {
        const answer = await onApproval(ev.approval);
        if (typeof answer === "boolean") await this.answerApproval(ev.approval.approval_id, answer);
      } else if (ev.type === "end") status = ev.status;
    }
    return { status, text, errors };
  }

  approvals() {
    return this.#request("GET", "/api/approvals");
  }
  answerApproval(approvalId, approved, optionId) {
    return this.#request("POST", `/api/approvals/${encodeURIComponent(approvalId)}`, { approved, option_id: optionId });
  }
  approve(approvalId) {
    return this.answerApproval(approvalId, true);
  }
  deny(approvalId) {
    return this.answerApproval(approvalId, false);
  }
  cancel(runId) {
    return this.rpc("cancel_run", { runId });
  }

  /** Tamper-evident audit log of everything the daemon did. */
  audit = {
    export: ({ format = "json", filter = {} } = {}) =>
      this.rpc("export_audit_log", { format, filter }).then((t) => (format === "json" ? JSON.parse(t) : t)),
    verify: () => this.rpc("verify_audit_log"),
  };

  /** Per-project policy (`.super-agent/policy.json`). */
  policy = {
    get: (projectRoot) => this.rpc("get_policy", { projectRoot }),
    save: (projectRoot, policy) => this.rpc("save_policy", { projectRoot, policy }),
  };

  automations = {
    list: () => this.rpc("list_automations"),
    run: (id) => this.rpc("run_automation_now", { id }),
  };

  /** Pair a remote device that may only answer approvals. The token is returned once. */
  approvers = {
    create: (name) => this.rpc("create_approver", { name }),
    list: () => this.rpc("list_approvers"),
    revoke: (id) => this.rpc("revoke_approver", { id }),
  };
}

/** Connect to the local daemon (or to `{url, token}`). */
export async function connect(options = {}) {
  const target = options.url && options.token ? { url: options.url, token: options.token } : await discover(options);
  const sa = new SuperAgent(target);
  await sa.health();
  return sa;
}
