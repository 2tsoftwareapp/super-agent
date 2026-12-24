import type { StepId } from "../types";

export interface SlashCommandDef {
  order: number;
  command: string;
  alias: string;
  step: StepId;
  label: string;
  description: string;
  defaultPrompt: string;
}

export const SPECKIT_SLASH_COMMANDS: SlashCommandDef[] = [
  {
    order: 1,
    command: "/speckit.constitution",
    alias: "/constitution",
    step: "constitution",
    label: "Constitution",
    description: "Define project engineering principles & non-negotiable rules",
    defaultPrompt: "Establish engineering principles and constraints for this repository.",
  },
  {
    order: 2,
    command: "/speckit.specify",
    alias: "/specify",
    step: "specify",
    label: "Specify",
    description: "Create a new feature specification (spec.md)",
    defaultPrompt: "Draft a clear, testable feature specification.",
  },
  {
    order: 3,
    command: "/speckit.clarify",
    alias: "/clarify",
    step: "clarify",
    label: "Clarify",
    description: "Surface and resolve ambiguities in the active spec",
    defaultPrompt: "Identify the highest-impact ambiguities in the current specification.",
  },
  {
    order: 4,
    command: "/speckit.plan",
    alias: "/plan",
    step: "plan",
    label: "Plan",
    description: "Design technical architecture and implementation plan (plan.md)",
    defaultPrompt: "Design the technical implementation plan for the active specification.",
  },
  {
    order: 5,
    command: "/speckit.tasks",
    alias: "/tasks",
    step: "tasks",
    label: "Tasks",
    description: "Break the plan into ordered executable tasks (tasks.md)",
    defaultPrompt: "Generate an ordered, verifiable task breakdown from the active plan.",
  },
  {
    order: 6,
    command: "/speckit.implement",
    alias: "/implement",
    step: "implement",
    label: "Implement",
    description: "Execute tasks and edit code with approval gates",
    defaultPrompt: "Implement the pending tasks for this feature and verify with tests.",
  },
  {
    order: 7,
    command: "/speckit.analyze",
    alias: "/analyze",
    step: "analyze",
    label: "Analyze",
    description: "Audit consistency across spec, plan, and tasks",
    defaultPrompt: "Audit spec.md, plan.md, and tasks.md for gaps and contradictions.",
  },
  {
    order: 8,
    command: "/speckit.checklist",
    alias: "/checklist",
    step: "checklist",
    label: "Checklist",
    description: "Generate a reviewer sign-off checklist",
    defaultPrompt: "Generate a verification and sign-off checklist for the active feature.",
  },
  {
    order: 9,
    command: "/speckit.converge",
    alias: "/converge",
    step: "converge",
    label: "Converge",
    description: "Verify implementation matches spec, plan, and tasks",
    defaultPrompt: "Verify whether the current implementation converges with the artifacts.",
  },
];

export interface ParsedSlashCommand {
  command: string;
  step: StepId;
  prompt: string;
  def: SlashCommandDef;
}

/**
 * Parse a leading Spec Kit slash command (`/speckit.<step>` or `/<step>`).
 * Returns null for normal freeform chat messages.
 */
export function parseSlashCommand(input: string): ParsedSlashCommand | null {
  const trimmed = input.trim();
  if (!trimmed.startsWith("/")) return null;
  const match = /^(\/[a-zA-Z0-9._-]+)(?:\s+([\s\S]*))?$/.exec(trimmed);
  if (!match) return null;
  const head = match[1].toLowerCase();
  const rest = (match[2] ?? "").trim();
  const def = SPECKIT_SLASH_COMMANDS.find(
    (c) => c.command === head || c.alias === head,
  );
  if (!def) return null;
  return {
    command: def.command,
    step: def.step,
    prompt: rest || def.defaultPrompt,
    def,
  };
}

/**
 * Return matching slash commands when the user is typing a leading `/...` token.
 */
export function filterSlashCommands(input: string): SlashCommandDef[] {
  if (!input.startsWith("/")) return [];
  // Close autocomplete once the user has typed a space after the command.
  if (/\s/.test(input)) return [];
  const q = input.toLowerCase();
  if (q === "/") return SPECKIT_SLASH_COMMANDS;
  const needle = q.slice(1);
  return SPECKIT_SLASH_COMMANDS.filter(
    (c) =>
      c.command.toLowerCase().includes(needle) ||
      c.alias.toLowerCase().includes(needle) ||
      c.label.toLowerCase().includes(needle),
  );
}
