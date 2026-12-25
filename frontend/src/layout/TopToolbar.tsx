import type { ViewModel } from "../api/types";
import { useUiStore } from "../store/uiStore";

interface TopToolbarProps {
  viewModel: ViewModel;
  onNewProject: () => void;
  onOpenProject: () => void;
  onSaveProject: () => void;
  onUndo: () => void;
  onRedo: () => void;
  onSelectFloor: (floorId: string) => void;
  onAddFloor: () => void;
}

export function TopToolbar({
  viewModel,
  onNewProject,
  onOpenProject,
  onSaveProject,
  onUndo,
  onRedo,
  onSelectFloor,
  onAddFloor,
}: TopToolbarProps) {
  const gridSnapEnabled = useUiStore((s) => s.gridSnapEnabled);
  const setGridSnapEnabled = useUiStore((s) => s.setGridSnapEnabled);
  const areaUnit = useUiStore((s) => s.areaUnit);
  const setAreaUnit = useUiStore((s) => s.setAreaUnit);
  const showDimensions = useUiStore((s) => s.showDimensions);
  const setShowDimensions = useUiStore((s) => s.setShowDimensions);
  const showUnderlay = useUiStore((s) => s.showUnderlay);
  const setShowUnderlay = useUiStore((s) => s.setShowUnderlay);
  const showCirculation = useUiStore((s) => s.showCirculation);
  const setShowCirculation = useUiStore((s) => s.setShowCirculation);
  const showFixtures = useUiStore((s) => s.showFixtures);
  const setShowFixtures = useUiStore((s) => s.setShowFixtures);
  const showFurnitureGuides = useUiStore((s) => s.showFurnitureGuides);
  const setShowFurnitureGuides = useUiStore((s) => s.setShowFurnitureGuides);
  const rightSidebarOpen = useUiStore((s) => s.rightSidebarOpen);
  const setRightSidebarOpen = useUiStore((s) => s.setRightSidebarOpen);
  const bottomPanelOpen = useUiStore((s) => s.bottomPanelOpen);
  const setBottomPanelOpen = useUiStore((s) => s.setBottomPanelOpen);

  const { properties, floorplan } = viewModel;
  const activeFloor = floorplan.floors.find(
    (f) => f.id === properties.active_floor_id,
  );
  const isUpperFloor = (activeFloor?.floor_index ?? 1) > 1;

  return (
    <header className="top-toolbar">
      <div className="toolbar-group">
        <span className="project-title">
          {properties.project_name}
          {properties.is_dirty ? "*" : ""}
        </span>
        <button type="button" onClick={onNewProject}>
          新規
        </button>
        <button type="button" onClick={onOpenProject}>
          開く
        </button>
        <button type="button" onClick={onSaveProject}>
          保存{properties.is_dirty ? "*" : ""}
        </button>
      </div>

      <div className="toolbar-group">
        <button
          type="button"
          disabled={!properties.can_undo}
          onClick={onUndo}
        >
          Undo
        </button>
        <button
          type="button"
          disabled={!properties.can_redo}
          onClick={onRedo}
        >
          Redo
        </button>
      </div>

      <div className="toolbar-group">
        <div
          className="floor-segment-group"
          role="group"
          aria-label="階切替"
        >
          {floorplan.floors.map((f) => {
            const active = f.id === properties.active_floor_id;
            return (
              <button
                key={f.id}
                type="button"
                className={`floor-segment-btn ${active ? "active" : ""}`}
                aria-pressed={active}
                title={`${f.name} (${f.floor_index}F)`}
                onClick={() => onSelectFloor(f.id)}
              >
                {f.floor_index}F
              </button>
            );
          })}
          <button
            type="button"
            className="floor-segment-btn floor-segment-add"
            aria-label="新しい階を追加"
            title="新しい階を追加"
            onClick={onAddFloor}
          >
            +
          </button>
        </div>

        <button
          type="button"
          className={gridSnapEnabled ? "toggle-on" : ""}
          aria-pressed={gridSnapEnabled}
          onClick={() => setGridSnapEnabled(!gridSnapEnabled)}
        >
          Grid {gridSnapEnabled ? "ON" : "OFF"}
        </button>

        <button
          type="button"
          className={showDimensions ? "toggle-on" : ""}
          aria-pressed={showDimensions}
          onClick={() => setShowDimensions(!showDimensions)}
          title="外周寸法線の表示切替"
        >
          寸法線
        </button>

        <button
          type="button"
          className={showUnderlay && isUpperFloor ? "toggle-on" : ""}
          aria-pressed={showUnderlay}
          disabled={!isUpperFloor}
          onClick={() => setShowUnderlay(!showUnderlay)}
          title="2F以上で下階の壁・水回り・階段を透かし表示"
        >
          下階透かし
        </button>

        <button
          type="button"
          className={showCirculation ? "toggle-on" : ""}
          aria-pressed={showCirculation}
          onClick={() => setShowCirculation(!showCirculation)}
          title="全館の静的動線グラフと到達不能室を表示"
        >
          動線表示
        </button>

        <button
          type="button"
          className={showFixtures ? "toggle-on" : ""}
          aria-pressed={showFixtures}
          onClick={() => setShowFixtures(!showFixtures)}
          title="主要住宅設備シンボルの表示切替"
        >
          設備表示
        </button>

        <button
          type="button"
          className={showFurnitureGuides ? "toggle-on" : ""}
          aria-pressed={showFurnitureGuides}
          onClick={() => setShowFurnitureGuides(!showFurnitureGuides)}
          title="家具スケール視覚ガイドの表示切替（スコア非連動）"
        >
          家具目安
        </button>

        <label htmlFor="area-unit-selector">単位:</label>
        <select
          id="area-unit-selector"
          aria-label="面積表示単位"
          value={areaUnit}
          onChange={(e) =>
            setAreaUnit(e.target.value as "tatami" | "m2" | "tsubo")
          }
        >
          <option value="tatami">畳</option>
          <option value="m2">m²</option>
          <option value="tsubo">坪</option>
        </select>
      </div>

      <div className="toolbar-group">
        {!bottomPanelOpen && (
          <button
            type="button"
            onClick={() => setBottomPanelOpen(true)}
            title="診断・トレースパネルを表示"
          >
            下部パネル
          </button>
        )}
        {!rightSidebarOpen && (
          <button
            type="button"
            onClick={() => setRightSidebarOpen(true)}
            title="AI・プロパティパネルを表示"
          >
            右パネル
          </button>
        )}
      </div>
    </header>
  );
}
