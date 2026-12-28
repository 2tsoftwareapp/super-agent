import type { StepId } from "../types";
import type { DaemonStepStreamPayload, RunSnapshot } from "./daemon";

const CANCELLED_MESSAGE = "cancelled by user";

function shortArtifactPath(path: string): string {
  const parts = path.split(/[/\\]/);
  return parts.length > 2 ? parts.slice(-2).join("/") : path;
}

export type Msg =
  | { role: "user"; text: string }
  | { role: "assistant"; text: string; author?: MsgAuthor }
  | { role: "system"; variant: "info" | "success" | "error" | "warning" | "tool"; text: string };

/** Which agent/model produced an assistant message, captured when the run started. */
export interface MsgAuthor {
  name: string;
  detail: string;
}

export interface ApprovalReq {
  approval_id: string;
  tool: string;
  detail: string;
  preview: string | null;
  /** Choices offered by an external ACP agent (empty for built-in tool approvals). */
  options?: { option_id: string; name: string; kind: string }[];
  /** The agent asked a question instead of a yes/no. */
  chooser?: boolean;
  step: StepId;
  projectRoot: string;
  featureSlug: string | null;
  runId?: string;
}

export interface TokenTotals {
  input: number;
  output: number;
}

export interface SessionUsage {
  /** Billed totals per model, so each is priced at its own rate. */
  byModel: Record<string, TokenTotals>;
  /** The most recent request: what currently fills the context window. */
  lastModel: string;
  contextTokens: number;
}

export function addUsage(
  usage: SessionUsage | undefined,
  model: string,
  input: number,
  output: number,
): SessionUsage {
  const total = usage?.byModel[model] ?? { input: 0, output: 0 };
  return {
    byModel: { ...usage?.byModel, [model]: { input: total.input + input, output: total.output + output } },
    lastModel: model,
    contextTokens: input + output,
  };
}

/** Totals of both sessions; the context window is the later one's. */
export function mergeUsage(earlier?: SessionUsage, later?: SessionUsage): SessionUsage | undefined {
  if (!earlier || !later) return later ?? earlier;
  const byModel = { ...earlier.byModel };
  for (const [model, t] of Object.entries(later.byModel)) {
    byModel[model] = { input: t.input + (byModel[model]?.input ?? 0), output: t.output + (byModel[model]?.output ?? 0) };
  }
  return { ...later, byModel };
}

export interface WorkspaceContext {
  projectRoot: string;
  featureSlug: string | null;
  step: StepId;
}

export interface WorkspaceState extends WorkspaceContext {
  key: string;
  draft: string;
  messages: Msg[];
  approvals: ApprovalReq[];
  running: boolean;
  activeRunId: string | null;
  /** Which step (e.g. "plan", "implement", "chat") is currently running in this session. */
  activeRunStep?: string | null;
  failedPrompt: string | null;
  lastPrompt: string | null;
  /** Author stamped onto assistant messages streamed by the current run. */
  authorTag?: MsgAuthor;
  usage?: SessionUsage;
}

export type WorkspaceMap = Record<string, WorkspaceState>;

export function sessionKey(
  projectRoot: string,
  featureSlug: string | null,
  chatId?: string | null,
): string {
  if (featureSlug && !isForkChatId(chatId)) {
    return JSON.stringify([projectRoot, featureSlug]);
  }
  if (chatId) {
    return JSON.stringify([projectRoot, featureSlug, chatId]);
  }
  return JSON.stringify([projectRoot, null]);
}

export function workspaceKey(projectRoot: string, featureSlug: string | null, step: StepId): string {
  const scopedFeature = step === "constitution" ? null : featureSlug;
  return JSON.stringify([projectRoot, scopedFeature, step]);
}

export function normalizeWorkspaceContext(context: WorkspaceContext): WorkspaceContext {
  return {
    ...context,
    featureSlug: context.step === "constitution" ? null : context.featureSlug,
  };
}

