// No runtime imports: the regression script loads this file directly.
import type { ModelRef } from "../types";

/** "openai:gpt-5, ollama:llama3:8b" — the model keeps any further colons. */
export function parseModelRefs(text: string): ModelRef[] {
  return text.split(",").flatMap((part) => {
    const at = part.indexOf(":");
    const provider_id = part.slice(0, at).trim();
    const model = part.slice(at + 1).trim();
    return at > 0 && provider_id && model ? [{ provider_id, model }] : [];
  });
}

export function formatModelRefs(refs: ModelRef[]): string {
  return refs.map((r) => `${r.provider_id}:${r.model}`).join(", ");
}
