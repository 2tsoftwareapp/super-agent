/** Line-level diff with hunk accept/reject. Import-free so the regression script can load it. */

export type DiffSegment =
  | { type: "same"; lines: string[] }
  | { type: "change"; hunk: number; removed: string[]; added: string[] };

export type DiffRow =
  | { kind: "hunk"; hunk: number }
  | { kind: "gap"; count: number }
  | { kind: "same" | "add" | "del"; oldLine: number | null; newLine: number | null; text: string };

export interface SplitCell {
  kind: "same" | "add" | "del";
  line: number;
  text: string;
}

export type SplitRow =
  | { kind: "hunk"; hunk: number }
  | { kind: "gap"; count: number }
  | { kind: "pair"; left: SplitCell | null; right: SplitCell | null };

// Bounds the LCS table (4M cells ≈ 16 MB). Larger rewrites collapse into a single hunk.
const MAX_CELLS = 4_000_000;

/** Splitting on "\n" keeps the trailing newline (and any "\r"), so joining is lossless. */
function toLines(text: string): string[] {
  return text === "" ? [] : text.split("\n");
}

export function diffLines(before: string, after: string): DiffSegment[] {
  const a = toLines(before);
  const b = toLines(after);
  let start = 0;
  while (start < a.length && start < b.length && a[start] === b[start]) start += 1;
  let endA = a.length;
  let endB = b.length;
  while (endA > start && endB > start && a[endA - 1] === b[endB - 1]) {
    endA -= 1;
    endB -= 1;
  }

  const segments: DiffSegment[] = [];
  let hunks = 0;
  const same = (line: string) => {
    const last = segments[segments.length - 1];
    if (last?.type === "same") last.lines.push(line);
    else segments.push({ type: "same", lines: [line] });
  };
  const change = () => {
    const last = segments[segments.length - 1];
    if (last?.type === "change") return last;
    const next = { type: "change" as const, hunk: hunks++, removed: [] as string[], added: [] as string[] };
    segments.push(next);
    return next;
  };

  for (let i = 0; i < start; i += 1) same(a[i]);

  const n = endA - start;
  const m = endB - start;
  if (n * m > MAX_CELLS) {
    const block = change();
    for (let i = start; i < endA; i += 1) block.removed.push(a[i]);
    for (let j = start; j < endB; j += 1) block.added.push(b[j]);
  } else {
    // lcs[i * w + j] = length of the common subsequence of a[start+i..] and b[start+j..].
    const w = m + 1;
    const lcs = new Uint32Array((n + 1) * w);
    for (let i = n - 1; i >= 0; i -= 1) {
      for (let j = m - 1; j >= 0; j -= 1) {
        lcs[i * w + j] = a[start + i] === b[start + j]
          ? lcs[(i + 1) * w + j + 1] + 1
          : Math.max(lcs[(i + 1) * w + j], lcs[i * w + j + 1]);
      }
    }
    let i = 0;
    let j = 0;
    while (i < n || j < m) {
      if (i < n && j < m && a[start + i] === b[start + j]) {
        same(a[start + i]);
        i += 1;
        j += 1;
      } else if (j >= m || (i < n && lcs[(i + 1) * w + j] >= lcs[i * w + j + 1])) {
        change().removed.push(a[start + i]);
        i += 1;
      } else {
        change().added.push(b[start + j]);
        j += 1;
      }
    }
  }

  for (let i = endA; i < a.length; i += 1) same(a[i]);
  return segments;
}

function compose(segments: DiffSegment[], useAdded: (hunk: number) => boolean): string {
  return segments
    .flatMap((s) => (s.type === "same" ? s.lines : useAdded(s.hunk) ? s.added : s.removed))
    .join("\n");
}

/** The new baseline once `hunk` is accepted. */
export function acceptHunk(before: string, after: string, hunk: number): string {
  return compose(diffLines(before, after), (h) => h === hunk);
}

/** The new file content once `hunk` is rejected. */
export function rejectHunk(before: string, after: string, hunk: number): string {
  return compose(diffLines(before, after), (h) => h !== hunk);
}

/** How many unchanged lines to show on each side of a segment, and how many to fold away. */
function fold(length: number, first: boolean, last: boolean, context: number) {
  const head = first ? 0 : context;
  const tail = last ? 0 : context;
  return length > head + tail + 1
    ? { head, tail, hidden: length - head - tail }
    : { head: length, tail: 0, hidden: 0 };
}

export function unifiedRows(segments: DiffSegment[], context = 3): DiffRow[] {
  const rows: DiffRow[] = [];
  let oldLine = 1;
  let newLine = 1;
  segments.forEach((segment, index) => {
    if (segment.type === "change") {
      rows.push({ kind: "hunk", hunk: segment.hunk });
      for (const text of segment.removed) rows.push({ kind: "del", oldLine: oldLine++, newLine: null, text });
      for (const text of segment.added) rows.push({ kind: "add", oldLine: null, newLine: newLine++, text });
      return;
    }
    const { head, tail, hidden } = fold(segment.lines.length, index === 0, index === segments.length - 1, context);
    const push = (text: string) => rows.push({ kind: "same", oldLine: oldLine++, newLine: newLine++, text });
    segment.lines.slice(0, head).forEach(push);
    if (hidden > 0) {
      rows.push({ kind: "gap", count: hidden });
      oldLine += hidden;
      newLine += hidden;
    }
    segment.lines.slice(segment.lines.length - tail).forEach(push);
  });
  return rows;
}

export function splitRows(segments: DiffSegment[], context = 3): SplitRow[] {
  const rows: SplitRow[] = [];
  const unified = unifiedRows(segments, context);
  for (let i = 0; i < unified.length; ) {
    const row = unified[i];
    if (row.kind === "hunk" || row.kind === "gap") {
      rows.push(row);
      i += 1;
    } else if (row.kind === "same") {
      rows.push({
        kind: "pair",
        left: { kind: "same", line: row.oldLine!, text: row.text },
        right: { kind: "same", line: row.newLine!, text: row.text },
      });
      i += 1;
    } else {
      const left: SplitCell[] = [];
      const right: SplitCell[] = [];
      for (; i < unified.length; i += 1) {
        const next = unified[i];
        if (next.kind === "del") left.push({ kind: "del", line: next.oldLine!, text: next.text });
        else if (next.kind === "add") right.push({ kind: "add", line: next.newLine!, text: next.text });
        else break;
      }
      for (let k = 0; k < Math.max(left.length, right.length); k += 1) {
        rows.push({ kind: "pair", left: left[k] ?? null, right: right[k] ?? null });
      }
    }
  }
  return rows;
}
