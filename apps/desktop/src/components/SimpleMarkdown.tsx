import { memo, type ReactNode } from "react";
import ReactMarkdown, { type Components } from "react-markdown";
import remarkGfm from "remark-gfm";
import { stripMarkdownComments } from "../lib/markdown";

function isExternal(href: string | undefined) {
  return !!href && /^(https?:|mailto:)/i.test(href);
}

const components: Components = {
  h1: ({ children }) => <h2 className="sa-md-h1">{children}</h2>,
  h2: ({ children }) => <h3 className="sa-md-h2">{children}</h3>,
  h3: ({ children }) => <h4 className="sa-md-h3">{children}</h4>,
  h4: ({ children }) => <h5 className="sa-md-h4">{children}</h5>,
  h5: ({ children }) => <h5 className="sa-md-h4">{children}</h5>,
  h6: ({ children }) => <h5 className="sa-md-h4">{children}</h5>,
  p: ({ children }) => <p className="sa-md-p">{children}</p>,
  ul: ({ children, className }) => (
    <ul className={`sa-md-ul${className === "contains-task-list" ? " tasks" : ""}`}>{children}</ul>
  ),
  ol: ({ children, start }) => (
    <ol className="sa-md-ol" start={start ?? undefined}>
      {children}
    </ol>
  ),
  li: ({ children, className }) => (
    <li className={`sa-md-li${className === "task-list-item" ? " task" : ""}`}>{children}</li>
  ),
  input: ({ checked, type }) =>
    type === "checkbox" ? <input type="checkbox" checked={!!checked} readOnly disabled /> : null,
  a: ({ href, children }) =>
    isExternal(href) ? (
      <a className="sa-md-a" href={href} target="_blank" rel="noopener noreferrer">
        {children}
      </a>
    ) : (
      <span className="sa-md-a">{children}</span>
    ),
  blockquote: ({ children }) => <blockquote className="sa-md-quote">{children}</blockquote>,
  hr: () => <hr className="sa-md-hr" />,
  table: ({ children }) => (
    <div className="sa-md-table-wrap">
      <table className="sa-md-table">{children}</table>
    </div>
  ),
  pre: ({ children }) => <pre className="sa-code-pre">{children}</pre>,
  code: ({ className, children }) => {
    const isBlock = /language-/.test(className ?? "") || String(children).includes("\n");
    return isBlock ? <code className={className}>{children}</code> : <code className="sa-inline-code">{children}</code>;
  },
  img: ({ alt }) => <span className="sa-muted">[image{alt ? `: ${alt}` : ""}]</span>,
};

/**
 * Renders agent / artifact Markdown (GFM: tables, task lists, strikethrough, autolinks).
 * Raw HTML is never rendered and HTML comments are stripped, so model output such as
 * `<!-- Sync Impact Report -->` stays out of the transcript.
 */
export const SimpleMarkdown = memo(function SimpleMarkdown({ children }: { children: string }): ReactNode {
  return (
    <div className="sa-md">
      <ReactMarkdown remarkPlugins={[remarkGfm]} components={components}>
        {stripMarkdownComments(children)}
      </ReactMarkdown>
    </div>
  );
});
