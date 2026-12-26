# Remote approval: design and threat model

Goal: answer an agent's "may I run this?" prompt from a phone while away from the desk, without
weakening the daemon's security.

## What is exposed

The daemon (`super-agentd`) listens on `127.0.0.1` by default. Two kinds of bearer token exist:

| Token | Held by | Can do |
|---|---|---|
| Owner token (`daemon.json`, mode 0600) | the desktop app, CLI, SDK | everything |
| Approver token (`sa_appr_…`) | a paired phone | list pending approvals and answer them. Nothing else. |

Approver tokens are rejected (401) on `/api/rpc/*`, `/api/runs` and the event socket, so a stolen
phone cannot start runs, read run output, change policy or export the audit log.

## Getting the phone to the daemon

The daemon never listens on a public interface by itself and never serves plain HTTP to the
internet. Reach it through a TLS tunnel you control: Tailscale (`tailscale serve`), an SSH tunnel,
or `cloudflared`. Pairing produces a link `https://<your-host>/approve#t=<token>`.

- The token lives in the URL **fragment**, which browsers do not send to servers, proxies or
  `Referer`. The page reads it from `location.hash` and sends it in an `Authorization` header.
- The page is served with a strict CSP, `Cache-Control: no-store` and `Referrer-Policy: no-referrer`.

## Controls

- **Scoped**: approver tokens only reach `GET /api/approvals` and `POST /api/approvals/{id}`.
- **Hashed at rest**: `approvers.json` (0600) stores SHA-256 of the token. The token is shown once.
- **Revocable**: `super-agent approver revoke ID` (or Settings) takes effect immediately.
- **Constant-time compare** for every token check.
- **Throttled**: 10 failed authentications per minute per daemon gives HTTP 429.
- **Per project opt-out**: `allow_remote_approval: false` in `.super-agent/policy.json` makes that
  project's approvals invisible to approver tokens and answering them returns 403.
- **Least disclosure**: approver views show the project's folder name, not absolute paths.
- **Audited**: every decision is in the hash-chained audit log with the decider (`remote:<name>` or
  `user`).

## What each agent enforces

A phone can only answer prompts the agent actually raises. Before a run, the daemon checks
`allowed_agents` and `max_approval_mode` for every agent. The modes below correspond to
`ask`, `auto-edit` and `full-auto`, in that order.

| Agent | Enforcement during a run |
|---|---|
| Built-in (`builtin`) | The host enforces the approval level and all project rules, including `deny_commands` and `protected_paths`. |
| Claude Code | The adapter sets the session mode to `default`, `acceptEdits` or `bypassPermissions`. `deny_commands` and `protected_paths` are passed as `disallowedTools` in `session/new`, so they are enforced even in `bypassPermissions` (tested). |
| Codex | Uses session modes `read-only` (ask), `workspace-write` (auto-edit) or `agent-full-access` (full-auto) via the `@agentclientprotocol/codex-acp` adapter. |
| agy | **Do not rely on `ask`.** In local tests, `default` ran shell commands without prompting, `--sandbox` imposed no restrictions, and a `permissions.ask` rule in agy's `settings.json` did not make it prompt. A `permissions.deny` rule in that file does block commands, but it is a global user setting, not per project. The other modes are `accept-edits` and `auto`. Full auto also adds `--dangerously-skip-permissions`. |
| opencode | Only the two pre-run checks apply. It offers no permission modes or flags to enforce the selected level. |

## Residual risk (be honest about it)

- Anyone holding an approver token can approve whatever is pending in projects that allow it.
  Treat it like a password; revoke on loss.
- A tunnel's TLS and access control are the user's responsibility. Do not expose the port directly.
- Policy is a guard rail on the daemon's own tool path. An external ACP agent in its own
  full-auto mode never asks, so policy cannot filter it; restrict `max_approval_mode` and
  `allowed_agents` instead.
- The audit log is tamper-**evident** (hash chain), not tamper-proof: someone with file access can
  truncate or rewrite it wholesale. Export and store it elsewhere for stronger guarantees.

## Out of scope for now

Push notifications, per-approver project scoping, expiry on approver tokens, and a hosted relay.
