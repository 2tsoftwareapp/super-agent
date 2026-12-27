import { CONTEXT_WARN_RATIO, estimateCost, modelMeta, type CatalogEntry } from "../lib/models";
import type { SessionUsage } from "../lib/workspaceSessions";

const compact = new Intl.NumberFormat("en", { notation: "compact", maximumFractionDigits: 1 });

/** Session token totals, estimated spend and context-window fill. */
export function UsageMeter({ usage, catalog }: { usage: SessionUsage; catalog: CatalogEntry[] }) {
  const totals = Object.values(usage.byModel);
  const input = totals.reduce((sum, t) => sum + t.input, 0);
  const output = totals.reduce((sum, t) => sum + t.output, 0);
  const cost = estimateCost(usage.byModel, catalog);
  const limit = modelMeta(usage.lastModel, catalog).contextLength;
  const ratio = limit ? usage.contextTokens / limit : null;
  const warn = ratio != null && ratio >= CONTEXT_WARN_RATIO;
  const percent = ratio == null ? null : Math.round(ratio * 100);

  return (
    <div className={`sa-usage${warn ? " warn" : ""}`}>
      <span className="sa-mono" title={`${input.toLocaleString()} input · ${output.toLocaleString()} output tokens`}>
        ↑{compact.format(input)} ↓{compact.format(output)}
      </span>
      <span className="sa-mono" title="Estimated at list price, without cache discounts">
        {cost == null ? "cost n/a" : `~$${cost.toFixed(cost < 1 ? 3 : 2)}`}
      </span>
      {percent != null && (
        <>
          <span
            className="sa-usage-bar"
            role="meter"
            aria-label="Context window used"
            aria-valuemin={0}
            aria-valuemax={100}
            aria-valuenow={Math.min(percent, 100)}
          >
            <span style={{ width: `${Math.min(percent, 100)}%` }} />
          </span>
          <span className="sa-mono" title={`${usage.contextTokens.toLocaleString()} of ${limit!.toLocaleString()} tokens`}>
            {percent}% ctx
          </span>
          {warn && (
            <span role="alert" title="Split the task into smaller runs, or pick a model with a larger context window.">
              Context almost full
            </span>
          )}
        </>
      )}
    </div>
  );
}
