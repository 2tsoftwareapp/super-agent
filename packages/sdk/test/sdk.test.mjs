// Runs against a real `super-agentd` in an isolated home. Set SUPER_AGENT_DAEMON_BIN to the binary
// (defaults to the debug build); the test is skipped when it does not exist.
import { test, before, after } from "node:test";
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { existsSync, mkdtempSync, rmSync, mkdirSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { connect, discover, SuperAgentError } from "../index.js";

const bin = process.env.SUPER_AGENT_DAEMON_BIN ?? resolve(import.meta.dirname, "../../../apps/desktop/src-tauri/target/debug/super-agentd");
const skip = existsSync(bin) ? false : `daemon binary not built (${bin})`;

let home, project, proc, sa;

before(async () => {
  if (skip) return;
  home = mkdtempSync(join(tmpdir(), "sa-sdk-home-"));
  project = mkdtempSync(join(tmpdir(), "sa-sdk-proj-"));
  proc = spawn(bin, ["serve", "--port", String(20000 + Math.floor(Math.random() * 20000))], { env: { ...process.env, SUPER_AGENT_HOME: home }, stdio: "ignore" });
  for (let i = 0; i < 100; i++) {
    try { sa = await connect({ home }); break; } catch { await new Promise((r) => setTimeout(r, 100)); }
  }
  assert.ok(sa, "daemon did not start");
});

after(() => {
  proc?.kill();
  if (home) rmSync(home, { recursive: true, force: true });
  if (project) rmSync(project, { recursive: true, force: true });
});

test("discover fails clearly without a daemon", { skip }, async () => {
  const empty = mkdtempSync(join(tmpdir(), "sa-sdk-empty-"));
  await assert.rejects(discover({ home: empty }), /No running Super Agent daemon/);
  rmSync(empty, { recursive: true });
});

test("a wrong token is rejected", { skip }, async () => {
  const { SuperAgent } = await import("../index.js");
  const bad = new SuperAgent({ url: sa.url, token: "nope" });
  await assert.rejects(bad.rpc("list_automations"), (e) => e instanceof SuperAgentError && e.status === 401);
});

test("policy round-trip is validated and audited; audit chain verifies", { skip }, async () => {
  mkdirSync(project, { recursive: true });
  const before = await sa.policy.get(project);
  assert.equal(before.exists, false);
  await sa.policy.save(project, { max_approval_mode: "ask", allowed_agents: ["claude-code"], deny_commands: ["rm -rf"], protected_paths: [".env"], allow_remote_approval: false });
  const after = await sa.policy.get(project);
  assert.equal(after.exists, true);
  assert.deepEqual(after.policy.allowed_agents, ["claude-code"]);

  const entries = await sa.audit.export({ filter: { kind: "policy_changed" } });
  assert.equal(entries.length, 1);
  assert.equal((await sa.audit.verify()).ok, true);
  assert.match(await sa.audit.export({ format: "csv" }), /policy_changed/);
});

test("a run with an agent the policy forbids is refused and audited", { skip }, async () => {
  await assert.rejects(sa.run({ prompt: "hi", projectRoot: project, agent: "opencode" }), /policy/i);
  const denied = await sa.audit.export({ filter: { kind: "policy_denied" } });
  assert.ok(denied.length >= 1);
});

test("approvers: token shown once, listed, revoked", { skip }, async () => {
  const { approver, token } = await sa.approvers.create("phone");
  assert.match(token, /^sa_appr_/);
  const list = await sa.approvers.list();
  assert.ok(list.some((a) => a.id === approver.id));
  assert.ok(!JSON.stringify(list).includes(token));
  await sa.approvers.revoke(approver.id);
});
