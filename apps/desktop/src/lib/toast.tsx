import { createContext, useCallback, useContext, useMemo, useRef, useState, type ReactNode } from "react";

interface ToastEntry {
  id: number;
  kind: "info" | "success" | "error";
  text: string;
}

interface ToastApi {
  info: (message: string, description?: string) => void;
  success: (message: string, description?: string) => void;
  error: (message: string, description?: string) => void;
}

const noop: ToastApi = {
  info: () => {},
  success: () => {},
  error: () => {},
};

const ToastContext = createContext<ToastApi>(noop);

function formatMessage(message: string, description?: string) {
  return description ? `${message} — ${description}` : message;
}

export function ToastProvider({ children }: { children: ReactNode }) {
  const [toast, setToast] = useState<ToastEntry | null>(null);
  const timerRef = useRef<number | null>(null);

  const push = useCallback((kind: ToastEntry["kind"], message: string, description?: string) => {
    if (timerRef.current) window.clearTimeout(timerRef.current);
    setToast({ id: Date.now(), kind, text: formatMessage(message, description) });
    timerRef.current = window.setTimeout(() => setToast(null), 3200);
  }, []);

  const api = useMemo<ToastApi>(
    () => ({
      info: (m, d) => push("info", m, d),
      success: (m, d) => push("success", m, d),
      error: (m, d) => push("error", m, d),
    }),
    [push],
  );

  return (
    <ToastContext.Provider value={api}>
      {children}
      {toast && (
        <div className="sa-toast" role="status" aria-live="polite">
          <span className={`sa-dot ${toast.kind === "error" ? "danger" : toast.kind === "success" ? "ok" : "accent"}`} />
          <span>{toast.text}</span>
        </div>
      )}
    </ToastContext.Provider>
  );
}

export function useAppToast() {
  return useContext(ToastContext);
}