export function emptyWorkspace(context: WorkspaceContext): WorkspaceState {
  const normalized = normalizeWorkspaceContext(context);
  return {
    ...normalized,
    key: workspaceKey(normalized.projectRoot, normalized.featureSlug, normalized.step),
    draft: "",
    messages: [],
    approvals: [],
    running: false,
    activeRunId: null,
    failedPrompt: null,
    lastPrompt: null,
  };
}

export function upsertWorkspace(
  workspaces: WorkspaceMap,
  key: string,
  context: WorkspaceContext,
  updater: (workspace: WorkspaceState) => WorkspaceState,
): WorkspaceMap {
  const normalized = normalizeWorkspaceContext(context);
  const current = workspaces[key] ?? { ...emptyWorkspace(normalized), key };
  return { ...workspaces, [key]: updater({ ...current, ...normalized, key }) };
}

export function appendStreamDelta(workspace: WorkspaceState, text: string): WorkspaceState {
  const messages = [...workspace.messages];
  const last = messages[messages.length - 1];
  if (last?.role === "assistant") {
    messages[messages.length - 1] = { ...last, text: last.text + text };
  } else {
    messages.push({ role: "assistant", text, author: workspace.authorTag });
  }
  return { ...workspace, messages };
}

export function appendMessage(workspace: WorkspaceState, message: Msg): WorkspaceState {
  return { ...workspace, messages: [...workspace.messages, message] };
}

export function stepWorkspaceMatches(
  workspace: WorkspaceState,
  projectRoot: string,
  featureSlug: string | null,
  step: StepId,
): boolean {
  return workspace.projectRoot === projectRoot
    && workspace.step === step
    && (step === "constitution" || workspace.featureSlug === featureSlug);
}

export function applyStepStreamToWorkspace(
  workspace: WorkspaceState,
  p: DaemonStepStreamPayload,
): WorkspaceState {
  if (p.kind === "delta") {
    return appendStreamDelta(workspace, p.text);
  }
  if (p.kind === "usage") {
    return { ...workspace, usage: addUsage(workspace.usage, p.model, p.input_tokens, p.output_tokens) };
  }
  if (p.kind === "tool_use") {
    return appendMessage(workspace, { role: "system", variant: "tool", text: `${p.name}: ` });
  }
  if (p.kind === "tool_result") {
    return appendMessage(workspace, {
      role: "system",
      variant: p.ok ? "tool" : "error",
      text: `${p.name} → ${p.detail.length > 240 ? `${p.detail.slice(0, 240)}…` : p.detail}`,
    });
  }
  if (p.kind === "artifact_written") {
    return appendMessage(workspace, {
      role: "system",
      variant: "success",
      text: `Saved ${shortArtifactPath(p.path)}`,
    });
  }
  if (p.kind === "gate_blocked") {
    return {
      ...appendMessage(workspace, { role: "system", variant: "warning", text: p.reason }),
      running: false,
      activeRunId: null,
      activeRunStep: null,
    };
  }
  if (p.kind === "done") {
    return {
      ...workspace,
      running: false,
      activeRunId: null,
      activeRunStep: null,
    };
  }
  if (p.kind === "error") {
    const cancelled = p.message === CANCELLED_MESSAGE;
    return {
      ...appendMessage(workspace, {
        role: "system",
        variant: cancelled ? "info" : "error",
        text: cancelled ? "Run cancelled." : p.message,
      }),
      running: false,
      activeRunId: null,
      activeRunStep: null,
      failedPrompt: cancelled ? null : workspace.lastPrompt,
    };
  }
  return workspace;
}

export interface HydratedRuns {
  workspaces: WorkspaceMap;
  runWorkspaces: Record<string, string>;
  latestSeq: number;
}

/**
 * Rebuilds workspace chat histories, active run indicators, and pending approval cards
 * from daemon `RunSnapshot`s after a UI restart or reconnect.
 */
