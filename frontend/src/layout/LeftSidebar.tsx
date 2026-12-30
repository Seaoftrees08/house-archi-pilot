import type {
  CardinalSide,
  ColumnKind,
  OpeningKind,
  PatchBatch,
  RoomKind,
  SelectionTarget,
  StairCornerStyle,
  StairKind,
  StairTurnDirection,
  ViewModel,
  WallRole,
} from "../api/types";
import {
  buildRemoveFloorBatch,
  findFloorReferencedStairs,
} from "../canvas/patchBuilder";
import { DesignBriefPanel } from "../panels/DesignBriefPanel";
import { useUiStore } from "../store/uiStore";

interface LeftSidebarProps {
  viewModel: ViewModel;
  onSelectElement: (target: SelectionTarget) => void;
  onSelectFloor: (floorId: string) => void;
  onAddFloor: () => void;
  onApplyHumanPatch: (batch: PatchBatch) => void;
  onDispatchCommand?: (command: import("../api/types").UiCommand) => void;
}

const ROOM_PRESETS: { label: string; name: string; kind: RoomKind; is_void: boolean }[] = [
  { label: "部屋", name: "洋室", kind: "bedroom", is_void: false },
  { label: "LDK", name: "LDK", kind: "living", is_void: false },
  { label: "洋室", name: "洋室", kind: "bedroom", is_void: false },
  { label: "和室 (畳)", name: "和室", kind: "bedroom", is_void: false },
  { label: "玄関", name: "玄関", kind: "entrance", is_void: false },
  { label: "浴室", name: "浴室", kind: "bathroom", is_void: false },
  { label: "洗面", name: "洗面", kind: "washroom", is_void: false },
  { label: "トイレ", name: "トイレ", kind: "toilet", is_void: false },
  { label: "廊下", name: "廊下", kind: "hallway", is_void: false },
  { label: "収納", name: "収納", kind: "storage", is_void: false },
  { label: "吹抜", name: "吹抜", kind: "void", is_void: true },
];

const WALL_PRESETS: { label: string; role: WallRole; is_load_bearing: boolean; thickness: number }[] = [
  { label: "壁", role: "interior_partition", is_load_bearing: false, thickness: 120 },
  { label: "外壁", role: "exterior", is_load_bearing: false, thickness: 150 },
  { label: "耐力壁", role: "exterior", is_load_bearing: true, thickness: 150 },
];

const OPENING_PRESETS: { label: string; kind: OpeningKind }[] = [
  { label: "片開きドア", kind: "hinged_door" },
  { label: "両開きドア", kind: "double_door" },
  { label: "引き戸", kind: "sliding_door" },
  { label: "引違い窓", kind: "window" },
  { label: "FIX窓", kind: "fixed_window" },
];

const COLUMN_PRESETS: { label: string; kind: ColumnKind }[] = [
  { label: "管柱", kind: "post" },
  { label: "通し柱", kind: "through" },
];

const STAIR_PRESETS: { label: string; kind: StairKind; cornerStyle: StairCornerStyle }[] = [
  { label: "直階段", kind: "straight", cornerStyle: "flat_landing" },
  { label: "直階段（中踊り場）", kind: "straight", cornerStyle: "mid_landing" },
  { label: "L字・踊り場", kind: "l_shaped", cornerStyle: "flat_landing" },
  { label: "L字・2段回り", kind: "l_shaped", cornerStyle: "winder2_per90" },
  { label: "L字・3段回り", kind: "l_shaped", cornerStyle: "winder3_per90" },
  { label: "U字・1枚踊り場", kind: "u_shaped", cornerStyle: "flat_landing" },
  { label: "U字・2分割踊り場", kind: "u_shaped", cornerStyle: "split_landing2" },
  { label: "U字・4段回り", kind: "u_shaped", cornerStyle: "winder2_per90" },
  { label: "U字・6段回り", kind: "u_shaped", cornerStyle: "winder3_per90" },
];

