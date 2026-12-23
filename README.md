# super-agent

A speckit-native AI desktop app built with Tauri (Rust + React).

super-agent turns the [spec-kit](https://github.com/github/spec-kit) methodology into a
desktop workflow: open a project, run the specify → clarify → plan → tasks →
implement pipeline with an AI agent, with human approval gates at every step.

## Features

- **Speckit pipeline** — constitution, specify, clarify, plan, tasks, implement,
  analyze, checklist as first-class steps with artifact-driven handoff
- **Multi-provider** — Anthropic, OpenAI, Gemini, OpenRouter and other
  OpenAI-compatible endpoints; custom model IDs supported
- **Approval gates** — ask / auto-edit / full-auto modes; shell commands
  always require confirmation, including in full-auto mode
- **Per-context workspaces** — drafts, transcripts and approvals are isolated
  per project + feature + step
- **Artifact editor** — read and edit spec artifacts in-app with draft safety
- **Hybrid code search** — BM25 plus optional embedding-based semantic search
  with cached per-project vectors, provider/model overrides, and graceful lexical fallback
- **Exact code intelligence** — LSP-powered definition, references, and document
  symbols for Rust, TypeScript/JavaScript, and Python when language servers are installed
- **Agent memory** — project-scoped memory backed by ai-memory for recall and
  agent-owned notes during pipeline runs, with an in-app read-only browser

## Trust boundary

Open only projects and code you trust. super-agent is not an OS sandbox: approved
shell commands and project language servers run with your user account's
filesystem, environment, and network access. Review commands and the project
code they execute before approving them. Approval is not containment.

The agent can invoke only tools granted to the current run. File tools reject
out-of-project paths and skip symlinks during recursive traversal, but these
checks are not a security boundary against concurrent hostile filesystem changes.
Memory is keyed by the full project path. Legacy basename-scoped memory is
preserved on disk but not automatically adopted, because it may mix projects.

## Architecture

```
apps/desktop/
  src/            React + Astryx design system UI
  src-tauri/      Rust backend
    crates/
      speckit-core   pipeline steps, gates, runner state
      agent-loop     agent execution loop
      executor       tool execution with approval enforcement
      providers      LLM and embeddings provider clients
      search         project code indexing, BM25, vector cache, hybrid retrieval
      lsp            language-server clients for exact code intelligence
      memory-bridge  project-scoped agent memory backed by ai-memory
      app-state      persisted app state
  speckit-templates/  vendored, SHA256-verified spec-kit templates
```

The backend logic is implemented in Rust crates; the app has no runtime
dependency on the original spec-kit CLI — only the template format is vendored
and hash-pinned.

## Development

Requires Node 22+, pnpm 9, Rust stable, and Tauri system dependencies.

```bash
pnpm install
pnpm dev            # run the desktop app in dev mode
pnpm build          # typecheck + production web build
pnpm test           # ui-conventions + regression checks
pnpm lint           # eslint
pnpm desktop:build  # produce platform bundle
(cd apps/desktop/src-tauri && cargo test --workspace)
```

## License

MIT — see [LICENSE](LICENSE). Vendored spec-kit templates retain their own
upstream license (`apps/desktop/speckit-templates/UPSTREAM-LICENSE`).