export function hydrateWorkspacesFromRuns(
  runs: RunSnapshot[],
  forks: Array<Pick<SessionRef, "chatId" | "featureSlug">> = [],
): HydratedRuns {
  let workspaces: WorkspaceMap = {};
  const runWorkspaces: Record<string, string> = {};
  let latestSeq = 0;

  for (const run of runs) {
    latestSeq = Math.max(latestSeq, run.latest_seq ?? 0);
    const step = (run.step === "chat" ? "specify" : run.step) as StepId;
    // The daemon renames a run's feature when specify creates one. A fork keeps its own.
    const fork = forks.find((f) => f.chatId === run.chat_id);
    const context: WorkspaceContext = {
      projectRoot: run.project_root,
      featureSlug: fork ? fork.featureSlug : run.feature_slug,
      step,
    };
    const key = sessionKey(context.projectRoot, context.featureSlug, run.chat_id ?? null);
    runWorkspaces[run.run_id] = key;

    const displayPrompt =
      run.step !== "chat" && !run.user_input.trim().startsWith("/")
        ? `/speckit.${run.step} ${run.user_input}`
        : run.user_input;

    workspaces = upsertWorkspace(workspaces, key, context, (current) => {
      let next: WorkspaceState = {
        ...current,
        messages: [...current.messages, { role: "user", text: displayPrompt }],
        lastPrompt: displayPrompt,
        authorTag: run.author ?? current.authorTag,
      };
      for (const ev of run.events) {
        latestSeq = Math.max(latestSeq, ev.seq);
        if (ev.type === "step_stream") {
          next = applyStepStreamToWorkspace(next, ev.payload);
        }
      }
      const isActive = run.status === "running" || run.status === "waiting_approval";
      const hydratedApprovals: ApprovalReq[] = run.pending_approvals.map((a) => ({
        approval_id: a.approval_id,
        tool: a.tool,
        detail: a.detail,
        preview: a.preview,
        options: a.options,
        chooser: a.chooser,
        step: context.step,
        projectRoot: context.projectRoot,
        featureSlug: context.featureSlug,
        runId: run.run_id,
      }));
      return {
        ...next,
        running: isActive,
        activeRunId: isActive ? run.run_id : null,
        activeRunStep: isActive ? run.step : null,
        approvals: isActive ? hydratedApprovals : [],
      };
    });
  }

  return { workspaces, runWorkspaces, latestSeq };
}

export interface ArtifactVersions {
  /** Last version the reviewer accepted: the "previous" side of the diff. */
  baseline: string;
  /** Latest version seen on disk: the "proposed" side. */
  current: string;
}

export interface ArtifactSnapshot extends ArtifactVersions {
  /** State before the last review decision, so it can be taken back. */
  undo?: ArtifactVersions;
}

// Lives outside React so snapshots survive the inspector unmounting. Cleared on app restart.
const artifactSnapshots = new Map<string, ArtifactSnapshot>();

export function artifactKey(projectRoot: string, featureSlug: string | null, relPath: string): string {
  return JSON.stringify([projectRoot, relPath.startsWith(".specify") ? null : featureSlug, relPath]);
}

export function artifactSnapshot(key: string): ArtifactSnapshot | undefined {
  return artifactSnapshots.get(key);
}

/** Records what is on disk. The first sighting becomes the baseline. */
export function observeArtifact(key: string, content: string): void {
  const known = artifactSnapshots.get(key);
  if (known?.current === content) return;
  artifactSnapshots.set(key, { baseline: known?.baseline ?? content, current: content });
}

/** The reviewer's own edit is not a proposal, unless agent changes are still awaiting review. */
export function recordReviewerEdit(key: string, before: string, after: string): void {
  const known = artifactSnapshots.get(key);
  const pending = known !== undefined && known.baseline !== before;
  artifactSnapshots.set(key, { baseline: pending ? known.baseline : after, current: after });
}

