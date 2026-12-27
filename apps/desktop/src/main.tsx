import React, { useEffect, useState } from "react";
import ReactDOM from "react-dom/client";
import "./index.css";
import { ToastProvider } from "./lib/toast";
import { migrateStoredModel } from "./lib/modelIds";
import { App } from "./App";

migrateStoredModel(localStorage);

function Root() {
  const [mode, setMode] = useState<"dark" | "light">(() => {
    const saved = localStorage.getItem("super-agent-theme");
    return saved === "light" ? "light" : "dark";
  });

  useEffect(() => {
    document.documentElement.setAttribute("data-theme", mode);
    document.documentElement.classList.toggle("dark", mode === "dark");
    localStorage.setItem("super-agent-theme", mode);
  }, [mode]);

  useEffect(() => {
    const handler = (ev: Event) => {
      const next = (ev as CustomEvent<"dark" | "light">).detail;
      if (next === "dark" || next === "light") setMode(next);
    };
    window.addEventListener("sa-theme-change", handler);
    return () => window.removeEventListener("sa-theme-change", handler);
  }, []);

  return (
    <ToastProvider>
      <App themeMode={mode} onSetThemeMode={setMode} />
    </ToastProvider>
  );
}

ReactDOM.createRoot(document.getElementById("root")!).render(
  <React.StrictMode>
    <Root />
  </React.StrictMode>,
);
