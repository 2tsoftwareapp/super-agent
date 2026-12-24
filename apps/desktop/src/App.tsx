import { useCallback, useEffect, useMemo, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { AppShell } from "@astryxdesign/core/AppShell";
import { HStack, VStack, StackItem } from "@astryxdesign/core/Layout";
import { Card } from "@astryxdesign/core/Card";
import { IconButton } from "@astryxdesign/core/IconButton";
import { ResizeHandle, useResizable } from "@astryxdesign/core/Resizable";
import { PanelRightOpen } from "lucide-react";
import { Sidebar } from "./components/Sidebar";
import { TopBar } from "./components/TopBar";
import { CommandPalette } from "./components/CommandPalette";
import { ActivityRail } from "./components/ActivityRail";
import { SettingsView } from "./components/SettingsView";
import { ReviewsView } from "./components/ReviewsView";
import { KnowledgeView } from "./components/KnowledgeView";
import { ChatPanel } from "./components/ChatPanel";
import { WorkInspector } from "./components/WorkInspector";
import { ProviderSetup } from "./components/ProviderSetup";
import { MemoryBrowser } from "./components/MemoryBrowser";
import { useAppToast } from "./lib/toast";
import type { PipelineState, PrimaryView, PullRequestSummary, StepId } from "./types";
import type { WorkspaceContext } from "./lib/workspaceSessions";
import { addRecent, getLastProject } from "./lib/recents";
import { chooseProjectDirectory } from "./lib/projectDialog";

export function App({
  themeMode = "dark",
  onSetThemeMode,
}: {
  themeMode?: "dark" | "light";
  onSetThemeMode?: (mode: "dark" | "light") => void;
}) {
  const toast = useAppToast();
  const [activeView, setActiveView] = useState<PrimaryView>("work");
  const [activeStep, setActiveStep] = useState<StepId>((localStorage.getItem("super-agent-step") as never) ?? "specify");
  const [projectRoot, setProjectRoot] = useState<string | null>(null);
  const [pipeline, setPipeline] = useState<PipelineState | null>(null);
  const [activeFeature, setActiveFeature] = useState<string | null>(null);
  const [showSetup, setShowSetup] = useState(false);
  const [showMemory, setShowMemory] = useState(false);
  const [showCmdPalette, setShowCmdPalette] = useState(false);
  const [openPrCount, setOpenPrCount] = useState(0);
  const [injectedPrompt, setInjectedPrompt] = useState<{ id: number; text: string } | null>(null);
  const [refreshToken, setRefreshToken] = useState(0);
  const artifactResize = useResizable({
    defaultSize: 430,
    minSize: 320,
    maxSize: 720,
    autoSaveId: "super-agent-artifact-panel",
  });
  const [artifactCollapsed, setArtifactCollapsed] = useState(() => localStorage.getItem("super-agent-artifact-collapsed") === "1");
  const [windowWidth, setWindowWidth] = useState(() => window.innerWidth);

  useEffect(() => {
    const onResize = () => setWindowWidth(window.innerWidth);
    window.addEventListener("resize", onResize);
    return () => window.removeEventListener("resize", onResize);
  }, []);

  const toggleTheme = useCallback(() => {
    const next = themeMode === "dark" ? "light" : "dark";
    onSetThemeMode?.(next);
    window.dispatchEvent(new CustomEvent("sa-theme-change", { detail: next }));
  }, [themeMode, onSetThemeMode]);

  const artifactOverlay = windowWidth < 1150;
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
    [toast]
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
    [pipeline, activeFeature]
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
              <AppShell
                height="fill"
                variant="section"
                contentPadding={0}
                sideNav={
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
                }
              >
                <HStack height="100%" width="100%" gap={0} style={{ position: "relative", minWidth: 0, overflow: "hidden" }}>
                  <StackItem size="fill" style={{ minWidth: 0, overflow: "hidden" }}>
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
                  </StackItem>
                  {!artifactCollapsed && !artifactOverlay && (
                    <ResizeHandle
                      direction="horizontal"
                      resizable={artifactResize.props}
                      isReversed
                      hasDivider
                      label="Resize artifact panel"
                    />
                  )}
                  {artifactCollapsed ? (
                    <StackItem size="static" style={{ width: 40 }}>
                      <VStack padding={2} hAlign="center">
                        <IconButton
                          icon={<PanelRightOpen size={14} />}
                          label="Expand artifact panel"
                          size="sm"
                          onClick={toggleArtifact}
                        />
                      </VStack>
                    </StackItem>
                  ) : artifactOverlay ? (
                    <div
                      className="super-agent-artifact-overlay"
                      style={{
                        position: "absolute", top: 0, right: 0, bottom: 0, zIndex: 20,
                        width: Math.min(artifactResize.size, Math.max(320, windowWidth - 240)),
                        background: "var(--sa-surface-popover)",
                        borderLeft: "1px solid var(--sa-line-default)",
                        boxShadow: "-12px 0 32px rgba(0,0,0,0.35)",
                      }}
                    >
                      <Card variant="transparent" padding={0} width="100%" height="100%">
                        <WorkInspector
                          step={activeStep}
                          projectRoot={projectRoot}
                          featureSlug={activeFeature}
                          refreshToken={refreshToken}
                          checklists={activeChecklists}
                          onCollapse={toggleArtifact}
                          onOpenReviews={() => setActiveView("reviews")}
                        />
                      </Card>
                    </div>
                  ) : (
                    <StackItem size="static" className="super-agent-artifact-panel" style={{ width: artifactResize.size }}>
                      <Card variant="transparent" padding={0} width="100%" height="100%">
                        <WorkInspector
                          step={activeStep}
                          projectRoot={projectRoot}
                          featureSlug={activeFeature}
                          refreshToken={refreshToken}
                          checklists={activeChecklists}
                          onCollapse={toggleArtifact}
                          onOpenReviews={() => setActiveView("reviews")}
                        />
                      </Card>
                    </StackItem>
                  )}
                </HStack>
              </AppShell>
            )}

            {activeView === "reviews" && (
              <ReviewsView
                projectRoot={projectRoot}
                onFixWithAgent={sendPromptToWork}
              />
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
