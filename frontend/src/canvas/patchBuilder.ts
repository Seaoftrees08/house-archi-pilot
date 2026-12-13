import type {
  FloorViewDto,
  OpeningKind,
  PatchBatch,
  PatchOp,
  Point2,
  Room,
  RoomKind,
  RoomViewDto,
  SelectedElementProperties,
  StairKind,
  WallRole,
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

export interface RoomPresetInput {
  name: string;
  kind: RoomKind;
  is_void: boolean;
}

export interface WallPresetInput {
  role: WallRole;
  is_load_bearing: boolean;
  thickness: number;
}

function sameEdge(a0: Point2, a1: Point2, b0: Point2, b1: Point2): boolean {
  return (
    (a0.x === b0.x && a0.y === b0.y && a1.x === b1.x && a1.y === b1.y) ||
    (a0.x === b1.x && a0.y === b1.y && a1.x === b0.x && a1.y === b0.y)
  );
}

export function buildAddRoomWithWallsBatch(
  floorId: string,
  p0: Point2,
  p1: Point2,
  preset: RoomPresetInput,
  floorHeightMm: number,
  existingWalls: WallViewDto[],
  includeWalls: boolean,
): PatchBatch {
  const minX = Math.min(p0.x, p1.x);
  const maxX = Math.max(p0.x, p1.x);
  const minY = Math.min(p0.y, p1.y);
  const maxY = Math.max(p0.y, p1.y);

  const polygon: Point2[] = [
    { x: minX, y: minY },
    { x: maxX, y: minY },
    { x: maxX, y: maxY },
    { x: minX, y: maxY },
  ];

  const room: Room = {
    id: crypto.randomUUID(),
    name: preset.name,
    kind: preset.kind,
    polygon,
    ceiling_height_override: null,
    is_void: preset.is_void,
    finish_ref_id: null,
    notes: "",
  };

  const operations: PatchOp[] = [
    {
      op: "add_room",
      floor_id: floorId,
      room,
    },
  ];

  if (includeWalls && !preset.is_void) {
    const height = Math.round(floorHeightMm > 0 ? floorHeightMm : 2900);
    const edges: [Point2, Point2][] = [
      [polygon[0], polygon[1]],
      [polygon[1], polygon[2]],
      [polygon[2], polygon[3]],
      [polygon[3], polygon[0]],
    ];
    for (const [start, end] of edges) {
      const exists = existingWalls.some((w) =>
        sameEdge(w.start, w.end, start, end),
      );
      if (!exists) {
        operations.push({
          op: "add_wall",
          floor_id: floorId,
          wall: {
            id: crypto.randomUUID(),
            start,
            end,
            thickness: 120,
            height,
            role: "interior_partition",
            is_load_bearing: false,
            material_ref_id: null,
          },
        });
      }
    }
  }

  return {
    idempotency_key: crypto.randomUUID(),
    source: "human",
    description: `部屋「${preset.name}」を追加`,
    operations,
  };
}

export function buildAddFloorBatch(existingFloors: FloorViewDto[]): PatchBatch {
  const maxFloor = existingFloors.reduce<FloorViewDto | null>(
    (acc, f) => (!acc || f.floor_index > acc.floor_index ? f : acc),
    null,
  );
  const nextIndex = maxFloor ? maxFloor.floor_index + 1 : 1;
  const flElevation = maxFloor
    ? maxFloor.fl_elevation_mm + maxFloor.floor_height_mm
    : 450;
  const name = `${nextIndex}F`;

  return {
    idempotency_key: crypto.randomUUID(),
    source: "human",
    description: `階「${name}」を追加`,
    operations: [
      {
        op: "add_floor",
        floor: {
          id: crypto.randomUUID(),
          floor_index: nextIndex,
          name,
          fl_elevation: flElevation,
          floor_height: 2900,
          default_ceiling_height: 2400,
          rooms: [],
          walls: [],
          columns: [],
          openings: [],
          stairs: [],
        },
      },
    ],
  };
}

export function findFloorReferencedStairs(
  floorId: string,
  floors: FloorViewDto[],
): { floorId: string; stairId: string; isLocked: boolean }[] {
  const refs: { floorId: string; stairId: string; isLocked: boolean }[] = [];
  for (const f of floors) {
    for (const s of f.stairs) {
      if (s.from_floor === floorId || s.to_floor === floorId) {
        refs.push({ floorId: f.id, stairId: s.id, isLocked: s.is_locked });
      }
    }
  }
  return refs;
}

export function buildRemoveFloorBatch(
  floorId: string,
  floors: FloorViewDto[],
): PatchBatch {
  const refs = findFloorReferencedStairs(floorId, floors);
  if (refs.some((r) => r.isLocked)) {
    throw new Error("参照中の階段がロックされているため階を削除できません");
  }
  const operations: PatchOp[] = refs.map((r) => ({
    op: "remove_stair",
    floor_id: r.floorId,
    stair_id: r.stairId,
  }));
  operations.push({ op: "remove_floor", floor_id: floorId });

  return {
    idempotency_key: crypto.randomUUID(),
    source: "human",
    description: "階を削除",
    operations,
  };
}

export function buildRemoveSelectionBatch(
  sel: SelectedElementProperties,
  activeFloor: FloorViewDto,
): PatchBatch | null {
  if (sel.is_effectively_locked) {
    return null;
  }

  switch (sel.kind) {
    case "room":
      return {
        idempotency_key: crypto.randomUUID(),
        source: "human",
        description: `部屋「${sel.room.name}」を削除`,
        operations: [
          {
            op: "remove_room",
            floor_id: sel.floor_id,
            room_id: sel.room.id,
          },
        ],
      };
    case "wall": {
      const linkedOpenings = activeFloor.openings.filter(
        (o) => o.wall_id === sel.wall.id,
      );
      if (linkedOpenings.some((o) => o.is_locked)) {
        return null;
      }
      const operations: PatchOp[] = linkedOpenings.map((o) => ({
        op: "remove_opening",
        floor_id: sel.floor_id,
        opening_id: o.id,
      }));
      operations.push({
        op: "remove_wall",
        floor_id: sel.floor_id,
        wall_id: sel.wall.id,
      });
      return {
        idempotency_key: crypto.randomUUID(),
        source: "human",
        description: "壁を削除",
        operations,
      };
    }
    case "column":
      return {
        idempotency_key: crypto.randomUUID(),
        source: "human",
        description: "柱を削除",
        operations: [
          {
            op: "remove_column",
            floor_id: sel.floor_id,
            column_id: sel.column.id,
          },
        ],
      };
    case "opening":
      return {
        idempotency_key: crypto.randomUUID(),
        source: "human",
        description: "建具を削除",
        operations: [
          {
            op: "remove_opening",
            floor_id: sel.floor_id,
            opening_id: sel.opening.id,
          },
        ],
      };
    case "stair":
      return {
        idempotency_key: crypto.randomUUID(),
        source: "human",
        description: "階段を削除",
        operations: [
          {
            op: "remove_stair",
            floor_id: sel.floor_id,
            stair_id: sel.stair.id,
          },
        ],
      };
    default:
      return null;
  }
}

export function buildAddStairBatch(
  floorId: string,
  p0: Point2,
  p1: Point2,
  kind: StairKind,
  toFloorId: string,
  createVoidOnToFloor = false,
): PatchBatch {
  const minX = Math.min(p0.x, p1.x);
  const maxX = Math.max(p0.x, p1.x);
  const minY = Math.min(p0.y, p1.y);
  const maxY = Math.max(p0.y, p1.y);

  const footprint: Point2[] = [
    { x: minX, y: minY },
    { x: maxX, y: minY },
    { x: maxX, y: maxY },
    { x: minX, y: maxY },
  ];
  const width = Math.max(750, Math.min(maxX - minX, maxY - minY));

  const operations: PatchOp[] = [
    {
      op: "add_stair",
      floor_id: floorId,
      stair: {
        id: crypto.randomUUID(),
        kind,
        footprint,
        width,
        step_count: 14,
        riser_height: 207,
        tread_depth: 220,
        from_floor: floorId,
        to_floor: toFloorId,
      },
    },
  ];

  if (createVoidOnToFloor && toFloorId !== floorId) {
    operations.push({
      op: "add_room",
      floor_id: toFloorId,
      room: {
        id: crypto.randomUUID(),
        name: "階段吹抜",
        kind: "void",
        polygon: footprint,
        ceiling_height_override: null,
        is_void: true,
        finish_ref_id: null,
        notes: "",
      },
    });
  }

  return {
    idempotency_key: crypto.randomUUID(),
    source: "human",
    description: "階段を追加",
    operations,
  };
}

export function buildAddOpeningWithPresetBatch(
  floorId: string,
  wall: WallViewDto,
  clickMm: Point2,
  kind: OpeningKind,
): PatchBatch {
  const dx = wall.end.x - wall.start.x;
  const dy = wall.end.y - wall.start.y;
  const wallLen = Math.hypot(dx, dy);
  const isWindow = kind === "window" || kind === "fixed_window";
  const openingWidth = kind === "double_door" ? 1600 : isWindow ? 1650 : 800;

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
          kind,
          offset_from_start: offset,
          width: openingWidth,
          height: isWindow ? 1100 : 2000,
          sill_height: isWindow ? 900 : 0,
          swing_side: "left",
          swing_direction:
            kind === "sliding_door"
              ? "slide_positive"
              : isWindow
                ? "none"
                : "pull",
        },
      },
    ],
  };
}

