import { useEffect, useRef, useState } from "react";
import type {
  CardinalSide,
  ColumnKind,
  ConstructionMethod,
  Fixture,
  FixtureSpec,
  LockTarget,
  ModuleGrid,
  OpeningKind,
  PatchBatch,
  RoofKind,
  RoomKind,
  SelectedElementProperties,
  StairCornerStyle,
  StairKind,
  StairTurnDirection,
  SwingDirection,
  SwingSide,
  ToiletStyle,
  ViewModel,
  WallRole,
} from "../api/types";

interface FixturePresetOption {
  id: string;
  label: string;
  name: string;
  spec: FixtureSpec;
  width: number;
  depth: number;
  height: number;
}

const STANDARD_FIXTURE_PRESETS: FixturePresetOption[] = [
  { id: "kitchen_i_2100", label: "I型キッチン 2100×650", name: "システムキッチン", spec: { kind: "kitchen", layout: "i_style", aisle_width_mm: 950, has_cupboard: false }, width: 2100, depth: 650, height: 850 },
  { id: "kitchen_i_2550", label: "I型キッチン 2550×650 (標準)", name: "システムキッチン", spec: { kind: "kitchen", layout: "i_style", aisle_width_mm: 950, has_cupboard: false }, width: 2550, depth: 650, height: 850 },
  { id: "kitchen_i_2700", label: "I型キッチン 2700×650", name: "システムキッチン", spec: { kind: "kitchen", layout: "i_style", aisle_width_mm: 950, has_cupboard: false }, width: 2700, depth: 650, height: 850 },
  { id: "kitchen_peninsula_2550", label: "ペニンシュラ 2550×970", name: "システムキッチン", spec: { kind: "kitchen", layout: "peninsula", aisle_width_mm: 950, has_cupboard: true }, width: 2550, depth: 970, height: 850 },
  { id: "kitchen_island_2550", label: "アイランド 2550×970", name: "システムキッチン", spec: { kind: "kitchen", layout: "island", aisle_width_mm: 950, has_cupboard: true }, width: 2550, depth: 970, height: 850 },
  { id: "kitchen_l_2550", label: "L型キッチン 2550×1800", name: "システムキッチン", spec: { kind: "kitchen", layout: "l_style", secondary_length_mm: 1800, l_turn_side: "right", aisle_width_mm: 950, has_cupboard: false }, width: 2550, depth: 650, height: 850 },
  { id: "kitchen_parallel_1800", label: "II型キッチン 1800×650×2列", name: "システムキッチン", spec: { kind: "kitchen", layout: "parallel_two_row", aisle_width_mm: 950, has_cupboard: false }, width: 1800, depth: 650, height: 850 },
  { id: "vanity_600", label: "洗面化粧台 600×500", name: "洗面化粧台", spec: { kind: "vanity", style: "single_bowl" }, width: 600, depth: 500, height: 800 },
  { id: "vanity_750", label: "洗面化粧台 750×500 (標準)", name: "洗面化粧台", spec: { kind: "vanity", style: "single_bowl" }, width: 750, depth: 500, height: 800 },
  { id: "vanity_900", label: "洗面化粧台 900×550", name: "洗面化粧台", spec: { kind: "vanity", style: "wide_counter" }, width: 900, depth: 550, height: 800 },
  { id: "vanity_1200", label: "洗面化粧台 1200×550 (ワイド)", name: "洗面化粧台", spec: { kind: "vanity", style: "double_bowl" }, width: 1200, depth: 550, height: 800 },
  { id: "washer_640", label: "洗濯機パン 640×640 (標準)", name: "洗濯機パン", spec: { kind: "washing_machine", is_drum_type: false }, width: 640, depth: 640, height: 900 },
  { id: "washer_drum_740", label: "洗濯機パン 740×640 (ドラム式)", name: "洗濯機パン", spec: { kind: "washing_machine", is_drum_type: true }, width: 740, depth: 640, height: 1050 },
  { id: "toilet_tanked", label: "トイレ タンクあり 400×760", name: "トイレ", spec: { kind: "toilet", style: "tanked", has_handwash_counter: false }, width: 400, depth: 760, height: 900 },
  { id: "toilet_tankless", label: "トイレ タンクレス 380×670", name: "トイレ", spec: { kind: "toilet", style: "tankless", has_handwash_counter: false }, width: 380, depth: 670, height: 550 },
  { id: "bath_1616", label: "ユニットバス浴槽 1616 (1600×800)", name: "浴槽", spec: { kind: "bathtub", unit_size_code: "1616" }, width: 1600, depth: 800, height: 550 },
  { id: "bath_1620", label: "ユニットバス浴槽 1620 (1600×850)", name: "浴槽", spec: { kind: "bathtub", unit_size_code: "1620" }, width: 1600, depth: 850, height: 550 },
];

const ROTATE_CW_SIDE: Record<CardinalSide, CardinalSide> = {
  north: "east",
  east: "south",
  south: "west",
  west: "north",
};
import {
  buildRemoveFloorBatch,
  buildRemoveSelectionBatch,
  findFloorReferencedStairs,
} from "../canvas/patchBuilder";
import { formatArea, polygonAreaM2 } from "../canvas/coords";
import { type AreaUnit, useUiStore } from "../store/uiStore";

interface PropertiesPanelProps {
  viewModel: ViewModel;
  onApplyHumanPatch: (batch: PatchBatch) => void;
  onSetLock: (target: LockTarget, locked: boolean) => void;
}

function lockTargetForSelection(sel: SelectedElementProperties): LockTarget {
  switch (sel.kind) {
    case "site":
      return { kind: "site" };
    case "roof":
      return { kind: "roof" };
    case "floor":
      return { kind: "floor", id: sel.floor_id };
    case "room":
      return { kind: "room", id: sel.room.id };
    case "wall":
      return { kind: "wall", id: sel.wall.id };
    case "column":
      return { kind: "column", id: sel.column.id };
    case "opening":
      return { kind: "opening", id: sel.opening.id };
    case "stair":
      return { kind: "stair", id: sel.stair.id };
    case "fixture":
      return { kind: "fixture", id: sel.fixture.id };
  }
}

