import { renderToStaticMarkup } from "react-dom/server";
import ReactMarkdown, { type Components, type ExtraProps } from "react-markdown";
import remarkGfm from "remark-gfm";
import { outline, tableOfContents, type BundleDoc } from "./deliverables";

const CSS = `body{max-width:52rem;margin:2rem auto;padding:0 1rem;font:16px/1.6 system-ui,sans-serif;color:#1c1c1e;background:#fff}
pre{overflow-x:auto;padding:.75rem;background:#f4f4f5;border-radius:6px;line-height:1.4}code{font-family:ui-monospace,monospace;font-size:.9em}
table{border-collapse:collapse;display:block;overflow-x:auto}td,th{border:1px solid #ccc;padding:.3rem .6rem}
.task-list-item{list-style:none}nav ul{list-style:none;padding-left:0}nav .sub{padding-left:1.5rem}section{border-top:1px solid #ddd;margin-top:2rem}
@media(prefers-color-scheme:dark){body{color:#e5e5e7;background:#1c1c1e}pre{background:#2c2c2e}a{color:#7ab4ff}}`;

/** One self-contained page: no scripts, no external requests. Diagram source stays in code blocks. */
export function htmlBundle(featureSlug: string, docs: BundleDoc[]): string {
  const page = renderToStaticMarkup(
    <>
      <h1>{featureSlug}</h1>
      <nav>
        <ul>
          {tableOfContents(docs).map((e) => (
            <li key={e.id} className={e.depth ? "sub" : undefined}>
              <a href={`#${e.id}`}>{e.text}</a>
            </li>
          ))}
        </ul>
      </nav>
      {docs.map((doc) => {
        const ids = new Map(outline(doc.key, doc.content).map((h) => [h.line, h.id]));
        const heading =
          (Tag: "h1" | "h2" | "h3") =>
          ({ node, children }: React.ComponentProps<"h1"> & ExtraProps) => (
            <Tag id={ids.get(node?.position?.start.line ?? 0)}>{children}</Tag>
          );
        const components: Components = {
          h1: heading("h1"),
          h2: heading("h2"),
          h3: heading("h3"),
          img: ({ alt }) => <span>[image{alt ? `: ${alt}` : ""}]</span>,
        };
        return (
          <section key={doc.key} id={doc.key}>
            <ReactMarkdown remarkPlugins={[remarkGfm]} components={components}>
              {doc.content}
            </ReactMarkdown>
          </section>
        );
      })}
    </>,
  );
  const title = renderToStaticMarkup(<title>{featureSlug}</title>);
  return `<!doctype html><html><head><meta charset="utf-8"><meta http-equiv="Content-Security-Policy" content="default-src 'none'; style-src 'unsafe-inline'"><meta name="viewport" content="width=device-width,initial-scale=1">${title}<style>${CSS}</style></head><body>${page}</body></html>`;
}