export function buildAddWallWithPresetBatch(
  floorId: string,
  start: Point2,
  end: Point2,
  floorHeightMm: number,
  preset: WallPresetInput,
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
          thickness: preset.thickness > 0 ? preset.thickness : 120,
          height: Math.round(floorHeightMm > 0 ? floorHeightMm : 2900),
          role: preset.role,
          is_load_bearing: preset.is_load_bearing,
          material_ref_id: null,
        },
      },
    ],
  };
}

export function buildAddColumnWithPresetBatch(
  floorId: string,
  position: Point2,
  kind: "post" | "through",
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
          kind,
        },
      },
    ],
  };
}

export function buildResizeRoomBatch(
  floorId: string,
  room: Room | RoomViewDto,
  polygon: Point2[],
): PatchBatch {
  const fullRoom: Room =
    "ceiling_height_override" in room
      ? {
          ...room,
          polygon,
        }
      : {
          id: room.id,
          name: room.name,
          kind: room.kind,
          polygon,
          ceiling_height_override: room.ceiling_height_override_mm,
          is_void: room.is_void,
          finish_ref_id: room.finish_ref_id,
          notes: room.notes,
        };
  return {
    idempotency_key: crypto.randomUUID(),
    source: "human",
    description: `部屋「${room.name}」をリサイズ`,
    operations: [
      {
        op: "update_room",
        floor_id: floorId,
        room: fullRoom,
      },
    ],
  };
}

export function buildUpdateWallEndpointsBatch(
  floorId: string,
  wall: WallViewDto,
  start: Point2,
  end: Point2,
): PatchBatch {
  return {
    idempotency_key: crypto.randomUUID(),
    source: "human",
    description: "壁端点を更新",
    operations: [
      {
        op: "update_wall",
        floor_id: floorId,
        wall: {
          id: wall.id,
          start,
          end,
          thickness: wall.thickness_mm,
          height: wall.height_mm,
          role: wall.role,
          is_load_bearing: wall.is_load_bearing,
          material_ref_id: wall.material_ref_id,
        },
      },
    ],
  };
}
