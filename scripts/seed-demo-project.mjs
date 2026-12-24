#!/usr/bin/env node
/**
 * Seeds a rich, realistic team Git repository at `.super-agent/demo-workspace`
 * to exercise every Super Agent view (Work, Reviews, Knowledge Graph, Settings).
 *
 * Usage: node scripts/seed-demo-project.mjs [target-dir]
 */
import { execSync } from "node:child_process";
import { createHash } from "node:crypto";
import { mkdirSync, rmSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";

const target = resolve(process.argv[2] || ".super-agent/demo-workspace");
rmSync(target, { recursive: true, force: true });
mkdirSync(target, { recursive: true });

function write(rel, content) {
  const full = join(target, rel);
  mkdirSync(join(full, ".."), { recursive: true });
  writeFileSync(full, content.trimStart(), "utf8");
}

function sha256(text) {
  return createHash("sha256").update(text).digest("hex");
}

function git(cmd) {
  execSync(`git ${cmd}`, { cwd: target, stdio: "pipe" });
}

// 1. Constitution, Team Config, CODEOWNERS, External MCP
write(".super-agent/constitution.md", `
# Team Engineering Constitution

1. **Auditability**: Every auth or billing state mutation MUST emit a structured audit log (see ADR-003 and ADR-005).
2. **Timeouts & Resilience**: Every outbound network call MUST declare an explicit timeout <= 5s and bounded retry.
3. **Tenant Isolation**: Every PostgreSQL query MUST enforce Row-Level Security (see ADR-002 and tenant-isolation-model).
4. **Reviewer Ownership**: Acceptance checklists are owned by distinct human reviewers (CODEOWNERS); agents may never check them.
5. **Evidence-First Testing**: Every bugfix requires a failing regression test before patching production code.
`);

write(".super-agent/team.yaml", `
version: 1
gates:
  require_distinct_reviewer: true
  spec_drift_warning: true
  post_turn_diff_guard: true
defaults:
  workflow: feature-delivery
  preset: full
`);

write(".github/CODEOWNERS", `
* @truongnat
/.super-agent/ @truongnat @linh
/specs/ @linh @nam
/src/auth/ @linh @platform-sec
/src/billing/ @nam @minh
/src/middleware/ @minh
`);

write(".super-agent/mcp.json", JSON.stringify({
  servers: {
    "sentry-mcp": {
      url: "https://mcp.sentry.dev/mcp",
      required_env: ["SENTRY_AUTH_TOKEN"],
      policy: "read-only"
    },
    "postgres-readonly": {
      command: "npx",
      args: ["-y", "@modelcontextprotocol/server-postgres"],
      required_env: ["PG_READONLY_URL"],
      policy: "read-only"
    },
    "figma-design": {
      url: "https://mcp.figma.com/v1",
      required_env: ["FIGMA_ACCESS_TOKEN"],
      policy: "read-only"
    },
    "linear-issues": {
      url: "https://mcp.linear.app/sse",
      required_env: ["LINEAR_API_KEY"],
      policy: "read-auto-write-ask"
    },
    "datadog-logs": {
      command: "datadog-mcp",
      args: ["--stdio"],
      required_env: ["DD_API_KEY", "DD_APP_KEY"],
      policy: "read-only"
    }
  }
}, null, 2) + "\n");

// 2. Custom Repo Skills (+6 built-ins = 9 total)
write(".super-agent/skills/db-migration/SKILL.md", `
---
id: db-migration
version: 1
name: Zero-Downtime DB Migration
description: Authors expand-contract PostgreSQL migrations following ADR-006 and ADR-002 RLS policies.
permission_profile: scoped-write
allowed_write_globs:
  - "migrations/**"
  - "specs/**"
required_capabilities:
  - "mcp:super-agent.memory"
---
# Zero-Downtime DB Migration
Always split breaking column drops into expand -> backfill -> contract releases.
`);

write(".super-agent/skills/api-contract-check/SKILL.md", `
---
id: api-contract-check
version: 1
name: API Contract Verifier
description: Read-only check verifying OpenAPI schema backwards compatibility and idempotency headers (ADR-005).
permission_profile: read-only
allowed_write_globs: []
required_capabilities:
  - "mcp:super-agent.lsp"
---
# API Contract Verifier
Ensure no required request fields are added without default values or version bump.
`);

write(".super-agent/skills/release-checklist/SKILL.md", `
---
id: release-checklist
version: 1
name: Release Readiness Auditor
description: Compiles release notes, migration order, feature flags, and rollback plan before production deploy.
permission_profile: scoped-write
allowed_write_globs:
  - ".super-agent/handoffs/**"
  - "CHANGELOG.md"
---
# Release Readiness Auditor
Verify CI green, rollback SQL tested, and observability alerts configured.
`);

// 3. Custom Repo YAML Workflows (+4 built-ins = 6 total)
write(".super-agent/workflows/emergency-hotfix.yaml", `
id: emergency-hotfix
name: Emergency Production Hotfix
version: 1
description: Fast-track incident fix with mandatory regression test, distinct reviewer sign-off, and post-incident ADR.
presets:
  default: [triage, fix, review_gate, handoff]
steps:
  - id: triage
    label: Incident Triage
    kind: agent
    skill: bug-investigator
    agent_profile: coder
    workspace: current
  - id: fix
    label: Patch & Regression Test
    kind: agent
    skill: task-implementer
    agent_profile: coder
    workspace: worktree
  - id: review_gate
    label: Expedited Peer Review
    kind: human_gate
    require_distinct_reviewer: true
  - id: handoff
    label: Post-Incident Note
    kind: agent
    skill: team-handoff
    agent_profile: handoff
`);

write(".super-agent/workflows/db-migration-release.yaml", `
id: db-migration-release
name: Zero-Downtime DB Migration
version: 1
description: Expand-contract schema change workflow enforcing ADR-006 and RLS policy checks (ADR-002).
presets:
  default: [plan_migration, review_gate, apply_verify]
steps:
  - id: plan_migration
    label: Author Migration SQL
    kind: agent
    skill: db-migration
    agent_profile: reasoning
  - id: review_gate
    label: DBA / Lead Gate
    kind: human_gate
    require_distinct_reviewer: true
  - id: apply_verify
    label: Verify Rollback & Tests
    kind: agent
    skill: team-reviewer
    agent_profile: reviewer
`);

// 4. Rich Knowledge Graph: 6 ADRs + 5 Gotchas + 3 Domain Docs
write(".super-agent/memory/decisions/ADR-001-event-bus.md", `
# ADR-001: Outbox Pattern for Domain Events

Derives from constitution.md. All billing and auth domain events MUST be written to the transactional outbox table before publishing.
Relates to ADR-005-idempotency-keys and 004-webhook-idempotency.
`);

write(".super-agent/memory/decisions/ADR-002-postgres-rls.md", `
# ADR-002: PostgreSQL Row-Level Security

Derives from constitution.md. Every multi-tenant table MUST enforce RLS via \`app.current_tenant_id\`.
Governs 003-multi-tenant-rls and relates to tenant-isolation-model and pg-connection-pool-exhaustion.
`);

write(".super-agent/memory/decisions/ADR-003-oauth-audit.md", `
# ADR-003: OAuth Refresh & Audit Logging

Derives from constitution.md.
1. Every token refresh attempt (both success and failure) MUST call \`auditLog.record(...)\`.
2. Session cookies MUST use \`SameSite=Lax; HttpOnly; Secure\` (see oauth-samesite-safari).
3. Retry policy MUST enforce a hard 5s timeout per attempt.
Governs 001-oauth-pkce-login and relates to auth-session-lifecycle and jwt-clock-skew.
`);

write(".super-agent/memory/decisions/ADR-004-rate-limiting.md", `
# ADR-004: Distributed Sliding-Window Rate Limiter

Derives from constitution.md. Public API endpoints use Redis sliding-window Lua scripts with hash tags (see redis-cluster-lua-hash-tags).
Governs 005-rate-limiter-redis.
`);

write(".super-agent/memory/decisions/ADR-005-idempotency-keys.md", `
# ADR-005: Idempotency Keys for Billing & Webhooks

Derives from constitution.md. Every write endpoint in billing and webhook ingestion MUST accept an \`Idempotency-Key\` header persisted for 24h.
Governs 002-billing-csv-export and 004-webhook-idempotency. Relates to stripe-webhook-retry-ordering and billing-ledger-glossary.
`);

write(".super-agent/memory/decisions/ADR-006-zero-downtime-migrations.md", `
# ADR-006: Expand-Contract Zero-Downtime Migrations

Derives from constitution.md. Never drop or rename live columns in a single deployment; use expand -> backfill -> contract.
Relates to ADR-002-postgres-rls and 003-multi-tenant-rls.
`);

write(".super-agent/memory/gotchas/oauth-samesite-safari.md", `
# Gotcha: Safari Strips SameSite=Strict on OAuth Callback

Safari ITP drops \`SameSite=Strict\` state cookies during cross-origin OAuth redirects, breaking 001-oauth-pkce-login.
Always use \`SameSite=Lax\` as mandated in ADR-003-oauth-audit.
`);

write(".super-agent/memory/gotchas/pg-connection-pool-exhaustion.md", `
# Gotcha: PgBouncer Transaction Mode & SET LOCAL

Under PgBouncer transaction pooling, \`SET app.current_tenant_id\` leaks across tenants unless \`SET LOCAL\` is used inside an explicit transaction.
Affects 003-multi-tenant-rls and ADR-002-postgres-rls.
`);

write(".super-agent/memory/gotchas/stripe-webhook-retry-ordering.md", `
# Gotcha: Out-of-Order Stripe Webhook Retries

Stripe may deliver \`invoice.paid\` before \`customer.subscription.updated\`. Always compare \`event.created\` timestamps and enforce ADR-005-idempotency-keys.
Affects 004-webhook-idempotency and billing-ledger-glossary.
`);

write(".super-agent/memory/gotchas/redis-cluster-lua-hash-tags.md", `
# Gotcha: Redis Cluster CROSSSLOT in Lua Scripts

Multi-key Lua scripts fail with CROSSSLOT unless keys share a \`{tenant}\` hash tag.
Affects 005-rate-limiter-redis and ADR-004-rate-limiting.
`);

write(".super-agent/memory/gotchas/jwt-clock-skew.md", `
# Gotcha: JWT nbf/exp Clock Skew Across Regions

Allow 30s leeway when validating IdP JWT timestamps to avoid false 401 spikes across AWS regions.
Affects 001-oauth-pkce-login and ADR-003-oauth-audit.
`);

write(".super-agent/memory/domain/billing-ledger-glossary.md", `
# Domain Glossary: Billing Ledger

- **LedgerEntry**: Immutable double-entry financial record (never UPDATE/DELETE).
- **ExportBatch**: Async CSV export job governed by 002-billing-csv-export and ADR-005-idempotency-keys.
`);

write(".super-agent/memory/domain/auth-session-lifecycle.md", `
# Domain Model: Auth Session Lifecycle

Covers PKCE authorization, rotating refresh tokens, revocation lists, and audit logging defined in ADR-003-oauth-audit and 001-oauth-pkce-login.
`);

write(".super-agent/memory/domain/tenant-isolation-model.md", `
# Domain Model: Multi-Tenant Isolation

Defines tenant context propagation from JWT claims -> middleware -> PostgreSQL \`SET LOCAL\` RLS policies (ADR-002-postgres-rls, 003-multi-tenant-rls).
`);

// 5. Five Features in specs/ (001 has intentional spec drift!)
const spec001v1 = "# Spec 001: OAuth PKCE Login\nInitial spec version.\n";
const spec001v2 = `# Spec 001: OAuth PKCE Login & Refresh

## Requirements
- Implement OAuth 2.0 Authorization Code + PKCE flow with rotating refresh tokens (see ADR-003-oauth-audit).
- NFR-2: Enforce 5s per-attempt timeout with max 2 retries.
- Safari compatibility via \`SameSite=Lax\` (see oauth-samesite-safari).
- Added in v2: Record \`oauth.refresh.failed\` audit event on terminal failure.
`;
write("specs/001-oauth-pkce-login/spec.md", spec001v2);
write("specs/001-oauth-pkce-login/plan.md", `
---
source_spec_sha256: ${sha256(spec001v1)}
---
# Plan: 001-oauth-pkce-login
Implement PKCE verifier, encrypted token store, and refresh retry wrapper in \`src/auth/oauth.ts\`.
`);
write("specs/001-oauth-pkce-login/tasks.md", `
---
source_spec_sha256: ${sha256(spec001v1)}
---
# Tasks: 001-oauth-pkce-login

- [x] T001 [owner:@linh] Implement PKCE challenge & state nonce validation
- [x] T002 [owner:@linh] Encrypted token storage adapter
- [x] T003 [owner:@linh] Configure SameSite=Lax cookie per Safari gotcha
- [ ] T004 [owner:@truongnat] [wip] Add 5s timeout retry + ADR-003 failure audit log
- [ ] T005 [owner:@nam] End-to-end OAuth integration tests
`);
write("specs/001-oauth-pkce-login/checklists/requirements.md", `
# Reviewer Checklist: 001-oauth-pkce-login

- [x] PKCE state & nonce verified against replay attacks
- [x] SameSite=Lax verified on Safari
- [x] Unit tests cover happy-path token refresh
- [ ] Failure branch records \`oauth.refresh.failed\` per ADR-003
`);

const spec002 = `# Spec 002: Billing CSV Export
Stream double-entry ledger exports as chunked CSV with idempotent export job creation (ADR-005-idempotency-keys, billing-ledger-glossary).
`;
write("specs/002-billing-csv-export/spec.md", spec002);
write("specs/002-billing-csv-export/plan.md", `---\nsource_spec_sha256: ${sha256(spec002)}\n---\n# Plan: 002-billing-csv-export\nStreamed cursor export in \`src/billing/export.ts\`.\n`);
write("specs/002-billing-csv-export/tasks.md", `---\nsource_spec_sha256: ${sha256(spec002)}\n---\n# Tasks: 002-billing-csv-export\n- [x] T001 [owner:@nam] CSV serializer with RFC-4180 escaping\n- [x] T002 [owner:@nam] Idempotency-Key job deduplication\n- [ ] T003 [owner:@minh] [wip] Streaming cursor pagination for >100k rows\n- [ ] T004 Memory ceiling benchmark test\n`);
write("specs/002-billing-csv-export/checklists/requirements.md", `- [x] RFC-4180 formula injection protection\n- [ ] Verified peak RAM < 64MB on 100k rows\n`);

const spec003 = `# Spec 003: Multi-Tenant Row-Level Security
Enforce PostgreSQL RLS on all tenant-owned tables using \`SET LOCAL\` inside transactions (ADR-002-postgres-rls, pg-connection-pool-exhaustion).
`;
write("specs/003-multi-tenant-rls/spec.md", spec003);
write("specs/003-multi-tenant-rls/plan.md", `---\nsource_spec_sha256: ${sha256(spec003)}\n---\n# Plan: 003-multi-tenant-rls\nExpand-contract RLS rollout per ADR-006.\n`);
write("specs/003-multi-tenant-rls/tasks.md", `---\nsource_spec_sha256: ${sha256(spec003)}\n---\n# Tasks: 003-multi-tenant-rls\n- [ ] T001 [owner:@minh] Add tenant_id RLS policies\n- [ ] T002 Cross-tenant isolation fuzz test\n`);

const spec004 = `# Spec 004: Webhook Idempotency & Outbox
Guarantee exactly-once webhook processing under out-of-order Stripe retries (ADR-001-event-bus, ADR-005-idempotency-keys, stripe-webhook-retry-ordering).
`;
write("specs/004-webhook-idempotency/spec.md", spec004);
write("specs/004-webhook-idempotency/plan.md", `---\nsource_spec_sha256: ${sha256(spec004)}\n---\n# Plan: 004-webhook-idempotency\nDedupe table + timestamp guard.\n`);
write("specs/004-webhook-idempotency/tasks.md", `---\nsource_spec_sha256: ${sha256(spec004)}\n---\n# Tasks: 004-webhook-idempotency\n- [x] T001 [owner:@nam] Dedupe table migration\n- [x] T002 [owner:@nam] Out-of-order timestamp guard\n- [x] T003 [owner:@linh] Replay test suite\n`);

const spec005 = `# Spec 005: Distributed Redis Rate Limiter
Sliding-window Lua rate limiter using Redis Cluster hash tags (ADR-004-rate-limiting, redis-cluster-lua-hash-tags).
`;
write("specs/005-rate-limiter-redis/spec.md", spec005);

// 6. Handoffs (4 file-per-item briefs)
write(".super-agent/handoffs/1766500100-linh-001-oauth-pkce-login.md", `
---
feature: 001-oauth-pkce-login
author: linh
timestamp: 1766500100
---
# Handoff: 001-oauth-pkce-login

## Summary
Completed T001–T003 (PKCE flow, encrypted storage, SameSite=Lax cookie). Note that \`spec.md\` was updated to require \`oauth.refresh.failed\` audit logging per ADR-003.

## Next Exact Step
Finish T004 in \`src/auth/oauth.ts\`: add 5s AbortController timeout on retry and log failure events, then run unit tests.
`);

write(".super-agent/handoffs/1766500200-nam-002-billing-csv-export.md", `
---
feature: 002-billing-csv-export
author: nam
timestamp: 1766500200
---
# Handoff: 002-billing-csv-export

## Summary
RFC-4180 CSV escaping and Idempotency-Key dedupe are merged. Cursor pagination still buffers all rows in memory.

## Next Exact Step
Switch \`exportLedgerCsv\` in \`src/billing/export.ts\` to async generator streaming and add 100k-row memory test.
`);

write(".super-agent/handoffs/1766500300-minh-003-multi-tenant-rls.md", `
---
feature: 003-multi-tenant-rls
author: minh
timestamp: 1766500300
---
# Handoff: 003-multi-tenant-rls

## Summary
Drafted RLS policy matrix for 12 tenant tables; confirmed PgBouncer requires \`SET LOCAL\` inside transactions.

## Next Exact Step
Generate expand-phase SQL migration using \`db-migration\` skill.
`);

// 7. Sample source files (committed, then modified to create rich live working diff!)
write("src/auth/oauth.ts", `
export async function refresh(token: string) {
  return await fetchToken(token);
}

async function fetchToken(token: string): Promise<{ sub: string; accessToken: string } | null> {
  return { sub: "usr_123", accessToken: token };
}
`);

write("src/billing/export.ts", `
export async function exportLedgerCsv(tenantId: string): Promise<string> {
  return "id,amount,currency\\n1,4200,USD\\n";
}
`);

write("src/middleware/rateLimit.ts", `
export function rateLimitKey(tenantId: string, route: string): string {
  return \`rl:\${tenantId}:\${route}\`;
}
`);

write("README.md", `# Super Agent Demo Workspace\nRich seeded repository for full UAT.\n`);

// 8. Initialize real Git repo, commit baseline, create 2 worktrees, and make live uncommitted diffs
git("init -b main");
git('config user.email "truongdq.dev@gmail.com"');
git('config user.name "TruongDQ"');
git("remote add origin https://github.com/2tsoftwareapp/super-agent.git");
git("add .");
git('commit -m "chore: seed baseline demo workspace"');

// Create 2 realistic worktrees
git("worktree add -b feat/001-oauth-refresh .super-agent/worktrees/feat-001-oauth main");
git("worktree add -b review/pr-42 .super-agent/worktrees/review-pr-42 main");

// Modify 3 files in main checkout so WorkInspector -> Diff tab shows rich real diff
write("src/auth/oauth.ts", `
export async function refresh(token: string) {
  const controller = new AbortController();
  const timer = setTimeout(() => controller.abort(), 5000);
  try {
    const next = await fetchTokenWithRetry(token, 2, controller.signal);
    if (!next) {
      auditLog.record("oauth.refresh.failed", { reason: "empty_response" });
      return null;
    }
    auditLog.record("oauth.refresh", { userId: next.sub });
    return next;
  } finally {
    clearTimeout(timer);
  }
}

const auditLog = { record: (_event: string, _meta: Record<string, unknown>) => {} };
async function fetchTokenWithRetry(token: string, _retries: number, _signal: AbortSignal) {
  return { sub: "usr_123", accessToken: token };
}
`);

write("src/billing/export.ts", `
export async function* exportLedgerCsv(tenantId: string, idempotencyKey: string): AsyncGenerator<string> {
  if (!idempotencyKey) throw new Error("Idempotency-Key required per ADR-005");
  yield "id,tenant,amount,currency\\n";
  yield \`1,\${tenantId},4200,USD\\n\`;
}
`);

write("src/middleware/rateLimit.ts", `
export function rateLimitKey(tenantId: string, route: string): string {
  // Hash tag {tenantId} prevents Redis Cluster CROSSSLOT errors
  return \`rl:{\${tenantId}}:\${route}\`;
}
`);

console.log(`Seeded rich demo workspace at: ${target}`);
