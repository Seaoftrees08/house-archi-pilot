import type { CalculationKind } from "../api/types";
import { useUiStore } from "../store/uiStore";

interface ActivityBarProps {
  onTriggerCalculation: (kind: CalculationKind) => void;
}

export function ActivityBar({ onTriggerCalculation }: ActivityBarProps) {
  const activeMainTab = useUiStore((s) => s.activeMainTab);
  const leftSidebarOpen = useUiStore((s) => s.leftSidebarOpen);
  const leftSidebarTab = useUiStore((s) => s.leftSidebarTab);
  const setActiveMainTab = useUiStore((s) => s.setActiveMainTab);
  const setLeftSidebarOpen = useUiStore((s) => s.setLeftSidebarOpen);
  const setLeftSidebarTab = useUiStore((s) => s.setLeftSidebarTab);
  const setSettingsOpen = useUiStore((s) => s.setSettingsOpen);

  const toggleLeftTab = (tab: "outline" | "palette" | "brief") => {
    if (leftSidebarOpen && leftSidebarTab === tab) {
      setLeftSidebarOpen(false);
    } else {
      setLeftSidebarTab(tab);
      setLeftSidebarOpen(true);
    }
  };

  return (
    <aside className="activity-bar" aria-label="作業モード切替">
      <button
        type="button"
        className={`activity-btn ${leftSidebarOpen && leftSidebarTab === "outline" ? "active" : ""}`}
        title="モデル階層 (Explorer)"
        aria-label="モデル階層"
        onClick={() => toggleLeftTab("outline")}
      >
        <svg width="20" height="20" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.8" aria-hidden="true">
          <path d="M3 7h7l2 2h9v10H3z" />
        </svg>
      </button>

      <button
        type="button"
        className={`activity-btn ${leftSidebarOpen && leftSidebarTab === "palette" ? "active" : ""}`}
        title="作図パーツ (Shapes)"
        aria-label="作図パーツ"
        onClick={() => toggleLeftTab("palette")}
      >
        <svg width="20" height="20" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.8" aria-hidden="true">
          <rect x="3" y="3" width="8" height="8" rx="1" />
          <circle cx="17" cy="7" r="4" />
          <path d="M4 20l6-7 6 7z" />
        </svg>
      </button>

      <button
        type="button"
        className={`activity-btn ${leftSidebarOpen && leftSidebarTab === "brief" ? "active" : ""}`}
        title="設計方針 (Brief)"
        aria-label="設計方針"
        onClick={() => toggleLeftTab("brief")}
      >
        <svg width="20" height="20" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.8" aria-hidden="true">
          <path d="M9 5H7a2 2 0 0 0-2 2v12a2 2 0 0 0 2 2h10a2 2 0 0 0 2-2V7a2 2 0 0 0-2-2h-2" />
          <rect x="9" y="3" width="6" height="4" rx="1" />
          <line x1="9" y1="12" x2="15" y2="12" />
          <line x1="9" y1="16" x2="13" y2="16" />
        </svg>
      </button>

      <button
        type="button"
        className={`activity-btn ${activeMainTab === "site" ? "active" : ""}`}
        title="敷地・配置条件"
        aria-label="敷地・配置条件"
        onClick={() => setActiveMainTab("site")}
      >
        <svg width="20" height="20" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.8" aria-hidden="true">
          <polygon points="3 6 9 3 15 6 21 3 21 18 15 21 9 18 3 21" />
          <line x1="9" y1="3" x2="9" y2="18" />
          <line x1="15" y1="6" x2="15" y2="21" />
        </svg>
      </button>

      <div className="activity-spacer" />

      <button
        type="button"
        className="activity-btn"
        title="構造・外皮計算を実行（Milestone 3予約枠）"
        aria-label="計算"
        onClick={() => onTriggerCalculation("wall_quantity_milestone3")}
      >
        <svg width="20" height="20" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.8" aria-hidden="true">
          <rect x="4" y="2" width="16" height="20" rx="2" />
          <line x1="8" y1="6" x2="16" y2="6" />
          <line x1="8" y1="11" x2="10" y2="11" />
          <line x1="14" y1="11" x2="16" y2="11" />
          <line x1="8" y1="16" x2="10" y2="16" />
          <line x1="14" y1="16" x2="16" y2="16" />
        </svg>
      </button>

      <button
        type="button"
        className="activity-btn"
        title="BYOK設定"
        aria-label="BYOK"
        onClick={() => setSettingsOpen(true)}
      >
        <svg width="20" height="20" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.8" aria-hidden="true">
          <circle cx="12" cy="12" r="3" />
          <path d="M19.4 15a1.65 1.65 0 0 0 .33 1.82l.06.06a2 2 0 1 1-2.83 2.83l-.06-.06a1.65 1.65 0 0 0-1.82-.33 1.65 1.65 0 0 0-1 1.51V21a2 2 0 0 1-4 0v-.09A1.65 1.65 0 0 0 9 19.4a1.65 1.65 0 0 0-1.82.33l-.06.06a2 2 0 1 1-2.83-2.83l.06-.06a1.65 1.65 0 0 0 .33-1.82 1.65 1.65 0 0 0-1.51-1H3a2 2 0 0 1 0-4h.09A1.65 1.65 0 0 0 4.6 9a1.65 1.65 0 0 0-.33-1.82l-.06-.06a2 2 0 1 1 2.83-2.83l.06.06a1.65 1.65 0 0 0 1.82.33H9a1.65 1.65 0 0 0 1-1.51V3a2 2 0 0 1 4 0v.09a1.65 1.65 0 0 0 1 1.51 1.65 1.65 0 0 0 1.82-.33l.06-.06a2 2 0 1 1 2.83 2.83l-.06.06a1.65 1.65 0 0 0-.33 1.82V9a1.65 1.65 0 0 0 1.51 1H21a2 2 0 0 1 0 4h-.09a1.65 1.65 0 0 0-1.51 1z" />
        </svg>
      </button>
    </aside>
  );
}
