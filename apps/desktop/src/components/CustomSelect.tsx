import { useEffect, useRef, useState, type ReactNode } from "react";
import { Check, ChevronDown } from "lucide-react";

export interface SelectOption {
  value: string;
  label: string;
  sub?: string;
  dot?: "ok" | "accent" | "warn" | "muted";
}

export function CustomSelect({
  value,
  options,
  onChange,
  compact = false,
  ghost = false,
  dropUp = false,
  hasSearch = false,
  icon,
  title,
  disabled = false,
  ariaLabel,
}: {
  value: string;
  options: SelectOption[];
  onChange: (value: string) => void;
  compact?: boolean;
  ghost?: boolean;
  dropUp?: boolean;
  hasSearch?: boolean;
  icon?: ReactNode;
  title?: string;
  disabled?: boolean;
  ariaLabel: string;
}) {
  const [open, setOpen] = useState(false);
  const [search, setSearch] = useState("");
  const rootRef = useRef<HTMLDivElement | null>(null);
  const active = options.find((o) => o.value === value) ?? options[0];
  const visibleOptions =
    hasSearch && search.trim()
      ? options.filter((o) => `${o.label} ${o.sub ?? ""}`.toLowerCase().includes(search.trim().toLowerCase()))
      : options;

  useEffect(() => {
    if (!open) {
      setSearch("");
      return;
    }
    const onClickOutside = (e: MouseEvent) => {
      if (rootRef.current && !rootRef.current.contains(e.target as Node)) {
        setOpen(false);
      }
    };
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") setOpen(false);
    };
    document.addEventListener("mousedown", onClickOutside);
    document.addEventListener("keydown", onKey);
    return () => {
      document.removeEventListener("mousedown", onClickOutside);
      document.removeEventListener("keydown", onKey);
    };
  }, [open]);

  return (
    <div
      ref={rootRef}
      className={`sa-select${compact ? " compact" : ""}${ghost ? " ghost" : ""}${dropUp ? " drop-up" : ""}`}
      data-open={open ? "true" : "false"}
    >
      <button
        type="button"
        className="sa-select-trigger"
        role="combobox"
        aria-label={ariaLabel}
        title={title}
        disabled={disabled}
        aria-expanded={open}
        aria-haspopup="listbox"
        onClick={() => setOpen((prev) => !prev)}
      >
        <span className="sa-select-label">
          {icon}
          {active?.dot && <span className={`sa-dot ${active.dot}`} />}
          <span className="sa-select-text">{active?.label ?? value}</span>
        </span>
        <ChevronDown size={15} className="sa-select-chev" />
      </button>

      <div className="sa-select-menu" role="listbox" aria-label={ariaLabel}>
        {hasSearch && (
          <div style={{ padding: "4px 4px 6px" }}>
            <input
              className="sa-kb-input"
              style={{ width: "100%", height: 30, fontSize: 14 }}
              value={search}
              onChange={(e) => setSearch(e.target.value)}
              placeholder="Search…"
              onClick={(e) => e.stopPropagation()}
            />
          </div>
        )}
        {visibleOptions.map((opt) => {
          const selected = opt.value === value;
          return (
            <button
              key={opt.value}
              type="button"
              role="option"
              aria-selected={selected}
              className="sa-select-opt"
              onClick={() => {
                onChange(opt.value);
                setOpen(false);
              }}
            >
              <span className="sa-select-opt-main">
                <span className="sa-select-opt-row">
                  {opt.dot && <span className={`sa-dot ${opt.dot}`} />}
                  <span>{opt.label}</span>
                </span>
                {opt.sub && <span className="sa-select-opt-sub">{opt.sub}</span>}
              </span>
              <Check size={16} className="sa-select-check" />
            </button>
          );
        })}
      </div>
    </div>
  );
}
