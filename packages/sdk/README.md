# @super-agent/sdk

Drive [Super Agent](../../README.md) from scripts and CI. Zero dependencies, Node 22+. It talks to the
local daemon, so the project's policy, approvals and audit log apply to everything you start.

```js
import { connect } from "@super-agent/sdk";

const sa = await connect();                       // reads ~/.super-agent/daemon.json
const { runId } = await sa.run({
  prompt: "Fix the failing test in src/parser",
  projectRoot: "/path/to/repo",
  agent: "claude-code",
  mode: "ask",
});
const { status, text } = await sa.wait(runId, {
  onApproval: (a) => !/rm -rf/.test(a.detail),   // true = allow, false = deny, undefined = leave to someone else
});

console.log(status, text);
console.log(await sa.audit.verify());             // { ok: true, entries: 42, broken_at: null }
```

`sa.stream(runId)` yields `text`, `tool`, `error`, `approval` and `end` events. See `index.d.ts` for the full API
(`policy`, `approvers`, `automations`, `audit.export({format: "csv"})`).
