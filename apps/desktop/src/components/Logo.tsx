/** Super Agent mark: a prompt chevron and cursor on a rounded tile. Two shapes, one tile. */
export function Logo({ size = 22 }: { size?: number }) {
  return (
    <svg className="sa-logo" width={size} height={size} viewBox="0 0 24 24" fill="none" aria-hidden="true">
      <rect width="24" height="24" rx="6.5" fill="var(--sa-fill-inverse)" />
      <path
        d="M7.6 8.4 12 12l-4.4 3.6"
        stroke="var(--sa-ink-inverse)"
        strokeWidth="2.1"
        strokeLinecap="round"
        strokeLinejoin="round"
      />
      <path d="M13.6 15.9h3.2" stroke="var(--sa-ink-inverse)" strokeOpacity="0.5" strokeWidth="2.1" strokeLinecap="round" />
    </svg>
  );
}
