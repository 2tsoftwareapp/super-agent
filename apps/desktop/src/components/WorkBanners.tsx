import { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import type { HandoffEntry, SpecDriftReport } from "../types";

export function WorkBanners({
  projectRoot,
  featureSlug,
  onResumeHandoff,
}: {
  projectRoot: string | null;
  featureSlug: string | null;
  onResumeHandoff: (text: string) => void;
}) {
  const [handoff, setHandoff] = useState<HandoffEntry | null>(null);
  const [dismissedHandoff, setDismissedHandoff] = useState<string | null>(null);
  const [drift, setDrift] = useState<SpecDriftReport | null>(null);

  useEffect(() => {
    if (!projectRoot || !featureSlug) {
      setHandoff(null);
      setDrift(null);
      return;
    }
    invoke<HandoffEntry | null>("get_latest_handoff", { projectRoot, feature: featureSlug })
      .then(setHandoff)
      .catch(() => setHandoff(null));
    invoke<SpecDriftReport>("check_feature_spec_drift", { projectRoot, featureSlug })
      .then(setDrift)
      .catch(() => setDrift(null));
  }, [projectRoot, featureSlug]);

  const showHandoff = handoff && dismissedHandoff !== handoff.rel_path;
  const showDrift = Boolean(drift?.drifted);

  if (!showHandoff && !showDrift) return null;

  return (
    <div className="sa-banners-stack">
      {showDrift && (
        <div className="sa-banner">
          <div className="sa-banner-text">
            <span className="sa-dot warn" />
            <span>
              <strong>Spec drifted</strong> — <code>specs/{featureSlug}/spec.md</code> changed after plan/tasks were generated.
            </span>
          </div>
        </div>
      )}
      {showHandoff && (
        <div className="sa-banner">
          <div className="sa-banner-text">
            <span className="sa-dot accent" />
            <span className="sa-banner-line">
              <strong>Handoff from @{handoff.author}</strong>
              <code title={handoff.rel_path}>{handoff.rel_path}</code>
            </span>
          </div>
          <div className="sa-banner-actions">
            <button
              type="button"
              className="sa-btn-primary sa-btn-sm"
              onClick={() => {
                onResumeHandoff(`Resume from teammate handoff (${handoff.rel_path}):\n\n${handoff.content}`);
                setDismissedHandoff(handoff.rel_path);
              }}
            >
              Resume
            </button>
            <button
              type="button"
              className="sa-btn-ghost sa-btn-sm"
              onClick={() => setDismissedHandoff(handoff.rel_path)}
            >
              Dismiss
            </button>
          </div>
        </div>
      )}
    </div>
  );
}
