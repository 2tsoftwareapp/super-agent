import { useState } from "react";
import { diffLines, splitRows, unifiedRows, type SplitCell } from "../lib/lineDiff";

const SIGN = { same: "", add: "+", del: "-" } as const;

export function ArtifactDiff({
  before,
  after,
  disabled,
  notice,
  canUndo,
  onAccept,
  onReject,
  onAcceptAll,
  onRevert,
  onUndo,
}: {
  before: string;
  after: string;
  disabled: boolean;
  notice: string | null;
  canUndo: boolean;
  onAccept: (hunk: number) => void;
  onReject: (hunk: number) => void;
  onAcceptAll: () => void;
  onRevert: () => void;
  onUndo: () => void;
}) {
  const [layout, setLayout] = useState<"unified" | "split">("unified");
  const segments = diffLines(before, after);
  const changed = segments.some((s) => s.type === "change");

  const hunkBar = (hunk: number) => (
    <div key={`hunk-${hunk}`} className="sa-diff-hunkbar">
      <span>Change {hunk + 1}</span>
      <span className="sa-diff-hunkactions">
        <button type="button" className="sa-btn-ghost sa-btn-sm" disabled={disabled} aria-label={`Accept change ${hunk + 1}`} onClick={() => onAccept(hunk)}>
          Accept
        </button>
        <button type="button" className="sa-btn-ghost sa-btn-sm" disabled={disabled} aria-label={`Reject change ${hunk + 1}`} onClick={() => onReject(hunk)}>
          Reject
        </button>
      </span>
    </div>
  );
  const gap = (index: number, count: number) => (
    <div key={`gap-${index}`} className="sa-diff-more">{count} unchanged lines</div>
  );
  const cell = (side: SplitCell | null) => (
    <div className={`sa-diff-cell${side ? ` ${side.kind}` : ""}`}>
      <span className="sa-diff-ln">{side?.line}</span>
      <span className="sa-diff-sign">{side ? SIGN[side.kind] : ""}</span>
      <span className="sa-diff-text">{side?.text}</span>
    </div>
  );

  return (
    <div className="sa-art-diff">
      <div className="sa-art-difftools">
        <div className="sa-seg-control" role="group" aria-label="Diff layout">
          {(["unified", "split"] as const).map((option) => (
            <button
              key={option}
              type="button"
              className={`sa-seg-btn${layout === option ? " active" : ""}`}
              aria-pressed={layout === option}
              onClick={() => setLayout(option)}
            >
              {option === "unified" ? "Unified" : "Side by side"}
            </button>
          ))}
        </div>
        <div className="sa-diff-hunkactions">
          {canUndo && (
            <button type="button" className="sa-btn-ghost sa-btn-sm" disabled={disabled} onClick={onUndo}>
              Undo
            </button>
          )}
          {changed && (
            <>
              <button type="button" className="sa-btn-ghost sa-btn-sm" disabled={disabled} onClick={onAcceptAll}>
                Accept all
              </button>
              <button type="button" className="sa-btn-ghost sa-btn-sm" disabled={disabled} onClick={onRevert}>
                Revert to previous snapshot
              </button>
            </>
          )}
        </div>
      </div>
      {notice && <div className="sa-empty-note">{notice}</div>}
      {!changed ? (
        <div className="sa-empty-note">No changes since the previous snapshot.</div>
      ) : (
        <div className="sa-diff-card">
          {layout === "unified" ? (
            <div className="sa-diff-scroll">
              <div className="sa-diff-lines">
                {unifiedRows(segments).map((row, index) => {
                  if (row.kind === "hunk") return hunkBar(row.hunk);
                  if (row.kind === "gap") return gap(index, row.count);
                  return (
                    <div key={index} className={`sa-diff-row compact ${row.kind}`}>
                      <span className="sa-diff-ln">{row.oldLine}</span>
                      <span className="sa-diff-ln">{row.newLine}</span>
                      <span className="sa-diff-sign">{SIGN[row.kind]}</span>
                      <span className="sa-diff-text">{row.text}</span>
                    </div>
                  );
                })}
              </div>
            </div>
          ) : (
            splitRows(segments).map((row, index) => {
              if (row.kind === "hunk") return hunkBar(row.hunk);
              if (row.kind === "gap") return gap(index, row.count);
              return (
                <div key={index} className="sa-diff-split">
                  {cell(row.left)}
                  {cell(row.right)}
                </div>
              );
            })
          )}
        </div>
      )}
    </div>
  );
}
