import assert from "node:assert/strict";
import { readdirSync, readFileSync } from "node:fs";
import ts from "typescript";

function loadTsModule(path) {
  const source = readFileSync(path, "utf8");
  const output = ts.transpileModule(source, {
    compilerOptions: { module: ts.ModuleKind.CommonJS, target: ts.ScriptTarget.ES2022 },
  }).outputText;
  const module = { exports: {} };
  new Function("exports", "module", output)(module.exports, module);
  return module.exports;
}

const { stripMarkdownComments } = loadTsModule(new URL("../src/lib/markdown.ts", import.meta.url));

{
  const input = "Use `<!-- marker -->` here.\n";
  assert.equal(stripMarkdownComments(input), input, "inline code must keep comment-like text verbatim");
}
{
  const input = "before\n\n  ```markdown\n  <!-- sample comment -->\n  ```\n\nafter\n";
  assert.equal(stripMarkdownComments(input), input, "indented fenced code must keep sample comments verbatim");
}
{
  const input = "<!-- template guidance -->\n# Visible\n";
  assert.equal(stripMarkdownComments(input), "# Visible\n", "template comments outside code are removed");
}
{
  const input = "before\n~~~\n<!-- sample -->\n~~~\nafter\n";
  assert.equal(stripMarkdownComments(input), input, "tilde fences keep sample comments verbatim");
}


const workspaceModulePath = new URL("../src/lib/workspaceSessions.ts", import.meta.url);
const {
  workspaceKey,
  sessionKey,
  upsertWorkspace,
  emptyWorkspace,
  appendStreamDelta,
  stepWorkspaceMatches,
  hydrateWorkspacesFromRuns,
} = loadTsModule(workspaceModulePath);
const {
  parseSlashCommand,
  filterSlashCommands,
  SPECKIT_SLASH_COMMANDS,
} = loadTsModule(new URL("../src/lib/slashCommands.ts", import.meta.url));

{
  const project = "/repo";
  const feature = "001-alpha";
  const specifyKey = workspaceKey(project, feature, "specify");
  const planKey = workspaceKey(project, feature, "plan");
  const otherFeatureKey = workspaceKey(project, "002-beta", "plan");
  assert.notEqual(specifyKey, planKey, "workspace keys must be separate per step");
  assert.notEqual(planKey, otherFeatureKey, "workspace keys must be separate per feature");

  const specifyContext = { projectRoot: project, featureSlug: feature, step: "specify" };
  const planContext = { projectRoot: project, featureSlug: feature, step: "plan" };
  let workspaces = {};
  workspaces = upsertWorkspace(workspaces, specifyKey, specifyContext, (ws) => ({ ...ws, draft: "spec draft" }));
  workspaces = upsertWorkspace(workspaces, planKey, planContext, (ws) => ({ ...ws, draft: "plan draft" }));
  assert.equal(workspaces[specifyKey].draft, "spec draft", "specify draft survives independently");
  assert.equal(workspaces[planKey].draft, "plan draft", "plan draft survives independently");

  workspaces = upsertWorkspace(workspaces, specifyKey, specifyContext, (ws) => appendStreamDelta(ws, "hello"));
  workspaces = upsertWorkspace(workspaces, specifyKey, specifyContext, (ws) => appendStreamDelta(ws, " world"));
  assert.equal(workspaces[specifyKey].messages.at(-1).text, "hello world", "stream deltas append to the originating assistant message");
  assert.equal(workspaces[planKey].messages.length, 0, "stream deltas do not leak into another step");

  assert.equal(stepWorkspaceMatches(workspaces[specifyKey], project, feature, "specify"), true, "originating step matches its workspace");
  assert.equal(stepWorkspaceMatches(workspaces[specifyKey], project, feature, "plan"), false, "other steps do not match the originating workspace");
  assert.deepEqual(emptyWorkspace(planContext).draft, "", "new workspaces start with an empty draft");

  const constitutionAlpha = { projectRoot: project, featureSlug: feature, step: "constitution" };
  const constitutionBeta = { projectRoot: project, featureSlug: "002-beta", step: "constitution" };
  assert.equal(
    workspaceKey(project, feature, "constitution"),
    workspaceKey(project, "002-beta", "constitution"),
    "constitution is a project-level workspace across features",
  );
  assert.equal(emptyWorkspace(constitutionAlpha).featureSlug, null, "constitution workspace state is normalized to the project");
  workspaces = upsertWorkspace(workspaces, workspaceKey(project, feature, "constitution"), constitutionBeta, (ws) => ws);
  assert.equal(
    workspaces[workspaceKey(project, feature, "constitution")].featureSlug,
    null,
    "upserting constitution from another feature keeps project-level ownership",
  );
}

const bridgeSource = readFileSync(new URL("../src/lib/useDaemonEventBridge.ts", import.meta.url), "utf8");
const chatPanelSource = readFileSync(new URL("../src/components/ChatPanel.tsx", import.meta.url), "utf8");
const artifactPanelSource = readFileSync(new URL("../src/components/ArtifactPanel.tsx", import.meta.url), "utf8");

