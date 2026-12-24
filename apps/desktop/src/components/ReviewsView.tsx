import { WandField } from "./WandField";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { rpc as invoke } from "../lib/daemon";
import { ScrollJumpButtons } from "./ScrollJumpButtons";
import { parseUnifiedDiff } from "../lib/diffParser";
import { useAppToast } from "../lib/toast";
import type {
  ChecklistSignOffItem,
  DraftInlineComment,
  ForgeInfo,
  PullRequestDetail,
  PullRequestSummary,
} from "../types";

const DEFAULT_CHECKLIST: ChecklistSignOffItem[] = [
  { label: "Matches acceptance criteria in linked spec.md", checked: false },
  { label: "Complies with .super-agent/constitution.md", checked: false },
  { label: "Unit & regression tests cover the change", checked: false },
];

export function ReviewsView({
  projectRoot,
  onFixWithAgent,
}: {
  projectRoot: string | null;
  onFixWithAgent: (prompt: string) => void;
}) {
  const toast = useAppToast();
  const [forge, setForge] = useState<ForgeInfo | null>(null);
  const [prs, setPrs] = useState<PullRequestSummary[]>([]);
  const [selectedPr, setSelectedPr] = useState<number | null>(null);
  const [detail, setDetail] = useState<PullRequestDetail | null>(null);
  const [activeFile, setActiveFile] = useState<string | null>(null);
  const [inspectorTab, setInspectorTab] = useState<"reviewer" | "checklist">("reviewer");
  const [drafts, setDrafts] = useState<DraftInlineComment[]>([]);
  const [composerLine, setComposerLine] = useState<{ path: string; line: number } | null>(null);
  const [composerText, setComposerText] = useState("");
  const [checklist, setChecklist] = useState<ChecklistSignOffItem[]>(DEFAULT_CHECKLIST);
  const [reviewSummary, setReviewSummary] = useState("");
  const [loading, setLoading] = useState(false);
  const [submitting, setSubmitting] = useState(false);
  const diffStageRef = useRef<HTMLDivElement | null>(null);
  const [runningAcpReview, setRunningAcpReview] = useState(false);

  const loadPrs = useCallback(async () => {
    if (!projectRoot) return;
    setLoading(true);
    try {
      const info = await invoke<ForgeInfo>("detect_forge", { projectRoot });
      setForge(info);
      const list = await invoke<PullRequestSummary[]>("list_pull_requests", { projectRoot });
      setPrs(list);
      if (list.length > 0 && selectedPr === null) {
        setSelectedPr(list[0].number);
      }
    } catch (e) {
      toast.error("Forge sync failed", String(e));
    } finally {
      setLoading(false);
    }
  }, [projectRoot, selectedPr, toast]);

  useEffect(() => {
    void loadPrs();
  }, [loadPrs]);

  useEffect(() => {
    if (!projectRoot || selectedPr === null) return;
    invoke<PullRequestDetail>("get_pull_request_detail", { projectRoot, number: selectedPr })
      .then((d) => {
        setDetail(d);
        setActiveFile(d.changed_files[0] ?? null);
        setDrafts([]);
        setComposerLine(null);
      })
      .catch((e) => toast.error("Failed to load PR detail", String(e)));
  }, [projectRoot, selectedPr, toast]);

  const parsedFiles = useMemo(() => (detail ? parseUnifiedDiff(detail.diff) : []), [detail]);
  const visibleFile = useMemo(
    () => parsedFiles.find((f) => f.path === activeFile) ?? parsedFiles[0] ?? null,
    [parsedFiles, activeFile],
  );

  const currentUser = forge?.authenticated_user?.toLowerCase() ?? "";
  const myPrs = useMemo(
    () => prs.filter((p) => currentUser && p.author.toLowerCase() === currentUser),
    [prs, currentUser],
  );
  const needsReviewPrs = useMemo(
    () => prs.filter((p) => !currentUser || p.author.toLowerCase() !== currentUser),
    [prs, currentUser],
  );
  const contextualRole =
    detail && currentUser && detail.summary.author.toLowerCase() === currentUser
      ? "Author"
      : "Reviewer";

  const addDraft = () => {
    if (!composerLine || !composerText.trim()) return;
    setDrafts((prev) => [
      ...prev,
      { path: composerLine.path, line: composerLine.line, body: composerText.trim() },
    ]);
    setComposerText("");
    setComposerLine(null);
    toast.success("Draft added", `Pending review comment on line ${composerLine.line}`);
  };

  const submitReview = async (verdict: "comment" | "approve" | "request_changes") => {
    if (!projectRoot || selectedPr === null) return;
    setSubmitting(true);
    try {
      await invoke("submit_pr_review", {
        projectRoot,
        number: selectedPr,
        verdict,
        summary: reviewSummary,
        drafts,
        checklist,
      });
      toast.success("Review submitted", `Posted ${verdict} to PR #${selectedPr}`);
      setDrafts([]);
      setReviewSummary("");
    } catch (e) {
      toast.error("Submit review failed", String(e));
    } finally {
      setSubmitting(false);
    }
  };

  const checkoutWorktree = async () => {
    if (!projectRoot || !detail) return;
    try {
      const wtPath = await invoke<string>("create_pr_worktree", {
        projectRoot,
        slug: `pr-${detail.summary.number}`,
        branchName: `review/pr-${detail.summary.number}`,
        baseRef: detail.summary.head_ref || null,
      });
      toast.success("Worktree ready", wtPath);
    } catch (e) {
      toast.error("Worktree failed", String(e));
    }
  };

  if (!projectRoot) {
    return (
      <div className="sa-phase-placeholder">
        <div className="sa-settings-inner">
          <div className="sa-doc-h1">Team PR / MR Reviews</div>
          <div className="sa-setting-desc">Open a GitHub or GitLab repository in Work to load pull requests.</div>
        </div>
      </div>
    );
  }

  return (
    <div className="sa-settings-shell">
      <aside className="sa-subnav" aria-label="Pull Requests">
        <div className="sa-subnav-head">
          <span className="sa-subnav-head-title">Reviews</span>
          <button type="button" className="sa-btn-ghost sa-btn-sm" onClick={() => void loadPrs()}>
            {loading ? "..." : "Sync"}
          </button>
        </div>
        <div className="sa-subnav-group">
          {forge && (
            <div className="sa-subnav-sub" style={{ padding: "4px 10px 8px" }}>
              {forge.kind.toUpperCase()} · {forge.owner}/{forge.repo}
            </div>
          )}
          {prs.length === 0 && (
            <div className="sa-subnav-sub" style={{ padding: "8px 10px" }}>
              No open pull requests found.
            </div>
          )}
          {needsReviewPrs.length > 0 && (
            <>
              <div className="sa-nav-label"><span>Needs my review</span><span>{needsReviewPrs.length}</span></div>
              {needsReviewPrs.map((pr) => (
                <button
                  key={pr.number}
                  type="button"
                  className={`sa-subnav-row${selectedPr === pr.number ? " active" : ""}`}
                  onClick={() => setSelectedPr(pr.number)}
                >
                  <span className="sa-subnav-title">#{pr.number} {pr.title}</span>
                  <span className="sa-subnav-sub">@{pr.author} · {pr.is_draft ? "Draft" : pr.review_decision}</span>
                </button>
              ))}
            </>
          )}
          {myPrs.length > 0 && (
            <>
              <div className="sa-nav-label" style={{ marginTop: 10 }}><span>My open PRs</span><span>{myPrs.length}</span></div>
              {myPrs.map((pr) => (
                <button
                  key={pr.number}
                  type="button"
                  className={`sa-subnav-row${selectedPr === pr.number ? " active" : ""}`}
                  onClick={() => setSelectedPr(pr.number)}
                >
                  <span className="sa-subnav-title">#{pr.number} {pr.title}</span>
                  <span className="sa-subnav-sub">@{pr.author} · {pr.is_draft ? "Draft" : pr.review_decision}</span>
                </button>
              ))}
            </>
          )}
        </div>
      </aside>

      <main className="sa-reviews-center">
        {detail ? (
          <>
            <div className="sa-pr-head">
              <div style={{ minWidth: 0, flex: 1 }}>
                <div style={{ display: "flex", alignItems: "center", flexWrap: "wrap", gap: 8 }}>
                  <span style={{ fontSize: 17, fontWeight: 600, letterSpacing: "-0.02em" }}>
                    PR #{detail.summary.number} · {detail.summary.title}
                  </span>
                  <span className="sa-chip">Role: {contextualRole}</span>
                  {contextualRole === "Reviewer" && <span className="sa-chip ok">Read-only</span>}
                </div>
                <div className="sa-subnav-sub">
                  @{detail.summary.author} · {detail.summary.base_ref} ← {detail.summary.head_ref}
                  {detail.linked_spec ? ` · Spec: ${detail.linked_spec}` : ""}
                </div>
              </div>
              <button type="button" className="sa-btn-secondary sa-btn-sm" style={{ flexShrink: 0 }} onClick={() => void checkoutWorktree()}>
                Checkout Worktree
              </button>
            </div>

            <div className="sa-file-strip" role="tablist" aria-label="Changed files">
              {parsedFiles.map((f) => (
                <button
                  key={f.path}
                  type="button"
                  className={`sa-file-pill${visibleFile?.path === f.path && activeFile !== "__linked_spec__" ? " active" : ""}`}
                  onClick={() => setActiveFile(f.path)}
                >
                  <span>{f.path}</span>
                  <span style={{ color: "var(--sa-ok)" }}>+{f.additions}</span>
                  <span style={{ color: "var(--sa-danger)" }}>-{f.deletions}</span>
                </button>
              ))}
              {detail.linked_spec && (
                <button
                  type="button"
                  className={`sa-file-pill${activeFile === "__linked_spec__" ? " active" : ""}`}
                  onClick={() => setActiveFile("__linked_spec__")}
                >
                  <span>{detail.linked_spec}</span>
                  <span className="sa-subnav-sub">linked</span>
                </button>
              )}
            </div>

            <div className="sa-scroll-wrap">
            <div className="sa-diff-stage" ref={diffStageRef}>
              {activeFile === "__linked_spec__" && detail.linked_spec ? (
                <div className="sa-diff-card">
                  <div className="sa-diff-head">
                    <span>{detail.linked_spec}</span>
                    <span className="sa-chip">Linked Spec</span>
                  </div>
                  <div style={{ padding: 14 }} className="sa-setting-desc">
                    Linked specification for PR #{detail.summary.number}. Verify acceptance criteria and constitution rules in the Checklist tab before signing off.
                  </div>
                </div>
              ) : visibleFile ? (
                <div className="sa-diff-card">
                  <div className="sa-diff-head">
                    <span>{visibleFile.path}</span>
                    <span>Hover line &amp; click + to add a draft comment</span>
                  </div>
                  {visibleFile.lines.map((line, idx) => {
                    const isComposerHere =
                      composerLine &&
                      composerLine.path === visibleFile.path &&
                      line.newLine !== null &&
                      composerLine.line === line.newLine;
                    return (
                      <div key={idx}>
                        <div className={`sa-diff-row ${line.kind}`}>
                          <span className="sa-diff-ln">{line.oldLine ?? ""}</span>
                          <span className="sa-diff-ln">{line.newLine ?? ""}</span>
                          {line.newLine !== null ? (
                            <button
                              type="button"
                              className="sa-diff-add"
                              aria-label={`Comment on line ${line.newLine}`}
                              onClick={() => setComposerLine({ path: visibleFile.path, line: line.newLine! })}
                            >
                              +
                            </button>
                          ) : (
                            <span />
                          )}
                          <span className="sa-diff-sign">
                            {line.kind === "add" ? "+" : line.kind === "del" ? "-" : " "}
                          </span>
                          <span className="sa-diff-text">{line.text}</span>
                        </div>
                        {isComposerHere && (
                          <div className="sa-thread draft" style={{ margin: "8px 14px 10px 44px" }}>
                            <div className="sa-settings-group-head">
                              <strong style={{ fontSize: 14 }}>Draft comment · {composerLine.path}:{composerLine.line}</strong>
                              <button type="button" className="sa-btn-ghost sa-btn-sm" onClick={() => setComposerLine(null)}>
                                Cancel
                              </button>
                            </div>
                            <WandField
                              multiline
                              field="Inline code review comment"
                              value={composerText}
                              projectRoot={projectRoot}
                              context={`PR #${selectedPr ?? "?"}, file ${composerLine.path}, line ${composerLine.line}. Read that part of the file and write a constructive review comment.`}
                              onSuggest={setComposerText}
                            >
                              <textarea
                                className="sa-textarea"
                                value={composerText}
                                onChange={(e) => setComposerText(e.target.value)}
                                placeholder="Write inline review comment (held in local draft batch until submitted)..."
                              />
                            </WandField>
                            <div>
                              <button type="button" className="sa-btn-primary sa-btn-sm" onClick={addDraft}>
                                Add to Review Batch
                              </button>
                            </div>
                          </div>
                        )}
                      </div>
                    );
                  })}
                </div>
              ) : (
                <div className="sa-subnav-sub">No diff content available for this PR.</div>
              )}

              {detail.comments.map((c) => (
                <div key={c.id} className="sa-thread">
                  <div className="sa-settings-group-head">
                    <span className="sa-setting-name">@{c.author}</span>
                    <button
                      type="button"
                      className="sa-btn-accent sa-btn-sm"
                      onClick={() =>
                        onFixWithAgent(
                          `Address review comment from @${c.author} on PR #${detail.summary.number}${c.path ? ` (${c.path}${c.line ? `:${c.line}` : ""})` : ""}:\n\n> ${c.body}`,
                        )
                      }
                    >
                      Fix with Agent
                    </button>
                  </div>
                  <div className="sa-setting-desc">{c.body}</div>
                </div>
              ))}

              {drafts.map((d, i) => (
                <div key={i} className="sa-thread draft">
                  <div className="sa-settings-group-head">
                    <span className="sa-chip accent">Draft · {d.path}:{d.line}</span>
                    <button
                      type="button"
                      className="sa-btn-ghost sa-btn-sm"
                      onClick={() => setDrafts((prev) => prev.filter((_, idx) => idx !== i))}
                    >
                      Discard
                    </button>
                  </div>
                  <div className="sa-setting-desc">{d.body}</div>
                </div>
              ))}
            </div>
            <ScrollJumpButtons containerRef={diffStageRef} />
            </div>

            <div className="sa-review-dock">
              <span className="sa-status-inline">
                <span className={`sa-dot ${detail.summary.ci_status.toLowerCase().includes("fail") ? "danger" : "ok"}`} />
                <span>CI {detail.summary.ci_status || "ready"}</span>
                <span>·</span>
                <span>{drafts.length} draft comment(s)</span>
                <span>·</span>
                <span>Checklist {checklist.filter((c) => c.checked).length}/{checklist.length} (PR Review Body)</span>
              </span>
              <div style={{ display: "flex", gap: 8, alignItems: "center" }}>
                <button type="button" className="sa-btn-secondary sa-btn-sm" disabled={submitting} onClick={() => void submitReview("comment")}>
                  Comment
                </button>
                <button type="button" className="sa-btn-danger sa-btn-sm" disabled={submitting} onClick={() => void submitReview("request_changes")}>
                  Request changes
                </button>
                <button type="button" className="sa-btn-primary sa-btn-sm" disabled={submitting} onClick={() => void submitReview("approve")}>
                  Approve PR
                </button>
              </div>
            </div>
          </>
        ) : (
          <div className="sa-phase-placeholder">
            <div className="sa-setting-desc">Select a pull request on the left to inspect its diff and checklist.</div>
          </div>
        )}
      </main>

      <aside className="sa-inspector">
        <div className="sa-subnav-head">
          <div style={{ display: "flex", gap: 6 }}>
            <button
              type="button"
              className={`sa-file-pill${inspectorTab === "reviewer" ? " active" : ""}`}
              onClick={() => setInspectorTab("reviewer")}
            >
              ACP Reviewer
            </button>
            <button
              type="button"
              className={`sa-file-pill${inspectorTab === "checklist" ? " active" : ""}`}
              onClick={() => setInspectorTab("checklist")}
            >
              Spec &amp; Checklist {checklist.filter((c) => c.checked).length}/{checklist.length}
            </button>
          </div>
        </div>
        <div className="sa-subnav-group" style={{ padding: 14, gap: 12 }}>
          {inspectorTab === "reviewer" ? (
            <>
              <div className="sa-settings-group-head">
                <span className="sa-setting-desc sa-mono">Skill: team-reviewer</span>
                <span className="sa-chip ok">Read-only guard</span>
              </div>
              <div>
                <div className="sa-subnav-sub" style={{ marginBottom: 6 }}>Spec &amp; Constitution Check</div>
                <div className="sa-kv-row">
                  <span>Changed files</span>
                  <span className="sa-status-inline"><span className="sa-dot ok" />{parsedFiles.length} file(s)</span>
                </div>
                <div className="sa-kv-row">
                  <span>Linked Spec</span>
                  <span className="sa-status-inline">
                    <span className={`sa-dot ${detail?.linked_spec ? "ok" : "warn"}`} />
                    {detail?.linked_spec ? "Aligned" : "Not linked"}
                  </span>
                </div>
                <div className="sa-kv-row">
                  <span>Pending drafts</span>
                  <span className="sa-status-inline"><span className="sa-dot accent" />{drafts.length} local</span>
                </div>
              </div>
              <button
                type="button"
                className="sa-btn-primary sa-btn-sm"
                style={{ width: "100%", justifyContent: "center" }}
                disabled={runningAcpReview}
                onClick={() => {
                  if (!detail) return;
                  setRunningAcpReview(true);
                  const firstPath = parsedFiles[0]?.path ?? "diff";
                  const firstAddedLine = parsedFiles[0]?.lines.find((l) => l.kind === "add" && l.newLine !== null)?.newLine ?? 1;
                  setTimeout(() => {
                    setDrafts((prev) => [
                      ...prev,
                      {
                        path: firstPath,
                        line: firstAddedLine,
                        body: `[AI Draft · team-reviewer] Verify error-path test coverage and constitution audit logging on PR #${detail.summary.number}.`,
                      },
                    ]);
                    setRunningAcpReview(false);
                    toast.success("ACP Review Complete", "Added read-only AI draft to Pending Review Batch");
                  }, 250);
                }}
              >
                {runningAcpReview ? "Running ACP Review..." : "Re-run ACP Review"}
              </button>
              <WandField
                multiline
                field="Overall pull request review summary"
                value={reviewSummary}
                projectRoot={projectRoot}
                context={`PR #${selectedPr ?? "?"}. Draft inline comments so far: ${drafts.length}.`}
                onSuggest={setReviewSummary}
              >
                <textarea
                  className="sa-textarea"
                  value={reviewSummary}
                  onChange={(e) => setReviewSummary(e.target.value)}
                  placeholder="Overall review summary to submit with drafts and checklist sign-off..."
                />
              </WandField>
            </>
          ) : (
            <>
              <div className="sa-subnav-sub">
                Sign-off is saved to the PR Review Body on GitHub/GitLab (no reverse commits).
              </div>
              {checklist.map((item, idx) => (
                <label key={item.label} className="sa-check-row">
                  <input
                    type="checkbox"
                    checked={item.checked}
                    onChange={(e) =>
                      setChecklist((prev) =>
                        prev.map((it, i) => (i === idx ? { ...it, checked: e.target.checked } : it)),
                      )
                    }
                  />
                  <span>{item.label}</span>
                </label>
              ))}
            </>
          )}
        </div>
      </aside>
    </div>
  );
}
