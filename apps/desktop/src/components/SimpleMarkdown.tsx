import type { ReactNode } from "react";

function renderInline(text: string): ReactNode[] {
  const tokens = text.split(/(`[^`]+`|\*\*[^*]+\*\*)/g);
  return tokens.map((tok, i) => {
    if (tok.startsWith("`") && tok.endsWith("`") && tok.length >= 2) {
      return (
        <code key={i} className="sa-inline-code">
          {tok.slice(1, -1)}
        </code>
      );
    }
    if (tok.startsWith("**") && tok.endsWith("**") && tok.length >= 4) {
      return <strong key={i}>{tok.slice(2, -2)}</strong>;
    }
    return <span key={i}>{tok}</span>;
  });
}

export function SimpleMarkdown({ children }: { children: string }) {
  const lines = children.split("\n");
  const blocks: ReactNode[] = [];
  let i = 0;

  while (i < lines.length) {
    const line = lines[i];

    if (line.trim().startsWith("```") || line.trim().startsWith("~~~")) {
      const fence = line.trim().slice(0, 3);
      const codeLines: string[] = [];
      i += 1;
      while (i < lines.length && !lines[i].trim().startsWith(fence)) {
        codeLines.push(lines[i]);
        i += 1;
      }
      i += 1;
      blocks.push(
        <pre key={`code-${i}`} className="sa-code-pre">
          <code>{codeLines.join("\n")}</code>
        </pre>,
      );
      continue;
    }

    if (!line.trim()) {
      i += 1;
      continue;
    }

    const heading = line.match(/^(#{1,4})\s+(.*)$/);
    if (heading) {
      const level = heading[1].length;
      const cls =
        level === 1
          ? "sa-md-h1"
          : level === 2
            ? "sa-md-h2"
            : "sa-md-h3";
      blocks.push(
        <div key={`h-${i}`} className={cls}>
          {renderInline(heading[2])}
        </div>,
      );
      i += 1;
      continue;
    }

    if (/^\s*[-*]\s+/.test(line)) {
      const items: ReactNode[] = [];
      while (i < lines.length && /^\s*[-*]\s+/.test(lines[i])) {
        const task = lines[i].match(/^\s*[-*]\s+\[( |x|X)\]\s*(.*)$/);
        if (task) {
          const checked = task[1].toLowerCase() === "x";
          items.push(
            <div key={`t-${i}`} className="sa-task-item">
              <input type="checkbox" checked={checked} readOnly />
              <div className={checked ? "sa-muted" : ""}>{renderInline(task[2])}</div>
            </div>,
          );
        } else {
          items.push(
            <li key={`li-${i}`} className="sa-md-li">
              {renderInline(lines[i].replace(/^\s*[-*]\s+/, ""))}
            </li>,
          );
        }
        i += 1;
      }
      const isTaskList = items.some((el) => (el as { props?: { className?: string } })?.props?.className === "sa-task-item");
      blocks.push(
        isTaskList ? (
          <div key={`tl-${i}`} className="sa-task-list">
            {items}
          </div>
        ) : (
          <ul key={`ul-${i}`} className="sa-md-ul">
            {items}
          </ul>
        ),
      );
      continue;
    }

    const para: string[] = [];
    while (
      i < lines.length &&
      lines[i].trim() &&
      !lines[i].trim().startsWith("```") &&
      !lines[i].trim().startsWith("~~~") &&
      !/^#{1,4}\s+/.test(lines[i]) &&
      !/^\s*[-*]\s+/.test(lines[i])
    ) {
      para.push(lines[i]);
      i += 1;
    }
    blocks.push(
      <p key={`p-${i}`} className="sa-md-p">
        {renderInline(para.join(" "))}
      </p>,
    );
  }

  return <div className="sa-md">{blocks}</div>;
}