{
  assert.match(chatPanelSource, /^\s+model: runModel,$/m, "the selected model (built-in or agent-native) is sent to the backend");
  assert.match(chatPanelSource, /description: "custom"/, "a persisted custom model stays visible in the selector options");
  assert.match(chatPanelSource, /hasSearch/, "the model selector offers search like the other chat selectors");
  assert.doesNotMatch(chatPanelSource, /Typeahead/, "the model picker uses the same Selector control as the other chat selects");
  assert.doesNotMatch(
    chatPanelSource,
    /setMessages\(\[\]\);\s*\}, \[step, projectRoot, featureSlug\]\);/,
    "context switches must not reset the transcript because workspaces are keyed per step",
  );
  assert.match(chatPanelSource, /run_id: runId/, "run_step sends a client-generated run id");
  assert.match(bridgeSource, /updateRunWorkspace|applyStepStreamToWorkspace/, "stream events update the originating workspace rather than the visible step");
  assert.match(chatPanelSource, /registerRun\(runId, key\)/, "runs are registered against their workspace before invocation");
  assert.match(bridgeSource, /rekeyRunWorkspace\(ev\.run_id, p\.feature_slug\)/, "specify workspaces follow the feature created by the backend");
  assert.match(bridgeSource, /workspaceContextForRun\(ev\.run_id\)/, "done handling uses the pinned run context rather than the visible step");
  assert.doesNotMatch(chatPanelSource, /kind === "done"[\s\S]{0,500}failedPrompt: null/, "a trailing done event must not erase a failed prompt restored for retry");
  assert.match(chatPanelSource, /cancel_run", \{ runId: activeRunId \}/, "stop cancellation targets the run displayed in the current workspace");
}
{
  assert.match(artifactPanelSource, /target\.key !== identityKey/, "saves are bound to the currently loaded artifact identity");
  assert.match(artifactPanelSource, /draftsRef\.current\.get\(identityKey\)/, "artifact drafts are restored by project-feature-file identity");
  assert.match(artifactPanelSource, /loadGenerationRef\.current !== generation/, "stale artifact loads cannot overwrite the active file buffer");
}