export function decideArtifact(key: string, next: ArtifactVersions): void {
  const known = artifactSnapshots.get(key);
  const undo = known && { baseline: known.baseline, current: known.current };
  artifactSnapshots.set(key, { baseline: next.baseline, current: next.current, undo });
}

export function undoArtifactDecision(key: string): void {
  const undo = artifactSnapshots.get(key)?.undo;
  if (undo) artifactSnapshots.set(key, { ...undo });
}

/** Snapshots the workflow artifacts before an agent run can revise them. */
export async function captureArtifactSnapshots(
  projectRoot: string,
  featureSlug: string | null,
  read: (relPath: string) => Promise<string>,
): Promise<void> {
  const paths = [".specify/memory/constitution.md"];
  if (featureSlug) paths.push("spec.md", "plan.md", "tasks.md", "checklists/requirements.md");
  await Promise.allSettled(
    paths.map(async (relPath) => observeArtifact(artifactKey(projectRoot, featureSlug, relPath), await read(relPath))),
  );
}

const FORK_PREFIX = "fork-";

/** Forks get their own chat id, which also separates them from the feature session they came from. */
export function isForkChatId(chatId: string | null | undefined): boolean {
  return chatId?.startsWith(FORK_PREFIX) ?? false;
}

export interface SessionRef {
  projectRoot: string;
  featureSlug: string | null;
  chatId: string | null;
}

export function parseSessionKey(key: string): SessionRef {
  const [projectRoot, featureSlug, chatId] = JSON.parse(key) as [string, string | null, string?];
  return { projectRoot, featureSlug, chatId: chatId ?? null };
}

export interface SessionFork extends SessionRef {
  key: string;
  parentKey: string;
  step: StepId;
  /** Transcript copied from the parent. Runs made in the fork are appended after it. */
  base: Msg[];
}

/** Branches `source` after the message at `index`. The source is left untouched. */
export function forkSession(sourceKey: string, source: WorkspaceState, index: number, id: string): SessionFork {
  const { projectRoot, featureSlug } = parseSessionKey(sourceKey);
  const chatId = `${FORK_PREFIX}${id}`;
  return {
    key: sessionKey(projectRoot, featureSlug, chatId),
    parentKey: sourceKey,
    projectRoot,
    featureSlug,
    chatId,
    step: source.step,
    base: source.messages.slice(0, index + 1).map((message) => ({ ...message })),
  };
}

export function forkWorkspaceState(fork: SessionFork): WorkspaceState {
  return { ...emptyWorkspace(fork), key: fork.key, featureSlug: fork.featureSlug, messages: fork.base };
}

export function sessionTitle(workspace: WorkspaceState | undefined): string {
  const first = workspace?.messages.find((m) => m.role === "user")?.text.trim().split("\n")[0];
  if (!first) return "Untitled chat";
  return first.length > 60 ? `${first.slice(0, 60)}…` : first;
}

export interface SessionInfo extends SessionRef {
  key: string;
  title: string;
}

/** Every session that has a transcript. Parallel-task lanes are internal and left out. */
export function listSessions(workspaces: WorkspaceMap): SessionInfo[] {
  return Object.entries(workspaces)
    .filter(([, workspace]) => workspace.messages.length > 0)
    .map(([key, workspace]) => {
      const ref = parseSessionKey(key);
      const isFeature = ref.featureSlug !== null && ref.chatId === null;
      return { key, ...ref, title: isFeature ? ref.featureSlug! : sessionTitle(workspace) };
    })
    .filter((session) => !session.chatId?.startsWith("parallel-"));
}

/** Whether the view should move to the feature a specify run created. A forked chat stays put. */
export function followsCreatedFeature(key: string | null | undefined): boolean {
  return !key || !isForkChatId(parseSessionKey(key).chatId);
}
