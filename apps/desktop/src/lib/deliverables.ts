// Pure builders for exported spec bundles and GitHub drafts. No runtime imports: the regression script loads this file directly.

export interface BundleDoc {
  /** Anchor prefix, e.g. "spec" or "checklist-requirements". */
  key: string;
  title: string;
  /** Markdown with HTML comments already stripped. */
  content: string;
}

export interface Heading {
  /** 1-based source line. */
  line: number;
  level: number;
  text: string;
  id: string;
}

export function slugify(text: string): string {
  return text
    .toLowerCase()
    .replace(/[^\p{L}\p{M}\p{N}\s-]/gu, "")
    .trim()
    .replace(/\s+/g, "-");
}

/** Calls `visit` for every line, saying whether it sits inside (or delimits) a fenced code block. */
function eachLine(markdown: string, visit: (line: string, index: number, inCode: boolean) => void) {
  let fence = "";
  markdown.split("\n").forEach((line, index) => {
    const marker = line.match(/^ {0,3}(`{3,}|~{3,})/)?.[1] ?? "";
    const inCode = fence !== "" || marker !== "";
    if (!fence) fence = marker;
    else if (marker[0] === fence[0] && marker.length >= fence.length) fence = "";
    visit(line, index, inCode);
  });
}

/** ATX headings (levels 1–3) with document-unique anchor ids. */
export function outline(key: string, markdown: string): Heading[] {
  const seen = new Map<string, number>();
  const headings: Heading[] = [];
  eachLine(markdown, (line, index, inCode) => {
    const match = !inCode && line.match(/^(#{1,3})\s+(.*?)(?:\s+#+)?\s*$/);
    if (!match) return;
    const text = match[2].replace(/[*`_]|\[([^\]]*)\]\([^)]*\)/g, "$1");
    const base = `${key}-${slugify(text)}`;
    const count = (seen.get(base) ?? 0) + 1;
    seen.set(base, count);
    headings.push({ line: index + 1, level: match[1].length, text, id: count > 1 ? `${base}-${count}` : base });
  });
  return headings;
}

/** Table of contents entries: each document, then its level-2 headings. */
export function tableOfContents(docs: BundleDoc[]): { id: string; text: string; depth: 0 | 1 }[] {
  return docs.flatMap((doc) => [
    { id: doc.key, text: doc.title, depth: 0 as const },
    ...outline(doc.key, doc.content)
      .filter((h) => h.level === 2)
      .map((h) => ({ id: h.id, text: h.text, depth: 1 as const })),
  ]);
}

export function markdownBundle(featureSlug: string, docs: BundleDoc[]): string {
  const toc = tableOfContents(docs)
    .map((e) => `${"  ".repeat(e.depth)}- [${e.text.replace(/[[\]]/g, "\\$&")}](#${e.id})`)
    .join("\n");
  const sections = docs.map((doc) => {
    const ids = new Map(outline(doc.key, doc.content).map((h) => [h.line, h.id]));
    const body = doc.content
      .split("\n")
      .map((line, i) => (ids.has(i + 1) ? `<a id="${ids.get(i + 1)}"></a>\n\n${line}` : line))
      .join("\n");
    return `<a id="${doc.key}"></a>\n\n${body.trim()}`;
  });
  return `# ${featureSlug}\n\n## Contents\n\n${toc}\n\n---\n\n${sections.join("\n\n---\n\n")}\n`;
}

export type DraftKind = "issue" | "pr";

/** GitHub rejects bodies over 65,536 characters. */
const BODY_LIMIT = 65_000;

/** The `## …` section whose heading contains `name`, including its subsections. */
function section(markdown: string, name: string): string {
  const out: string[] = [];
  let taking = false;
  eachLine(markdown, (line, _i, inCode) => {
    if (!inCode && /^#{1,2}\s/.test(line)) {
      taking = line.startsWith("## ") && line.toLowerCase().includes(name.toLowerCase());
      if (taking) return;
    }
    if (taking) out.push(line);
  });
  return out.join("\n").trim();
}

/** Phase headings and task checkboxes only; the prose around them stays in tasks.md. */
function taskList(markdown: string): string {
  const out: string[] = [];
  eachLine(markdown, (line, _i, inCode) => {
    if (inCode) return;
    const phase = line.match(/^##\s+(.*)$/);
    if (phase) out.push(`\n### ${phase[1]}\n`);
    else if (/^\s*[-*]\s+\[[ xX]\]/.test(line)) out.push(line);
  });
  // Drop phases that hold no task.
  return out
    .join("\n")
    .replace(/\n### [^\n]*\n(?=\s*(\n### |$))/g, "")
    .trim();
}

export function githubDraft(
  kind: DraftKind,
  featureSlug: string,
  spec: string | null,
  tasks: string | null,
): { title: string; body: string } {
  const name = spec?.match(/^#\s+(?:Feature Specification:\s*)?(.+)$/m)?.[1].trim() || featureSlug;
  const input = spec?.match(/^\*\*Input\*\*:\s*(?:User description:\s*)?(.+)$/m)?.[1].replace(/^"|"$/g, "");
  const parts = [`## Summary\n\n${input || name}\n\nSpec: \`specs/${featureSlug}/\``];
  for (const heading of ["Requirements", "Success Criteria"]) {
    const found = spec ? section(spec, heading) : "";
    if (found) parts.push(`## ${heading}\n\n${found}`);
  }
  const list = tasks ? taskList(tasks) : "";
  if (list) parts.push(`## Tasks\n\n${list}`);
  let body = parts.join("\n\n");
  if (body.length > BODY_LIMIT) {
    body = `${body.slice(0, BODY_LIMIT)}\n\n_Truncated — see \`specs/${featureSlug}/\` for the rest._`;
  }
  return { title: kind === "pr" ? `feat: ${name}` : name, body };
}