const appSource = readFileSync(new URL("../src/App.tsx", import.meta.url), "utf8");
const commandsDir = new URL("../src-tauri/crates/daemon-core/src/commands/", import.meta.url);
const commandsSource =
  readdirSync(commandsDir)
    .map((file) => readFileSync(new URL(file, commandsDir), "utf8"))
    .join("\n") +
  "\n" +
  readFileSync(new URL("../src-tauri/crates/daemon-core/src/events.rs", import.meta.url), "utf8");
{
  assert.match(appSource, /if \(selectNewest\) return state\.features\[state\.features\.length - 1\]/, "specify completion selects the newest created feature");
  assert.match(appSource, /setActiveStep\("specify"\)/, "specify completion returns to the workspace whose spec is opened");
  assert.match(appSource, /completedFeatureSlug != null/, "failed specify runs do not trigger created-feature navigation");
  assert.match(commandsSource, /RunContext \{\s*feature_slug: Option<String>,?\s*\}/, "backend streams the feature target pinned to each run");
  assert.match(commandsSource, /emit\(StepStreamPayload::RunContext/, "backend emits run context before streaming output");
  assert.match(commandsSource, /specify_context_pending/, "specify migration waits until the new feature artifact exists so failed runs keep their prompt in the originating workspace");
  assert.match(commandsSource, /Done \{\s*feature_slug: Option<String>,?\s*\}/, "done events report whether a feature artifact was actually committed");
  assert.match(appSource, /close_project_lsp/, "switching projects shuts down language servers for the previous project");
  assert.match(commandsSource, /shutdown_project/, "backend exposes project-scoped LSP shutdown");
}

const sidebarSource = readFileSync(new URL("../src/components/Sidebar.tsx", import.meta.url), "utf8");
const providerSetupSource = readFileSync(new URL("../src/components/ProviderSetup.tsx", import.meta.url), "utf8");
const memoryBrowserSource = readFileSync(new URL("../src/components/MemoryBrowser.tsx", import.meta.url), "utf8");
const stepsLibSource = readFileSync(new URL("../src/lib/steps.ts", import.meta.url), "utf8");
{
  assert.match(chatPanelSource, /stepWorkspaceMatches/, "step navigation finds run state at the originating workspace step");
  assert.match(sidebarSource, /approval pending/, "sidebar exposes pending approval indicators");
  assert.match(chatPanelSource, /approval pending/, "step navigation exposes pending approval indicators at the originating step");
  assert.match(chatPanelSource, /blockedTarget/, "blocked pipeline steps expose prerequisite navigation");
  assert.match(chatPanelSource, /Go to \$\{target\}|aria-label=\{`Go to/, "prerequisite navigation jumps to the blocking step");
  assert.doesNotMatch(chatPanelSource, /disabled=\{blocked\}/, "blocked steps stay navigable — the gate blocks runs, not viewing workspaces");
  assert.match(stepsLibSource, /case "clarify":\s*return "none"/, "spec.md existing does not mark clarify as completed");
  assert.match(sidebarSource, /\/3 docs/, "feature rows distinguish artifact/document presence from run state");
}
{
  assert.match(providerSetupSource, /get_embedding_settings/, "provider settings load persisted embedding overrides");
  assert.match(providerSetupSource, /save_embedding_settings/, "provider settings save embedding overrides");
  assert.match(providerSetupSource, /SUPER_AGENT_EMBEDDING_PROVIDER/, "embedding settings document environment precedence");
  assert.match(commandsSource, /embedding-settings\.json/, "embedding overrides persist in app data");
  assert.match(commandsSource, /embedding_capable/, "embedding provider validation rejects non-embedding vendors");
}
{
  assert.match(appSource, /MemoryBrowser/, "app wires the memory browser dialog");
  assert.match(sidebarSource, /Project memory/, "sidebar exposes project memory");
  assert.match(memoryBrowserSource, /search_memory_pages/, "memory browser searches project-scoped memory pages");
  assert.match(memoryBrowserSource, /read_memory_page/, "memory browser reads full memory pages");
  assert.match(commandsSource, /search_memory_pages/, "backend exposes memory page search");
  assert.match(commandsSource, /read_memory_page/, "backend exposes memory page reads");
}
{
  const settingsViewSource = readFileSync(new URL("../src/components/SettingsView.tsx", import.meta.url), "utf8");
  const customSelectSource = readFileSync(new URL("../src/components/CustomSelect.tsx", import.meta.url), "utf8");
  assert.match(appSource, /<Sidebar/, "app mounts the unified Paseo-style Sidebar (nav + workflows)");
  assert.match(sidebarSource, /aria-label="Primary navigation"/, "Sidebar exposes primary navigation for Work/Reviews/Knowledge/Settings");
  assert.match(appSource, /SettingsView/, "app wires the v4 SettingsView");
  assert.match(settingsViewSource, /get_agents_config/, "settings loads local ACP agents.yaml");
  assert.match(settingsViewSource, /save_agents_config/, "settings persists local ACP agents.yaml");
  assert.match(settingsViewSource, /test_acp_agent/, "settings supports live ACP handshake testing");
  assert.match(settingsViewSource, /list_skills/, "settings displays loaded skills");
  assert.match(settingsViewSource, /list_workflows/, "settings displays loaded YAML workflows");
  assert.doesNotMatch(settingsViewSource, /<select[\s>]/, "settings uses CustomSelect instead of raw native <select>");
  assert.match(customSelectSource, /role="combobox"/, "CustomSelect exposes combobox accessibility role");
  assert.match(customSelectSource, /role="listbox"/, "CustomSelect exposes listbox accessibility role");
  assert.match(customSelectSource, /Escape/, "CustomSelect dismisses on Escape");
}
{
  const { parseUnifiedDiff } = loadTsModule(new URL("../src/lib/diffParser.ts", import.meta.url));
  const sample = [
    "diff --git a/src/auth/oauth.ts b/src/auth/oauth.ts",
    "index 111..222 100644",
    "--- a/src/auth/oauth.ts",
    "+++ b/src/auth/oauth.ts",
    "@@ -40,3 +40,4 @@",
    " export async function refresh(t: string) {",
    "-  return fetchToken(t);",
    "+  const next = await fetchTokenWithRetry(t, 2);",
    "+  return next;",
    " }",
  ].join("\n");
  const files = parseUnifiedDiff(sample);
  assert.equal(files.length, 1, "parses one file from unified diff");
  assert.equal(files[0].path, "src/auth/oauth.ts");
  assert.equal(files[0].additions, 2);
  assert.equal(files[0].deletions, 1);
  assert.equal(files[0].lines.find((l) => l.kind === "add").newLine, 41);

  const reviewsSource = readFileSync(new URL("../src/components/ReviewsView.tsx", import.meta.url), "utf8");
  const settingsSource = readFileSync(new URL("../src/components/SettingsView.tsx", import.meta.url), "utf8");
  assert.match(appSource, /ReviewsView/, "app mounts ReviewsView for the Reviews rail tab");
  assert.match(reviewsSource, /list_pull_requests/, "ReviewsView loads PRs from team-sync");
  assert.match(reviewsSource, /submit_pr_review/, "ReviewsView submits batched reviews with checklist sign-off");
  assert.match(reviewsSource, /create_pr_worktree/, "ReviewsView supports on-demand PR worktree checkout");
  assert.match(settingsSource, /get_mcp_status/, "SettingsView displays Built-in MCP status");
  assert.match(settingsSource, /list_external_mcp/, "SettingsView displays external .super-agent/mcp.json servers");
  assert.match(settingsSource, /detect_forge/, "SettingsView displays detected GitHub/GitLab forge");
}
{
  const { layoutGraphNodes, computeGraphBounds } = loadTsModule(new URL("../src/lib/graphLayout.ts", import.meta.url));
  const pos = layoutGraphNodes(["adr003", "spec001", "gotcha1"]);
  assert.equal(Object.keys(pos).length, 3, "layoutGraphNodes positions every node");
  assert.ok(
    pos.adr003.x !== pos.spec001.x || pos.adr003.y !== pos.spec001.y,
    "surrounding nodes do not overlap focal node",
  );

  // Lock collision-free multi-ring layout for dense real-repo graphs (23+ nodes)
  const denseIds = Array.from({ length: 25 }, (_, i) => `node-${i}`);
  const densePos = layoutGraphNodes(denseIds);
  const denseList = Object.values(densePos);
  assert.equal(denseList.length, 25, "layoutGraphNodes positions all 25 nodes");
  for (let i = 0; i < denseList.length; i += 1) {
    for (let j = i + 1; j < denseList.length; j += 1) {
      const a = denseList[i];
      const b = denseList[j];
      const overlaps =
        a.x < b.x + b.width &&
        a.x + a.width > b.x &&
        a.y < b.y + b.height &&
        a.y + a.height > b.y;
      assert.equal(overlaps, false, `nodes ${a.id} and ${b.id} must not overlap`);
    }
  }
  const denseBounds = computeGraphBounds(densePos);
  assert.ok(denseBounds.width > 760 && denseBounds.height > 440, "computeGraphBounds expands viewBox for dense graphs");

  const knowledgeSource = readFileSync(new URL("../src/components/KnowledgeView.tsx", import.meta.url), "utf8");
  const settingsSource = readFileSync(new URL("../src/components/SettingsView.tsx", import.meta.url), "utf8");
  assert.match(appSource, /KnowledgeView/, "app mounts KnowledgeView for the Knowledge rail tab");
  assert.match(knowledgeSource, /search_knowledge_graph/, "KnowledgeView runs hybrid vector + graph search");
  assert.match(knowledgeSource, /promote_to_team_memory/, "KnowledgeView supports promoting notes to .super-agent/memory/");
  assert.match(knowledgeSource, /init_team_config/, "KnowledgeView supports zero-config team repo bootstrap");
  assert.match(knowledgeSource, /Cite in Chat/, "KnowledgeView supports citing ADR/Gotcha directly into Work chat");
  assert.match(settingsSource, /Knowledge Graph & Vector/, "SettingsView exposes Knowledge Graph & Neo4j configuration");

  const repoInfoSource = readFileSync(new URL("../src/lib/repoInfo.ts", import.meta.url), "utf8");
  const headerSource = readFileSync(new URL("../src/components/WorkspaceHeader.tsx", import.meta.url), "utf8");
  const paletteSource = readFileSync(new URL("../src/components/CommandPalette.tsx", import.meta.url), "utf8");
  const bannersSource = readFileSync(new URL("../src/components/WorkBanners.tsx", import.meta.url), "utf8");
  const inspectorSource = readFileSync(new URL("../src/components/WorkInspector.tsx", import.meta.url), "utf8");
  assert.match(appSource, /WorkspaceHeader/, "App mounts the workspace header above the chat");
  assert.match(appSource, /CommandPalette/, "App mounts zero-animation CommandPalette");
  assert.match(appSource, /WorkInspector/, "App mounts 3-tab WorkInspector");
  assert.match(appSource, /onFixWithAgent/, "App connects ReviewsView Fix with Agent to Work chat");
  assert.match(appSource, /onCiteInChat/, "App connects KnowledgeView Cite in Chat to Work chat");
  assert.match(repoInfoSource, /get_git_branch/, "repo info loads the live git branch");
  assert.doesNotMatch(headerSource, /GitBranch/, "git branch lives in the composer, not the header");
  assert.match(chatPanelSource, /ariaLabel="Git branch"/, "ChatPanel composer exposes the git branch selector");
  assert.match(chatPanelSource, /checkout_git_branch/, "ChatPanel can switch git branches");
  assert.match(paletteSource, /Escape/, "CommandPalette closes on Escape");
  assert.doesNotMatch(chatPanelSource, /WorkflowStepper/, "top stage bar is removed in favor of /speckit.* slash commands");
  assert.match(chatPanelSource, /parseSlashCommand/, "ChatPanel routes /speckit.* slash commands and defaults to freeform chat");
  assert.match(chatPanelSource, /sessionKey\(context\.projectRoot, context\.featureSlug, chatId\)/, "ChatPanel isolates each New chat by chatId and unifies feature threads");
  assert.match(appSource, /setActiveChatId\(crypto\.randomUUID\(\)\)/, "New chat generates a fresh chatId so it never reuses previous chat content");
  assert.match(appSource, /if \(activeChatIdRef\.current\) return null;/, "refreshPipeline does not yank an active New chat back to an old feature");

  // Runtime behavior locks for New chat isolation + slash command routing
  const chatA = sessionKey("/repo", null, "chat-a");
  const chatB = sessionKey("/repo", null, "chat-b");
  assert.notEqual(chatA, chatB, "two New chat sessions must have distinct keys");
  assert.equal(
    sessionKey("/repo", "001-feat", "chat-a"),
    sessionKey("/repo", "001-feat", null),
    "feature threads stay unified regardless of chatId",
  );
  const hydrated = hydrateWorkspacesFromRuns([
    {
      run_id: "r1",
      project_root: "/repo",
      feature_slug: null,
      chat_id: "chat-a",
      step: "chat",
      user_input: "old question",
      status: "done",
      started_at_ms: 1,
      events: [{ seq: 1, run_id: "r1", ts_ms: 2, type: "step_stream", payload: { kind: "delta", text: "old answer" } }],
      pending_approvals: [],
      latest_seq: 1,
    },
  ]);
  assert.equal(hydrated.workspaces[chatA]?.messages.length, 2, "hydrated run restores into its own chat session");
  assert.equal(hydrated.workspaces[chatB], undefined, "hydrated runs never leak into a brand-new chat session");

  assert.equal(parseSlashCommand("explain this repo"), null, "normal messages route to freeform chat");
  assert.equal(parseSlashCommand("/speckit.plan auth")?.step, "plan", "/speckit.plan routes to plan step");
  assert.equal(parseSlashCommand("/implement")?.step, "implement", "short slash alias /implement works");
  assert.deepEqual(
    SPECKIT_SLASH_COMMANDS.map((c) => c.order),
    [1, 2, 3, 4, 5, 6, 7, 8, 9],
    "Spec Kit slash commands carry sequential 1..9 flow numbers",
  );
  assert.equal(filterSlashCommands("/").length, 9, "typing / shows all 9 Spec Kit commands");
  assert.equal(filterSlashCommands("/plan").length, 1, "typing /plan narrows autocomplete to /speckit.plan");
  assert.equal(filterSlashCommands("/plan build it").length, 0, "typing space closes slash autocomplete");
  assert.match(bannersSource, /get_latest_handoff/, "WorkBanners shows teammate handoff resume strip");
  assert.match(bannersSource, /check_feature_spec_drift/, "WorkBanners shows spec-drift warning");
  assert.match(inspectorSource, /get_working_diff/, "WorkInspector Diff tab shows live working tree diff");
  assert.match(inspectorSource, /write_team_handoff/, "WorkInspector Checks tab writes file-per-item handoff");
  assert.match(sidebarSource, /Recent handoffs/, "Sidebar displays recent teammate handoffs");
  assert.doesNotMatch(sidebarSource, /SuperAgentLogo/, "Sidebar does not use a separate logo component");
  // The agent picker is only honest if the choice reaches the backend and runs through the ACP host.
  assert.match(chatPanelSource, /ariaLabel="ACP agent"/, "ChatPanel offers an ACP agent picker");
  assert.match(chatPanelSource, /agent_id: isAuto \? AUTO_AGENT_ID : activeAgent\?\.id/, "ChatPanel sends the chosen agent to run_step");
  assert.match(commandsSource, /pub agent_id: Option<String>/, "RunStepInput accepts agent_id");
  assert.match(commandsSource, /acp_client::run_external_turn\(/, "run_step drives external ACP agents through the ACP host");
  assert.match(commandsSource, /acp_client::run_builtin_turn\(/, "built-in runs go through the ACP host too (Strict Host Guard)");
  assert.doesNotMatch(commandsSource, /agent_loop::run\(/, "run_step must not bypass the ACP host with a direct agent_loop::run");
  assert.match(commandsSource, /pub option_id: Option<String>|option_id: Option<String>,/, "respond_approval carries the agent's chosen option id");
  assert.match(chatPanelSource, /respond_approval", \{ approvalId: id, approved, optionId/, "ChatPanel answers approvals with approved + optionId");
  assert.match(commandsSource, /LoopbackMcpServer::start\(/, "external runs start the per-run loopback MCP server");
  assert.match(commandsSource, /mcp_servers: &mcp_specs/, "MCP server specs reach the ACP host");
  const daemonClientSource = readFileSync(new URL("../src/lib/daemon.ts", import.meta.url), "utf8");
  assert.match(daemonClientSource, /kind: "tool_use"[\s\S]*kind: "tool_result"/, "daemon client handles the tool events the backend actually emits");
  assert.match(bridgeSource, /applyStepStreamToWorkspace/, "the event bridge applies daemon step stream events through the shared reducer");
  assert.match(paletteSource, /ArrowDown/, "CommandPalette supports keyboard arrow navigation");
  assert.match(readFileSync(new URL("../src/components/ReviewsView.tsx", import.meta.url), "utf8"), /Re-run ACP Review/, "ReviewsView supports Re-run ACP Review");
  assert.match(knowledgeSource, /sa-graph-overlay-top/, "KnowledgeView shows floating graph telemetry overlay");
  assert.match(settingsSource, /Embedding Override/, "SettingsView renders inline Embedding Override controls");
  assert.match(settingsSource, /Sync &amp; PR Behavior/, "SettingsView renders Forge Sync & PR Behavior section");
  const indexCss = readFileSync(new URL("../src/index.css", import.meta.url), "utf8");
  assert.match(indexCss, /\.sa-diff-card\s*\{[^}]*flex-shrink:\s*0/, "diff cards do not collapse to thin lines in flex scroll containers");
  assert.match(indexCss, /\.sa-kb-input\s*\{[^}]*min-height:\s*38px/, "text inputs never collapse to 0px inside flex-column containers");
  const tauriConf = JSON.parse(readFileSync(new URL("../src-tauri/tauri.conf.json", import.meta.url), "utf8"));
  assert.equal(tauriConf.app.windows[0].maximized, true, "desktop window opens maximized by default");
}

{
  // recents: schema versioning + corrupt-state preservation
  const store = new Map();
  globalThis.localStorage = {
    getItem: (k) => (store.has(k) ? store.get(k) : null),
    setItem: (k, v) => void store.set(k, String(v)),
    removeItem: (k) => void store.delete(k),
  };
  const { getRecents, addRecent, removeRecent } = loadTsModule(new URL("../src/lib/recents.ts", import.meta.url));
  store.set("super-agent.recentProjects", JSON.stringify(["/a", "/b"])); // legacy v0
  assert.deepEqual(getRecents(), ["/a", "/b"], "legacy bare array still readable");
  addRecent("/c");
  assert.equal(JSON.parse(store.get("super-agent.recentProjects")).schemaVersion, 1, "rewritten as v1");
  assert.deepEqual(getRecents(), ["/c", "/a", "/b"]);
  removeRecent("/a");
  assert.deepEqual(getRecents(), ["/c", "/b"]);
  store.set("super-agent.recentProjects", "{ broken");
  assert.deepEqual(getRecents(), [], "corrupt state does not throw");
  assert.ok([...store.keys()].some((k) => k.startsWith("super-agent.recentProjects.corrupt.")), "corrupt value preserved");
  store.set("super-agent.recentProjects", JSON.stringify({ items: [1, "/ok", null] }));
  assert.deepEqual(getRecents(), ["/ok"], "non-string entries are dropped");
}

{
  // artifact diff: rendering, hunk decisions and snapshot history
  const { createRequire } = await import("node:module");
  const lineDiff = loadTsModule(new URL("../src/lib/lineDiff.ts", import.meta.url));
  const { diffLines, unifiedRows, splitRows, acceptHunk, rejectHunk } = lineDiff;

  const before = "keep\nold\nsame 1\nsame 2\ngone\ntail\n";
  const after = "keep\nnew\nsame 1\nsame 2\ntail\nextra\n";

  const require = createRequire(import.meta.url);
  const compiled = ts.transpileModule(
    readFileSync(new URL("../src/components/ArtifactDiff.tsx", import.meta.url), "utf8"),
    { compilerOptions: { module: ts.ModuleKind.CommonJS, target: ts.ScriptTarget.ES2022, jsx: ts.JsxEmit.ReactJSX } },
  ).outputText;
  const component = { exports: {} };
  new Function("exports", "module", "require", compiled)(component.exports, component, (id) =>
    id === "../lib/lineDiff" ? lineDiff : require(id),
  );
  const { createElement } = require("react");
  const { renderToStaticMarkup } = require("react-dom/server");
  const noop = () => {};
  const render = (a, b) =>
    renderToStaticMarkup(
      createElement(component.exports.ArtifactDiff, {
        before: a, after: b, disabled: false, notice: null, canUndo: false,
        onAccept: noop, onReject: noop, onAcceptAll: noop, onRevert: noop, onUndo: noop,
      }),
    );
  const html = render(before, after);
  assert.match(html, /sa-diff-row compact add.*?>new</, "added lines render as additions");
  assert.match(html, /sa-diff-row compact del.*?>gone</, "removed lines render as removals");
  assert.match(html, /sa-diff-row compact same.*?>same 1</, "unchanged lines render as context");
  assert.match(html, /aria-label="Reject change 3"/, "every hunk has its own controls");
  assert.match(render(before, before), /No changes since the previous snapshot/);

  const segments = diffLines(before, after);
  assert.equal(segments.filter((s) => s.type === "change").length, 3);
  const pairs = splitRows(segments).filter((r) => r.kind === "pair");
  assert.ok(pairs.some((r) => r.left?.text === "old" && r.right?.text === "new"), "side by side pairs replacements");
  assert.ok(pairs.some((r) => r.left?.text === "gone" && r.right === null), "removals leave the right side empty");

  const long = Array.from({ length: 20 }, (_, i) => `line ${i}`).join("\n");
  const rows = unifiedRows(diffLines(long, long.replace("line 10", "changed")));
  assert.deepEqual(rows.filter((r) => r.kind === "gap").map((r) => r.count), [7, 6], "long unchanged runs fold");
  assert.equal(rows.find((r) => r.kind === "add").newLine, 11, "line numbers survive folding");

  assert.equal(rejectHunk(before, after, 0), "keep\nold\nsame 1\nsame 2\ntail\nextra\n");
  assert.equal(acceptHunk(before, after, 0), "keep\nnew\nsame 1\nsame 2\ngone\ntail\n");
  for (const [a, b] of [["", "a\n"], ["a\n", ""], ["a", "a\n"], ["a\r\nb\r\n", "a\r\nc\r\n"]]) {
    assert.equal(rejectHunk(a, b, 0), a, "rejecting the only hunk restores the exact previous bytes");
    assert.equal(acceptHunk(a, b, 0), b, "accepting the only hunk yields the exact proposed bytes");
  }

  const history = loadTsModule(workspaceModulePath);
  const key = history.artifactKey("/repo", "001", "spec.md");
  history.observeArtifact(key, "v1");
  history.observeArtifact(key, "v2");
  history.observeArtifact(key, "v3");
  assert.deepEqual(history.artifactSnapshot(key), { baseline: "v1", current: "v3" }, "diffs against the last accepted version");
  history.recordReviewerEdit(key, "v3", "v4");
  assert.equal(history.artifactSnapshot(key).baseline, "v1", "a reviewer edit keeps pending changes visible");
  history.decideArtifact(key, { baseline: "v1", current: "v1" });
  history.undoArtifactDecision(key);
  assert.deepEqual(history.artifactSnapshot(key), { baseline: "v1", current: "v4" }, "a revert can be undone");
  history.decideArtifact(key, { baseline: "v4", current: "v4" });
  history.recordReviewerEdit(key, "v4", "v5");
  assert.deepEqual(history.artifactSnapshot(key), { baseline: "v5", current: "v5" }, "own edits are not proposals");

  await history.captureArtifactSnapshots("/repo", "002", async (rel) => {
    if (rel === "plan.md") throw new Error("missing");
    return `${rel} v1`;
  });
  assert.equal(history.artifactSnapshot(history.artifactKey("/repo", "002", "spec.md")).baseline, "spec.md v1");
  assert.equal(history.artifactSnapshot(history.artifactKey("/repo", "002", "plan.md")), undefined);
  assert.match(chatPanelSource, /await captureArtifactSnapshots[\s\S]*?invoke\("run_step"/, "snapshots are taken before a run starts");
}

{
  const { applyStepStreamToWorkspace, mergeUsage } = loadTsModule(workspaceModulePath);
  const { modelMeta, estimateCost, CONTEXT_WARN_RATIO } = loadTsModule(new URL("../src/lib/models.ts", import.meta.url));
  let ws = emptyWorkspace({ projectRoot: "/repo", featureSlug: null, step: "plan" });
  const use = (model, input_tokens, output_tokens) => {
    ws = applyStepStreamToWorkspace(ws, { kind: "usage", model, input_tokens, output_tokens });
  };
  use("claude-sonnet-4-5", 1000, 200);
  use("claude-sonnet-4-5", 3000, 100);
  assert.deepEqual(ws.usage.byModel["claude-sonnet-4-5"], { input: 4000, output: 300 }, "requests add up to billed totals");
  assert.equal(ws.usage.contextTokens, 3100, "context fill is the latest request, not the sum");
  assert.equal(estimateCost(ws.usage.byModel), (4000 * 3 + 300 * 15) / 1e6);
  assert.equal(modelMeta("claude-haiku-4-5-20251001").contextLength, 200000, "dated ids share the alias entry");
  const catalog = [{ id: "v/m", context_length: 1000, pricing: { prompt: "0.000001", completion: "0.000002" } }];
  assert.equal(estimateCost({ "v/m": { input: 10, output: 10 } }, catalog), (10 * 1 + 10 * 2) / 1e6);
  assert.equal(estimateCost({ "v/unpriced": { input: 1, output: 1 } }, catalog), null, "no guessed prices");
  assert.equal(mergeUsage(ws.usage, ws.usage).byModel["claude-sonnet-4-5"].input, 8000);
  assert.ok(CONTEXT_WARN_RATIO < 0.85, "the warning comes before 85%");
}

console.log("regression helper tests passed");

{
  // session forks: linked branch up to the chosen turn, parent untouched
  const { forkSession, forkWorkspaceState, listSessions, parseSessionKey } = loadTsModule(workspaceModulePath);
  const parentKey = sessionKey("/repo", "001-alpha");
  const parent = {
    ...emptyWorkspace({ projectRoot: "/repo", featureSlug: "001-alpha", step: "plan" }),
    messages: [
      { role: "user", text: "use postgres" },
      { role: "assistant", text: "ok" },
      { role: "user", text: "add a cache" },
    ],
  };
  const before = structuredClone(parent);
  const fork = forkSession(parentKey, parent, 1, "abc");
  assert.deepEqual(fork.base, parent.messages.slice(0, 2), "history is copied up to the selected turn");
  assert.equal(fork.parentKey, parentKey, "fork links back to its parent");
  assert.notEqual(fork.key, parentKey, "fork is a separate session even within a feature");
  assert.deepEqual(parseSessionKey(fork.key), { projectRoot: "/repo", featureSlug: "001-alpha", chatId: "fork-abc" });
  fork.base[0].text = "changed";
  assert.deepEqual(parent, before, "parent transcript is not mutated");
  assert.equal(sessionKey("/repo", "001-alpha", "chat-1"), parentKey, "plain chat ids still defer to the feature");

  const listed = listSessions({
    [parentKey]: parent,
    [fork.key]: forkWorkspaceState(fork),
    [sessionKey("/repo", null, "parallel-1")]: parent,
    [sessionKey("/repo", null, "empty")]: emptyWorkspace({ projectRoot: "/repo", featureSlug: null, step: "plan" }),
  });
  assert.deepEqual(listed.map((s) => s.title), ["001-alpha", "changed"], "parallel lanes and empty chats are hidden");
}

{
  // forks keep their own session when specify creates a feature
  const { forkSession, followsCreatedFeature } = loadTsModule(workspaceModulePath);
  const source = emptyWorkspace({ projectRoot: "/repo", featureSlug: null, step: "specify" });
  const fork = forkSession(sessionKey("/repo", null, "chat-1"), { ...source, messages: [] }, 0, "xyz");
  const run = (chatId) => ({
    run_id: `run-${chatId}`,
    step: "specify",
    project_root: "/repo",
    feature_slug: "002-new", // as saved by the daemon after the feature was created
    chat_id: chatId,
    user_input: "add login",
    status: "done",
    events: [],
    pending_approvals: [],
  });

  const restored = hydrateWorkspacesFromRuns([run(fork.chatId)], [fork]);
  assert.deepEqual(Object.keys(restored.workspaces), [fork.key], "fork runs return to the fork after a restart");
  assert.equal(restored.workspaces[fork.key].featureSlug, null);
  assert.equal(restored.runWorkspaces[`run-${fork.chatId}`], fork.key);
  assert.deepEqual(
    Object.keys(hydrateWorkspacesFromRuns([run("chat-1")], [fork]).workspaces),
    [sessionKey("/repo", "002-new")],
    "a plain chat still moves to the feature it created",
  );

  assert.equal(followsCreatedFeature(fork.key), false, "a fork is not left when it creates a feature");
  assert.equal(followsCreatedFeature(sessionKey("/repo", "002-new")), true);
  assert.equal(followsCreatedFeature(sessionKey("/repo", null, "chat-1")), true);
  assert.equal(followsCreatedFeature(null), true);
}

{
  // quick search: all terms must match, title hits rank first, fast on a large history
  const { searchDocs } = loadTsModule(new URL("../src/lib/quickSearch.ts", import.meta.url));
  const doc = (id, kind, title, body) => ({ id, kind, title, body, target: id });
  const docs = [
    doc("a", "message", "notes", "we picked the Axum server"),
    doc("b", "message", "axum server", "unrelated"),
    doc("c", "artifact", "plan.md", "axum only"),
  ];
  const hits = searchDocs(docs, "AXUM server");
  assert.deepEqual(hits.map((h) => h.id), ["b", "a"], "title matches come first and every term is required");
  assert.match(hits[1].snippet, /Axum server/, "snippet shows the match");
  assert.deepEqual(searchDocs(docs, "  "), [], "empty query returns nothing");

  const many = Array.from({ length: 20_000 }, (_, i) => doc(String(i), "message", `chat ${i}`, "lorem ipsum ".repeat(100)));
  const started = performance.now();
  assert.equal(searchDocs(many, "ipsum missing-term").length, 0);
  assert.equal(searchDocs(many, "lorem").length, 5, "results are capped per kind");
  assert.ok(performance.now() - started < 150, "searching 24 MB of history stays under 150 ms");
}

{
  const { migrateStoredModel } = loadTsModule(new URL("../src/lib/modelIds.ts", import.meta.url));
  const run = (entries) => {
    const map = new Map(Object.entries(entries));
    migrateStoredModel({ getItem: (k) => map.get(k) ?? null, setItem: (k, v) => map.set(k, v) });
    return map.get("super-agent-model");
  };
  assert.equal(run({ "super-agent-model": "claude-sonnet-4-5" }), "claude-sonnet-5-6", "retired default is replaced");
  assert.equal(run({ "super-agent-model": "claude-opus-4-1" }), "claude-opus-5-6");
  assert.equal(run({ "super-agent-model": "claude-opus-4-8" }), "claude-opus-4-8", "served ids are kept");
  assert.equal(
    run({ "super-agent-provider": "bedrock", "super-agent-model": "claude-sonnet-4-5" }),
    "claude-sonnet-4-5",
    "other providers keep their ids",
  );
}
