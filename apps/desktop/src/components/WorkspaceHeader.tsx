import { PanelRightClose, PanelRightOpen, Search } from "lucide-react";
import { STEPS } from "../lib/steps";
import type { RepoInfo } from "../lib/repoInfo";
import type { StepId } from "../types";

export function WorkspaceHeader({
  repo,
  projectRoot,
  featureSlug,
  step,
  inspectorOpen,
  onToggleInspector,
  onOpenCommandPalette,
}: {
  repo: RepoInfo;
  projectRoot: string | null;
  featureSlug: string | null;
  step: StepId;
  inspectorOpen: boolean;
  onToggleInspector: () => void;
  onOpenCommandPalette: () => void;
}) {
  const stepLabel = STEPS.find((s) => s.id === step)?.label ?? step;
  const InspectorIcon = inspectorOpen ? PanelRightClose : PanelRightOpen;

  return (
    <header className="sa-wsheader">
      <div className="sa-wsheader-title">
        <strong className="sa-wsheader-feature">{featureSlug ?? (projectRoot ? repo.label : "No project open")}</strong>
        <span className="sa-wsheader-slash">/</span>
        <span className="sa-wsheader-step">{stepLabel}</span>
      </div>

      <div className="sa-wsheader-actions">
        <button type="button" className="sa-search-btn" aria-label="Open command palette" onClick={onOpenCommandPalette}>
          <Search size={15} strokeWidth={1.75} />
          <span>Search or run…</span>
          <span className="sa-kbd">⌘K</span>
        </button>
        <button
          type="button"
          className="sa-icon-btn"
          aria-label={inspectorOpen ? "Collapse inspector" : "Expand inspector"}
          title={inspectorOpen ? "Hide inspector" : "Show inspector"}
          onClick={onToggleInspector}
        >
          <InspectorIcon size={17} strokeWidth={1.75} />
        </button>
      </div>
    </header>
  );
}
