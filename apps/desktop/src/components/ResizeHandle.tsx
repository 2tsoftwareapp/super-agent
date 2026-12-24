import { useRef, useState } from "react";

/**
 * Vertical drag handle for resizing a side column.
 * `edge="right"` sits on the right edge of a left column (drag right = wider);
 * `edge="left"` sits on the left edge of a right column (drag left = wider).
 */
export function ResizeHandle({
  edge,
  width,
  min,
  max,
  defaultWidth,
  label,
  onChange,
}: {
  edge: "left" | "right";
  width: number;
  min: number;
  max: number;
  defaultWidth: number;
  label: string;
  onChange: (next: number) => void;
}) {
  const [dragging, setDragging] = useState(false);
  const start = useRef({ x: 0, width: 0 });
  const clamp = (v: number) => Math.round(Math.min(Math.max(v, min), Math.max(min, max)));

  return (
    <div
      role="separator"
      aria-orientation="vertical"
      aria-label={label}
      aria-valuenow={Math.round(width)}
      aria-valuemin={min}
      aria-valuemax={max}
      tabIndex={0}
      className={`sa-resize sa-resize-${edge}${dragging ? " dragging" : ""}`}
      title="Drag to resize · double-click to reset"
      onPointerDown={(e) => {
        e.preventDefault();
        e.currentTarget.setPointerCapture(e.pointerId);
        start.current = { x: e.clientX, width };
        setDragging(true);
        document.body.classList.add("sa-resizing");
      }}
      onPointerMove={(e) => {
        if (!dragging) return;
        const dx = e.clientX - start.current.x;
        onChange(clamp(start.current.width + (edge === "right" ? dx : -dx)));
      }}
      onPointerUp={(e) => {
        e.currentTarget.releasePointerCapture(e.pointerId);
        setDragging(false);
        document.body.classList.remove("sa-resizing");
      }}
      onPointerCancel={() => {
        setDragging(false);
        document.body.classList.remove("sa-resizing");
      }}
      onDoubleClick={() => onChange(clamp(defaultWidth))}
      onKeyDown={(e) => {
        const step = e.shiftKey ? 48 : 16;
        const grow = edge === "right" ? "ArrowRight" : "ArrowLeft";
        const shrink = edge === "right" ? "ArrowLeft" : "ArrowRight";
        if (e.key === grow) {
          e.preventDefault();
          onChange(clamp(width + step));
        } else if (e.key === shrink) {
          e.preventDefault();
          onChange(clamp(width - step));
        } else if (e.key === "Home") {
          e.preventDefault();
          onChange(clamp(defaultWidth));
        }
      }}
    />
  );
}
