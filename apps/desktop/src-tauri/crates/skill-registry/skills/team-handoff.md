---
id: team-handoff
version: 1
name: Team Handoff
description: Synthesizes async handoff briefs and proposes durable ADRs/gotchas into Git-first Markdown team memory.
permission_profile: scoped-write
allowed_write_globs:
  - ".super-agent/handoffs/**"
  - ".super-agent/memory/**"
required_capabilities:
  - "mcp:super-agent.memory"
  - "mcp:super-agent.forge"
---
# Team Handoff

Preserve team continuity across shifts, machines, and parallel contributors.

## Rules
- Always write file-per-item Markdown (`<date>-<author>-<slug>.md`) to prevent merge conflicts.
- Never include absolute local paths or secrets in handoff or memory files.
- Summarize completed work, key decisions (ADRs), blockers, and the exact next step.
