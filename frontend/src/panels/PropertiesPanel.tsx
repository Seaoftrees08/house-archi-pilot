import { useEffect, useRef, useState } from "react";
import type {
  LockTarget,
  PatchBatch,
  SelectedElementProperties,
  ViewModel,
} from "../api/types";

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
  }
}

export function PropertiesPanel({
  viewModel,
  onApplyHumanPatch,
  onSetLock,
}: PropertiesPanelProps) {
  const sel = viewModel.properties.selected_properties;
  const revision = viewModel.properties.revision;
  const selectionKey = JSON.stringify(viewModel.properties.selection);
  const lastSyncTokenRef = useRef<string>("");

  const [roomName, setRoomName] = useState("");
  const [roomNotes, setRoomNotes] = useState("");
  const [wallThickness, setWallThickness] = useState(120);
  const [wallHeight, setWallHeight] = useState(2900);
  const [wallLoadBearing, setWallLoadBearing] = useState(false);
  const [openingWidth, setOpeningWidth] = useState(800);
  const [openingHeight, setOpeningHeight] = useState(2000);
  const [openingSillHeight, setOpeningSillHeight] = useState(0);

  // ViewModel 再取得のたびに編集中入力がリセットされないよう、選択対象または revision 変化時のみ同期する
  useEffect(() => {
    if (!sel) {
      lastSyncTokenRef.current = "";
      return;
    }
    const token = `${selectionKey}:${revision}`;
    if (lastSyncTokenRef.current === token) return;
    lastSyncTokenRef.current = token;

    if (sel.kind === "room") {
      setRoomName(sel.room.name);
      setRoomNotes(sel.room.notes);
    } else if (sel.kind === "wall") {
      setWallThickness(sel.wall.thickness);
      setWallHeight(sel.wall.height);
      setWallLoadBearing(sel.wall.is_load_bearing);
    } else if (sel.kind === "opening") {
      setOpeningWidth(sel.opening.width);
      setOpeningHeight(sel.opening.height);
      setOpeningSillHeight(sel.opening.sill_height);
    }
  }, [sel, selectionKey, revision]);

  if (!sel) {
    return (
      <div className="panel-section">
        <h3>Properties</h3>
        <p className="muted-text">
          キャンバス上で部屋・壁・柱・建具を選択すると詳細を編集できます。
        </p>
        <div className="prop-row">
          <span>プロジェクト:</span>
          <strong>{viewModel.properties.project_name}</strong>
        </div>
        <div className="prop-row">
          <span>リビジョン:</span>
          <strong>rev.{viewModel.properties.revision}</strong>
        </div>
      </div>
    );
  }

  const locked = sel.is_effectively_locked;
  const lockTarget = lockTargetForSelection(sel);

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

      {sel.kind === "room" && (
        <form
          className="prop-form"
          onSubmit={(e) => {
            e.preventDefault();
            onApplyHumanPatch({
              idempotency_key: crypto.randomUUID(),
              source: "human",
              description: `部屋「${roomName}」を更新`,
              operations: [
                {
                  op: "update_room",
                  floor_id: sel.floor_id,
                  room: { ...sel.room, name: roomName, notes: roomNotes },
                },
              ],
            });
          }}
        >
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
        </form>
      )}

      {sel.kind === "wall" && (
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
        </form>
      )}

      {sel.kind === "opening" && (
        <form
          className="prop-form"
          onSubmit={(e) => {
            e.preventDefault();
            onApplyHumanPatch({
              idempotency_key: crypto.randomUUID(),
              source: "human",
              description: "建具寸法を更新",
              operations: [
                {
                  op: "update_opening",
                  floor_id: sel.floor_id,
                  opening: {
                    ...sel.opening,
                    width: Math.max(300, Math.round(openingWidth)),
                    height: Math.max(300, Math.round(openingHeight)),
                    sill_height: Math.max(0, Math.round(openingSillHeight)),
                  },
                },
              ],
            });
          }}
        >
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
          <button type="submit" disabled={locked}>
            建具プロパティを適用
          </button>
        </form>
      )}

      {sel.kind !== "room" && sel.kind !== "wall" && sel.kind !== "opening" && (
        <pre className="json-preview">{JSON.stringify(sel, null, 2)}</pre>
      )}
    </div>
  );
}
