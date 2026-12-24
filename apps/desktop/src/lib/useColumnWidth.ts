import { useCallback, useEffect, useState } from "react";

/** Persisted pixel width for a resizable column. */
export function useColumnWidth(storageKey: string, fallback: number) {
  const [width, setWidthState] = useState(() => {
    const saved = Number(localStorage.getItem(storageKey));
    return Number.isFinite(saved) && saved > 0 ? saved : fallback;
  });
  const setWidth = useCallback(
    (next: number) => {
      setWidthState(next);
      localStorage.setItem(storageKey, String(next));
    },
    [storageKey],
  );
  return [width, setWidth] as const;
}

export function useWindowWidth() {
  const [w, setW] = useState(() => window.innerWidth);
  useEffect(() => {
    const onResize = () => setW(window.innerWidth);
    window.addEventListener("resize", onResize);
    return () => window.removeEventListener("resize", onResize);
  }, []);
  return w;
}
