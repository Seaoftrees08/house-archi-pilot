import type {
  PatchBatch,
  Point2,
  Room,
  RoomViewDto,
  WallViewDto,
} from "../api/types";

export function buildAddWallBatch(
  floorId: string,
  start: Point2,
  end: Point2,
  floorHeightMm = 2900,
): PatchBatch {
  return {
    idempotency_key: crypto.randomUUID(),
    source: "human",
    description: "壁を追加",
    operations: [
      {
        op: "add_wall",
        floor_id: floorId,
        wall: {
          id: crypto.randomUUID(),
          start,
          end,
          thickness: 120,
          height: Math.round(floorHeightMm > 0 ? floorHeightMm : 2900),
          role: "interior_partition",
          is_load_bearing: false,
          material_ref_id: null,
        },
      },
    ],
  };
}

export function buildAddRoomBatch(
  floorId: string,
  p0: Point2,
  p1: Point2,
  name = "洋室",
): PatchBatch {
  const minX = Math.min(p0.x, p1.x);
  const maxX = Math.max(p0.x, p1.x);
  const minY = Math.min(p0.y, p1.y);
  const maxY = Math.max(p0.y, p1.y);

  const room: Room = {
    id: crypto.randomUUID(),
    name,
    kind: "other",
    // 右手系 CCW ポリゴン
    polygon: [
      { x: minX, y: minY },
      { x: maxX, y: minY },
      { x: maxX, y: maxY },
      { x: minX, y: maxY },
    ],
    ceiling_height_override: null,
    is_void: false,
    finish_ref_id: null,
    notes: "",
  };

  return {
    idempotency_key: crypto.randomUUID(),
    source: "human",
    description: `部屋「${name}」を追加`,
    operations: [
      {
        op: "add_room",
        floor_id: floorId,
        room,
      },
    ],
  };
}

export function buildMoveRoomBatch(
  floorId: string,
  room: Room | RoomViewDto,
  deltaMm: Point2,
): PatchBatch {
  const movedPolygon = room.polygon.map((p) => ({
    x: p.x + deltaMm.x,
    y: p.y + deltaMm.y,
  }));

  const fullRoom: Room =
    "ceiling_height_override" in room
      ? {
          ...room,
          polygon: movedPolygon,
        }
      : {
          id: room.id,
          name: room.name,
          kind: room.kind,
          polygon: movedPolygon,
          ceiling_height_override: room.ceiling_height_override_mm,
          is_void: room.is_void,
          finish_ref_id: room.finish_ref_id,
          notes: room.notes,
        };

  return {
    idempotency_key: crypto.randomUUID(),
    source: "human",
    description: `部屋「${room.name}」を移動`,
    operations: [
      {
        op: "update_room",
        floor_id: floorId,
        room: fullRoom,
      },
    ],
  };
}

export function buildAddColumnBatch(
  floorId: string,
  position: Point2,
): PatchBatch {
  return {
    idempotency_key: crypto.randomUUID(),
    source: "human",
    description: "柱を追加",
    operations: [
      {
        op: "add_column",
        floor_id: floorId,
        column: {
          id: crypto.randomUUID(),
          position,
          width: 120,
          depth: 120,
          kind: "post",
        },
      },
    ],
  };
}

export function buildAddOpeningBatch(
  floorId: string,
  wall: WallViewDto,
  clickMm: Point2,
): PatchBatch {
  const dx = wall.end.x - wall.start.x;
  const dy = wall.end.y - wall.start.y;
  const wallLen = Math.hypot(dx, dy);
  const openingWidth = 800;

  let offset = 0;
  if (wallLen > 0) {
    const t =
      ((clickMm.x - wall.start.x) * dx + (clickMm.y - wall.start.y) * dy) /
      (wallLen * wallLen);
    const rawOffset = Math.round(t * wallLen - openingWidth / 2);
    offset = Math.max(
      0,
      Math.min(rawOffset, Math.max(0, Math.round(wallLen) - openingWidth)),
    );
  }

  return {
    idempotency_key: crypto.randomUUID(),
    source: "human",
    description: "建具を追加",
    operations: [
      {
        op: "add_opening",
        floor_id: floorId,
        opening: {
          id: crypto.randomUUID(),
          wall_id: wall.id,
          kind: "hinged_door",
          offset_from_start: offset,
          width: openingWidth,
          height: 2000,
          sill_height: 0,
          swing_side: "left",
          swing_direction: "pull",
        },
      },
    ],
  };
}
