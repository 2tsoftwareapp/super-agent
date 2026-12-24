import { useEffect, useState, type RefObject } from "react";
import { ArrowDown, ArrowUp } from "lucide-react";

/**
 * Floating scroll jump controls anchored to the bottom-right of a `.sa-scroll-wrap`.
 *
 * - Always offers "Scroll to top" once scrolled past `threshold` px.
 * - When `showBottom` is true (Chat), also offers "Scroll to bottom" whenever not near the bottom.
 */
export function ScrollJumpButtons({
  containerRef,
  showBottom = false,
  centered = false,
  threshold = 220,
}: {
  containerRef: RefObject<HTMLElement | null>;
  showBottom?: boolean;
  centered?: boolean;
  threshold?: number;
}) {
  const [canTop, setCanTop] = useState(false);
  const [canBottom, setCanBottom] = useState(false);

  useEffect(() => {
    const el = containerRef.current;
    if (!el) return;

    const update = () => {
      const top = el.scrollTop;
      const distBottom = el.scrollHeight - el.scrollTop - el.clientHeight;
      setCanTop(top > threshold);
      setCanBottom(showBottom && distBottom > threshold);
    };

    update();
    el.addEventListener("scroll", update, { passive: true });
    const ro = new ResizeObserver(update);
    ro.observe(el);
    if (el.firstElementChild) {
      ro.observe(el.firstElementChild);
    }
    return () => {
      el.removeEventListener("scroll", update);
      ro.disconnect();
    };
  }, [containerRef, showBottom, threshold]);

  if (!canTop && !canBottom) return null;

  return (
    <div className={`sa-scroll-jumps${centered ? " centered" : ""}`}>
      {canTop && (
        <button
          type="button"
          className="sa-scroll-jump-btn"
          aria-label="Scroll to top"
          title="Scroll to top"
          onClick={() => containerRef.current?.scrollTo({ top: 0, behavior: "smooth" })}
        >
          <ArrowUp size={15} strokeWidth={2} />
        </button>
      )}
      {canBottom && (
        <button
          type="button"
          className="sa-scroll-jump-btn"
          aria-label="Scroll to bottom"
          title="Scroll to bottom"
          onClick={() =>
            containerRef.current?.scrollTo({
              top: containerRef.current.scrollHeight,
              behavior: "smooth",
            })
          }
        >
          <ArrowDown size={15} strokeWidth={2} />
        </button>
      )}
    </div>
  );
}
