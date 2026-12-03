import type { CalculationKind } from "../api/types";
import { useUiStore } from "../store/uiStore";

interface ActivityBarProps {
  onTriggerCalculation: (kind: CalculationKind) => void;
}

export function ActivityBar({ onTriggerCalculation }: ActivityBarProps) {
  const activeMainTab = useUiStore((s) => s.activeMainTab);
  const rightSidebarTab = useUiStore((s) => s.rightSidebarTab);
  const setActiveMainTab = useUiStore((s) => s.setActiveMainTab);
  const setRightSidebarTab = useUiStore((s) => s.setRightSidebarTab);
  const setSettingsOpen = useUiStore((s) => s.setSettingsOpen);

  return (
    <aside className="activity-bar" aria-label="作業モード切替">
      <button
        type="button"
        className={`activity-btn ${activeMainTab === "floorplan" ? "active" : ""}`}
        title="間取り作成"
        onClick={() => {
          setActiveMainTab("floorplan");
          setRightSidebarTab("properties");
        }}
      >
        間取り
      </button>
      <button
        type="button"
        className={`activity-btn ${activeMainTab === "site" ? "active" : ""}`}
        title="敷地・法規制"
        onClick={() => setActiveMainTab("site")}
      >
        敷地
      </button>
      <button
        type="button"
        className={`activity-btn ${rightSidebarTab === "ai_chat" ? "active" : ""}`}
        title="AIアシスタント"
        onClick={() => setRightSidebarTab("ai_chat")}
      >
        AI
      </button>
      <button
        type="button"
        className="activity-btn"
        title="BYOK設定"
        onClick={() => setSettingsOpen(true)}
      >
        BYOK
      </button>
      <div className="activity-spacer" />
      <button
        type="button"
        className="activity-btn"
        title="構造・外皮計算を実行（Milestone 3予約枠）"
        onClick={() => onTriggerCalculation("wall_quantity_milestone3")}
      >
        計算
      </button>
    </aside>
  );
}
