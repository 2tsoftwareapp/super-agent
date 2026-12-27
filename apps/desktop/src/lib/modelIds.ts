export const DEFAULT_MODEL = "claude-sonnet-5-6";

export const ANTHROPIC_MODELS = [DEFAULT_MODEL, "claude-opus-5-6", "claude-haiku-5-5"];

// Ids the Claude API no longer serves. Mirrors `replace_retired_model` in crates/providers.
const RETIRED: [RegExp, string][] = [
  [/^claude-(sonnet-4-5(-20250929)?|sonnet-4-(0|20250514)|3-7-sonnet-(latest|20250219))$/, DEFAULT_MODEL],
  [/^claude-opus-4-(0|20250514|1(-20250805)?)$/, "claude-opus-5-6"],
  [/^claude-(3-5-haiku-(latest|20241022)|3-haiku-20240307)$/, "claude-haiku-5-5"],
];

/** Swap a stored retired model for its replacement. Other providers may still serve these ids. */
export function migrateStoredModel(storage: Pick<Storage, "getItem" | "setItem">) {
  if ((storage.getItem("super-agent-provider") ?? "anthropic") !== "anthropic") return;
  const stored = storage.getItem("super-agent-model");
  const match = stored && RETIRED.find(([retired]) => retired.test(stored));
  if (match) storage.setItem("super-agent-model", match[1]);
}
