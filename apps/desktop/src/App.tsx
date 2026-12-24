import { useCallback, useEffect, useMemo, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { PanelRightOpen } from "lucide-react";
import { TopBar } from "./components/TopBar";
import { ActivityRail } from "./components/ActivityRail";
import { CommandPalette } from "./components/CommandPalette";
import { Sidebar } from "./components/Sidebar";
import { ChatPanel } from "./components/ChatPanel";
import { WorkInspector } from "./components/WorkInspector";
import { ProviderSetup } from "./components/ProviderSetup";
import { MemoryBrowser } from "./components/MemoryBrowser";
import { ReviewsView } from "./components/ReviewsView";
import { KnowledgeView } from "./components/KnowledgeView";
import { SettingsView } from "./components/SettingsView";
import { addRecent, getLastProject } from "./lib/recents";
import { chooseProjectDirectory } from "./lib/projectDialog";
import { useAppToast } from "./lib/toast";
import type { PipelineState, PrimaryView, PullRequestSummary, StepId } from "./types";
import type { WorkspaceContext } from "./lib/workspaceSessions";

function readInitialStep(): StepId {
  const saved = localStorage.getItem("super-agent-step") as StepId | null;
  const valid: StepId[] = [
    "constitution", "specify", "clarify", "plan",
    "checklist", "tasks", "analyze", "implement", "converge",
  ];
  return saved && valid.includes(saved) ? saved : "constitution";
}

export function App({
  themeMode = "dark",
  onSetThemeMode,
}: {
  themeMode?: "dark" | "light";
  onSetThemeMode?: (mode: "dark" | "light") => void;
}) {
  const toast = useAppToast();
  const [activeView, setActiveView] = useState<PrimaryView>("work");
  const [projectRoot, setProjectRoot] = useState<string | null>(null);
  const [pipeline, setPipeline] = useState<PipelineState | null>(null);
  const [activeFeature, setActiveFeature] = useState<string | null>(null);
  const [activeStep, setActiveStep] = useState<StepId>(readInitialStep);
  const [refreshToken, setRefreshToken] = useState(0);
  const [showSetup, setShowSetup] = useState(false);
  const [showMemory, setShowMemory] = useState(false);
  const [showCmdPalette, setShowCmdPalette] = useState(false);
  const [openPrCount, setOpenPrCount] = useState(0);
  const [injectedPrompt, setInjectedPrompt] = useState<{ id: number; text: string } | null>(null);
  const [artifactCollapsed, setArtifactCollapsed] = useState(
    () => localStorage.getItem("super-agent-artifact-collapsed") === "1",
  );

  const toggleTheme = useCallback(() => {
    const next = themeMode === "dark" ? "light" : "dark";
    onSetThemeMode?.(next);
    window.dispatchEvent(new CustomEvent("sa-theme-change", { detail: next }));
  }, [themeMode, onSetThemeMode]);

  const toggleArtifact = () => {
    setArtifactCollapsed((prev) => {
      localStorage.setItem("super-agent-artifact-collapsed", prev ? "0" : "1");
      return !prev;
    });
  };

  const refreshPipeline = useCallback(
    async (root: string, selectNewest = false) => {
      try {
        const state = await invoke<PipelineState>("scan_pipeline", { projectRoot: root });
        if (!state || !Array.isArray(state.features)) {
          throw new Error("scan_pipeline returned invalid pipeline state");
        }
        setPipeline(state);
        setActiveFeature((current) => {
          if (!selectNewest && current && state.features.some((f) => f.slug === current)) return current;
          if (selectNewest) return state.features[state.features.length - 1]?.slug ?? null;
          const remembered = localStorage.getItem("super-agent-feature");
          const valid = remembered && state.features.some((f) => f.slug === remembered);
          return valid ? remembered : state.features[state.features.length - 1]?.slug ?? null;
        });
      } catch (e) {
        toast.error("Project scan failed", String(e));
      }
    },
    [toast],
  );

  useEffect(() => { localStorage.setItem("super-agent-step", activeStep); }, [activeStep]);
  useEffect(() => { if (activeFeature) localStorage.setItem("super-agent-feature", activeFeature); }, [activeFeature]);
  useEffect(() => {
    const last = getLastProject();
    if (last) setProjectRoot(last);
  }, []);

  const openProject = useCallback((path: string) => {
    if (projectRoot && projectRoot !== path) {
      void invoke("close_project_lsp", { projectRoot }).catch((error) => {
        console.warn("LSP shutdown failed", error);
      });
    }
    addRecent(path);
    setActiveFeature(null);
    setProjectRoot(path);
  }, [projectRoot]);

  const openProjectPicker = useCallback(async () => {
    try {
      const path = await chooseProjectDirectory();
      if (path) openProject(path);
    } catch (error) {
      toast.error("Couldn't open project picker", String(error));
    }
  }, [openProject, toast]);

  useEffect(() => {
    let chordG = false;
    let chordTimer: number | null = null;
    const isTypingTarget = (el: EventTarget | null) =>
      el instanceof HTMLElement &&
      (el.tagName === "INPUT" || el.tagName === "TEXTAREA" || el.isContentEditable);

    const onKeyDown = (e: KeyboardEvent) => {
      if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === "k") {
        e.preventDefault();
        setShowCmdPalette((prev) => !prev);
        return;
      }
      if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === "o") {
        e.preventDefault();
        void openProjectPicker();
        return;
      }
      if (isTypingTarget(e.target) || e.metaKey || e.ctrlKey || e.altKey) return;

      const k = e.key.toLowerCase();
      if (chordG) {
        chordG = false;
        if (chordTimer) window.clearTimeout(chordTimer);
        if (k === "w") setActiveView("work");
        else if (k === "r") setActiveView("reviews");
        else if (k === "k") setActiveView("knowledge");
        else if (k === "s") setActiveView("settings");
        return;
      }
      if (k === "g") {
        chordG = true;
        chordTimer = window.setTimeout(() => { chordG = false; }, 900);
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => {
      window.removeEventListener("keydown", onKeyDown);
      if (chordTimer) window.clearTimeout(chordTimer);
    };
  }, [openProjectPicker]);

  useEffect(() => {
    if (!projectRoot) {
      setOpenPrCount(0);
      return;
    }
    refreshPipeline(projectRoot);
    invoke<PullRequestSummary[]>("list_pull_requests", { projectRoot })
      .then((prs) => setOpenPrCount(prs.length))
      .catch(() => setOpenPrCount(0));
  }, [projectRoot, refreshPipeline]);

  const activeChecklists = useMemo(
    () => pipeline?.features.find((f) => f.slug === activeFeature)?.artifacts.checklists.map((c) => c.name) ?? [],
    [pipeline, activeFeature],
  );

  const handleStepDone = useCallback((doneContext: WorkspaceContext | null, completedFeatureSlug: string | null) => {
    if (projectRoot && (!doneContext || doneContext.projectRoot === projectRoot)) {
      const completedSpecify = doneContext?.step === "specify" && completedFeatureSlug != null;
      refreshPipeline(projectRoot, completedSpecify);
      if (completedSpecify) setActiveStep("specify");
    }
    setRefreshToken((t) => t + 1);
  }, [projectRoot, refreshPipeline]);

  const sendPromptToWork = useCallback((text: string) => {
    setActiveView("work");
    setInjectedPrompt({ id: Date.now(), text });
  }, []);

  const handleInitTeamConfig = useCallback(async () => {
    if (!projectRoot) {
      toast.error("No project open", "Open a repository first");
      return;
    }
    try {
      const created = await invoke<string[]>("init_team_config", { projectRoot });
      toast.success(
        "Team Config Ready",
        created.length > 0 ? `Created ${created.join(", ")}` : ".super-agent/ already exists",
      );
    } catch (e) {
      toast.error("Init failed", String(e));
    }
  }, [projectRoot, toast]);

  return (
    <>
      <div className="sa-app-frame">
        <TopBar
          projectRoot={projectRoot}
          themeMode={themeMode}
          onToggleTheme={toggleTheme}
          onOpenProject={() => void openProjectPicker()}
          onOpenCommandPalette={() => setShowCmdPalette(true)}
        />
        <div className="sa-shell">
          <ActivityRail
            activeView={activeView}
            onSelectView={setActiveView}
            reviewBadge={openPrCount}
          />
          <div className="sa-shell-body">
            {activeView === "work" && (
              <div className="sa-settings-shell">
                <Sidebar
                  projectRoot={projectRoot}
                  onOpenProject={openProject}
                  pipeline={pipeline}
                  activeFeature={activeFeature}
                  onSelectFeature={setActiveFeature}
                  onOpenMemory={() => setShowMemory(true)}
                  onNewWorkflow={() => {
                    setActiveStep("specify");
                    setInjectedPrompt({ id: Date.now(), text: "Specify a new feature: " });
                  }}
                />
                <div className="sa-center">
                  <ChatPanel
                    step={activeStep}
                    pipeline={pipeline}
                    onSelectStep={setActiveStep}
                    projectRoot={projectRoot}
                    featureSlug={activeFeature}
                    injectedPrompt={injectedPrompt}
                    onStepDone={handleStepDone}
                    onOpenProject={openProjectPicker}
                    onOpenSetup={() => setShowSetup(true)}
                  />
                </div>
                {artifactCollapsed ? (
                  <div style={{ width: 40, borderLeft: "1px solid var(--sa-line-subtle)", display: "flex", justifyContent: "center", paddingTop: 8 }}>
                    <button
                      type="button"
                      className="sa-btn-ghost sa-btn-sm"
                      aria-label="Expand artifact panel"
                      onClick={toggleArtifact}
                    >
                      <PanelRightOpen size={14} />
                    </button>
                  </div>
                ) : (
                  <aside className="sa-inspector">
                    <WorkInspector
                      step={activeStep}
                      projectRoot={projectRoot}
                      featureSlug={activeFeature}
                      refreshToken={refreshToken}
                      checklists={activeChecklists}
                      onCollapse={toggleArtifact}
                      onOpenReviews={() => setActiveView("reviews")}
                    />
                  </aside>
                )}
              </div>
            )}
            {activeView === "reviews" && (
              <ReviewsView projectRoot={projectRoot} onFixWithAgent={sendPromptToWork} />
            )}
            {activeView === "knowledge" && (
              <KnowledgeView
                projectRoot={projectRoot}
                onOpenLocalMemory={() => setShowMemory(true)}
                onCiteInChat={sendPromptToWork}
              />
            )}
            {activeView === "settings" && (
              <SettingsView
                projectRoot={projectRoot}
                onOpenProviderSetup={() => setShowSetup(true)}
              />
            )}
          </div>
        </div>
      </div>

      <CommandPalette
        isOpen={showCmdPalette}
        onClose={() => setShowCmdPalette(false)}
        onSelectView={setActiveView}
        onToggleTheme={toggleTheme}
        onOpenProject={() => void openProjectPicker()}
        onInitTeamConfig={() => void handleInitTeamConfig()}
        pendingReviews={openPrCount}
      />
      <ProviderSetup isOpen={showSetup} onClose={() => setShowSetup(false)} />
      <MemoryBrowser isOpen={showMemory} onClose={() => setShowMemory(false)} projectRoot={projectRoot} />
    </>
  );
}
