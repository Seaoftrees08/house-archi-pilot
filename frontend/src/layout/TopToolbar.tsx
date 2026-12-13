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
  const activeTool = useUiStore((s) => s.activeTool);
  const setActiveTool = useUiStore((s) => s.setActiveTool);

  const { properties, floorplan } = viewModel;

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
        <label htmlFor="floor-selector">階:</label>
        <select
          id="floor-selector"
          value={properties.active_floor_id ?? ""}
          onChange={(e) => {
            if (e.target.value) onSelectFloor(e.target.value);
          }}
        >
          {floorplan.floors.map((f) => (
            <option key={f.id} value={f.id}>
              {f.name} ({f.floor_index}F)
            </option>
          ))}
        </select>
        <button
          type="button"
          title="新しい階を追加"
          onClick={onAddFloor}
        >
          +階追加
        </button>

        <button
          type="button"
          className={gridSnapEnabled ? "toggle-on" : ""}
          aria-pressed={gridSnapEnabled}
          onClick={() => setGridSnapEnabled(!gridSnapEnabled)}
        >
          Grid {gridSnapEnabled ? "ON" : "OFF"}
        </button>
      </div>

      <div className="toolbar-group" role="group" aria-label="作図ツール">
        {(
          [
            ["select", "選択"],
            ["draw_room", "部屋"],
            ["draw_wall", "壁"],
            ["place_opening", "建具"],
            ["place_column", "柱"],
          ] as const
        ).map(([toolId, label]) => (
          <button
            key={toolId}
            type="button"
            className={activeTool === toolId ? "toggle-on" : ""}
            aria-pressed={activeTool === toolId}
            onClick={() => setActiveTool(toolId)}
          >
            {label}
          </button>
        ))}
      </div>
    </header>
  );
}
