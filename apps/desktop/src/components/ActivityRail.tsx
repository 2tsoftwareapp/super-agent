import { GitPullRequest, LayoutGrid, Settings, Share2 } from "lucide-react";
import type { PrimaryView } from "../types";

export function ActivityRail({
  activeView,
  onSelectView,
  reviewBadge = 0,
}: {
  activeView: PrimaryView;
  onSelectView: (view: PrimaryView) => void;
  reviewBadge?: number;
}) {
  const topItems: Array<{ id: PrimaryView; label: string; icon: typeof LayoutGrid; badge?: number }> = [
    { id: "work", label: "Work · Author Workflows", icon: LayoutGrid },
    { id: "reviews", label: "Reviews · GitHub / GitLab PRs", icon: GitPullRequest, badge: reviewBadge },
    { id: "knowledge", label: "Knowledge Base · Graph + Vector", icon: Share2 },
  ];

  return (
    <nav className="sa-rail" aria-label="Primary navigation">
      {topItems.map((item) => {
        const Icon = item.icon;
        const isActive = activeView === item.id;
        return (
          <button
            key={item.id}
            type="button"
            className={`sa-rail-btn${isActive ? " active" : ""}`}
            aria-label={item.label}
            title={item.label}
            aria-current={isActive ? "page" : undefined}
            onClick={() => onSelectView(item.id)}
          >
            <Icon size={18} strokeWidth={1.75} />
            {item.badge != null && item.badge > 0 && (
              <span className="sa-rail-count">{item.badge}</span>
            )}
          </button>
        );
      })}
      <div className="sa-rail-spacer" />
      <button
        type="button"
        className={`sa-rail-btn${activeView === "settings" ? " active" : ""}`}
        aria-label="Settings · ACP, Forge, MCP, Guards"
        title="Settings"
        aria-current={activeView === "settings" ? "page" : undefined}
        onClick={() => onSelectView("settings")}
      >
        <Settings size={18} strokeWidth={1.75} />
      </button>
    </nav>
  );
}
