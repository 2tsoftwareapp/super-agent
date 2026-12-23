import React, { useEffect, useState } from "react";
import ReactDOM from "react-dom/client";
import { Theme } from "@astryxdesign/core/theme";
import { neutralTheme } from "@astryxdesign/theme-neutral/built";
import "@astryxdesign/core/reset.css";
import "@astryxdesign/core/astryx.css";
import "@astryxdesign/theme-neutral/theme.css";
import "@astryxdesign/theme-neutral/fonts.css";
import "./index.css";
import { App } from "./App";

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
    <Theme theme={neutralTheme} mode={mode}>
      <App themeMode={mode} onSetThemeMode={setMode} />
    </Theme>
  );
}

ReactDOM.createRoot(document.getElementById("root")!).render(
  <React.StrictMode>
    <Root />
  </React.StrictMode>,
);
