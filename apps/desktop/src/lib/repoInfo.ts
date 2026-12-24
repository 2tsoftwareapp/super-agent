import { useCallback, useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import type { ForgeInfo } from "../types";

export interface RepoInfo {
  label: string;
  branch: string | null;
  forge: ForgeInfo | null;
  /** Re-read the current branch (e.g. after a checkout). */
  reloadBranch: () => void;
}

export function useRepoInfo(projectRoot: string | null): RepoInfo {
  const [branch, setBranch] = useState<string | null>(null);
  const [forge, setForge] = useState<ForgeInfo | null>(null);

  const reloadBranch = useCallback(() => {
    if (!projectRoot) return;
    invoke<string | null>("get_git_branch", { projectRoot })
      .then(setBranch)
      .catch(() => setBranch(null));
  }, [projectRoot]);

  useEffect(() => {
    if (!projectRoot) {
      setBranch(null);
      setForge(null);
      return;
    }
    reloadBranch();
    invoke<ForgeInfo>("detect_forge", { projectRoot })
      .then(setForge)
      .catch(() => setForge(null));
  }, [projectRoot, reloadBranch]);

  const label =
    forge?.owner && forge?.repo
      ? `${forge.owner}/${forge.repo}`
      : projectRoot
        ? projectRoot.split(/[\\/]/).filter(Boolean).pop() ?? projectRoot
        : "No project open";

  return { label, branch, forge, reloadBranch };
}
