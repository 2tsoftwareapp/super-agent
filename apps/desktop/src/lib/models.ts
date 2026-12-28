export interface CatalogEntry {
  id: string;
  name?: string;
  context_length?: number | null;
  /** OpenRouter: USD per token, as strings. */
  pricing?: { prompt?: string; completion?: string } | null;
}

export interface ModelMeta {
  contextLength?: number;
  /** USD per million tokens. */
  inputPrice?: number;
  outputPrice?: number;
}

const meta = (contextLength: number, inputPrice?: number, outputPrice?: number): ModelMeta => ({
  contextLength,
  inputPrice,
  outputPrice,
});

/**
 * List prices and context windows for providers whose catalog carries neither (checked 2026-12-27).
 * OpenRouter models use the live catalog. An unlisted model shows tokens without cost or bar.
 */
const MODEL_META: Record<string, ModelMeta> = {
  "claude-fable-5-2": meta(1_000_000, 8, 40),
  "claude-opus-5-6": meta(1_000_000, 4, 20),
  "claude-opus-5-5": meta(1_000_000, 4, 20),
  "claude-opus-5": meta(1_000_000, 5, 25),
  "claude-opus-4-8": meta(1_000_000, 5, 25),
  "claude-opus-4-7": meta(1_000_000, 5, 25),
  "claude-opus-4-6": meta(1_000_000, 5, 25),
  "claude-opus-4-5": meta(200_000, 5, 25),
  "claude-opus-4-1": meta(200_000, 15, 75),
  "claude-sonnet-5-6": meta(1_000_000, 2, 10),
  "claude-sonnet-5-5": meta(1_000_000, 2, 10),
  "claude-sonnet-5": meta(1_000_000, 2, 10),
  "claude-sonnet-4-6": meta(1_000_000, 3, 15),
  "claude-sonnet-4-5": meta(200_000, 3, 15),
  "claude-haiku-4-5": meta(200_000, 1, 5),
  "gpt-5": meta(400_000, 1.25, 10),
  "gpt-4.1": meta(1_047_576, 2, 8),
  "o3-mini": meta(200_000, 1.1, 4.4),
  // No list price published for these any more.
  "gemini-2.5-pro": meta(1_048_576),
  "gemini-2.5-flash": meta(1_048_576),
};

/** Warn ahead of the 85% mark, while there is still room to react. */
export const CONTEXT_WARN_RATIO = 0.8;

export function modelMeta(model: string, catalog: CatalogEntry[] = []): ModelMeta {
  const entry = catalog.find((e) => e.id === model);
  if (entry) {
    const perMillion = (v?: string) => (v != null && Number(v) >= 0 ? Number(v) * 1_000_000 : undefined);
    return {
      contextLength: entry.context_length ?? undefined,
      inputPrice: perMillion(entry.pricing?.prompt),
      outputPrice: perMillion(entry.pricing?.completion),
    };
  }
  // Dated snapshot ids ("claude-haiku-4-5-20251001") share their alias's entry.
  return MODEL_META[model.replace(/-\d{8}$/, "")] ?? {};
}

/** Estimated USD, or null when any model used has no known price. */
export function estimateCost(
  byModel: Record<string, { input: number; output: number }>,
  catalog: CatalogEntry[] = [],
): number | null {
  let total = 0;
  for (const [model, tokens] of Object.entries(byModel)) {
    const { inputPrice, outputPrice } = modelMeta(model, catalog);
    if (inputPrice == null || outputPrice == null) return null;
    total += (tokens.input * inputPrice + tokens.output * outputPrice) / 1_000_000;
  }
  return total;
}

/** Adds up per-model token counts. */
export function sumUsage(
  parts: Record<string, { input: number; output: number }>[],
): Record<string, { input: number; output: number }> {
  const total: Record<string, { input: number; output: number }> = {};
  for (const part of parts) {
    for (const [model, tokens] of Object.entries(part)) {
      const sum = (total[model] ??= { input: 0, output: 0 });
      sum.input += tokens.input;
      sum.output += tokens.output;
    }
  }
  return total;
}

/** "anthropic/claude-sonnet-4.5" → "anthropic"; bare ids → "" */
export function vendorOf(id: string): string {
  const slash = id.indexOf("/");
  return slash > 0 ? id.slice(0, slash) : "";
}

export function formatContextLength(n?: number | null): string {
  if (!n) return "";
  if (n >= 1_000_000) return `${(n / 1_000_000).toFixed(n % 1_000_000 === 0 ? 0 : 1)}M ctx`;
  if (n >= 1_000) return `${Math.round(n / 1_000)}k ctx`;
  return `${n} ctx`;
}

/** Stable ordering: vendor asc, then display name asc. */
export function sortCatalog(entries: CatalogEntry[]): CatalogEntry[] {
  return [...entries].sort((a, b) => {
    const va = vendorOf(a.id);
    const vb = vendorOf(b.id);
    if (va !== vb) return va.localeCompare(vb);
    return (a.name || a.id).localeCompare(b.name || b.id);
  });
}

export function catalogStats(entries: CatalogEntry[]): { models: number; vendors: number } {
  return { models: entries.length, vendors: new Set(entries.map((e) => vendorOf(e.id)).filter(Boolean)).size };
}