export function PropertiesPanel({
  viewModel,
  onApplyHumanPatch,
  onSetLock,
}: PropertiesPanelProps) {
  const setStatusMessage = useUiStore((s) => s.setStatusMessage);
  const areaUnit = useUiStore((s) => s.areaUnit);
  const setAreaUnit = useUiStore((s) => s.setAreaUnit);
  const sel = viewModel.properties.selected_properties;
  const revision = viewModel.properties.revision;
  const selectionKey = JSON.stringify(viewModel.properties.selection);
  const lastSyncTokenRef = useRef<string>("");

  // 建物全体（未選択時）
  const [constructionMethod, setConstructionMethod] =
    useState<ConstructionMethod>(viewModel.properties.construction_method);
  const [gridKind, setGridKind] = useState<ModuleGrid["kind"]>(
    viewModel.properties.module_grid.kind,
  );
  const [customPitch, setCustomPitch] = useState<number>(
    viewModel.properties.module_grid.kind === "custom"
      ? viewModel.properties.module_grid.pitch
      : 910,
  );
  const [offsetX, setOffsetX] = useState<number>(
    viewModel.floorplan.building_footprint_offset.x,
  );
  const [offsetY, setOffsetY] = useState<number>(
    viewModel.floorplan.building_footprint_offset.y,
  );

  // 敷地
  const [siteAzimuth, setSiteAzimuth] = useState(
    viewModel.floorplan.site.north_azimuth_deg,
  );
  const [siteCoverage, setSiteCoverage] = useState(
    viewModel.floorplan.site.regulations.building_coverage_limit_percent,
  );
  const [siteFar, setSiteFar] = useState(
    viewModel.floorplan.site.regulations.floor_area_ratio_limit_percent,
  );
  const [siteMaxHeight, setSiteMaxHeight] = useState<string>(
    viewModel.floorplan.site.regulations.max_height !== null
      ? String(viewModel.floorplan.site.regulations.max_height)
      : "",
  );

  // 屋根
  const [roofKind, setRoofKind] = useState<RoofKind>(
    viewModel.floorplan.roof.kind,
  );
  const [roofPitch, setRoofPitch] = useState<number>(
    viewModel.floorplan.roof.pitch_ratio_tenths,
  );
  const [roofEaves, setRoofEaves] = useState<number>(
    viewModel.floorplan.roof.eaves_overhang_mm,
  );
  const [roofRidge, setRoofRidge] = useState<number>(
    viewModel.floorplan.roof.ridge_elevation_mm,
  );

  // 階
  const [floorName, setFloorName] = useState("");
  const [floorFl, setFloorFl] = useState(450);
  const [floorHeight, setFloorHeight] = useState(2900);
  const [floorCeilingHeight, setFloorCeilingHeight] = useState(2400);

  // 部屋
  const [roomName, setRoomName] = useState("");
  const [roomKind, setRoomKind] = useState<RoomKind>("living");
  const [roomIsVoid, setRoomIsVoid] = useState(false);
  const [roomCeilingOverride, setRoomCeilingOverride] = useState("");
  const [roomNotes, setRoomNotes] = useState("");

  // 壁
  const [wallRole, setWallRole] = useState<WallRole>("interior_partition");
  const [wallThickness, setWallThickness] = useState(120);
  const [wallHeight, setWallHeight] = useState(2900);
  const [wallLoadBearing, setWallLoadBearing] = useState(false);

  // 建具
  const [openingKind, setOpeningKind] = useState<OpeningKind>("hinged_door");
  const [openingWidth, setOpeningWidth] = useState(800);
  const [openingHeight, setOpeningHeight] = useState(2000);
  const [openingSillHeight, setOpeningSillHeight] = useState(0);
  const [openingSwingSide, setOpeningSwingSide] = useState<SwingSide>("left");
  const [openingSwingDir, setOpeningSwingDir] =
    useState<SwingDirection>("pull");

  // 柱
  const [columnKind, setColumnKind] = useState<ColumnKind>("post");
  const [columnWidth, setColumnWidth] = useState(120);
  const [columnDepth, setColumnDepth] = useState(120);
  const [columnX, setColumnX] = useState(0);
  const [columnY, setColumnY] = useState(0);

  // 階段
  const [stairKind, setStairKind] = useState<StairKind>("straight");
  const [stairWidth, setStairWidth] = useState(910);
  const [stairStepCount, setStairStepCount] = useState(14);
  const [stairRiserHeight, setStairRiserHeight] = useState(207);
  const [stairTreadDepth, setStairTreadDepth] = useState(220);
  const [stairFromFloor, setStairFromFloor] = useState("");
  const [stairToFloor, setStairToFloor] = useState("");
  const [stairEntrySide, setStairEntrySide] = useState<CardinalSide | "">("");
  const [stairExitSide, setStairExitSide] = useState<CardinalSide | "">("");
  const [stairTurnDirection, setStairTurnDirection] =
    useState<StairTurnDirection>("clockwise");
  const [stairCornerStyle, setStairCornerStyle] =
    useState<StairCornerStyle>("flat_landing");

  useEffect(() => {
    const token = `${selectionKey}:${revision}`;
    if (lastSyncTokenRef.current === token) return;
    lastSyncTokenRef.current = token;

    setConstructionMethod(viewModel.properties.construction_method);
    setGridKind(viewModel.properties.module_grid.kind);
    if (viewModel.properties.module_grid.kind === "custom") {
      setCustomPitch(viewModel.properties.module_grid.pitch);
    }
    setOffsetX(viewModel.floorplan.building_footprint_offset.x);
    setOffsetY(viewModel.floorplan.building_footprint_offset.y);

    setRoofKind(viewModel.floorplan.roof.kind);
    setRoofPitch(viewModel.floorplan.roof.pitch_ratio_tenths);
    setRoofEaves(viewModel.floorplan.roof.eaves_overhang_mm);
    setRoofRidge(viewModel.floorplan.roof.ridge_elevation_mm);

    if (!sel) return;

    if (sel.kind === "site") {
      setSiteAzimuth(sel.site.north_azimuth_deg);
      setSiteCoverage(sel.site.regulations.building_coverage_limit_percent);
      setSiteFar(sel.site.regulations.floor_area_ratio_limit_percent);
      setSiteMaxHeight(
        sel.site.regulations.max_height !== null
          ? String(sel.site.regulations.max_height)
          : "",
      );
    } else if (sel.kind === "roof") {
      setRoofKind(sel.roof.kind);
      setRoofPitch(sel.roof.pitch_ratio_tenths);
      setRoofEaves(sel.roof.eaves_overhang);
      setRoofRidge(sel.roof.ridge_elevation);
    } else if (sel.kind === "floor") {
      setFloorName(sel.name);
      setFloorFl(sel.fl_elevation_mm);
      setFloorHeight(sel.floor_height_mm);
      setFloorCeilingHeight(sel.default_ceiling_height_mm);
    } else if (sel.kind === "room") {
      setRoomName(sel.room.name);
      setRoomKind(sel.room.kind);
      setRoomIsVoid(sel.room.is_void);
      setRoomCeilingOverride(
        sel.room.ceiling_height_override !== null
          ? String(sel.room.ceiling_height_override)
          : "",
      );
      setRoomNotes(sel.room.notes);
    } else if (sel.kind === "wall") {
      setWallRole(sel.wall.role);
      setWallThickness(sel.wall.thickness);
      setWallHeight(sel.wall.height);
      setWallLoadBearing(sel.wall.is_load_bearing);
    } else if (sel.kind === "opening") {
      setOpeningKind(sel.opening.kind);
      setOpeningWidth(sel.opening.width);
      setOpeningHeight(sel.opening.height);
      setOpeningSillHeight(sel.opening.sill_height);
      setOpeningSwingSide(sel.opening.swing_side);
      setOpeningSwingDir(sel.opening.swing_direction);
    } else if (sel.kind === "column") {
      setColumnKind(sel.column.kind);
      setColumnWidth(sel.column.width);
      setColumnDepth(sel.column.depth);
      setColumnX(sel.column.position.x);
      setColumnY(sel.column.position.y);
    } else if (sel.kind === "stair") {
      setStairKind(sel.stair.kind);
      setStairWidth(sel.stair.width);
      setStairStepCount(sel.stair.step_count);
      setStairRiserHeight(sel.stair.riser_height);
      setStairTreadDepth(sel.stair.tread_depth);
      setStairFromFloor(sel.stair.from_floor);
      setStairToFloor(sel.stair.to_floor);
      setStairEntrySide(sel.stair.entry_side ?? "");
      setStairExitSide(sel.stair.exit_side ?? "");
      setStairTurnDirection(sel.stair.turn_direction ?? "clockwise");
      setStairCornerStyle(sel.stair.corner_style ?? "flat_landing");
    }
  }, [sel, selectionKey, revision, viewModel]);

  if (!sel) {
    const builtGrid: ModuleGrid =
      gridKind === "custom"
        ? { kind: "custom", pitch: Math.max(100, Math.round(customPitch)) }
        : { kind: gridKind };

    return (
      <div className="panel-section">
        <h3>Properties（建物全体）</h3>

        <details open className="prop-details">
          <summary>プロジェクト情報</summary>
          <div className="prop-row">
            <span>プロジェクト:</span>
            <strong>{viewModel.properties.project_name}</strong>
          </div>
          <div className="prop-row">
            <span>リビジョン:</span>
            <strong>rev.{viewModel.properties.revision}</strong>
          </div>
        </details>

        <details open className="prop-details">
          <summary>工法・モジュール・配置オフセット</summary>
          <form
            className="prop-form"
            onSubmit={(e) => {
              e.preventDefault();
              onApplyHumanPatch({
                idempotency_key: crypto.randomUUID(),
                source: "human",
                description: "建物基本設定を更新",
                operations: [
                  {
                    op: "update_building_meta",
                    building_footprint_offset: {
                      x: Math.round(offsetX),
                      y: Math.round(offsetY),
                    },
                    construction_method: constructionMethod,
                    module_grid: builtGrid,
                  },
                ],
              });
            }}
          >
            <label>
              工法
              <select
                value={constructionMethod}
                onChange={(e) =>
                  setConstructionMethod(e.target.value as ConstructionMethod)
                }
              >
                <option value="wood_post_and_beam">木造軸組</option>
                <option value="wood_two_by_four">2×4 (枠組壁)</option>
                <option value="light_steel">軽量鉄骨</option>
                <option value="rc">RC造</option>
              </select>
            </label>
            <label>
              面積表示単位
              <select
                value={areaUnit}
                onChange={(e) => setAreaUnit(e.target.value as AreaUnit)}
              >
                <option value="tatami">畳（初期設定）</option>
                <option value="m2">平米 (m²)</option>
                <option value="tsubo">坪</option>
              </select>
            </label>
            <label>
              モジュールグリッド
              <select
                value={gridKind}
                onChange={(e) =>
                  setGridKind(e.target.value as ModuleGrid["kind"])
                }
              >
                <option value="shaku910">尺モジュール (910mm)</option>
                <option value="meter1000">メーターモジュール (1000mm)</option>
                <option value="custom">カスタム</option>
              </select>
            </label>
            {gridKind === "custom" && (
              <label>
                カスタムピッチ (mm)
                <input
                  type="number"
                  min={100}
                  value={customPitch}
                  onChange={(e) => setCustomPitch(Number(e.target.value))}
                />
              </label>
            )}
            <label>
              建物オフセット X (mm)
              <input
                type="number"
                value={offsetX}
                onChange={(e) => setOffsetX(Number(e.target.value))}
              />
            </label>
            <label>
              建物オフセット Y (mm)
              <input
                type="number"
                value={offsetY}
                onChange={(e) => setOffsetY(Number(e.target.value))}
              />
            </label>
            <button type="submit">建物設定を適用</button>
          </form>
        </details>

        <details open className="prop-details">
          <summary>屋根設定</summary>
          <form
            className="prop-form"
            onSubmit={(e) => {
              e.preventDefault();
              onApplyHumanPatch({
                idempotency_key: crypto.randomUUID(),
                source: "human",
                description: "屋根設定を更新",
                operations: [
                  {
                    op: "update_roof",
                    roof: {
                      kind: roofKind,
                      pitch_ratio_tenths: Math.max(0, Math.round(roofPitch)),
                      eaves_overhang: Math.max(0, Math.round(roofEaves)),
                      ridge_elevation: Math.max(1000, Math.round(roofRidge)),
                      material_ref_id: viewModel.floorplan.roof.material_ref_id,
                    },
                  },
                ],
              });
            }}
          >
            <label>
              屋根形状
              <select
                value={roofKind}
                disabled={viewModel.floorplan.roof.is_locked}
                onChange={(e) => setRoofKind(e.target.value as RoofKind)}
              >
                <option value="gable">切妻 (Gable)</option>
                <option value="hip">寄棟 (Hip)</option>
                <option value="shed">片流れ (Shed)</option>
                <option value="flat">陸屋根 (Flat)</option>
              </select>
            </label>
            <label>
              勾配 (1/10寸)
              <input
                type="number"
                min={0}
                max={120}
                disabled={viewModel.floorplan.roof.is_locked}
                value={roofPitch}
                onChange={(e) => setRoofPitch(Number(e.target.value))}
              />
            </label>
            <label>
              軒の出 (mm)
              <input
                type="number"
                min={0}
                disabled={viewModel.floorplan.roof.is_locked}
                value={roofEaves}
                onChange={(e) => setRoofEaves(Number(e.target.value))}
              />
            </label>
            <label>
              棟高さ (mm)
              <input
                type="number"
                min={1000}
                disabled={viewModel.floorplan.roof.is_locked}
                value={roofRidge}
                onChange={(e) => setRoofRidge(Number(e.target.value))}
              />
            </label>
            <button type="submit" disabled={viewModel.floorplan.roof.is_locked}>
              屋根設定を適用
            </button>
          </form>
        </details>
      </div>
    );
  }

  const locked = sel.is_effectively_locked;
  const lockTarget = lockTargetForSelection(sel);
  const activeFloor =
    viewModel.floorplan.floors.find(
      (f) => f.id === viewModel.properties.active_floor_id,
    ) ?? viewModel.floorplan.floors[0];

  const handleDeleteElement = () => {
    if (!activeFloor) return;
    const batch = buildRemoveSelectionBatch(sel, activeFloor);
    if (!batch) {
      setStatusMessage("ロック中の要素または建具が含まれるため削除できません");
      return;
    }
    onApplyHumanPatch(batch);
  };

  return (
    <div className="panel-section">
      <div className="panel-title-row">
        <h3>Properties ({sel.kind})</h3>
        <button
          type="button"
          className={`lock-btn ${locked ? "locked" : ""}`}
          onClick={() => onSetLock(lockTarget, !locked)}
        >
          {locked ? "🔒 ロック解除" : "🔓 ロックする"}
        </button>
      </div>

      {locked && (
        <div className="lock-banner" role="status">
          この要素はロック中（AI変更禁止）です。編集するにはロックを解除してください（階や部屋のロックが継承されている場合は親要素側のロック解除も必要です）。
        </div>
      )}

      {sel.kind === "site" && (
        <details open className="prop-details">
          <summary>敷地・法規制</summary>
          <form
            className="prop-form"
            onSubmit={(e) => {
              e.preventDefault();
              const trimmedMax = siteMaxHeight.trim();
              const parsedMax =
                trimmedMax === ""
                  ? null
                  : Math.max(1, Math.round(Number(trimmedMax)));
              onApplyHumanPatch({
                idempotency_key: crypto.randomUUID(),
                source: "human",
                description: "敷地条件を更新",
                operations: [
                  {
                    op: "update_site",
                    site: {
                      ...sel.site,
                      north_azimuth_deg: siteAzimuth,
                      regulations: {
                        ...sel.site.regulations,
                        building_coverage_limit_percent: siteCoverage,
                        floor_area_ratio_limit_percent: siteFar,
                        max_height: Number.isFinite(parsedMax)
                          ? parsedMax
                          : null,
                      },
                    },
                  },
                ],
              });
            }}
          >
            <label>
              真北方位角 (deg)
              <input
                type="number"
                step="0.5"
                min={0}
                max={359.9}
                disabled={locked}
                value={siteAzimuth}
                onChange={(e) => setSiteAzimuth(Number(e.target.value))}
              />
            </label>
            <label>
              建ぺい率上限 (%)
              <input
                type="number"
                min={1}
                max={100}
                disabled={locked}
                value={siteCoverage}
                onChange={(e) => setSiteCoverage(Number(e.target.value))}
              />
            </label>
            <label>
              容積率上限 (%)
              <input
                type="number"
                min={10}
                max={1000}
                disabled={locked}
                value={siteFar}
                onChange={(e) => setSiteFar(Number(e.target.value))}
              />
            </label>
            <label>
              絶対高さ制限 (mm)
              <input
                type="number"
                min={1}
                disabled={locked}
                value={siteMaxHeight}
                onChange={(e) => setSiteMaxHeight(e.target.value)}
                placeholder="制限なし"
              />
            </label>
            <button type="submit" disabled={locked}>
              敷地プロパティを適用
            </button>
          </form>
        </details>
      )}

      {sel.kind === "roof" && (
        <details open className="prop-details">
          <summary>屋根パラメータ</summary>
          <form
            className="prop-form"
            onSubmit={(e) => {
              e.preventDefault();
              onApplyHumanPatch({
                idempotency_key: crypto.randomUUID(),
                source: "human",
                description: "屋根プロパティを更新",
                operations: [
                  {
                    op: "update_roof",
                    roof: {
                      ...sel.roof,
                      kind: roofKind,
                      pitch_ratio_tenths: Math.max(0, Math.round(roofPitch)),
                      eaves_overhang: Math.max(0, Math.round(roofEaves)),
                      ridge_elevation: Math.max(1000, Math.round(roofRidge)),
                    },
                  },
                ],
              });
            }}
          >
            <label>
              屋根形状
              <select
                value={roofKind}
                disabled={locked}
                onChange={(e) => setRoofKind(e.target.value as RoofKind)}
              >
                <option value="gable">切妻 (Gable)</option>
                <option value="hip">寄棟 (Hip)</option>
                <option value="shed">片流れ (Shed)</option>
                <option value="flat">陸屋根 (Flat)</option>
              </select>
            </label>
            <label>
              勾配 (1/10寸)
              <input
                type="number"
                min={0}
                max={120}
                disabled={locked}
                value={roofPitch}
                onChange={(e) => setRoofPitch(Number(e.target.value))}
              />
            </label>
            <label>
              軒の出 (mm)
              <input
                type="number"
                min={0}
                disabled={locked}
                value={roofEaves}
                onChange={(e) => setRoofEaves(Number(e.target.value))}
              />
            </label>
            <label>
              棟高さ (mm)
              <input
                type="number"
                min={1000}
                disabled={locked}
                value={roofRidge}
                onChange={(e) => setRoofRidge(Number(e.target.value))}
              />
            </label>
            <button type="submit" disabled={locked}>
              屋根プロパティを適用
            </button>
          </form>
        </details>
      )}

      {sel.kind === "floor" && (
        <details open className="prop-details">
          <summary>階パラメータ</summary>
          <form
            className="prop-form"
            onSubmit={(e) => {
              e.preventDefault();
              onApplyHumanPatch({
                idempotency_key: crypto.randomUUID(),
                source: "human",
                description: `階「${floorName}」を更新`,
                operations: [
                  {
                    op: "update_floor",
                    floor_id: sel.floor_id,
                    name: floorName.trim() || sel.name,
                    fl_elevation: Math.round(floorFl),
                    floor_height: Math.max(2000, Math.round(floorHeight)),
                    default_ceiling_height: Math.max(
                      1800,
                      Math.round(floorCeilingHeight),
                    ),
                  },
                ],
              });
            }}
          >
            <label>
              階名
              <input
                type="text"
                value={floorName}
                disabled={locked}
                onChange={(e) => setFloorName(e.target.value)}
              />
            </label>
            <label>
              FL 高さ (mm)
              <input
                type="number"
                value={floorFl}
                disabled={locked}
                onChange={(e) => setFloorFl(Number(e.target.value))}
              />
            </label>
            <label>
              階高 (mm)
              <input
                type="number"
                min={2000}
                value={floorHeight}
                disabled={locked}
                onChange={(e) => setFloorHeight(Number(e.target.value))}
              />
            </label>
            <label>
              基準天井高 (mm)
              <input
                type="number"
                min={1800}
                value={floorCeilingHeight}
                disabled={locked}
                onChange={(e) => setFloorCeilingHeight(Number(e.target.value))}
              />
            </label>
            <button type="submit" disabled={locked}>
              階プロパティを適用
            </button>
            <button
              type="button"
              className="danger-btn"
              disabled={locked || viewModel.floorplan.floors.length <= 1}
              onClick={() => {
                const refs = findFloorReferencedStairs(
                  sel.floor_id,
                  viewModel.floorplan.floors,
                );
                if (refs.some((r) => r.isLocked)) {
                  setStatusMessage(
                    "参照中の階段がロックされているため階を削除できません",
                  );
                  return;
                }
                const msg =
                  refs.length > 0
                    ? `階「${sel.name}」を削除しますか？参照している階段 ${refs.length} 件も連動削除されます。`
                    : `階「${sel.name}」を削除しますか？`;
                if (
                  typeof window !== "undefined" &&
                  typeof window.confirm === "function" &&
                  !window.confirm(msg)
                ) {
                  return;
                }
                onApplyHumanPatch(
                  buildRemoveFloorBatch(
                    sel.floor_id,
                    viewModel.floorplan.floors,
                  ),
                );
              }}
            >
              階を削除
            </button>
          </form>
        </details>
      )}

      {sel.kind === "room" && (
        <details open className="prop-details">
          <summary>部屋パラメータ</summary>
          <form
            className="prop-form"
            onSubmit={(e) => {
              e.preventDefault();
              const trimmedCeil = roomCeilingOverride.trim();
              const parsedCeil =
                trimmedCeil === ""
                  ? null
                  : Math.max(1500, Math.round(Number(trimmedCeil)));
              onApplyHumanPatch({
                idempotency_key: crypto.randomUUID(),
                source: "human",
                description: `部屋「${roomName}」を更新`,
                operations: [
                  {
                    op: "update_room",
                    floor_id: sel.floor_id,
                    room: {
                      ...sel.room,
                      name: roomName,
                      kind: roomKind,
                      is_void: roomIsVoid,
                      ceiling_height_override:
                        parsedCeil !== null && Number.isFinite(parsedCeil)
                          ? parsedCeil
                          : null,
                      notes: roomNotes,
                    },
                  },
                ],
              });
            }}
          >
            <label>
              面積
              <input
                type="text"
                readOnly
                value={`${formatArea(polygonAreaM2(sel.room.polygon), areaUnit, viewModel.properties.module_grid)} (${polygonAreaM2(sel.room.polygon).toFixed(2)} m²)`}
              />
            </label>
            <label>
              室名
              <input
                type="text"
                value={roomName}
                disabled={locked}
                onChange={(e) => setRoomName(e.target.value)}
              />
            </label>
            <label>
              部屋種別
              <select
                value={roomKind}
                disabled={locked}
                onChange={(e) => setRoomKind(e.target.value as RoomKind)}
              >
                <option value="living">リビング (Living)</option>
                <option value="kitchen">キッチン (Kitchen)</option>
                <option value="bedroom">居室/和室 (Bedroom)</option>
                <option value="bathroom">浴室 (Bathroom)</option>
                <option value="toilet">トイレ (Toilet)</option>
                <option value="washroom">洗面 (Washroom)</option>
                <option value="entrance">玄関 (Entrance)</option>
                <option value="hallway">廊下 (Hallway)</option>
                <option value="storage">収納 (Storage)</option>
                <option value="balcony">バルコニー (Balcony)</option>
                <option value="void">吹抜 (Void)</option>
                <option value="other">その他 (Other)</option>
              </select>
            </label>
            <label className="checkbox-row">
              <input
                type="checkbox"
                checked={roomIsVoid}
                disabled={locked}
                onChange={(e) => setRoomIsVoid(e.target.checked)}
              />
              吹抜 (is_void)
            </label>
            <label>
              天井高上書き (mm・空欄で基準値)
              <input
                type="number"
                min={1500}
                value={roomCeilingOverride}
                disabled={locked}
                onChange={(e) => setRoomCeilingOverride(e.target.value)}
                placeholder="基準天井高を使用"
              />
            </label>
            <label>
              メモ
              <textarea
                value={roomNotes}
                disabled={locked}
                rows={3}
                onChange={(e) => setRoomNotes(e.target.value)}
              />
            </label>
            <button type="submit" disabled={locked}>
              部屋プロパティを適用
            </button>
            <button
              type="button"
              className="danger-btn"
              disabled={locked}
              onClick={handleDeleteElement}
            >
              部屋を削除
            </button>
          </form>
        </details>
      )}

      {sel.kind === "wall" && (
        <details open className="prop-details">
          <summary>壁パラメータ</summary>
          <form
            className="prop-form"
            onSubmit={(e) => {
              e.preventDefault();
              onApplyHumanPatch({
                idempotency_key: crypto.randomUUID(),
                source: "human",
                description: "壁パラメータを更新",
                operations: [
                  {
                    op: "update_wall",
                    floor_id: sel.floor_id,
                    wall: {
                      ...sel.wall,
                      role: wallRole,
                      thickness: Math.max(50, Math.round(wallThickness)),
                      height: Math.max(1000, Math.round(wallHeight)),
                      is_load_bearing: wallLoadBearing,
                    },
                  },
                ],
              });
            }}
          >
            <label>
              役割
              <select
                value={wallRole}
                disabled={locked}
                onChange={(e) => setWallRole(e.target.value as WallRole)}
              >
                <option value="exterior">外壁 (exterior)</option>
                <option value="interior_partition">
                  間仕切壁 (interior_partition)
                </option>
              </select>
            </label>
            <label>
              壁厚 (mm)
              <input
                type="number"
                step={1}
                value={wallThickness}
                disabled={locked}
                min={50}
                onChange={(e) => setWallThickness(Number(e.target.value))}
              />
            </label>
            <label>
              壁高 (mm)
              <input
                type="number"
                step={1}
                value={wallHeight}
                disabled={locked}
                min={1000}
                onChange={(e) => setWallHeight(Number(e.target.value))}
              />
            </label>
            <label className="checkbox-row">
              <input
                type="checkbox"
                checked={wallLoadBearing}
                disabled={locked}
                onChange={(e) => setWallLoadBearing(e.target.checked)}
              />
              耐力壁
            </label>
            <button type="submit" disabled={locked}>
              壁プロパティを適用
            </button>
            <button
              type="button"
              className="danger-btn"
              disabled={locked}
              onClick={handleDeleteElement}
            >
              壁を削除
            </button>
          </form>
        </details>
      )}

      {sel.kind === "opening" && (
        <details open className="prop-details">
          <summary>建具パラメータ</summary>
          <form
            className="prop-form"
            onSubmit={(e) => {
              e.preventDefault();
              onApplyHumanPatch({
                idempotency_key: crypto.randomUUID(),
                source: "human",
                description: "建具パラメータを更新",
                operations: [
                  {
                    op: "update_opening",
                    floor_id: sel.floor_id,
                    opening: {
                      ...sel.opening,
                      kind: openingKind,
                      width: Math.max(300, Math.round(openingWidth)),
                      height: Math.max(300, Math.round(openingHeight)),
                      sill_height: Math.max(0, Math.round(openingSillHeight)),
                      swing_side: openingSwingSide,
                      swing_direction: openingSwingDir,
                    },
                  },
                ],
              });
            }}
          >
            <label>
              種別
              <select
                value={openingKind}
                disabled={locked}
                onChange={(e) => setOpeningKind(e.target.value as OpeningKind)}
              >
                <option value="hinged_door">片開きドア</option>
                <option value="double_door">両開きドア</option>
                <option value="sliding_door">引き戸</option>
                <option value="window">引違い窓</option>
                <option value="fixed_window">FIX窓</option>
              </select>
            </label>
            <label>
              幅 (mm)
              <input
                type="number"
                step={1}
                value={openingWidth}
                disabled={locked}
                min={300}
                onChange={(e) => setOpeningWidth(Number(e.target.value))}
              />
            </label>
            <label>
              高さ (mm)
              <input
                type="number"
                step={1}
                value={openingHeight}
                disabled={locked}
                min={300}
                onChange={(e) => setOpeningHeight(Number(e.target.value))}
              />
            </label>
            <label>
              下端高 (mm)
              <input
                type="number"
                step={1}
                value={openingSillHeight}
                disabled={locked}
                min={0}
                onChange={(e) => setOpeningSillHeight(Number(e.target.value))}
              />
            </label>
            <label>
              勝手
              <select
                value={openingSwingSide}
                disabled={locked}
                onChange={(e) =>
                  setOpeningSwingSide(e.target.value as SwingSide)
                }
              >
                <option value="left">左 (left)</option>
                <option value="right">右 (right)</option>
              </select>
            </label>
            <label>
              開き方向
              <select
                value={openingSwingDir}
                disabled={locked}
                onChange={(e) =>
                  setOpeningSwingDir(e.target.value as SwingDirection)
                }
              >
                <option value="pull">手前引き (pull)</option>
                <option value="push">奥押し (push)</option>
                <option value="slide_positive">+方向引き (slide_positive)</option>
                <option value="slide_negative">-方向引き (slide_negative)</option>
                <option value="none">なし (none)</option>
              </select>
            </label>
            <button type="submit" disabled={locked}>
              建具プロパティを適用
            </button>
            <button
              type="button"
              className="danger-btn"
              disabled={locked}
              onClick={handleDeleteElement}
            >
              建具を削除
            </button>
          </form>
        </details>
      )}

      {sel.kind === "column" && (
        <details open className="prop-details">
          <summary>柱パラメータ</summary>
          <form
            className="prop-form"
            onSubmit={(e) => {
              e.preventDefault();
              onApplyHumanPatch({
                idempotency_key: crypto.randomUUID(),
                source: "human",
                description: "柱パラメータを更新",
                operations: [
                  {
                    op: "update_column",
                    floor_id: sel.floor_id,
                    column: {
                      ...sel.column,
                      kind: columnKind,
                      width: Math.max(60, Math.round(columnWidth)),
                      depth: Math.max(60, Math.round(columnDepth)),
                      position: {
                        x: Math.round(columnX),
                        y: Math.round(columnY),
                      },
                    },
                  },
                ],
              });
            }}
          >
            <label>
              柱種別
              <select
                value={columnKind}
                disabled={locked}
                onChange={(e) => setColumnKind(e.target.value as ColumnKind)}
              >
                <option value="post">管柱 (post)</option>
                <option value="through">通し柱 (through)</option>
              </select>
            </label>
            <label>
              幅 (mm)
              <input
                type="number"
                min={60}
                disabled={locked}
                value={columnWidth}
                onChange={(e) => setColumnWidth(Number(e.target.value))}
              />
            </label>
            <label>
              奥行 (mm)
              <input
                type="number"
                min={60}
                disabled={locked}
                value={columnDepth}
                onChange={(e) => setColumnDepth(Number(e.target.value))}
              />
            </label>
            <label>
              位置 X (mm)
              <input
                type="number"
                disabled={locked}
                value={columnX}
                onChange={(e) => setColumnX(Number(e.target.value))}
              />
            </label>
            <label>
              位置 Y (mm)
              <input
                type="number"
                disabled={locked}
                value={columnY}
                onChange={(e) => setColumnY(Number(e.target.value))}
              />
            </label>
            <button type="submit" disabled={locked}>
              柱プロパティを適用
            </button>
            <button
              type="button"
              className="danger-btn"
              disabled={locked}
              onClick={handleDeleteElement}
            >
              柱を削除
            </button>
          </form>
        </details>
      )}

      {sel.kind === "stair" && (
        <details open className="prop-details">
          <summary>階段パラメータ</summary>
          <form
            className="prop-form"
            onSubmit={(e) => {
              e.preventDefault();
              onApplyHumanPatch({
                idempotency_key: crypto.randomUUID(),
                source: "human",
                description: "階段パラメータを更新",
                operations: [
                  {
                    op: "update_stair",
                    floor_id: sel.floor_id,
                    stair: {
                      ...sel.stair,
                      kind: stairKind,
                      width: Math.max(600, Math.round(stairWidth)),
                      step_count: Math.max(1, Math.round(stairStepCount)),
                      riser_height: Math.max(100, Math.round(stairRiserHeight)),
                      tread_depth: Math.max(150, Math.round(stairTreadDepth)),
                      from_floor: stairFromFloor || sel.stair.from_floor,
                      to_floor: stairToFloor || sel.stair.to_floor,
                      entry_side: stairEntrySide === "" ? null : stairEntrySide,
                      exit_side: stairExitSide === "" ? null : stairExitSide,
                      turn_direction: stairTurnDirection,
                      corner_style: stairCornerStyle,
                    },
                  },
                ],
              });
            }}
          >
            <label>
              階段種別
              <select
                value={stairKind}
                disabled={locked}
                onChange={(e) => setStairKind(e.target.value as StairKind)}
              >
                <option value="straight">直階段 (straight)</option>
                <option value="l_shaped">L字階段 (l_shaped)</option>
                <option value="u_shaped">折り返し階段 (u_shaped)</option>
              </select>
            </label>
            <label>
              コーナー構成
              <select
                aria-label="階段コーナー構成"
                value={stairCornerStyle}
                disabled={locked}
                onChange={(e) =>
                  setStairCornerStyle(e.target.value as StairCornerStyle)
                }
              >
                <option value="flat_landing">フラット踊り場</option>
                <option value="mid_landing">中踊り場（直階段）</option>
                <option value="split_landing2">2分割踊り場（U字）</option>
                <option value="winder2_per90">2/4段回り（45°分割）</option>
                <option value="winder3_per90">3/6段回り（30°分割）</option>
              </select>
            </label>
            <label>
              上がり口方位
              <select
                aria-label="上がり口方位"
                value={stairEntrySide}
                disabled={locked}
                onChange={(e) =>
                  setStairEntrySide(e.target.value as CardinalSide | "")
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
              降り口方位
              <select
                aria-label="降り口方位"
                value={stairExitSide}
                disabled={locked}
                onChange={(e) =>
                  setStairExitSide(e.target.value as CardinalSide | "")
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
                aria-label="回り方向"
                value={stairTurnDirection}
                disabled={locked}
                onChange={(e) =>
                  setStairTurnDirection(e.target.value as StairTurnDirection)
                }
              >
                <option value="clockwise">右回り (CW)</option>
                <option value="counter_clockwise">左回り (CCW)</option>
              </select>
            </label>
            <div className="prop-btn-row">
              <button
                type="button"
                disabled={locked}
                onClick={() => {
                  const rotCw = (s: CardinalSide): CardinalSide =>
                    s === "north" ? "east" : s === "east" ? "south" : s === "south" ? "west" : "north";
                  const curEntry: CardinalSide = stairEntrySide || "south";
                  const opp: CardinalSide =
                    curEntry === "north" ? "south" : curEntry === "south" ? "north" : curEntry === "east" ? "west" : "east";
                  const curExit: CardinalSide =
                    stairExitSide ||
                    (stairKind === "straight"
                      ? opp
                      : stairKind === "l_shaped"
                        ? stairTurnDirection === "clockwise"
                          ? rotCw(opp)
                          : rotCw(rotCw(rotCw(opp)))
                        : curEntry);
                  setStairEntrySide(rotCw(curEntry));
                  setStairExitSide(rotCw(curExit));
                }}
              >
                90°回転
              </button>
              <button
                type="button"
                disabled={locked}
                onClick={() => {
                  const prevE = stairEntrySide;
                  const prevX = stairExitSide;
                  setStairEntrySide(prevX);
                  setStairExitSide(prevE);
                  setStairTurnDirection(
                    stairTurnDirection === "clockwise"
                      ? "counter_clockwise"
                      : "clockwise",
                  );
                }}
              >
                昇降反転
              </button>
              <button
                type="button"
                disabled={locked}
                onClick={() => {
                  const fl = viewModel.floorplan.floors.find(
                    (f) => f.id === (stairFromFloor || sel.stair.from_floor),
                  );
                  const fh = fl?.floor_height_mm ?? 2900;
                  const steps = Math.max(10, Math.min(22, Math.round(fh / 205)));
                  setStairStepCount(steps);
                  setStairRiserHeight(Math.round(fh / steps));
                }}
              >
                階高から自動計算
              </button>
            </div>
            <label>
              幅 (mm)
              <input
                type="number"
                min={600}
                disabled={locked}
                value={stairWidth}
                onChange={(e) => setStairWidth(Number(e.target.value))}
              />
            </label>
            <label>
              段数
              <input
                type="number"
                min={1}
                disabled={locked}
                value={stairStepCount}
                onChange={(e) => setStairStepCount(Number(e.target.value))}
              />
            </label>
            <label>
              蹴上 (mm)
              <input
                type="number"
                min={100}
                disabled={locked}
                value={stairRiserHeight}
                onChange={(e) => setStairRiserHeight(Number(e.target.value))}
              />
            </label>
            <label>
              踏面 (mm)
              <input
                type="number"
                min={150}
                disabled={locked}
                value={stairTreadDepth}
                onChange={(e) => setStairTreadDepth(Number(e.target.value))}
              />
            </label>
            <label>
              接続元階
              <select
                value={stairFromFloor}
                disabled={locked}
                onChange={(e) => setStairFromFloor(e.target.value)}
              >
                {viewModel.floorplan.floors.map((f) => (
                  <option key={f.id} value={f.id}>
                    {f.name}
                  </option>
                ))}
              </select>
            </label>
            <label>
              接続先階
              <select
                value={stairToFloor}
                disabled={locked}
                onChange={(e) => setStairToFloor(e.target.value)}
              >
                {viewModel.floorplan.floors.map((f) => (
                  <option key={f.id} value={f.id}>
                    {f.name}
                  </option>
                ))}
              </select>
            </label>
            <button type="submit" disabled={locked}>
              階段プロパティを適用
            </button>
            <button
              type="button"
              className="danger-btn"
              disabled={locked}
              onClick={handleDeleteElement}
            >
              階段を削除
            </button>
          </form>
        </details>
      )}

      {sel?.kind === "fixture" && (() => {
        const fx = sel.fixture;
        const persistFixture = (next: Fixture, description: string) => {
          onApplyHumanPatch({
            idempotency_key: crypto.randomUUID(),
            source: "human",
            description,
            operations: [
              fx.is_auto_placed
                ? { op: "add_fixture", floor_id: sel.floor_id, fixture: next }
                : { op: "update_fixture", floor_id: sel.floor_id, fixture: next },
            ],
          });
        };
        const toModel = (overrides?: Partial<Fixture>): Fixture => ({
          id: fx.id,
          room_id: fx.room_id,
          name: fx.name,
          spec: fx.spec,
          origin: fx.origin,
          facing: fx.facing,
          width: fx.width_mm,
          depth: fx.depth_mm,
          height: fx.height_mm,
          elevation: fx.elevation_mm,
          preset_id: fx.preset_id,
          ...overrides,
        });
        return (
          <details open className="prop-section" data-testid="fixture-properties-section">
            <summary>
              主要住宅設備{fx.is_auto_placed ? "（自動配置プレビュー）" : ""}
            </summary>
            <div className="prop-form">
              <label>
                定番プリセット
                <select
                  aria-label="設備プリセット"
                  value={fx.preset_id ?? ""}
                  disabled={locked}
                  onChange={(e) => {
                    const preset = STANDARD_FIXTURE_PRESETS.find(
                      (p) => p.id === e.target.value,
                    );
                    if (!preset) return;
                    persistFixture(
                      toModel({
                        name: preset.name,
                        spec: preset.spec,
                        width: preset.width,
                        depth: preset.depth,
                        height: preset.height,
                        preset_id: preset.id,
                      }),
                      `設備プリセットを変更: ${preset.label}`,
                    );
                  }}
                >
                  <option value="">カスタム</option>
                  {STANDARD_FIXTURE_PRESETS.map((p) => (
                    <option key={p.id} value={p.id}>
                      {p.label}
                    </option>
                  ))}
                </select>
              </label>
              <label>
                幅 (mm)
                <input
                  type="number"
                  min={200}
                  disabled={locked}
                  value={fx.width_mm}
                  onChange={(e) => {
                    const w = Math.max(200, Number(e.target.value) || fx.width_mm);
                    persistFixture(toModel({ width: w, preset_id: null }), "設備幅を変更");
                  }}
                />
              </label>
              <label>
                奥行 (mm)
                <input
                  type="number"
                  min={200}
                  disabled={locked}
                  value={fx.depth_mm}
                  onChange={(e) => {
                    const d = Math.max(200, Number(e.target.value) || fx.depth_mm);
                    persistFixture(toModel({ depth: d, preset_id: null }), "設備奥行を変更");
                  }}
                />
              </label>
              <label>
                向き
                <select
                  value={fx.facing}
                  disabled={locked}
                  onChange={(e) =>
                    persistFixture(
                      toModel({ facing: e.target.value as CardinalSide }),
                      "設備の向きを変更",
                    )
                  }
                >
                  <option value="north">北向き</option>
                  <option value="east">東向き</option>
                  <option value="south">南向き</option>
                  <option value="west">西向き</option>
                </select>
              </label>
              <button
                type="button"
                disabled={locked}
                onClick={() =>
                  persistFixture(
                    toModel({ facing: ROTATE_CW_SIDE[fx.facing] }),
                    "設備を90°回転",
                  )
                }
              >
                90°回転
              </button>

              {fx.spec.kind === "kitchen" && (
                <>
                  <label>
                    <input
                      type="checkbox"
                      disabled={locked}
                      checked={Boolean(fx.spec.has_cupboard)}
                      onChange={(e) => {
                        if (fx.spec.kind !== "kitchen") return;
                        persistFixture(
                          toModel({
                            spec: { ...fx.spec, has_cupboard: e.target.checked },
                          }),
                          "背面カップボードを切替",
                        );
                      }}
                    />
                    背面カップボードあり
                  </label>
                  {fx.spec.layout === "l_style" && (
                    <label>
                      L型折れ方向
                      <select
                        value={fx.spec.l_turn_side ?? "right"}
                        disabled={locked}
                        onChange={(e) => {
                          if (fx.spec.kind !== "kitchen") return;
                          persistFixture(
                            toModel({
                              spec: {
                                ...fx.spec,
                                l_turn_side: e.target.value as SwingSide,
                              },
                            }),
                            "L型折れ方向を変更",
                          );
                        }}
                      >
                        <option value="right">右折れ</option>
                        <option value="left">左折れ</option>
                      </select>
                    </label>
                  )}
                </>
              )}

              {fx.spec.kind === "toilet" && (
                <>
                  <label>
                    トイレ様式
                    <select
                      value={fx.spec.style}
                      disabled={locked}
                      onChange={(e) => {
                        if (fx.spec.kind !== "toilet") return;
                        const style = e.target.value as ToiletStyle;
                        persistFixture(
                          toModel({
                            spec: { ...fx.spec, style },
                            depth: style === "tanked" ? 760 : 670,
                            preset_id:
                              style === "tanked" ? "toilet_tanked" : "toilet_tankless",
                          }),
                          "トイレ様式を変更",
                        );
                      }}
                    >
                      <option value="tanked">タンクあり</option>
                      <option value="tankless">タンクレス</option>
                    </select>
                  </label>
                  <label>
                    <input
                      type="checkbox"
                      disabled={locked}
                      checked={Boolean(fx.spec.has_handwash_counter)}
                      onChange={(e) => {
                        if (fx.spec.kind !== "toilet") return;
                        persistFixture(
                          toModel({
                            spec: {
                              ...fx.spec,
                              has_handwash_counter: e.target.checked,
                            },
                          }),
                          "手洗いカウンターを切替",
                        );
                      }}
                    />
                    側面手洗いカウンターあり
                  </label>
                </>
              )}

              {!fx.is_auto_placed && (
                <button
                  type="button"
                  className="danger-btn"
                  disabled={locked}
                  onClick={() =>
                    onApplyHumanPatch({
                      idempotency_key: crypto.randomUUID(),
                      source: "human",
                      description: `設備「${fx.name}」を削除`,
                      operations: [
                        {
                          op: "remove_fixture",
                          floor_id: sel.floor_id,
                          fixture_id: fx.id,
                        },
                      ],
                    })
                  }
                >
                  設備を削除
                </button>
              )}
            </div>
          </details>
        );
      })()}
    </div>
  );
}
