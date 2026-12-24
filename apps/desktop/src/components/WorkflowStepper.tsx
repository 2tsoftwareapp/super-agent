import { useEffect, useMemo, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { CustomSelect, type SelectOption } from "./CustomSelect";
import type { SkillDef, StepId, WorkflowDef } from "../types";

export function WorkflowStepper({
  projectRoot,
  activeStep,
  onSelectStep,
}: {
  projectRoot: string | null;
  activeStep: StepId;
  onSelectStep: (step: StepId) => void;
}) {
  const [workflows, setWorkflows] = useState<WorkflowDef[]>([]);
  const [skills, setSkills] = useState<SkillDef[]>([]);
  const [workflowId, setWorkflowId] = useState("feature-delivery");
  const [preset, setPreset] = useState("full");

  useEffect(() => {
    invoke<WorkflowDef[]>("list_workflows", { projectRoot })
      .then((list) => {
        setWorkflows(list);
        if (list.length > 0 && !list.some((w) => w.id === workflowId)) {
          setWorkflowId(list[0].id);
        }
      })
      .catch(() => {});
    invoke<SkillDef[]>("list_skills", { projectRoot })
      .then(setSkills)
      .catch(() => {});
  }, [projectRoot, workflowId]);

  const activeWorkflow = useMemo(
    () => workflows.find((w) => w.id === workflowId) ?? workflows[0] ?? null,
    [workflows, workflowId],
  );

  const visibleSteps = useMemo(() => {
    if (!activeWorkflow) return [];
    const presetIds = activeWorkflow.presets[preset] ?? Object.values(activeWorkflow.presets)[0];
    if (!presetIds) return activeWorkflow.steps;
    return presetIds
      .map((id) => activeWorkflow.steps.find((s) => s.id === id))
      .filter((s): s is NonNullable<typeof s> => Boolean(s));
  }, [activeWorkflow, preset]);

  const activeWfStep = useMemo(
    () => visibleSteps.find((s) => s.speckit_step === activeStep) ?? visibleSteps[0] ?? null,
    [visibleSteps, activeStep],
  );

  const activeSkill = useMemo(
    () => (activeWfStep?.skill ? skills.find((sk) => sk.id === activeWfStep.skill) ?? null : null),
    [activeWfStep, skills],
  );

  const workflowOptions: SelectOption[] = workflows.map((w) => ({
    value: w.id,
    label: w.name,
    sub: `${w.source} · ${w.steps.length} steps`,
  }));

  const presetKeys = activeWorkflow ? Object.keys(activeWorkflow.presets) : [];

  return (
    <div className="sa-stage-bar">
      <div className="sa-stepper" role="tablist" aria-label="Workflow steps">
        {visibleSteps.map((st, idx) => {
          const isCurrent = st.speckit_step === activeStep;
          return (
            <span key={st.id} className="sa-step-wrap">
              {idx > 0 && <span className="sa-step-arrow">/</span>}
              <button
                type="button"
                className={`sa-step-btn${isCurrent ? " active" : ""}`}
                onClick={() => {
                  if (st.speckit_step) onSelectStep(st.speckit_step);
                }}
                title={st.skill ? `Skill: ${st.skill}` : st.label}
              >
                {st.label}
              </button>
            </span>
          );
        })}
      </div>

      <div style={{ display: "flex", alignItems: "center", gap: 6, flexShrink: 0 }}>
        {workflowOptions.length > 1 && (
          <CustomSelect
            ariaLabel="Active workflow"
            compact
            value={activeWorkflow?.id ?? workflowId}
            options={workflowOptions.map((o) => ({
              ...o,
              label: o.label.replace(/\s*\(.*?\)\s*/g, "").trim(),
            }))}
            onChange={(nextId) => {
              setWorkflowId(nextId);
              const nextWf = workflows.find((w) => w.id === nextId);
              if (nextWf) {
                const firstPreset = Object.keys(nextWf.presets)[0] ?? "default";
                setPreset(firstPreset);
              }
            }}
          />
        )}
        {presetKeys.length > 1 && (
          <div className="sa-seg-control" role="tablist" aria-label="Workflow preset">
            {presetKeys.map((p) => (
              <button
                key={p}
                type="button"
                className={`sa-seg-btn${preset === p ? " active" : ""}`}
                onClick={() => setPreset(p)}
              >
                {p}
              </button>
            ))}
          </div>
        )}
        <span className="sa-chip">
          <span className="sa-dot ok" />
          <span>
            Strict Guard · {activeSkill ? activeSkill.permission_profile : activeWfStep?.workspace ?? "scoped"}
          </span>
        </span>
      </div>
    </div>
  );
}