export function LeftSidebar({
  viewModel,
  onSelectElement,
  onSelectFloor,
  onAddFloor,
  onApplyHumanPatch,
  onDispatchCommand,
}: LeftSidebarProps) {
  const leftSidebarTab = useUiStore((s) => s.leftSidebarTab);
  const setLeftSidebarTab = useUiStore((s) => s.setLeftSidebarTab);
  const setLeftSidebarOpen = useUiStore((s) => s.setLeftSidebarOpen);
  const activeTool = useUiStore((s) => s.activeTool);
  const setActiveTool = useUiStore((s) => s.setActiveTool);
  const roomPreset = useUiStore((s) => s.roomPreset);
  const setRoomPreset = useUiStore((s) => s.setRoomPreset);
  const includeWallsOnRoomDraw = useUiStore((s) => s.includeWallsOnRoomDraw);
  const setIncludeWallsOnRoomDraw = useUiStore((s) => s.setIncludeWallsOnRoomDraw);
  const wallPreset = useUiStore((s) => s.wallPreset);
  const setWallPreset = useUiStore((s) => s.setWallPreset);
  const openingPreset = useUiStore((s) => s.openingPreset);
  const setOpeningPreset = useUiStore((s) => s.setOpeningPreset);
  const columnPreset = useUiStore((s) => s.columnPreset);
  const setColumnPreset = useUiStore((s) => s.setColumnPreset);
  const stairPreset = useUiStore((s) => s.stairPreset);
  const setStairPreset = useUiStore((s) => s.setStairPreset);
  const setStatusMessage = useUiStore((s) => s.setStatusMessage);

  const { floorplan, properties } = viewModel;
  const activeFloor =
    floorplan.floors.find((f) => f.id === properties.active_floor_id) ??
    floorplan.floors[0];

  const handleRemoveFloor = (floorId: string, floorName: string) => {
    if (floorplan.floors.length <= 1) {
      setStatusMessage("最後の1階は削除できません");
      return;
    }
    const refs = findFloorReferencedStairs(floorId, floorplan.floors);
    if (refs.some((r) => r.isLocked)) {
      setStatusMessage("参照中の階段がロックされているため階を削除できません");
      return;
    }
    const confirmMsg =
      refs.length > 0
        ? `階「${floorName}」を削除しますか？参照している階段 ${refs.length} 件も連動削除されます。`
        : `階「${floorName}」を削除しますか？`;
    if (typeof window !== "undefined" && typeof window.confirm === "function") {
      if (!window.confirm(confirmMsg)) return;
    }
    try {
      const batch = buildRemoveFloorBatch(floorId, floorplan.floors);
      onApplyHumanPatch(batch);
    } catch (err) {
      setStatusMessage(String(err));
    }
  };

  return (
    <aside className="left-sidebar" aria-label="階層と作図パーツ">
      <div className="tab-header" role="tablist">
        <button
          type="button"
          role="tab"
          aria-selected={leftSidebarTab === "outline"}
          className={`tab-btn ${leftSidebarTab === "outline" ? "active" : ""}`}
          onClick={() => setLeftSidebarTab("outline")}
        >
          階層
        </button>
        <button
          type="button"
          role="tab"
          aria-selected={leftSidebarTab === "palette"}
          className={`tab-btn ${leftSidebarTab === "palette" ? "active" : ""}`}
          onClick={() => setLeftSidebarTab("palette")}
        >
          パーツ
        </button>
        <button
          type="button"
          role="tab"
          aria-selected={leftSidebarTab === "brief"}
          className={`tab-btn ${leftSidebarTab === "brief" ? "active" : ""}`}
          onClick={() => setLeftSidebarTab("brief")}
        >
          設計方針
        </button>
        <div className="tab-header-spacer" />
        <button
          type="button"
          className="pane-close-btn"
          title="左サイドバーを閉じる"
          aria-label="左サイドバーを閉じる"
          onClick={() => setLeftSidebarOpen(false)}
        >
          ×
        </button>
      </div>

      <div className="sidebar-body">
        {leftSidebarTab === "brief" ? (
          <DesignBriefPanel
            viewModel={viewModel}
            onApplyHumanPatch={onApplyHumanPatch}
            onDispatchCommand={onDispatchCommand}
          />
        ) : leftSidebarTab === "outline" ? (
          <div className="outline-tree">
            <div className="outline-header">
              <strong>{properties.project_name}</strong>
              <button type="button" onClick={onAddFloor}>
                +階追加
              </button>
            </div>

            <button
              type="button"
              className={`tree-item ${properties.selection.kind === "site" ? "selected" : ""}`}
              onClick={() => onSelectElement({ kind: "site" })}
            >
              <span>敷地 (Site)</span>
              {floorplan.site.is_locked && <span title="ロック中">🔒</span>}
            </button>

            <button
              type="button"
              className={`tree-item ${properties.selection.kind === "roof" ? "selected" : ""}`}
              onClick={() => onSelectElement({ kind: "roof" })}
            >
              <span>屋根 (Roof)</span>
              {floorplan.roof.is_locked && <span title="ロック中">🔒</span>}
            </button>

            <div className="tree-section-title">階一覧</div>
            {floorplan.floors.map((f) => {
              const isActive = f.id === activeFloor?.id;
              return (
                <div key={f.id} className="tree-floor-group">
                  <div className="tree-floor-row">
                    <button
                      type="button"
                      className={`tree-item ${isActive ? "active-floor" : ""} ${
                        properties.selection.kind === "floor" &&
                        properties.selection.id === f.id
                          ? "selected"
                          : ""
                      }`}
                      onClick={() => {
                        onSelectFloor(f.id);
                        onSelectElement({ kind: "floor", id: f.id });
                      }}
                    >
                      <span>
                        {f.name} ({f.floor_index}F)
                      </span>
                      {f.is_locked && <span title="ロック中">🔒</span>}
                    </button>
                    <button
                      type="button"
                      className="tree-delete-btn"
                      title={`${f.name}を削除`}
                      disabled={f.is_locked || floorplan.floors.length <= 1}
                      onClick={() => handleRemoveFloor(f.id, f.name)}
                    >
                      削除
                    </button>
                  </div>

                  {isActive && (
                    <div className="tree-children">
                      {f.rooms.map((r) => (
                        <button
                          key={r.id}
                          type="button"
                          className={`tree-item child ${
                            properties.selection.kind === "room" &&
                            properties.selection.id === r.id
                              ? "selected"
                              : ""
                          }`}
                          onClick={() =>
                            onSelectElement({ kind: "room", id: r.id })
                          }
                        >
                          <span>部屋: {r.name}</span>
                          {r.is_locked && <span>🔒</span>}
                        </button>
                      ))}
                      {f.walls.map((w, idx) => (
                        <button
                          key={w.id}
                          type="button"
                          className={`tree-item child ${
                            properties.selection.kind === "wall" &&
                            properties.selection.id === w.id
                              ? "selected"
                              : ""
                          }`}
                          onClick={() =>
                            onSelectElement({ kind: "wall", id: w.id })
                          }
                        >
                          <span>
                            壁 #{idx + 1} ({w.role === "exterior" ? "外" : "内"})
                          </span>
                          {w.is_locked && <span>🔒</span>}
                        </button>
                      ))}
                      {f.columns.map((c, idx) => (
                        <button
                          key={c.id}
                          type="button"
                          className={`tree-item child ${
                            properties.selection.kind === "column" &&
                            properties.selection.id === c.id
                              ? "selected"
                              : ""
                          }`}
                          onClick={() =>
                            onSelectElement({ kind: "column", id: c.id })
                          }
                        >
                          <span>
                            柱 #{idx + 1} ({c.kind === "through" ? "通し" : "管"})
                          </span>
                          {c.is_locked && <span>🔒</span>}
                        </button>
                      ))}
                      {f.openings.map((o, idx) => (
                        <button
                          key={o.id}
                          type="button"
                          className={`tree-item child ${
                            properties.selection.kind === "opening" &&
                            properties.selection.id === o.id
                              ? "selected"
                              : ""
                          }`}
                          onClick={() =>
                            onSelectElement({ kind: "opening", id: o.id })
                          }
                        >
                          <span>建具 #{idx + 1} ({o.kind})</span>
                          {o.is_locked && <span>🔒</span>}
                        </button>
                      ))}
                      {f.stairs.map((s, idx) => (
                        <button
                          key={s.id}
                          type="button"
                          className={`tree-item child ${
                            properties.selection.kind === "stair" &&
                            properties.selection.id === s.id
                              ? "selected"
                              : ""
                          }`}
                          onClick={() =>
                            onSelectElement({ kind: "stair", id: s.id })
                          }
                        >
                          <span>階段 #{idx + 1} ({s.kind})</span>
                          {s.is_locked && <span>🔒</span>}
                        </button>
                      ))}
                      {(f.incoming_stairs ?? []).map((inc) => (
                        <button
                          key={`inc-${inc.id}`}
                          type="button"
                          className={`tree-item child ${
                            properties.selection.kind === "stair" &&
                            properties.selection.id === inc.id
                              ? "selected"
                              : ""
                          }`}
                          onClick={() =>
                            onSelectElement({ kind: "stair", id: inc.id })
                          }
                        >
                          <span>下階階段 ({inc.from_floor_name}→)</span>
                          {inc.is_locked && <span>🔒</span>}
                        </button>
                      ))}
                      {(f.fixtures ?? []).map((fx) => (
                        <button
                          key={fx.id}
                          type="button"
                          className={`tree-item child ${
                            properties.selection.kind === "fixture" &&
                            properties.selection.id === fx.id
                              ? "selected"
                              : ""
                          }`}
                          onClick={() =>
                            onSelectElement({ kind: "fixture", id: fx.id })
                          }
                        >
                          <span>
                            {fx.name}
                            {fx.is_auto_placed ? " (自動)" : ""}
                          </span>
                          {fx.is_locked && <span>🔒</span>}
                        </button>
                      ))}
                    </div>
                  )}
                </div>
              );
            })}
          </div>
        ) : (
          <div className="parts-palette">
            <div className="palette-section">
              <div className="palette-title">基本ツール</div>
              <button
                type="button"
                className={`palette-btn ${activeTool === "select" ? "active" : ""}`}
                onClick={() => setActiveTool("select")}
              >
                選択
              </button>
            </div>

            <div className="palette-section">
              <div className="palette-title">部屋プリセット</div>
              <div className="palette-grid">
                {ROOM_PRESETS.map((p) => {
                  const selected =
                    activeTool === "draw_room" &&
                    roomPreset.name === p.name &&
                    roomPreset.kind === p.kind;
                  return (
                    <button
                      key={p.label}
                      type="button"
                      className={`palette-btn ${selected ? "active" : ""}`}
                      onClick={() => {
                        setRoomPreset({
                          name: p.name,
                          kind: p.kind,
                          is_void: p.is_void,
                        });
                        setActiveTool("draw_room");
                      }}
                    >
                      {p.label}
                    </button>
                  );
                })}
              </div>
              <label className="palette-checkbox">
                <input
                  type="checkbox"
                  checked={includeWallsOnRoomDraw}
                  onChange={(e) => setIncludeWallsOnRoomDraw(e.target.checked)}
                />
                外周壁を同時作成
              </label>
            </div>

            <div className="palette-section">
              <div className="palette-title">壁</div>
              <div className="palette-grid">
                {WALL_PRESETS.map((p) => {
                  const selected =
                    activeTool === "draw_wall" &&
                    wallPreset.role === p.role &&
                    wallPreset.is_load_bearing === p.is_load_bearing;
                  return (
                    <button
                      key={p.label}
                      type="button"
                      className={`palette-btn ${selected ? "active" : ""}`}
                      onClick={() => {
                        setWallPreset({
                          role: p.role,
                          is_load_bearing: p.is_load_bearing,
                          thickness: p.thickness,
                        });
                        setActiveTool("draw_wall");
                      }}
                    >
                      {p.label}
                    </button>
                  );
                })}
              </div>
            </div>

            <div className="palette-section">
              <div className="palette-title">建具（壁上クリック）</div>
              <div className="palette-grid">
                {OPENING_PRESETS.map((p) => {
                  const selected =
                    activeTool === "place_opening" && openingPreset === p.kind;
                  return (
                    <button
                      key={p.label}
                      type="button"
                      className={`palette-btn ${selected ? "active" : ""}`}
                      onClick={() => {
                        setOpeningPreset(p.kind);
                        setActiveTool("place_opening");
                      }}
                    >
                      {p.label}
                    </button>
                  );
                })}
              </div>
            </div>

            <div className="palette-section">
              <div className="palette-title">柱</div>
              <div className="palette-grid">
                {COLUMN_PRESETS.map((p) => {
                  const selected =
                    activeTool === "place_column" && columnPreset === p.kind;
                  return (
                    <button
                      key={p.label}
                      type="button"
                      className={`palette-btn ${selected ? "active" : ""}`}
                      onClick={() => {
                        setColumnPreset(p.kind);
                        setActiveTool("place_column");
                      }}
                    >
                      {p.label}
                    </button>
                  );
                })}
              </div>
            </div>

            <div className="palette-section">
              <div className="palette-title">階段（9プリセット）</div>
              <div className="palette-grid">
                {STAIR_PRESETS.map((p) => {
                  const selected =
                    activeTool === "place_stair" &&
                    stairPreset.kind === p.kind &&
                    stairPreset.cornerStyle === p.cornerStyle;
                  return (
                    <button
                      key={p.label}
                      type="button"
                      className={`palette-btn ${selected ? "active" : ""}`}
                      onClick={() => {
                        setStairPreset({
                          ...stairPreset,
                          kind: p.kind,
                          cornerStyle: p.cornerStyle,
                        });
                        setActiveTool("place_stair");
                      }}
                    >
                      {p.label}
                    </button>
                  );
                })}
              </div>
              <div className="palette-stair-opts">
                <label>
                  上がり口
                  <select
                    aria-label="階段上がり口方位"
                    value={stairPreset.entrySide ?? ""}
                    onChange={(e) =>
                      setStairPreset({
                        ...stairPreset,
                        entrySide: (e.target.value || null) as CardinalSide | null,
                      })
                    }
                  >
                    <option value="">自動</option>
                    <option value="south">南</option>
                    <option value="north">北</option>
                    <option value="east">東</option>
                    <option value="west">西</option>
                  </select>
                </label>
                <label>
                  回り方向
                  <select
                    aria-label="階段回り方向"
                    value={stairPreset.turnDirection}
                    onChange={(e) =>
                      setStairPreset({
                        ...stairPreset,
                        turnDirection: e.target.value as StairTurnDirection,
                      })
                    }
                  >
                    <option value="clockwise">右回り (CW)</option>
                    <option value="counter_clockwise">左回り (CCW)</option>
                  </select>
                </label>
              </div>
              <label className="palette-checkbox">
                <input
                  type="checkbox"
                  checked={stairPreset.createVoidOnToFloor}
                  onChange={(e) =>
                    setStairPreset({
                      ...stairPreset,
                      createVoidOnToFloor: e.target.checked,
                    })
                  }
                />
                到達階に吹抜（is_void）を同時作成
              </label>
            </div>
          </div>
        )}
      </div>
    </aside>
  );
}
