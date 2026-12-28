import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { rpc as invoke } from "./lib/daemon";
import { StartupBanner } from "./components/StartupBanner";
import { WorkspaceHeader } from "./components/WorkspaceHeader";
import { CommandPalette } from "./components/CommandPalette";
import { Sidebar } from "./components/Sidebar";
import { ChatPanel } from "./components/ChatPanel";
import { WorkInspector } from "./components/WorkInspector";
import { ProviderSetup } from "./components/ProviderSetup";
import { MemoryBrowser } from "./components/MemoryBrowser";
import { ReviewsView } from "./components/ReviewsView";
import { KnowledgeView } from "./components/KnowledgeView";
import { CompareView } from "./components/CompareView";
import { useDaemonEventBridge } from "./lib/useDaemonEventBridge";
import { AutomationsView } from "./components/AutomationsView";
import { TemplatesView } from "./components/TemplatesView";
import { SettingsView } from "./components/SettingsView";
import { addRecent, getLastProject } from "./lib/recents";
import { useRepoInfo } from "./lib/repoInfo";
import { useColumnWidth, useWindowWidth } from "./lib/useColumnWidth";
import { ResizeHandle } from "./components/ResizeHandle";

const SIDEBAR = { def: 304, min: 220, max: 520 };
const INSPECTOR = { def: 420, min: 340, max: 760 };
const CENTER_MIN = 520;
import { chooseProjectDirectory } from "./lib/projectDialog";
import { useAppToast } from "./lib/toast";
import type { PipelineState, PrimaryView, PullRequestSummary, StepId } from "./types";
import { isForkChatId, sessionKey, type SessionRef, type WorkspaceContext } from "./lib/workspaceSessions";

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
  const [activeChatId, setActiveChatId] = useState<string | null>(null);
  const activeChatIdRef = useRef<string | null>(null);
  activeChatIdRef.current = activeChatId;
  const [activeStep, setActiveStep] = useState<StepId>(readInitialStep);
  const [refreshToken, setRefreshToken] = useState(0);
  const [showSetup, setShowSetup] = useState(false);
  const [showMemory, setShowMemory] = useState(false);
  const [memoryPath, setMemoryPath] = useState<string | null>(null);
  const [showCmdPalette, setShowCmdPalette] = useState(false);
  const [openPrCount, setOpenPrCount] = useState(0);
  const [injectedPrompt, setInjectedPrompt] = useState<{ id: number; text: string } | null>(null);
  const [artifactCollapsed, setArtifactCollapsed] = useState(
    () => localStorage.getItem("super-agent-artifact-collapsed") === "1",
  );

  const [sidebarCollapsed, setSidebarCollapsed] = useState(
    () => localStorage.getItem("super-agent-sidebar-collapsed") === "1",
  );
  const repo = useRepoInfo(projectRoot);
  const [sidebarPref, setSidebarPref] = useColumnWidth("super-agent-sidebar-width", SIDEBAR.def);
  const [inspectorPref, setInspectorPref] = useColumnWidth("super-agent-inspector-width", INSPECTOR.def);
  const windowWidth = useWindowWidth();
  const sidebarVisible = !sidebarCollapsed && activeView === "work";
  const inspectorVisible = activeView === "work" && !artifactCollapsed;
  // Keep the chat column usable: shrink side columns when the window gets narrow.
  const railWidth = sidebarVisible ? 0 : 52;
  const inspectorWidth = inspectorVisible
    ? Math.min(inspectorPref, Math.max(INSPECTOR.min, windowWidth - railWidth - (sidebarVisible ? SIDEBAR.min : 0) - CENTER_MIN))
    : 0;
  const sidebarWidth = Math.min(
    sidebarPref,
    Math.max(SIDEBAR.min, windowWidth - inspectorWidth - CENTER_MIN),
  );
  const sidebarMax = Math.min(SIDEBAR.max, Math.max(SIDEBAR.min, windowWidth - inspectorWidth - CENTER_MIN));
  const inspectorMax = Math.min(
    INSPECTOR.max,
    Math.max(INSPECTOR.min, windowWidth - railWidth - (sidebarVisible ? sidebarWidth : 0) - CENTER_MIN),
  );

  const toggleSidebar = useCallback(() => {
    setSidebarCollapsed((prev) => {
      localStorage.setItem("super-agent-sidebar-collapsed", prev ? "0" : "1");
      return !prev;
    });
  }, []);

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
          if (selectNewest) return state.features[state.features.length - 1]?.slug ?? null;
          // A fork of a feature session keeps its feature; other chats have none.
          if (isForkChatId(activeChatIdRef.current)) return current;
          if (activeChatIdRef.current) return null;
          if (current && state.features.some((f) => f.slug === current)) return current;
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

  const openProject = useCallback((path: string, featureSlug?: string) => {
    if (projectRoot === path) {
      if (featureSlug) {
        setActiveChatId(null);
        setActiveFeature(featureSlug);
      }
      return;
    }
    if (projectRoot) {
      void invoke("close_project_lsp", { projectRoot }).catch((error) => {
        console.warn("LSP shutdown failed", error);
      });
    }
    addRecent(path);
    if (featureSlug) localStorage.setItem("super-agent-feature", featureSlug);
    setActiveChatId(null);
    setActiveFeature(featureSlug ?? null);
    setProjectRoot(path);
  }, [projectRoot]);

  const openSession = useCallback((session: SessionRef) => {
    openProject(session.projectRoot);
    setActiveChatId(session.chatId);
    setActiveFeature(session.featureSlug);
    setActiveView("work");
  }, [openProject]);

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
      if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === "b") {
        e.preventDefault();
        toggleSidebar();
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
  }, [openProjectPicker, toggleSidebar]);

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

  const handleStepDone = useCallback((doneContext: WorkspaceContext | null, completedFeatureSlug: string | null, wasSpecify = false) => {
    if (projectRoot && (!doneContext || doneContext.projectRoot === projectRoot)) {
      if (wasSpecify && completedFeatureSlug != null) {
        setActiveChatId(null);
        setActiveFeature(completedFeatureSlug);
        setActiveStep("specify");
      }
      refreshPipeline(projectRoot, false);
    }
    setRefreshToken((t) => t + 1);
  }, [projectRoot, refreshPipeline]);

  useDaemonEventBridge(handleStepDone, () => {
    if (!projectRoot) return { key: null, context: null };
    const context: WorkspaceContext = { projectRoot, featureSlug: activeFeature, step: activeStep };
    return { key: sessionKey(projectRoot, activeFeature, activeChatIdRef.current), context };
  });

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

  const startNewChat = () => {
    setActiveView("work");
    setActiveFeature(null);
    setActiveChatId(crypto.randomUUID());
    setActiveStep("specify");
    setInjectedPrompt(null);
  };

  const selectFeature = useCallback((slug: string | null) => {
    setActiveChatId(null);
    setActiveFeature(slug);
  }, []);

  return (
    <>
      <StartupBanner />
      <div className="sa-app-frame">
        <Sidebar
          projectRoot={projectRoot}
          repo={repo}
          onOpenProject={openProject}
          onPickProject={() => void openProjectPicker()}
          pipeline={pipeline}
          activeFeature={activeFeature}
          onSelectFeature={selectFeature}
          activeChatId={activeChatId}
          onOpenSession={openSession}
          onOpenMemory={() => setShowMemory(true)}
          onNewChat={startNewChat}
          activeView={activeView}
          onSelectView={setActiveView}
          reviewBadge={openPrCount}
          collapsed={sidebarCollapsed || activeView !== "work"}
          width={sidebarWidth}
          maxWidth={sidebarMax}
          defaultWidth={SIDEBAR.def}
          minWidth={SIDEBAR.min}
          onResize={setSidebarPref}
          onToggleCollapsed={toggleSidebar}
          themeMode={themeMode}
          onToggleTheme={toggleTheme}
          onOpenCommandPalette={() => setShowCmdPalette(true)}
        />
        <div className="sa-shell-body">
          {activeView === "work" && (
            <>
              <div className="sa-center">
                <WorkspaceHeader
                  repo={repo}
                  projectRoot={projectRoot}
                  featureSlug={activeFeature}
                  step={activeStep}
                  inspectorOpen={!artifactCollapsed}
                  onToggleInspector={toggleArtifact}
                  onOpenCommandPalette={() => setShowCmdPalette(true)}
                />
                <ChatPanel
                  step={activeStep}
                  pipeline={pipeline}
                  onSelectStep={setActiveStep}
                  projectRoot={projectRoot}
                  featureSlug={activeFeature}
                  chatId={activeChatId}
                  repoLabel={repo.label}
                  branch={repo.branch}
                  onBranchChanged={repo.reloadBranch}
                  injectedPrompt={injectedPrompt}
                  onOpenProject={openProjectPicker}
                  onOpenSetup={() => setShowSetup(true)}
                  onOpenSession={openSession}
                />
              </div>
              {!artifactCollapsed && (
                <aside className="sa-inspector" style={{ width: inspectorWidth }}>
                  <ResizeHandle
                    edge="left"
                    label="Resize inspector"
                    width={inspectorWidth}
                    min={INSPECTOR.min}
                    max={inspectorMax}
                    defaultWidth={INSPECTOR.def}
                    onChange={setInspectorPref}
                  />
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
            </>
          )}
          {activeView === "reviews" && (
            <ReviewsView projectRoot={projectRoot} onFixWithAgent={sendPromptToWork} />
          )}
          {activeView === "compare" && (
            <CompareView
              projectRoot={projectRoot}
              onKeepWorkspace={(path) => {
                addRecent(path);
                openProject(path);
                setActiveView("work");
              }}
            />
          )}
          {activeView === "automations" && <AutomationsView projectRoot={projectRoot} />}
          {activeView === "templates" && <TemplatesView key={projectRoot} projectRoot={projectRoot} />}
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

      <CommandPalette
        isOpen={showCmdPalette}
        onClose={() => setShowCmdPalette(false)}
        onSelectView={setActiveView}
        onToggleTheme={toggleTheme}
        onOpenProject={() => void openProjectPicker()}
        onInitTeamConfig={() => void handleInitTeamConfig()}
        pendingReviews={openPrCount}
        projectRoot={projectRoot}
        pipeline={pipeline}
        onOpenSession={openSession}
        onOpenArtifact={(featureSlug, step) => {
          selectFeature(featureSlug);
          setActiveStep(step);
          setActiveView("work");
          if (artifactCollapsed) toggleArtifact();
        }}
        onOpenMemory={(path) => {
          setMemoryPath(path);
          setShowMemory(true);
        }}
      />
      <ProviderSetup isOpen={showSetup} onClose={() => setShowSetup(false)} />
      <MemoryBrowser
        isOpen={showMemory}
        onClose={() => {
          setShowMemory(false);
          setMemoryPath(null);
        }}
        projectRoot={projectRoot}
        initialPath={memoryPath}
      />
    </>
  );
}
