# super-agent

A speckit-native AI desktop app and background daemon (`super-agentd`) built with Rust, Tauri, and React.

`super-agent` turns the [spec-kit](https://github.com/github/spec-kit) methodology into a local engineering workflow: open a repository, run the `constitution → specify → clarify → plan → tasks → implement → converge` pipeline with either built-in LLM providers or external ACP coding agents, with human approval gates and a detached daemon so runs keep executing even when you restart the UI.

<div align="center">

<a href="https://2tsoftwareapp.github.io/super-agent/"><img src="docs/media/intro.gif" width="720" alt="Watch the Super Agent intro video (36 s, with sound)"></a>

[▶ Watch the 36-second intro](https://2tsoftwareapp.github.io/super-agent/)

</div>

## Features

- **Detached background daemon (`super-agentd`)** — runs independently of the desktop window (`~/.super-agent/`) over authenticated loopback HTTP RPC + sequenced WebSocket events (`after_seq` replay). Closing or restarting the desktop app does not interrupt running agents; reopening rehydrates transcripts, active runs, and pending approvals automatically.
- **Speckit pipeline** — `constitution`, `specify`, `clarify`, `plan`, `tasks`, `implement`, `analyze`, `checklist`, and `converge` as first-class steps with structural gate enforcement and artifact-driven handoff.
- **Built-in & External ACP agents** — run with Anthropic, OpenAI, Gemini, OpenRouter, or OpenAI-compatible providers, or delegate to external ACP agents (OpenCode, Claude Code via the `@agentclientprotocol/claude-agent-acp` adapter, Codex, Gemini CLI) with dynamic model/mode selection, role-based **Auto** routing (`coder` / `reasoning`), isolated process-group cleanup, and `terminal/*` support.
- **Per-run Loopback MCP server** — exposes project-scoped memory, hybrid code search, and LSP tools to external ACP agents over Streamable HTTP.
- **Session branching, pins and quick search** — **Fork from this message** copies a chat up to that turn into a linked session and leaves the original untouched. Pin sessions to the top of the sidebar. `Cmd/Ctrl+K` searches session titles, chat messages, the current project's Spec Kit documents and memory pages. Forks and pins are stored in the app, not the daemon, and each run still sends the agent only your prompt, project documents and memory, not earlier chat turns.
- **Workspace template overrides** — the **Templates** view previews the built-in constitution, spec, plan, tasks and checklist templates and clones one into `.aix/templates/` for your project. The matching step then follows your version. The view warns when a saved template drops structure the app relies on, and **Reset to default** keeps your copy as `.md.bak`.
- **Approval gates & host guard** — `ask` / `auto-edit` / `full-auto` modes; agent-offered permission choices render natively in the UI, chooser questions are never auto-approved, and a strict host guard reverts out-of-policy file edits on non-implement steps.
- **Hybrid code search & LSP intelligence** — BM25 + optional embedding-based semantic search, plus LSP definition, references, and document symbols.
- **Magic wand suggestions** — a wand button on text inputs (team handoff, PR review comments, knowledge notes, chat prompt) asks your selected agent to draft or improve the text. Read-only: Claude Code runs via `claude -p`, other agents through ACP with all permissions denied. Pick the agent in Settings → ACP Agents → Magic wand (default: same as chat).
- **Isolated workspaces** — one click creates a git worktree + `agent/<name>` branch under `.super-agent/worktrees/` and opens it as its own project, so parallel agents never share a working tree.
- **Compare agents** — run one task on 2+ agents at once (each in its own worktree), compare status, changed files and diffs side by side, then keep the winner.
- **Automations** — schedule a prompt (every N minutes, daily, or on every new commit) to run in the daemon even when the app is closed. Old isolated worktrees are pruned automatically (clean ones beyond the last N). To keep the daemon running after you log out of the app, run `super-agentd install-service` (launchd on macOS, systemd user unit on Linux; `--print` shows the file first, `uninstall-service` removes it). Unattended runs default to *Ask first* permissions; optionally run each in a fresh worktree, then merge the result into your branch with one click. Definitions live in `~/.super-agent/automations.json`.
- **Open PR from an isolated workspace** — commit, push and open a GitHub PR (via `gh`) or GitLab MR (via `glab`) from the Compare view or the sidebar, after a confirmation.
- **Project policy** — `.super-agent/policy.json` (Settings → Guards) limits which agents and approval levels the app, CLI, SDK and automations can use. An invalid file blocks runs. The built-in agent enforces all rules, including blocked commands and protected paths. Claude Code and Codex use native approval controls. Claude Code also gets the command and path rules as `disallowedTools`, which held even in full auto when tested. **agy ran shell commands without prompting in local `ask` tests**, and opencode cannot enforce the selected level. See [what each agent enforces](design/remote-approval.md#what-each-agent-enforces).
- **Spec traceability and drift guard** — the **Trace** tab lists every `FR-`, `SC-`, user story and acceptance scenario of a spec with the code and tests linked to it, as *Implemented*, *Tested*, *Missing* or *Needs re-check*. Link code with a comment (`// FR-012`) or a test name (`test_fr012_…`), or confirm a suggestion; qualify the tag (`003:FR-012`) when several specs share a number. `super-agent trace --check` fails CI when a functional requirement has no test or its linked code changed. Commit `specs/<feature>/trace.json`: it holds the accepted state that drift is measured against.
- **Parallel Implement** — the **Parallel** tab runs the unfinished tasks of `tasks.md` with 2–4 agents at once. `[P]` tasks and separate user story phases run together, each in its own worktree on `aix/<feature>/<task>`. A task is merged into `aix/<feature>/integration` only after your test command passes (with two fix attempts by default), conflicts go to an integrator agent and wait for your approval, and you decide when to push and open the pull request. Your checked-out branch is not modified. Jobs are held in memory: after a daemon restart, use **Discard leftovers** to remove the old branches and worktrees.
- **Shell sandbox (opt-in)** — set `"sandbox": { "enabled": true, "network": "off" }` in the policy, or use Settings → Guards. The built-in agent's shell commands then run under bubblewrap (Linux) or Seatbelt (macOS), and `full-auto` stops asking before them. They can write the project and a private temp directory, cannot read `$HOME` outside toolchain directories, and cannot change git hooks, manifests, `.env` files or the policy. A command that needs more (commit, push, publish) asks for approval first. Windows and external ACP agents are not sandboxed.
- **Audit log** — a hash-chained log (`~/.super-agent/audit.jsonl`) of runs, agent tool calls, approvals (and who decided), merges, PRs, policy changes and automations. Export JSON/CSV and verify integrity from Settings or `super-agent audit export|verify`.
- **API keys** — stored in the OS keyring (macOS Keychain, Windows Credential Manager, Linux Secret Service). Without a usable keyring, or with `SUPER_AGENT_KEYRING=off`, they stay in `~/.config/super-agent/credentials.json` (mode 0600).
- **Remote approval** — pair a phone that can *only* answer pending approvals (scoped, hashed, revocable token; per-project opt-out; throttled; audited as `remote:<name>`). Reach the daemon through a TLS tunnel you control. Design and threat model: [`design/remote-approval.md`](design/remote-approval.md).
- **CLI and SDK** — `super-agent run|runs|approvals|approve|deny|audit|policy|automations|approver` (build with `cargo build -p super-agentd --bin super-agent`) and the zero-dependency Node SDK in [`packages/sdk`](packages/sdk) (`@super-agent/sdk`).
- **Agent memory & team sync** — project-scoped memory backed by `ai-memory`, PR reviews, git worktrees, knowledge graph, and spec-drift checks.

## Trust boundary

Open only projects and code you trust. `super-agent` is not an OS sandbox unless you enable the shell sandbox above, and that covers only the built-in agent's shell commands: approved commands that leave it, external ACP agents, and project language servers run with your user account's filesystem, environment, and network access. Review commands and the project code they execute before approving them. Approval is not containment.

## Architecture

```text
apps/desktop/
  src/                     React + TypeScript UI (talks to super-agentd via HTTP/WS)
  src-tauri/
    src/                   Thin Tauri desktop shell (daemon attach/spawn + native dialog)
    crates/
      super-agentd         Standalone detached daemon binary (Axum HTTP RPC + WebSocket)
      daemon-core          Core RPC handlers, multi-run RunManager, EventBus, .jsonl journal
      acp-client           ACP host for built-in & external stdio agents + strict write guard
      super-agent-mcp      Loopback Streamable HTTP MCP server & external MCP registry
      speckit-core         Pipeline steps, gates, runner state
      traceability         Spec requirement links to code/tests and drift detection
      agent-loop           Built-in agent execution loop
      executor             Tool execution with approval enforcement
      providers            LLM and embeddings provider clients
      search               Project code indexing, BM25, vector cache, hybrid retrieval
      lsp                  Language-server clients for exact code intelligence
      memory-bridge        Project-scoped agent memory backed by ai-memory
      skill-registry       Skill definitions loader
      workflow-engine      Workflow presets and repo workflow loader
      team-sync            Forge PRs, git worktrees, knowledge graph, handoffs
      app-state            Persisted app state
  speckit-templates/       Vendored, SHA256-verified spec-kit templates
apps/intro-video/          Remotion project that renders the intro video (see below)
```

### Daemon runtime (`~/.super-agent/`)

- `daemon.json` (`0600`) — active PID, loopback address/port, bearer token, version
- `daemon.lock` — exclusive `flock` preventing duplicate daemons per `SUPER_AGENT_HOME`
- `daemon.log` — daemon stdout/stderr log
- `memory/` — embedded SQLite `ai-memory` store (single-writer owned by `super-agentd`)
- `runs/<run_id>.jsonl` — append-only run metadata and sequenced event journal

## Install & quickstart

> Early preview, in development. Prebuilt macOS builds appear on the [Releases](https://github.com/2tsoftwareapp/super-agent/releases) page once published; builds are **unsigned** unless noted, so right-click the app → **Open** the first time.

1. Install and sign in to at least one agent CLI (for example `claude`, `codex`, `gemini` or `opencode`), or add an API key in **Settings** for the built-in adapter.
2. Open Super Agent and choose a project folder (a git repo works best).
3. In the composer type `/` and pick `/speckit.specify`, describe a small feature, and approve the prompts the agent raises.
4. Continue with `/speckit.plan` → `/speckit.tasks` → implement, and watch the live diff in the Inspector.

Prefer to build it yourself? See [Development](#development).

## Development

Requires Node 22+, pnpm 9, Rust stable, and Tauri system dependencies.

```bash
pnpm install

# Desktop app (builds super-agentd and launches Tauri dev shell)
pnpm --filter @super-agent/desktop dev:desktop

# Daemon CLI helpers
pnpm --filter @super-agent/desktop daemon:build
pnpm --filter @super-agent/desktop daemon:status
pnpm --filter @super-agent/desktop daemon:stop

# Build & tests
pnpm --filter @super-agent/desktop build
pnpm --filter @super-agent/desktop test:ui-conventions
pnpm --filter @super-agent/desktop test:regression
(cd apps/desktop/src-tauri && cargo test --workspace)
```

### Intro video

`apps/intro-video` is a [Remotion](https://www.remotion.dev) project. The soundtrack (music + SFX) is synthesised by `scripts/make-audio.py`, so there are no licensed assets.

```bash
pnpm --filter @super-agent/intro-video studio   # live preview with audio
pnpm --filter @super-agent/intro-video render   # writes apps/intro-video/out/intro.mp4
```

Rendering needs Chrome (set `CHROME_PATH` if it is not in the default macOS location), `ffmpeg` and `python3` with `numpy`. `render.sh` renders frames with Remotion and mixes audio with ffmpeg, because Remotion's own mux step is incompatible with the repo-wide `cross-spawn` pnpm override.

## License

MIT — see [LICENSE](LICENSE). Vendored spec-kit templates retain their own upstream license (`apps/desktop/speckit-templates/UPSTREAM-LICENSE`).
