export interface SearchDoc<T> {
  id: string;
  kind: "session" | "message" | "artifact";
  title: string;
  body: string;
  target: T;
}

export interface SearchHit<T> extends SearchDoc<T> {
  snippet: string;
}

const PER_KIND = 5;
const KINDS = ["session", "message", "artifact"] as const;

function snippetAround(body: string, term: string): string {
  const at = Math.max(0, body.toLowerCase().indexOf(term) - 40);
  return `${at > 0 ? "…" : ""}${body.slice(at, at + 120).replace(/\s+/g, " ").trim()}`;
}

/** Case-insensitive match of every term, title hits first, grouped by kind. */
export function searchDocs<T>(docs: SearchDoc<T>[], query: string): SearchHit<T>[] {
  const terms = query.toLowerCase().split(/\s+/).filter(Boolean);
  if (terms.length === 0) return [];
  const found = KINDS.map(() => ({ title: [] as SearchDoc<T>[], body: [] as SearchDoc<T>[] }));
  for (const doc of docs) {
    const bucket = found[KINDS.indexOf(doc.kind)];
    if (bucket.title.length >= PER_KIND) continue;
    const title = doc.title.toLowerCase();
    if (terms.every((t) => title.includes(t))) {
      bucket.title.push(doc);
    } else if (bucket.body.length < PER_KIND) {
      const text = `${title}\n${doc.body.toLowerCase()}`;
      if (terms.every((t) => text.includes(t))) bucket.body.push(doc);
    }
  }
  return found.flatMap(({ title, body }) =>
    [...title, ...body].slice(0, PER_KIND).map((doc) => ({ ...doc, snippet: snippetAround(doc.body, terms[0]) })),
  );
}
