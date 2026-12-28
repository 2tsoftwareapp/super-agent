import { useEffect, useRef } from "react";
import { listRuns, subscribeDaemonEvents, type DaemonEvent } from "./daemon";
import {
  hydrateFromRuns,
  rekeyRunWorkspace,
  removeApprovalEverywhere,
  updateRunWorkspace,
  updateWorkspace,
  workspaceContextForRun,
  workspaceKeyForRun,
} from "./workspaceStore";
import {
  applyStepStreamToWorkspace,
  followsCreatedFeature,
  type ApprovalReq,
  type WorkspaceContext,
  type WorkspaceState,
} from "./workspaceSessions";

export interface FallbackContext {
  key: string | null;
  context: WorkspaceContext | null;
}

type StepDone = (context: WorkspaceContext | null, completedFeatureSlug: string | null, wasSpecify?: boolean) => void;

/**
 * Single app-wide subscription that feeds daemon events into the workspace store.
 * Mounted once at the App root so runs keep updating whichever view is on screen
 * (Work, Compare, Automations, ...), not only while the chat panel is mounted.
 */
export function useDaemonEventBridge(onStepDone: StepDone, getFallback: () => FallbackContext) {
  const doneRef = useRef(onStepDone);
  doneRef.current = onStepDone;
  const fallbackRef = useRef(getFallback);
  fallbackRef.current = getFallback;

  useEffect(() => {
    let cancelled = false;
    let unsubscribe: (() => void) | null = null;

    const handle = (ev: DaemonEvent) => {
      if (ev.type === "step_stream") {
        const p = ev.payload;
        if (p.kind === "run_context") {
          if (p.feature_slug) {
            const ctx = workspaceContextForRun(ev.run_id);
            if (!ctx?.featureSlug) {
              // Only rekey when a /speckit.specify run actually created a new feature.
              let isSpecify = false;
              updateRunWorkspace(ev.run_id, (cur) => {
                isSpecify = cur.activeRunStep === "specify";
                return cur;
              });
              if (isSpecify) rekeyRunWorkspace(ev.run_id, p.feature_slug);
            }
          }
          return;
        }
        const doneContext = p.kind === "done" ? workspaceContextForRun(ev.run_id) : null;
        let wasSpecify = false;
        updateRunWorkspace(ev.run_id, (current) => {
          if (p.kind === "done") wasSpecify = current.activeRunStep === "specify";
          return applyStepStreamToWorkspace(current, p);
        });
        if (p.kind === "done") doneRef.current(doneContext, p.feature_slug, wasSpecify && followsCreatedFeature(workspaceKeyForRun(ev.run_id)));
        return;
      }

      if (ev.type === "approval_request") {
        const r = ev.request;
        const fallback = fallbackRef.current();
        const ctx = workspaceContextForRun(r.run_id) ?? fallback.context;
        const req: ApprovalReq = {
          approval_id: r.approval_id,
          tool: r.tool,
          detail: r.detail,
          preview: r.preview,
          options: r.options,
          chooser: r.chooser,
          step: ctx?.step ?? "specify",
          projectRoot: ctx?.projectRoot ?? "",
          featureSlug: ctx?.featureSlug ?? null,
          runId: r.run_id,
        };
        const append = (current: WorkspaceState): WorkspaceState =>
          current.approvals.some((a) => a.approval_id === req.approval_id)
            ? current
            : { ...current, approvals: [...current.approvals, req] };
        if (!updateRunWorkspace(r.run_id, append) && fallback.key && fallback.context) {
          updateWorkspace(fallback.key, fallback.context, append);
        }
        return;
      }

      if (ev.type === "approval_resolved") removeApprovalEverywhere(ev.approval_id);
    };

    void (async () => {
      let afterSeq = 0;
      try {
        afterSeq = hydrateFromRuns(await listRuns());
      } catch {
        // Daemon may still be warming up; subscribeDaemonEvents re-hydrates on reconnect.
      }
      if (cancelled) return;
      unsubscribe = subscribeDaemonEvents(handle, {
        afterSeq,
        onReconnect: () => {
          void listRuns()
            .then((runs) => {
              if (!cancelled) hydrateFromRuns(runs);
            })
            .catch(() => undefined);
        },
      });
    })();

    return () => {
      cancelled = true;
      unsubscribe?.();
    };
  }, []);
}
