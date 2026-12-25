import { useEffect, useRef, useState } from "react";
import type {
  FloorViewDto,
  Opening,
  OpeningViewDto,
  PatchBatch,
  Point2,
  RoomViewDto,
  SelectionTarget,
  StairViewDto,
  ViewModel,
  WallViewDto,
} from "../api/types";
import { useUiStore } from "../store/uiStore";
import {
  computeFitViewport,
  computeGridLines,
  formatArea,
  gridPitchMm,
  mmToScreen,
  polygonAreaM2,
  safeRoomLabelPointMm,
  screenToMm,
  snapMmToGrid,
} from "./coords";
import {
  buildAddColumnWithPresetBatch,
  buildAddOpeningWithPresetBatch,
  buildAddRoomWithWallsBatch,
  buildAddStairBatch,
  buildAddWallWithPresetBatch,
  buildMoveRoomBatch,
  buildMoveStairWithVoidBatch,
  buildResizeRoomBatch,
  buildUpdateWallEndpointsBatch,
} from "./patchBuilder";

interface FloorplanCanvasProps {
  viewModel: ViewModel;
  onSelectElement: (target: SelectionTarget) => void;
  onApplyHumanPatch: (batch: PatchBatch) => void;
}

type DragSession =
  | { kind: "none" }
  | {
      kind: "pan";
      pointerId: number;
      startClientX: number;
      startClientY: number;
      originCenter: Point2;
    }
  | { kind: "draw_wall"; pointerId: number; startMm: Point2 }
  | { kind: "draw_room"; pointerId: number; startMm: Point2 }
  | { kind: "place_stair"; pointerId: number; startMm: Point2 }
  | { kind: "move_room"; pointerId: number; room: RoomViewDto; startMm: Point2 }
  | { kind: "move_stair"; pointerId: number; stair: StairViewDto; startMm: Point2 }
  | {
      kind: "resize_room";
      pointerId: number;
      room: RoomViewDto;
      fixedCornerMm: Point2;
    }
  | {
      kind: "resize_wall";
      pointerId: number;
      wall: WallViewDto;
      endpoint: "start" | "end";
    };

function rectCornersFromBounds(pts: Point2[]): Point2[] {
  if (pts.length === 0) return [];
  let minX = Infinity;
  let maxX = -Infinity;
  let minY = Infinity;
  let maxY = -Infinity;
  for (const p of pts) {
    if (p.x < minX) minX = p.x;
    if (p.x > maxX) maxX = p.x;
    if (p.y < minY) minY = p.y;
    if (p.y > maxY) maxY = p.y;
  }
  return [
    { x: minX, y: minY },
    { x: maxX, y: minY },
    { x: maxX, y: maxY },
    { x: minX, y: maxY },
  ];
}

function buildRectPolygon(p0: Point2, p1: Point2): Point2[] {
  const minX = Math.min(p0.x, p1.x);
  const maxX = Math.max(p0.x, p1.x);
  const minY = Math.min(p0.y, p1.y);
  const maxY = Math.max(p0.y, p1.y);
  return [
    { x: minX, y: minY },
    { x: maxX, y: minY },
    { x: maxX, y: maxY },
    { x: minX, y: maxY },
  ];
}

function polygonCenterMm(pts: Point2[]): Point2 {
  if (pts.length === 0) return { x: 0, y: 0 };
  const sum = pts.reduce(
    (acc, p) => ({ x: acc.x + p.x, y: acc.y + p.y }),
    { x: 0, y: 0 },
  );
  return {
    x: Math.round(sum.x / pts.length),
    y: Math.round(sum.y / pts.length),
  };
}

function renderDoorPaths(
  opening: OpeningViewDto,
  viewport: ReturnType<typeof useUiStore.getState>["viewport"],
): string[] {
  const s = mmToScreen(opening.start, viewport);
  const e = mmToScreen(opening.end, viewport);
  const dx = e.sx - s.sx;
  const dy = e.sy - s.sy;
  const len = Math.hypot(dx, dy);
  if (len < 2) return [];

  const nx = -dy / len;
  const ny = dx / len;
  const sideSign = opening.swing_side === "left" ? 1 : -1;
  const dirSign = opening.swing_direction === "push" ? -1 : 1;
  const sign = sideSign * dirSign;

  if (opening.kind === "double_door") {
    const midX = (s.sx + e.sx) / 2;
    const midY = (s.sy + e.sy) / 2;
    const half = len / 2;
    const tip1X = s.sx + nx * half * sign;
    const tip1Y = s.sy + ny * half * sign;
    const tip2X = e.sx + nx * half * sign;
    const tip2Y = e.sy + ny * half * sign;
    const sweep1 = sign > 0 ? 0 : 1;
    const sweep2 = sign > 0 ? 1 : 0;
    return [
      `M ${s.sx} ${s.sy} L ${tip1X} ${tip1Y} A ${half} ${half} 0 0 ${sweep1} ${midX} ${midY}`,
      `M ${e.sx} ${e.sy} L ${tip2X} ${tip2Y} A ${half} ${half} 0 0 ${sweep2} ${midX} ${midY}`,
    ];
  }

  if (opening.kind === "sliding_door") {
    const ux = dx / len;
    const uy = dy / len;
    const slideDir = opening.swing_direction === "slide_negative" ? -1 : 1;
    const offX = nx * 6 * sideSign;
    const offY = ny * 6 * sideSign;
    const ax1 = s.sx + offX + ux * len * 0.2;
    const ay1 = s.sy + offY + uy * len * 0.2;
    const ax2 = ax1 + ux * len * 0.6 * slideDir;
    const ay2 = ay1 + uy * len * 0.6 * slideDir;
    return [`M ${ax1} ${ay1} L ${ax2} ${ay2}`];
  }

  // 片開きドア
  const tipX = s.sx + nx * len * sign;
  const tipY = s.sy + ny * len * sign;
  const sweepFlag = sign > 0 ? 0 : 1;
  return [`M ${s.sx} ${s.sy} L ${tipX} ${tipY} A ${len} ${len} 0 0 ${sweepFlag} ${e.sx} ${e.sy}`];
}

export function FloorplanCanvas({
  viewModel,
  onSelectElement,
  onApplyHumanPatch,
}: FloorplanCanvasProps) {
  const wrapperRef = useRef<HTMLDivElement | null>(null);
  const svgRef = useRef<SVGSVGElement | null>(null);
  const lastFittedSiteRef = useRef<string | null>(null);
  const [drag, setDrag] = useState<DragSession>({ kind: "none" });
  const [hoverOpeningGhost, setHoverOpeningGhost] = useState<{
    start: Point2;
    end: Point2;
  } | null>(null);

  const activeTool = useUiStore((s) => s.activeTool);
  const gridSnapEnabled = useUiStore((s) => s.gridSnapEnabled);
  const areaUnit = useUiStore((s) => s.areaUnit);
  const viewport = useUiStore((s) => s.viewport);
  const ghostPreview = useUiStore((s) => s.ghostPreview);
  const highlightedTargetId = useUiStore((s) => s.highlightedTargetId);
  const roomPreset = useUiStore((s) => s.roomPreset);
  const includeWallsOnRoomDraw = useUiStore((s) => s.includeWallsOnRoomDraw);
  const wallPreset = useUiStore((s) => s.wallPreset);
  const openingPreset = useUiStore((s) => s.openingPreset);
  const columnPreset = useUiStore((s) => s.columnPreset);
  const stairPreset = useUiStore((s) => s.stairPreset);
  const previewFloorId = useUiStore((s) => s.previewFloorId);
  const diffPreviewMode = useUiStore((s) => s.diffPreviewMode);
  const showUnderlay = useUiStore((s) => s.showUnderlay);
  const showDimensions = useUiStore((s) => s.showDimensions);
  const showCirculation = useUiStore((s) => s.showCirculation);
  const showFixtures = useUiStore((s) => s.showFixtures);
  const showFurnitureGuides = useUiStore((s) => s.showFurnitureGuides);
  const setViewport = useUiStore((s) => s.setViewport);
  const setGhostPreview = useUiStore((s) => s.setGhostPreview);
  const setStatusMessage = useUiStore((s) => s.setStatusMessage);
  const setPreviewFloorId = useUiStore((s) => s.setPreviewFloorId);
  const setDiffPreviewMode = useUiStore((s) => s.setDiffPreviewMode);

  // 実測コンテナサイズと SVG viewBox を同期し、クリック座標・パン倍率のズレを防ぐ
  useEffect(() => {
    const el = wrapperRef.current;
    if (!el || typeof ResizeObserver === "undefined") return;
    const syncSize = () => {
      const rect = el.getBoundingClientRect();
      if (rect.width > 0 && rect.height > 0) {
        setViewport({
          widthPx: Math.round(rect.width),
          heightPx: Math.round(rect.height),
        });
      }
    };
    syncSize();
    const observer = new ResizeObserver(syncSize);
    observer.observe(el);
    return () => observer.disconnect();
  }, [setViewport]);

  // 敷地境界の初回読込・変更時に敷地全体が中央に収まるよう自動フィット
  const siteBoundaryKey = JSON.stringify(viewModel.floorplan.site.boundary);
  useEffect(() => {
    if (viewport.widthPx <= 0 || viewport.heightPx <= 0) return;
    if (lastFittedSiteRef.current === siteBoundaryKey) return;
    lastFittedSiteRef.current = siteBoundaryKey;
    const fit = computeFitViewport(
      viewModel.floorplan.site.boundary,
      viewport.widthPx,
      viewport.heightPx,
    );
    if (fit.pxPerMm !== undefined) {
      setViewport(fit);
    }
  }, [
    siteBoundaryKey,
    setViewport,
    viewModel.floorplan.site.boundary,
    viewport.heightPx,
    viewport.widthPx,
  ]);

  // Escape キーで進行中のドラッグ・ゴーストを強制キャンセル
  useEffect(() => {
    const onKeyDown = (ev: KeyboardEvent) => {
      if (ev.key === "Escape" && drag.kind !== "none") {
        setDrag({ kind: "none" });
        setGhostPreview({ kind: "none" });
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [drag.kind, setGhostPreview]);

  const activeFloor: FloorViewDto | undefined =
    viewModel.floorplan.floors.find(
      (f) => f.id === viewModel.properties.active_floor_id,
    ) ?? viewModel.floorplan.floors[0];

  const pendingRunId = viewModel.pending_ai_diff?.run_id ?? null;
  useEffect(() => {
    setPreviewFloorId(null);
    setDiffPreviewMode("after");
  }, [pendingRunId, setPreviewFloorId, setDiffPreviewMode]);

  const effectivePreviewFloorId =
    (viewModel.pending_ai_diff && previewFloorId) || activeFloor?.id || null;
  const previewFloor: FloorViewDto | undefined = viewModel.pending_ai_diff
    ? viewModel.floorplan.floors.find((f) => f.id === effectivePreviewFloorId)
    : activeFloor;
  const displayFloor = previewFloor;

  const diffFloorTabs: { id: string; label: string }[] = (() => {
    if (!viewModel.pending_ai_diff) return [];
    const proposedNewFloors = viewModel.pending_ai_diff.operations
      .filter((op): op is Extract<typeof op, { op: "add_floor" }> => op.op === "add_floor")
      .map((op) => ({ id: op.floor.id, label: `${op.floor.name} (新規提案)` }));
    const touchedOtherFloors = viewModel.pending_ai_diff.operations.some(
      (op) => "floor_id" in op && op.floor_id !== activeFloor?.id,
    );
    if (proposedNewFloors.length === 0 && !touchedOtherFloors) return [];
    const existing = viewModel.floorplan.floors.map((f) => ({
      id: f.id,
      label: f.name,
    }));
    return [...existing, ...proposedNewFloors];
  })();

  const pitch = gridPitchMm(viewModel.properties.module_grid);
  const gridLines = computeGridLines(viewport, pitch);

  const clientToLocal = (clientX: number, clientY: number) => {
    const rect = svgRef.current?.getBoundingClientRect();
    if (rect && rect.width > 0 && rect.height > 0) {
      return {
        sx: ((clientX - rect.left) * viewport.widthPx) / rect.width,
        sy: ((clientY - rect.top) * viewport.heightPx) / rect.height,
      };
    }
    return {
      sx: clientX - (rect?.left ?? 0),
      sy: clientY - (rect?.top ?? 0),
    };
  };

  const clientToMmSnapped = (clientX: number, clientY: number): Point2 => {
    const { sx, sy } = clientToLocal(clientX, clientY);
    const raw = screenToMm(sx, sy, viewport);
    return snapMmToGrid(raw, viewModel.properties.module_grid, gridSnapEnabled);
  };

  const capturePointer = (pointerId: number) => {
    try {
      svgRef.current?.setPointerCapture?.(pointerId);
    } catch {
      // jsdom 等で未対応の場合は無視
    }
  };

  const releasePointer = (pointerId: number) => {
    try {
      if (svgRef.current?.hasPointerCapture?.(pointerId)) {
        svgRef.current.releasePointerCapture(pointerId);
      }
    } catch {
      // ignore
    }
  };

  const handleBackgroundPointerDown = (e: React.PointerEvent<SVGSVGElement>) => {
    if (!activeFloor) return;
    const mm = clientToMmSnapped(e.clientX, e.clientY);

    if (e.button === 1 || e.altKey || (e.button === 0 && activeTool === "select")) {
      capturePointer(e.pointerId);
      setDrag({
        kind: "pan",
        pointerId: e.pointerId,
        startClientX: e.clientX,
        startClientY: e.clientY,
        originCenter: viewport.centerMm,
      });
      return;
    }

    if (e.button !== 0) return;

    if (activeTool === "draw_wall") {
      capturePointer(e.pointerId);
      setDrag({ kind: "draw_wall", pointerId: e.pointerId, startMm: mm });
      setGhostPreview({ kind: "wall", start: mm, end: mm });
    } else if (activeTool === "draw_room") {
      capturePointer(e.pointerId);
      setDrag({ kind: "draw_room", pointerId: e.pointerId, startMm: mm });
      setGhostPreview({ kind: "room", start: mm, end: mm });
    } else if (activeTool === "place_stair") {
      if (viewModel.floorplan.floors.length < 2) {
        setStatusMessage(
          "2F が未作成のため STRUCT-003 エラーが発生し AI 提案がブロックされます。先に [+階追加] で 2F を作成してください。",
        );
        return;
      }
      capturePointer(e.pointerId);
      setDrag({ kind: "place_stair", pointerId: e.pointerId, startMm: mm });
      setGhostPreview({ kind: "stair", start: mm, end: mm });
    } else if (activeTool === "place_column") {
      onApplyHumanPatch(
        buildAddColumnWithPresetBatch(activeFloor.id, mm, columnPreset),
      );
    }
  };

  const handlePointerMove = (e: React.PointerEvent<SVGSVGElement>) => {
    if (drag.kind === "none") {
      if (activeTool === "place_opening" && activeFloor) {
        const mm = clientToMmSnapped(e.clientX, e.clientY);
        let bestWall: WallViewDto | null = null;
        let bestDist = 450;
        for (const w of activeFloor.walls) {
          const dx = w.end.x - w.start.x;
          const dy = w.end.y - w.start.y;
          const lenSq = dx * dx + dy * dy;
          if (lenSq <= 0) continue;
          const t = Math.max(
            0,
            Math.min(
              1,
              ((mm.x - w.start.x) * dx + (mm.y - w.start.y) * dy) / lenSq,
            ),
          );
          const px = w.start.x + t * dx;
          const py = w.start.y + t * dy;
          const dist = Math.hypot(mm.x - px, mm.y - py);
          if (dist < bestDist) {
            bestDist = dist;
            bestWall = w;
          }
        }
        if (bestWall) {
          const dx = bestWall.end.x - bestWall.start.x;
          const dy = bestWall.end.y - bestWall.start.y;
          const wallLen = Math.hypot(dx, dy);
          const openW =
            openingPreset === "double_door"
              ? 1600
              : openingPreset === "window" || openingPreset === "fixed_window"
                ? 1650
                : 800;
          const t =
            ((mm.x - bestWall.start.x) * dx + (mm.y - bestWall.start.y) * dy) /
            (wallLen * wallLen);
          const off = Math.max(
            0,
            Math.min(
              Math.round(t * wallLen - openW / 2),
              Math.max(0, Math.round(wallLen) - openW),
            ),
          );
          const ux = dx / wallLen;
          const uy = dy / wallLen;
          setHoverOpeningGhost({
            start: {
              x: Math.round(bestWall.start.x + ux * off),
              y: Math.round(bestWall.start.y + uy * off),
            },
            end: {
              x: Math.round(bestWall.start.x + ux * (off + openW)),
              y: Math.round(bestWall.start.y + uy * (off + openW)),
            },
          });
        } else if (hoverOpeningGhost) {
          setHoverOpeningGhost(null);
        }
      } else if (hoverOpeningGhost) {
        setHoverOpeningGhost(null);
      }
      return;
    }
    if (e.pointerId !== drag.pointerId) return;
    if (drag.kind === "pan") {
      const rect = svgRef.current?.getBoundingClientRect();
      const scaleX =
        rect && rect.width > 0 ? viewport.widthPx / rect.width : 1;
      const scaleY =
        rect && rect.height > 0 ? viewport.heightPx / rect.height : 1;
      const dxPx = (e.clientX - drag.startClientX) * scaleX;
      const dyPx = (e.clientY - drag.startClientY) * scaleY;
      setViewport({
        centerMm: {
          x: Math.round(drag.originCenter.x - dxPx / viewport.pxPerMm),
          y: Math.round(drag.originCenter.y + dyPx / viewport.pxPerMm),
        },
      });
      return;
    }

    const mm = clientToMmSnapped(e.clientX, e.clientY);
    if (drag.kind === "draw_wall") {
      setGhostPreview({ kind: "wall", start: drag.startMm, end: mm });
    } else if (drag.kind === "draw_room") {
      setGhostPreview({ kind: "room", start: drag.startMm, end: mm });
    } else if (drag.kind === "place_stair") {
      setGhostPreview({ kind: "stair", start: drag.startMm, end: mm });
    } else if (drag.kind === "move_room") {
      setGhostPreview({
        kind: "move_room",
        roomId: drag.room.id,
        deltaMm: { x: mm.x - drag.startMm.x, y: mm.y - drag.startMm.y },
      });
    } else if (drag.kind === "move_stair") {
      setGhostPreview({
        kind: "stair",
        start: {
          x: drag.stair.footprint[0].x + (mm.x - drag.startMm.x),
          y: drag.stair.footprint[0].y + (mm.y - drag.startMm.y),
        },
        end: {
          x: (drag.stair.footprint[2]?.x ?? drag.stair.footprint[0].x) + (mm.x - drag.startMm.x),
          y: (drag.stair.footprint[2]?.y ?? drag.stair.footprint[0].y) + (mm.y - drag.startMm.y),
        },
      });
    } else if (drag.kind === "resize_room") {
      setGhostPreview({
        kind: "resize_room",
        roomId: drag.room.id,
        polygon: buildRectPolygon(drag.fixedCornerMm, mm),
      });
    } else if (drag.kind === "resize_wall") {
      setGhostPreview({
        kind: "resize_wall",
        wallId: drag.wall.id,
        start: drag.endpoint === "start" ? mm : drag.wall.start,
        end: drag.endpoint === "end" ? mm : drag.wall.end,
      });
    }
  };

  const finishDrag = (e: React.PointerEvent<SVGSVGElement>, cancelled: boolean) => {
    if (drag.kind === "none" || e.pointerId !== drag.pointerId) return;
    releasePointer(drag.pointerId);

    if (!cancelled && activeFloor) {
      const mm = clientToMmSnapped(e.clientX, e.clientY);
      if (drag.kind === "draw_wall") {
        if (mm.x !== drag.startMm.x || mm.y !== drag.startMm.y) {
          onApplyHumanPatch(
            buildAddWallWithPresetBatch(
              activeFloor.id,
              drag.startMm,
              mm,
              activeFloor.floor_height_mm,
              wallPreset,
            ),
          );
        }
      } else if (drag.kind === "draw_room") {
        if (mm.x !== drag.startMm.x && mm.y !== drag.startMm.y) {
          onApplyHumanPatch(
            buildAddRoomWithWallsBatch(
              activeFloor.id,
              drag.startMm,
              mm,
              roomPreset,
              activeFloor.floor_height_mm,
              activeFloor.walls,
              includeWallsOnRoomDraw,
            ),
          );
        }
      } else if (drag.kind === "place_stair") {
        if (
          mm.x !== drag.startMm.x &&
          mm.y !== drag.startMm.y &&
          viewModel.floorplan.floors.length >= 2
        ) {
          const sorted = [...viewModel.floorplan.floors].sort(
            (a, b) => a.floor_index - b.floor_index,
          );
          const curIdx = sorted.findIndex((f) => f.id === activeFloor.id);
          const nextFloor =
            sorted[curIdx + 1] ??
            sorted.find((f) => f.id !== activeFloor.id);
          if (nextFloor) {
            onApplyHumanPatch(
              buildAddStairBatch(
                activeFloor.id,
                drag.startMm,
                mm,
                stairPreset.kind,
                nextFloor.id,
                stairPreset.createVoidOnToFloor,
                {
                  cornerStyle: stairPreset.cornerStyle,
                  entrySide: stairPreset.entrySide,
                  turnDirection: stairPreset.turnDirection,
                  floorHeightMm: activeFloor.floor_height_mm,
                },
              ),
            );
          }
        }
      } else if (drag.kind === "move_stair") {
        const delta = { x: mm.x - drag.startMm.x, y: mm.y - drag.startMm.y };
        if (delta.x !== 0 || delta.y !== 0) {
          const res = buildMoveStairWithVoidBatch(
            activeFloor.id,
            drag.stair,
            delta,
            viewModel.floorplan.floors,
          );
          if (res.ok) {
            onApplyHumanPatch(res.batch);
          } else {
            setStatusMessage(res.reason);
          }
        }
      } else if (drag.kind === "move_room") {
        const delta = { x: mm.x - drag.startMm.x, y: mm.y - drag.startMm.y };
        if (delta.x !== 0 || delta.y !== 0) {
          const selectedProps = viewModel.properties.selected_properties;
          const fullRoom =
            selectedProps?.kind === "room" &&
            selectedProps.room.id === drag.room.id
              ? selectedProps.room
              : drag.room;
          onApplyHumanPatch(buildMoveRoomBatch(activeFloor.id, fullRoom, delta));
        }
      } else if (drag.kind === "resize_room") {
        if (
          mm.x !== drag.fixedCornerMm.x &&
          mm.y !== drag.fixedCornerMm.y
        ) {
          const selectedProps = viewModel.properties.selected_properties;
          const fullRoom =
            selectedProps?.kind === "room" &&
            selectedProps.room.id === drag.room.id
              ? selectedProps.room
              : drag.room;
          onApplyHumanPatch(
            buildResizeRoomBatch(
              activeFloor.id,
              fullRoom,
              buildRectPolygon(drag.fixedCornerMm, mm),
            ),
          );
        }
      } else if (drag.kind === "resize_wall") {
        const newStart =
          drag.endpoint === "start" ? mm : drag.wall.start;
        const newEnd = drag.endpoint === "end" ? mm : drag.wall.end;
        if (
          (newStart.x !== drag.wall.start.x ||
            newStart.y !== drag.wall.start.y ||
            newEnd.x !== drag.wall.end.x ||
            newEnd.y !== drag.wall.end.y) &&
          (newStart.x !== newEnd.x || newStart.y !== newEnd.y)
        ) {
          onApplyHumanPatch(
            buildUpdateWallEndpointsBatch(
              activeFloor.id,
              drag.wall,
              newStart,
              newEnd,
            ),
          );
        }
      }
    }

    setDrag({ kind: "none" });
    setGhostPreview({ kind: "none" });
  };

  const handleWheel = (e: React.WheelEvent<SVGSVGElement>) => {
    const factor = e.deltaY < 0 ? 1.12 : 0.89;
    const nextPxPerMm = Math.min(0.25, Math.max(0.01, viewport.pxPerMm * factor));
    setViewport({ pxPerMm: nextPxPerMm });
  };

  const sitePoints = viewModel.floorplan.site.boundary
    .map((p) => {
      const s = mmToScreen(p, viewport);
      return `${s.sx},${s.sy}`;
    })
    .join(" ");

  const selection = viewModel.properties.selection;

  return (
    <div ref={wrapperRef} className="floorplan-svg-wrapper">
      <svg
        ref={svgRef}
        data-testid="floorplan-svg"
        className="floorplan-svg"
        viewBox={`0 0 ${viewport.widthPx} ${viewport.heightPx}`}
        onPointerDown={handleBackgroundPointerDown}
        onPointerMove={handlePointerMove}
        onPointerUp={(e) => finishDrag(e, false)}
        onPointerCancel={(e) => finishDrag(e, true)}
        onWheel={handleWheel}
      >
        <defs>
          <pattern
            id="void-hatch"
            width="8"
            height="8"
            patternTransform="rotate(45 0 0)"
            patternUnits="userSpaceOnUse"
          >
            <line x1="0" y1="0" x2="0" y2="8" stroke="#64748b" strokeWidth="1" />
          </pattern>
          <marker
            id="ai-move-arrow"
            markerWidth="8"
            markerHeight="8"
            refX="6"
            refY="3"
            orient="auto"
          >
            <polygon points="0 0, 6 3, 0 6" fill="#3b82f6" />
          </marker>
        </defs>

        {/* Layer 1: 背景グリッド */}
        <g data-layer="grid">
          {gridLines.verticals.map((v) => (
            <line
              key={`vx-${v.mm}`}
              x1={v.sx}
              y1={0}
              x2={v.sx}
              y2={viewport.heightPx}
              stroke={v.major ? "#2c323c" : "#21252d"}
              strokeWidth={1}
            />
          ))}
          {gridLines.horizontals.map((h) => (
            <line
              key={`hy-${h.mm}`}
              x1={0}
              y1={h.sy}
              x2={viewport.widthPx}
              y2={h.sy}
              stroke={h.major ? "#2c323c" : "#21252d"}
              strokeWidth={1}
            />
          ))}
        </g>

        {/* Layer 2: 敷地・方位・接道 */}
        <g data-layer="site">
          {sitePoints && (
            <polygon
              points={sitePoints}
              fill="none"
              stroke="#64748b"
              strokeWidth={1.5}
              strokeDasharray="6 4"
            />
          )}
          {viewModel.floorplan.site.road_edges.map((edge, idx) => {
            const boundary = viewModel.floorplan.site.boundary;
            const a = boundary[edge.edge_index];
            const b = boundary[(edge.edge_index + 1) % boundary.length];
            if (!a || !b) return null;
            const sa = mmToScreen(a, viewport);
            const sb = mmToScreen(b, viewport);
            return (
              <line
                key={`road-${idx}`}
                x1={sa.sx}
                y1={sa.sy}
                x2={sb.sx}
                y2={sb.sy}
                stroke="#f59e0b"
                strokeWidth={3}
                strokeOpacity={0.7}
              />
            );
          })}
          {/* 真北コンパス */}
          <g
            transform={`translate(${viewport.widthPx - 44}, 44) rotate(${viewModel.floorplan.site.north_azimuth_deg})`}
          >
            <circle r={18} fill="#1e293b" stroke="#64748b" />
            <polygon points="0,-13 5,5 0,2 -5,5" fill="#ef4444" />
            <text
              x={0}
              y={14}
              textAnchor="middle"
              fontSize={9}
              fill="#e2e8f0"
            >
              N
            </text>
          </g>
        </g>

        {/* Layer 2.5: 下階透かし（オニオンスキン） */}
        {showUnderlay &&
          displayFloor &&
          displayFloor.floor_index > 1 &&
          (() => {
            const lowerFloor = viewModel.floorplan.floors.find(
              (f) => f.floor_index === displayFloor.floor_index - 1,
            );
            if (!lowerFloor) return null;
            return (
              <g data-layer="underlay" opacity={0.28} pointerEvents="none">
                {lowerFloor.rooms
                  .filter((r) =>
                    ["bathroom", "toilet", "washroom", "kitchen"].includes(
                      r.kind,
                    ),
                  )
                  .map((r) => (
                    <polygon
                      key={`ul-wet-${r.id}`}
                      points={r.polygon
                        .map((p) => {
                          const s = mmToScreen(p, viewport);
                          return `${s.sx},${s.sy}`;
                        })
                        .join(" ")}
                      fill="#38bdf8"
                      stroke="#94a3b8"
                      strokeDasharray="4 3"
                    />
                  ))}
                {lowerFloor.walls
                  .filter((w) => w.role === "exterior" || w.is_load_bearing)
                  .map((w) => {
                    const a = mmToScreen(w.start, viewport);
                    const b = mmToScreen(w.end, viewport);
                    return (
                      <line
                        key={`ul-wall-${w.id}`}
                        x1={a.sx}
                        y1={a.sy}
                        x2={b.sx}
                        y2={b.sy}
                        stroke="#cbd5e1"
                        strokeWidth={3}
                        strokeDasharray="6 4"
                      />
                    );
                  })}
                {lowerFloor.stairs.map((st) => (
                  <polygon
                    key={`ul-stair-${st.id}`}
                    points={st.footprint
                      .map((p) => {
                        const s = mmToScreen(p, viewport);
                        return `${s.sx},${s.sy}`;
                      })
                      .join(" ")}
                    fill="none"
                    stroke="#c084fc"
                    strokeWidth={1.5}
                    strokeDasharray="4 3"
                  />
                ))}
              </g>
            );
          })()}

        {/* Layer 3: 部屋 */}
        <g data-layer="rooms">
          {(() => {
            const voidPolys =
              displayFloor?.rooms
                .filter((r) => r.is_void)
                .map((r) => r.polygon) ?? [];
            return displayFloor?.rooms.map((room) => {
              const pts = room.polygon
                .map((p) => {
                  const s = mmToScreen(p, viewport);
                  return `${s.sx},${s.sy}`;
                })
                .join(" ");
              const center = mmToScreen(
                safeRoomLabelPointMm(room.polygon, room.is_void, voidPolys),
                viewport,
              );
              const isSelected =
                selection.kind === "room" && selection.id === room.id;
              const isHighlighted = highlightedTargetId === room.id;

              return (
                <g
                  key={room.id}
                  onPointerDown={(e) => {
                    if (activeTool !== "select" || e.button !== 0 || e.altKey) {
                      return;
                    }
                    e.stopPropagation();
                    onSelectElement({ kind: "room", id: room.id });
                    if (!room.is_locked) {
                      capturePointer(e.pointerId);
                      const mm = clientToMmSnapped(e.clientX, e.clientY);
                      setDrag({
                        kind: "move_room",
                        pointerId: e.pointerId,
                        room,
                        startMm: mm,
                      });
                    }
                  }}
                >
                  <polygon
                    points={pts}
                    fill={
                      room.is_void
                        ? "url(#void-hatch)"
                        : isSelected
                          ? "rgba(59, 130, 246, 0.32)"
                          : "rgba(56, 189, 248, 0.16)"
                    }
                    stroke={
                      isHighlighted
                        ? "#ef4444"
                        : isSelected
                          ? "#60a5fa"
                          : "#38bdf8"
                    }
                    strokeWidth={isSelected || isHighlighted ? 2.5 : 1}
                  />
                  <text
                    x={center.sx}
                    y={center.sy}
                    textAnchor="middle"
                    fill="#e2e8f0"
                    fontSize={12}
                  >
                    {room.name}
                    {room.is_locked ? " 🔒" : ""}
                  </text>
                  <text
                    x={center.sx}
                    y={center.sy + 14}
                    textAnchor="middle"
                    fill="#94a3b8"
                    fontSize={10}
                  >
                    {formatArea(
                      polygonAreaM2(room.polygon),
                      areaUnit,
                      viewModel.properties.module_grid,
                    )}
                  </text>
                </g>
              );
            });
          })()}
        </g>

        {/* Layer 3.5: 家具スケール視覚ガイド（スコア非連動・控えめ破線） */}
        {showFurnitureGuides && (displayFloor?.furniture_guides ?? []).length > 0 && (
          <g data-layer="furniture-guides" pointerEvents="none" opacity={0.45}>
            {(displayFloor?.furniture_guides ?? []).map((g, idx) => {
              const pts = g.polygon
                .map((p) => {
                  const s = mmToScreen(p, viewport);
                  return `${s.sx},${s.sy}`;
                })
                .join(" ");
              const cx =
                g.polygon.reduce((acc, p) => acc + mmToScreen(p, viewport).sx, 0) /
                Math.max(1, g.polygon.length);
              const cy =
                g.polygon.reduce((acc, p) => acc + mmToScreen(p, viewport).sy, 0) /
                Math.max(1, g.polygon.length);
              return (
                <g key={`furn-${g.room_id}-${g.kind}-${idx}`}>
                  <polygon
                    points={pts}
                    fill="rgba(148, 163, 184, 0.08)"
                    stroke="#94a3b8"
                    strokeWidth={1}
                    strokeDasharray="4 3"
                  />
                  <text
                    x={cx}
                    y={cy}
                    textAnchor="middle"
                    dominantBaseline="central"
                    fill="#94a3b8"
                    fontSize={9}
                  >
                    {g.label}
                  </text>
                </g>
              );
            })}
          </g>
        )}

        {/* Layer 3.5: 主要住宅設備シンボル */}
        {showFixtures && (displayFloor?.fixtures ?? []).length > 0 && (
          <g data-layer="fixtures">
            {(displayFloor?.fixtures ?? []).map((fx) => {
              const pts = fx.polygon
                .map((p) => {
                  const s = mmToScreen(p, viewport);
                  return `${s.sx},${s.sy}`;
                })
                .join(" ");
              const sPts = fx.polygon.map((p) => mmToScreen(p, viewport));
              const minX = Math.min(...sPts.map((p) => p.sx));
              const maxX = Math.max(...sPts.map((p) => p.sx));
              const minY = Math.min(...sPts.map((p) => p.sy));
              const maxY = Math.max(...sPts.map((p) => p.sy));
              const w = Math.max(4, maxX - minX);
              const h = Math.max(4, maxY - minY);
              const cx = (minX + maxX) / 2;
              const cy = (minY + maxY) / 2;
              const isSelected =
                viewModel.properties.selection.kind === "fixture" &&
                viewModel.properties.selection.id === fx.id;
              const stroke = isSelected ? "#3b82f6" : fx.is_auto_placed ? "#64748b" : "#cbd5e1";
              const fill = isSelected
                ? "rgba(59, 130, 246, 0.22)"
                : fx.spec.kind === "kitchen"
                  ? "rgba(251, 191, 36, 0.14)"
                  : fx.spec.kind === "bathtub"
                    ? "rgba(56, 189, 248, 0.18)"
                    : "rgba(148, 163, 184, 0.16)";
              return (
                <g
                  key={fx.id}
                  data-fixture-id={fx.id}
                  data-fixture-kind={fx.spec.kind}
                  style={{ cursor: "pointer" }}
                  onClick={(ev) => {
                    ev.stopPropagation();
                    onSelectElement({ kind: "fixture", id: fx.id });
                  }}
                >
                  {(fx.secondary_polygons ?? []).map((sp, sIdx) => (
                    <polygon
                      key={`sec-${sIdx}`}
                      points={sp
                        .map((p) => {
                          const s = mmToScreen(p, viewport);
                          return `${s.sx},${s.sy}`;
                        })
                        .join(" ")}
                      fill={fill}
                      stroke={stroke}
                      strokeWidth={1.1}
                      strokeDasharray={fx.is_auto_placed ? "3 2" : undefined}
                    />
                  ))}
                  <polygon
                    points={pts}
                    fill={fill}
                    stroke={stroke}
                    strokeWidth={isSelected ? 2 : 1.3}
                    strokeDasharray={fx.is_auto_placed ? "3 2" : undefined}
                  />
                  {fx.spec.kind === "kitchen" && (
                    <g pointerEvents="none">
                      <rect
                        x={minX + w * 0.12}
                        y={minY + h * 0.2}
                        width={w * 0.26}
                        height={h * 0.55}
                        rx={2}
                        fill="none"
                        stroke={stroke}
                        strokeWidth={0.9}
                      />
                      <circle cx={minX + w * 0.72} cy={minY + h * 0.35} r={Math.max(1.8, Math.min(w, h) * 0.12)} fill="none" stroke={stroke} strokeWidth={0.9} />
                      <circle cx={minX + w * 0.84} cy={minY + h * 0.52} r={Math.max(1.6, Math.min(w, h) * 0.1)} fill="none" stroke={stroke} strokeWidth={0.9} />
                      <circle cx={minX + w * 0.72} cy={minY + h * 0.68} r={Math.max(1.6, Math.min(w, h) * 0.1)} fill="none" stroke={stroke} strokeWidth={0.9} />
                    </g>
                  )}
                  {fx.spec.kind === "toilet" && (
                    <g pointerEvents="none">
                      {fx.spec.style === "tanked" && (
                        <rect
                          x={minX + w * 0.12}
                          y={minY + h * 0.08}
                          width={w * 0.76}
                          height={h * 0.24}
                          rx={1}
                          fill={fill}
                          stroke={stroke}
                          strokeWidth={0.9}
                        />
                      )}
                      <ellipse
                        cx={cx}
                        cy={fx.spec.style === "tanked" ? minY + h * 0.64 : cy}
                        rx={w * 0.34}
                        ry={fx.spec.style === "tanked" ? h * 0.28 : h * 0.38}
                        fill="none"
                        stroke={stroke}
                        strokeWidth={1}
                      />
                    </g>
                  )}
                  {fx.spec.kind === "vanity" && (
                    <ellipse
                      pointerEvents="none"
                      cx={cx}
                      cy={cy}
                      rx={w * 0.28}
                      ry={h * 0.28}
                      fill="none"
                      stroke={stroke}
                      strokeWidth={0.9}
                    />
                  )}
                  {fx.spec.kind === "washing_machine" && (
                    <g pointerEvents="none">
                      <circle
                        cx={cx}
                        cy={cy}
                        r={Math.min(w, h) * 0.32}
                        fill="none"
                        stroke={stroke}
                        strokeWidth={0.9}
                        strokeDasharray={fx.spec.is_drum_type ? "3 2" : undefined}
                      />
                      <text
                        x={cx}
                        y={cy}
                        textAnchor="middle"
                        dominantBaseline="central"
                        fill={stroke}
                        fontSize={8}
                      >
                        W
                      </text>
                    </g>
                  )}
                  {fx.spec.kind === "bathtub" && (
                    <rect
                      pointerEvents="none"
                      x={minX + w * 0.1}
                      y={minY + h * 0.12}
                      width={w * 0.8}
                      height={h * 0.76}
                      rx={4}
                      fill="none"
                      stroke={stroke}
                      strokeWidth={1}
                    />
                  )}
                </g>
              );
            })}
          </g>
        )}

        {/* Layer 4: 階段（下階投影 incoming_stairs -> 当該階 stairs） */}
        <g data-layer="stairs">
          {(displayFloor?.incoming_stairs ?? []).map((inc) => {
            const pts = inc.footprint
              .map((p) => {
                const s = mmToScreen(p, viewport);
                return `${s.sx},${s.sy}`;
              })
              .join(" ");
            const isSelected =
              selection.kind === "stair" && selection.id === inc.id;
            const g = inc.geometry;
            const dnPos = mmToScreen(g.dn_label_pos, viewport);
            const pathStr = g.walk_path
              .slice()
              .reverse()
              .map((p, i) => {
                const s = mmToScreen(p, viewport);
                return `${i === 0 ? "M" : "L"} ${s.sx} ${s.sy}`;
              })
              .join(" ");
            return (
              <g
                key={`inc-${inc.id}`}
                data-testid={`incoming-stair-${inc.id}`}
                onPointerDown={(e) => {
                  if (activeTool !== "select" || e.button !== 0 || e.altKey) {
                    return;
                  }
                  e.stopPropagation();
                  onSelectElement({ kind: "stair", id: inc.id });
                }}
              >
                <polygon
                  points={pts}
                  fill="rgba(148, 163, 184, 0.14)"
                  stroke={isSelected ? "#60a5fa" : "#94a3b8"}
                  strokeWidth={isSelected ? 2 : 1.2}
                />
                {g.landing_polygons.map((lp, idx) => (
                  <polygon
                    key={`inc-land-${idx}`}
                    points={lp
                      .map((p) => {
                        const s = mmToScreen(p, viewport);
                        return `${s.sx},${s.sy}`;
                      })
                      .join(" ")}
                    fill="rgba(148, 163, 184, 0.2)"
                    stroke="#64748b"
                    strokeWidth={0.8}
                  />
                ))}
                {g.tread_lines.map((tl, idx) => {
                  const a = mmToScreen(tl.segment.start, viewport);
                  const b = mmToScreen(tl.segment.end, viewport);
                  return (
                    <line
                      key={`inc-tread-${idx}`}
                      x1={a.sx}
                      y1={a.sy}
                      x2={b.sx}
                      y2={b.sy}
                      stroke="#cbd5e1"
                      strokeWidth={1}
                    />
                  );
                })}
                {g.center_divider &&
                  (() => {
                    const a = mmToScreen(g.center_divider.start, viewport);
                    const b = mmToScreen(g.center_divider.end, viewport);
                    return (
                      <line
                        x1={a.sx}
                        y1={a.sy}
                        x2={b.sx}
                        y2={b.sy}
                        stroke="#e2e8f0"
                        strokeWidth={2}
                      />
                    );
                  })()}
                {g.upper_guardrail_edges.map((ge, idx) => {
                  const a = mmToScreen(ge.start, viewport);
                  const b = mmToScreen(ge.end, viewport);
                  return (
                    <line
                      key={`inc-rail-${idx}`}
                      x1={a.sx}
                      y1={a.sy}
                      x2={b.sx}
                      y2={b.sy}
                      stroke="#f59e0b"
                      strokeWidth={2}
                    />
                  );
                })}
                {pathStr && (
                  <path
                    d={pathStr}
                    fill="none"
                    stroke="#94a3b8"
                    strokeWidth={1.2}
                    markerEnd="url(#ai-move-arrow)"
                  />
                )}
                <text
                  x={dnPos.sx}
                  y={dnPos.sy}
                  textAnchor="middle"
                  fill="#e2e8f0"
                  fontSize={9}
                  fontWeight={600}
                >
                  DN
                </text>
              </g>
            );
          })}

          {displayFloor?.stairs.map((stair) => {
            const pts = stair.footprint
              .map((p) => {
                const s = mmToScreen(p, viewport);
                return `${s.sx},${s.sy}`;
              })
              .join(" ");
            const isSelected =
              selection.kind === "stair" && selection.id === stair.id;
            const isHighlighted = highlightedTargetId === stair.id;
            const g = stair.geometry;
            const center = mmToScreen(polygonCenterMm(stair.footprint), viewport);
            const upPos = g ? mmToScreen(g.up_label_pos, viewport) : center;
            const lowerPath = g
              ? g.lower_walk_path
                  .map((p, i) => {
                    const s = mmToScreen(p, viewport);
                    return `${i === 0 ? "M" : "L"} ${s.sx} ${s.sy}`;
                  })
                  .join(" ")
              : "";
            return (
              <g
                key={stair.id}
                data-testid={`stair-${stair.id}`}
                onPointerDown={(e) => {
                  if (activeTool !== "select" || e.button !== 0 || e.altKey) {
                    return;
                  }
                  e.stopPropagation();
                  onSelectElement({ kind: "stair", id: stair.id });
                  if (!stair.is_locked) {
                    capturePointer(e.pointerId);
                    const mm = clientToMmSnapped(e.clientX, e.clientY);
                    setDrag({
                      kind: "move_stair",
                      pointerId: e.pointerId,
                      stair,
                      startMm: mm,
                    });
                  }
                }}
              >
                <polygon
                  points={pts}
                  fill="rgba(168, 85, 247, 0.16)"
                  stroke={
                    isHighlighted
                      ? "#ef4444"
                      : isSelected
                        ? "#60a5fa"
                        : "#c084fc"
                  }
                  strokeWidth={isSelected || isHighlighted ? 2.5 : 1.5}
                />
                {g?.landing_polygons.map((lp, idx) => (
                  <polygon
                    key={`land-${idx}`}
                    points={lp
                      .map((p) => {
                        const s = mmToScreen(p, viewport);
                        return `${s.sx},${s.sy}`;
                      })
                      .join(" ")}
                    fill="rgba(192, 132, 252, 0.22)"
                    stroke="#a855f7"
                    strokeWidth={0.8}
                  />
                ))}
                {g?.tread_lines.map((tl, idx) => {
                  const a = mmToScreen(tl.segment.start, viewport);
                  const b = mmToScreen(tl.segment.end, viewport);
                  return (
                    <line
                      key={`tread-${idx}`}
                      x1={a.sx}
                      y1={a.sy}
                      x2={b.sx}
                      y2={b.sy}
                      stroke="#e9d5ff"
                      strokeWidth={1}
                      strokeDasharray={tl.is_above_cut ? "3 2" : undefined}
                    />
                  );
                })}
                {g?.center_divider &&
                  (() => {
                    const a = mmToScreen(g.center_divider.start, viewport);
                    const b = mmToScreen(g.center_divider.end, viewport);
                    return (
                      <line
                        x1={a.sx}
                        y1={a.sy}
                        x2={b.sx}
                        y2={b.sy}
                        stroke="#c084fc"
                        strokeWidth={2}
                      />
                    );
                  })()}
                {g?.cut_line &&
                  (() => {
                    const a = mmToScreen(g.cut_line.start, viewport);
                    const b = mmToScreen(g.cut_line.end, viewport);
                    return (
                      <>
                        <line
                          x1={a.sx}
                          y1={a.sy}
                          x2={b.sx}
                          y2={b.sy}
                          stroke="#f8fafc"
                          strokeWidth={1.4}
                        />
                        <line
                          x1={a.sx + 2}
                          y1={a.sy + 2}
                          x2={b.sx + 2}
                          y2={b.sy + 2}
                          stroke="#f8fafc"
                          strokeWidth={1.0}
                        />
                      </>
                    );
                  })()}
                {lowerPath && (
                  <path
                    d={lowerPath}
                    fill="none"
                    stroke="#d8b4fe"
                    strokeWidth={1.3}
                    markerEnd="url(#ai-move-arrow)"
                  />
                )}
                <text
                  x={upPos.sx}
                  y={upPos.sy}
                  textAnchor="middle"
                  fill="#f3e8ff"
                  fontSize={9}
                  fontWeight={700}
                >
                  UP{stair.is_locked ? " 🔒" : ""}
                </text>
                <text
                  x={center.sx}
                  y={center.sy + 14}
                  textAnchor="middle"
                  fill="#c4b5fd"
                  fontSize={8}
                >
                  {stair.step_count}段
                </text>
              </g>
            );
          })}
        </g>

        {/* Layer 5: 壁・柱 */}
        <g data-layer="walls-columns">
          {displayFloor?.walls.map((wall: WallViewDto) => {
            const a = mmToScreen(wall.start, viewport);
            const b = mmToScreen(wall.end, viewport);
            const strokeWidthPx = Math.max(
              3,
              wall.thickness_mm * viewport.pxPerMm,
            );
            const isSelected =
              selection.kind === "wall" && selection.id === wall.id;
            const isHighlighted = highlightedTargetId === wall.id;

            return (
              <line
                key={wall.id}
                x1={a.sx}
                y1={a.sy}
                x2={b.sx}
                y2={b.sy}
                stroke={
                  isHighlighted
                    ? "#ef4444"
                    : isSelected
                      ? "#60a5fa"
                      : wall.is_load_bearing
                        ? "#f8fafc"
                        : "#94a3b8"
                }
                strokeWidth={strokeWidthPx}
                strokeLinecap="square"
                onPointerDown={(e) => {
                  if (e.button !== 0 || e.altKey) return;
                  if (activeTool === "place_opening") {
                    e.stopPropagation();
                    const mm = clientToMmSnapped(e.clientX, e.clientY);
                    onApplyHumanPatch(
                      buildAddOpeningWithPresetBatch(
                        activeFloor.id,
                        wall,
                        mm,
                        openingPreset,
                      ),
                    );
                    return;
                  }
                  if (activeTool === "select") {
                    e.stopPropagation();
                    onSelectElement({ kind: "wall", id: wall.id });
                  }
                }}
              />
            );
          })}

          {displayFloor?.columns.map((col) => {
            const c = mmToScreen(col.position, viewport);
            const wPx = Math.max(6, col.width_mm * viewport.pxPerMm);
            const dPx = Math.max(6, col.depth_mm * viewport.pxPerMm);
            return (
              <g
                key={col.id}
                onPointerDown={(e) => {
                  if (activeTool !== "select" || e.button !== 0 || e.altKey) {
                    return;
                  }
                  e.stopPropagation();
                  onSelectElement({ kind: "column", id: col.id });
                }}
              >
                <rect
                  x={c.sx - wPx / 2}
                  y={c.sy - dPx / 2}
                  width={wPx}
                  height={dPx}
                  fill="#fbbf24"
                  stroke="#78350f"
                  strokeWidth={1.5}
                />
                {col.kind === "through" && (
                  <rect
                    x={c.sx - wPx / 4}
                    y={c.sy - dPx / 4}
                    width={wPx / 2}
                    height={dPx / 2}
                    fill="none"
                    stroke="#78350f"
                    strokeWidth={1}
                  />
                )}
              </g>
            );
          })}
        </g>

        {/* Layer 6: 建具（壁欠き込み + 開口7種意味分類） */}
        <g data-layer="openings">
          {displayFloor?.openings.map((opening) => {
            const s = mmToScreen(opening.start, viewport);
            const e = mmToScreen(opening.end, viewport);
            const dx = e.sx - s.sx;
            const dy = e.sy - s.sy;
            const len = Math.hypot(dx, dy) || 1;
            const nx = -dy / len;
            const ny = dx / len;
            const role =
              opening.semantic_role ??
              (opening.kind === "fixed_window"
                ? "fixed_window"
                : opening.kind === "window"
                  ? opening.sill_height_mm <= 100 && opening.height_mm >= 1800
                    ? "sweep_window"
                    : opening.sill_height_mm >= 1500
                      ? "high_side_window"
                      : "waist_window"
                  : opening.wall_role === "exterior"
                    ? "service_door"
                    : "interior_door");
            const isWindow =
              role === "fixed_window" ||
              role === "sweep_window" ||
              role === "high_side_window" ||
              role === "waist_window";
            const isSelected =
              selection.kind === "opening" && selection.id === opening.id;
            const isHighlighted = highlightedTargetId === opening.id;
            const strokeColor = isHighlighted
              ? "#ef4444"
              : isSelected
                ? "#60a5fa"
                : role === "entrance_door"
                  ? "#f59e0b"
                  : isWindow
                    ? "#38bdf8"
                    : "#fb923c";
            const wallThickPx = Math.max(
              5,
              (opening.wall_thickness_mm ?? 120) * viewport.pxPerMm,
            );
            const paths = !isWindow ? renderDoorPaths(opening, viewport) : [];
            const extNorm = opening.exterior_normal_x1000
              ? {
                  x: opening.exterior_normal_x1000.x / 1000,
                  y: -opening.exterior_normal_x1000.y / 1000,
                }
              : { x: nx, y: ny };
            const midX = (s.sx + e.sx) / 2;
            const midY = (s.sy + e.sy) / 2;

            return (
              <g
                key={opening.id}
                data-role={role}
                onPointerDown={(ev) => {
                  if (activeTool !== "select" || ev.button !== 0 || ev.altKey) {
                    return;
                  }
                  ev.stopPropagation();
                  onSelectElement({ kind: "opening", id: opening.id });
                }}
              >
                {/* 壁欠き込み（背景色抜き） */}
                <line
                  x1={s.sx}
                  y1={s.sy}
                  x2={e.sx}
                  y2={e.sy}
                  stroke="#0f172a"
                  strokeWidth={wallThickPx + 2}
                  strokeLinecap="butt"
                />
                {/* 両端枠（ジャム） */}
                <line
                  x1={s.sx - nx * (wallThickPx * 0.55)}
                  y1={s.sy - ny * (wallThickPx * 0.55)}
                  x2={s.sx + nx * (wallThickPx * 0.55)}
                  y2={s.sy + ny * (wallThickPx * 0.55)}
                  stroke={strokeColor}
                  strokeWidth={1.5}
                />
                <line
                  x1={e.sx - nx * (wallThickPx * 0.55)}
                  y1={e.sy - ny * (wallThickPx * 0.55)}
                  x2={e.sx + nx * (wallThickPx * 0.55)}
                  y2={e.sy + ny * (wallThickPx * 0.55)}
                  stroke={strokeColor}
                  strokeWidth={1.5}
                />
                {role === "fixed_window" && (
                  <line
                    x1={s.sx}
                    y1={s.sy}
                    x2={e.sx}
                    y2={e.sy}
                    stroke={strokeColor}
                    strokeWidth={3}
                  />
                )}
                {role === "sweep_window" && (
                  <>
                    <line
                      x1={s.sx + nx * 1.5}
                      y1={s.sy + ny * 1.5}
                      x2={midX + nx * 1.5}
                      y2={midY + ny * 1.5}
                      stroke={strokeColor}
                      strokeWidth={2}
                    />
                    <line
                      x1={midX - nx * 1.5}
                      y1={midY - ny * 1.5}
                      x2={e.sx - nx * 1.5}
                      y2={e.sy - ny * 1.5}
                      stroke={strokeColor}
                      strokeWidth={2}
                    />
                    <line
                      x1={s.sx + extNorm.x * 6}
                      y1={s.sy + extNorm.y * 6}
                      x2={e.sx + extNorm.x * 6}
                      y2={e.sy + extNorm.y * 6}
                      stroke={strokeColor}
                      strokeWidth={0.8}
                      strokeDasharray="2 2"
                    />
                  </>
                )}
                {role === "waist_window" && (
                  <>
                    <line
                      x1={s.sx + nx * 2}
                      y1={s.sy + ny * 2}
                      x2={e.sx + nx * 2}
                      y2={e.sy + ny * 2}
                      stroke={strokeColor}
                      strokeWidth={1.2}
                    />
                    <line
                      x1={s.sx - nx * 2}
                      y1={s.sy - ny * 2}
                      x2={e.sx - nx * 2}
                      y2={e.sy - ny * 2}
                      stroke={strokeColor}
                      strokeWidth={1.2}
                    />
                  </>
                )}
                {role === "high_side_window" && (
                  <>
                    <line
                      x1={s.sx}
                      y1={s.sy}
                      x2={e.sx}
                      y2={e.sy}
                      stroke={strokeColor}
                      strokeWidth={1.5}
                      strokeDasharray="4 2"
                    />
                    <text
                      x={midX + extNorm.x * 9}
                      y={midY + extNorm.y * 9}
                      textAnchor="middle"
                      fill={strokeColor}
                      fontSize={8}
                    >
                      H
                    </text>
                  </>
                )}
                {!isWindow && (
                  <>
                    <line
                      x1={s.sx}
                      y1={s.sy}
                      x2={e.sx}
                      y2={e.sy}
                      stroke={strokeColor}
                      strokeWidth={role === "entrance_door" ? 4.5 : 3}
                    />
                    {paths.map((d, idx) => (
                      <path
                        key={`${opening.id}-p-${idx}`}
                        d={d}
                        fill={
                          opening.kind === "sliding_door"
                            ? "none"
                            : role === "entrance_door"
                              ? "rgba(245, 158, 11, 0.18)"
                              : "rgba(251, 146, 60, 0.14)"
                        }
                        stroke={strokeColor}
                        strokeWidth={opening.kind === "sliding_door" ? 1.5 : 1}
                        strokeDasharray={
                          opening.kind === "sliding_door" ? undefined : "3 2"
                        }
                      />
                    ))}
                    {role === "entrance_door" && (
                      <>
                        <polygon
                          points={`${midX + extNorm.x * 4},${midY + extNorm.y * 4} ${midX + extNorm.x * 12 - (dx / len) * 5},${midY + extNorm.y * 12 - (dy / len) * 5} ${midX + extNorm.x * 12 + (dx / len) * 5},${midY + extNorm.y * 12 + (dy / len) * 5}`}
                          fill="#f59e0b"
                        />
                        <text
                          x={midX + extNorm.x * 22}
                          y={midY + extNorm.y * 22 + 3}
                          textAnchor="middle"
                          fill="#fbbf24"
                          fontSize={9}
                          fontWeight={700}
                        >
                          玄関
                        </text>
                      </>
                    )}
                    {role === "service_door" && (
                      <rect
                        x={midX + extNorm.x * 7 - 5}
                        y={midY + extNorm.y * 7 - 3}
                        width={10}
                        height={6}
                        fill="none"
                        stroke={strokeColor}
                        strokeWidth={1}
                      />
                    )}
                  </>
                )}
              </g>
            );
          })}
        </g>

        {/* Layer 6.5: 全館静的動線オーバーレイ */}
        {showCirculation &&
          displayFloor &&
          viewModel.floorplan.circulation && (
            <g data-layer="circulation" pointerEvents="none">
              {viewModel.floorplan.circulation.edges
                .filter((e) => e.floor_id === displayFloor.id)
                .map((e, idx) => {
                  const a = mmToScreen(e.from, viewport);
                  const b = mmToScreen(e.to, viewport);
                  const stroke =
                    e.kind === "exterior_door"
                      ? "#f59e0b"
                      : e.kind === "exterior_sweep_window"
                        ? "#38bdf8"
                        : e.kind === "stair_entry" || e.kind === "stair_exit"
                          ? "#a855f7"
                          : e.kind === "open_passage"
                            ? "#10b981"
                            : "#22c55e";
                  return (
                    <line
                      key={`circ-edge-${idx}`}
                      x1={a.sx}
                      y1={a.sy}
                      x2={b.sx}
                      y2={b.sy}
                      stroke={stroke}
                      strokeWidth={e.kind === "exterior_door" ? 3 : 2}
                      strokeDasharray={
                        e.kind === "exterior_sweep_window" ? "6 4" : undefined
                      }
                      opacity={0.85}
                    />
                  );
                })}
              {displayFloor.rooms
                .filter((r) =>
                  viewModel.floorplan.circulation!.unreachable_room_ids.includes(
                    r.id,
                  ),
                )
                .map((r) => {
                  const pts = r.polygon
                    .map((p) => {
                      const sp = mmToScreen(p, viewport);
                      return `${sp.sx},${sp.sy}`;
                    })
                    .join(" ");
                  return (
                    <polygon
                      key={`circ-unreach-${r.id}`}
                      points={pts}
                      fill="rgba(239, 68, 68, 0.14)"
                      stroke="#ef4444"
                      strokeWidth={2}
                      strokeDasharray="6 4"
                    />
                  );
                })}
              {viewModel.floorplan.circulation.blocked_points
                .filter((bp) => bp.floor_id === displayFloor.id)
                .map((bp, idx) => {
                  const sp = mmToScreen(bp.point, viewport);
                  return (
                    <g key={`circ-block-${idx}`} transform={`translate(${sp.sx},${sp.sy})`}>
                      <circle r={7} fill="#ef4444" opacity={0.9} />
                      <line x1={-3.5} y1={-3.5} x2={3.5} y2={3.5} stroke="#fff" strokeWidth={1.6} />
                      <line x1={3.5} y1={-3.5} x2={-3.5} y2={3.5} stroke="#fff" strokeWidth={1.6} />
                    </g>
                  );
                })}
            </g>
          )}

        {/* Layer 6.8: 外周寸法線 */}
        {showDimensions && (displayFloor?.outer_dimensions ?? []).length > 0 && (
          <g data-layer="outer-dimensions" pointerEvents="none">
            {(displayFloor?.outer_dimensions ?? []).map((dim, idx) => {
              const a = mmToScreen(dim.start, viewport);
              const b = mmToScreen(dim.end, viewport);
              const offPx = Math.max(18, dim.offset_mm * viewport.pxPerMm);
              const isShaku = viewModel.properties.module_grid.kind === "shaku910";
              const kenText = isShaku
                ? ` (${(dim.length_mm / 1820).toFixed(1)}間)`
                : "";
              const label = `${dim.length_mm.toLocaleString("ja-JP")}mm${kenText}`;
              let x1 = a.sx;
              let y1 = a.sy;
              let x2 = b.sx;
              let y2 = b.sy;
              if (dim.side_name === "south") {
                y1 += offPx;
                y2 += offPx;
              } else if (dim.side_name === "north") {
                y1 -= offPx;
                y2 -= offPx;
              } else if (dim.side_name === "west") {
                x1 -= offPx;
                x2 -= offPx;
              } else if (dim.side_name === "east") {
                x1 += offPx;
                x2 += offPx;
              }
              const mx = (x1 + x2) / 2;
              const my = (y1 + y2) / 2;
              return (
                <g key={`dim-${idx}`}>
                  <line
                    x1={x1}
                    y1={y1}
                    x2={x2}
                    y2={y2}
                    stroke="#64748b"
                    strokeWidth={1}
                  />
                  <line
                    x1={a.sx}
                    y1={a.sy}
                    x2={x1}
                    y2={y1}
                    stroke="#475569"
                    strokeWidth={0.7}
                    strokeDasharray="2 2"
                  />
                  <line
                    x1={b.sx}
                    y1={b.sy}
                    x2={x2}
                    y2={y2}
                    stroke="#475569"
                    strokeWidth={0.7}
                    strokeDasharray="2 2"
                  />
                  <text
                    x={mx}
                    y={dim.side_name === "south" ? my + 11 : my - 4}
                    textAnchor="middle"
                    fill="#94a3b8"
                    fontSize={9}
                  >
                    {label}
                  </text>
                </g>
              );
            })}
          </g>
        )}

        {/* Layer 7: ドラッグゴースト & ハイライト */}
        <g data-layer="overlay">
          {ghostPreview.kind === "wall" &&
            (() => {
              const s = mmToScreen(ghostPreview.start, viewport);
              const e = mmToScreen(ghostPreview.end, viewport);
              const lenMm = Math.round(
                Math.hypot(
                  ghostPreview.end.x - ghostPreview.start.x,
                  ghostPreview.end.y - ghostPreview.start.y,
                ),
              );
              return (
                <>
                  <line
                    x1={s.sx}
                    y1={s.sy}
                    x2={e.sx}
                    y2={e.sy}
                    stroke="#60a5fa"
                    strokeWidth={4}
                    strokeDasharray="5 3"
                  />
                  {lenMm > 0 && (
                    <text
                      x={(s.sx + e.sx) / 2}
                      y={(s.sy + e.sy) / 2 - 8}
                      textAnchor="middle"
                      fill="#93c5fd"
                      fontSize={11}
                    >
                      {lenMm} mm
                    </text>
                  )}
                </>
              );
            })()}

          {ghostPreview.kind === "room" &&
            (() => {
              const a = mmToScreen(ghostPreview.start, viewport);
              const b = mmToScreen(ghostPreview.end, viewport);
              const wMm = Math.abs(ghostPreview.end.x - ghostPreview.start.x);
              const dMm = Math.abs(ghostPreview.end.y - ghostPreview.start.y);
              const rx = Math.min(a.sx, b.sx);
              const ry = Math.min(a.sy, b.sy);
              const rw = Math.abs(b.sx - a.sx);
              const rh = Math.abs(b.sy - a.sy);
              return (
                <>
                  <rect
                    x={rx}
                    y={ry}
                    width={rw}
                    height={rh}
                    fill="rgba(59, 130, 246, 0.18)"
                    stroke="#60a5fa"
                    strokeDasharray="5 3"
                  />
                  {wMm > 0 && dMm > 0 && (
                    <text
                      x={rx + rw / 2}
                      y={ry - 6}
                      textAnchor="middle"
                      fill="#93c5fd"
                      fontSize={11}
                    >
                      {wMm} × {dMm} mm
                    </text>
                  )}
                </>
              );
            })()}

          {ghostPreview.kind === "stair" &&
            (() => {
              const a = mmToScreen(ghostPreview.start, viewport);
              const b = mmToScreen(ghostPreview.end, viewport);
              const wMm = Math.abs(ghostPreview.end.x - ghostPreview.start.x);
              const dMm = Math.abs(ghostPreview.end.y - ghostPreview.start.y);
              const rx = Math.min(a.sx, b.sx);
              const ry = Math.min(a.sy, b.sy);
              const rw = Math.abs(b.sx - a.sx);
              const rh = Math.abs(b.sy - a.sy);
              return (
                <>
                  <rect
                    x={rx}
                    y={ry}
                    width={rw}
                    height={rh}
                    fill="rgba(168, 85, 247, 0.22)"
                    stroke="#c084fc"
                    strokeDasharray="5 3"
                  />
                  {wMm > 0 && dMm > 0 && (
                    <text
                      x={rx + rw / 2}
                      y={ry - 6}
                      textAnchor="middle"
                      fill="#d8b4fe"
                      fontSize={11}
                    >
                      階段 {wMm} × {dMm} mm
                    </text>
                  )}
                </>
              );
            })()}

          {ghostPreview.kind === "resize_room" &&
            (() => {
              const pts = ghostPreview.polygon
                .map((p) => {
                  const s = mmToScreen(p, viewport);
                  return `${s.sx},${s.sy}`;
                })
                .join(" ");
              const bounds = rectCornersFromBounds(ghostPreview.polygon);
              const wMm = bounds[1].x - bounds[0].x;
              const dMm = bounds[2].y - bounds[0].y;
              const topLeft = mmToScreen(bounds[3], viewport);
              return (
                <>
                  <polygon
                    points={pts}
                    fill="rgba(59, 130, 246, 0.22)"
                    stroke="#60a5fa"
                    strokeDasharray="4 4"
                  />
                  <text
                    x={topLeft.sx}
                    y={topLeft.sy - 6}
                    fill="#93c5fd"
                    fontSize={11}
                  >
                    {wMm} × {dMm} mm
                  </text>
                </>
              );
            })()}

          {ghostPreview.kind === "resize_wall" &&
            (() => {
              const s = mmToScreen(ghostPreview.start, viewport);
              const e = mmToScreen(ghostPreview.end, viewport);
              const lenMm = Math.round(
                Math.hypot(
                  ghostPreview.end.x - ghostPreview.start.x,
                  ghostPreview.end.y - ghostPreview.start.y,
                ),
              );
              return (
                <>
                  <line
                    x1={s.sx}
                    y1={s.sy}
                    x2={e.sx}
                    y2={e.sy}
                    stroke="#60a5fa"
                    strokeWidth={4}
                    strokeDasharray="4 4"
                  />
                  <text
                    x={(s.sx + e.sx) / 2}
                    y={(s.sy + e.sy) / 2 - 8}
                    textAnchor="middle"
                    fill="#93c5fd"
                    fontSize={11}
                  >
                    {lenMm} mm
                  </text>
                </>
              );
            })()}

          {activeTool === "place_opening" &&
            hoverOpeningGhost &&
            (() => {
              const s = mmToScreen(hoverOpeningGhost.start, viewport);
              const e = mmToScreen(hoverOpeningGhost.end, viewport);
              return (
                <line
                  x1={s.sx}
                  y1={s.sy}
                  x2={e.sx}
                  y2={e.sy}
                  stroke="#fb923c"
                  strokeWidth={5}
                  strokeDasharray="3 2"
                  opacity={0.75}
                />
              );
            })()}

          {activeTool === "select" &&
            selection.kind === "room" &&
            activeFloor?.rooms
              .filter((r) => r.id === selection.id && !r.is_locked)
              .flatMap((room) => {
                const corners = rectCornersFromBounds(room.polygon);
                return corners.map((corner, idx) => {
                  const opposite = corners[(idx + 2) % 4];
                  const sc = mmToScreen(corner, viewport);
                  return (
                    <circle
                      key={`room-handle-${room.id}-${idx}`}
                      data-testid={`room-resize-handle-${idx}`}
                      cx={sc.sx}
                      cy={sc.sy}
                      r={5}
                      fill="#60a5fa"
                      stroke="#0f172a"
                      strokeWidth={1.5}
                      style={{ cursor: "nwse-resize" }}
                      onPointerDown={(e) => {
                        if (e.button !== 0 || e.altKey) return;
                        e.stopPropagation();
                        capturePointer(e.pointerId);
                        setDrag({
                          kind: "resize_room",
                          pointerId: e.pointerId,
                          room,
                          fixedCornerMm: opposite,
                        });
                      }}
                    />
                  );
                });
              })}

          {activeTool === "select" &&
            selection.kind === "wall" &&
            activeFloor?.walls
              .filter((w) => w.id === selection.id && !w.is_locked)
              .flatMap((wall) => {
                const sa = mmToScreen(wall.start, viewport);
                const sb = mmToScreen(wall.end, viewport);
                return (
                  [
                    ["start", sa] as const,
                    ["end", sb] as const,
                  ] as const
                ).map(([endpoint, pt]) => (
                  <circle
                    key={`wall-handle-${wall.id}-${endpoint}`}
                    data-testid={`wall-resize-handle-${endpoint}`}
                    cx={pt.sx}
                    cy={pt.sy}
                    r={5}
                    fill="#60a5fa"
                    stroke="#0f172a"
                    strokeWidth={1.5}
                    style={{ cursor: "crosshair" }}
                    onPointerDown={(e) => {
                      if (e.button !== 0 || e.altKey) return;
                      e.stopPropagation();
                      capturePointer(e.pointerId);
                      setDrag({
                        kind: "resize_wall",
                        pointerId: e.pointerId,
                        wall,
                        endpoint,
                      });
                    }}
                  />
                ));
              })}

          {ghostPreview.kind === "move_room" &&
            activeFloor?.rooms
              .filter((r) => r.id === ghostPreview.roomId)
              .map((r) => {
                const pts = r.polygon
                  .map((p) => {
                    const s = mmToScreen(
                      {
                        x: p.x + ghostPreview.deltaMm.x,
                        y: p.y + ghostPreview.deltaMm.y,
                      },
                      viewport,
                    );
                    return `${s.sx},${s.sy}`;
                  })
                  .join(" ");
                return (
                  <polygon
                    key={`ghost-${r.id}`}
                    points={pts}
                    fill="rgba(59, 130, 246, 0.22)"
                    stroke="#60a5fa"
                    strokeDasharray="4 4"
                  />
                );
              })}
        </g>

        {/* Layer 8: AI 差分ビジュアルオーバーレイ */}
        {viewModel.pending_ai_diff && diffPreviewMode === "after" && (
          <g data-layer="ai-diff-overlay">
            {viewModel.pending_ai_diff.operations.map((op, idx) => {
              if (op.op === "add_floor") {
                if (op.floor.id !== effectivePreviewFloorId) return null;
                return (
                  <g key={`ai-op-floor-${idx}`}>
                    {op.floor.rooms.map((r) => {
                      const pts = r.polygon
                        .map((p) => {
                          const s = mmToScreen(p, viewport);
                          return `${s.sx},${s.sy}`;
                        })
                        .join(" ");
                      return (
                        <polygon
                          key={`ai-newfloor-room-${r.id}`}
                          points={pts}
                          fill="rgba(34, 197, 94, 0.22)"
                          stroke="#22c55e"
                          strokeWidth={2}
                          strokeDasharray="6 3"
                        />
                      );
                    })}
                    {op.floor.walls.map((w) => {
                      const a = mmToScreen(w.start, viewport);
                      const b = mmToScreen(w.end, viewport);
                      return (
                        <line
                          key={`ai-newfloor-wall-${w.id}`}
                          x1={a.sx}
                          y1={a.sy}
                          x2={b.sx}
                          y2={b.sy}
                          stroke="#22c55e"
                          strokeWidth={6}
                          strokeDasharray="6 3"
                        />
                      );
                    })}
                    {op.floor.openings.map((opening) => {
                      const hostWall = op.floor.walls.find(
                        (w) => w.id === opening.wall_id,
                      );
                      if (!hostWall) return null;
                      const dx = hostWall.end.x - hostWall.start.x;
                      const dy = hostWall.end.y - hostWall.start.y;
                      const len = Math.hypot(dx, dy);
                      if (len <= 0) return null;
                      const ux = dx / len;
                      const uy = dy / len;
                      const startPt = {
                        x: Math.round(hostWall.start.x + ux * opening.offset_from_start),
                        y: Math.round(hostWall.start.y + uy * opening.offset_from_start),
                      };
                      const endPt = {
                        x: Math.round(
                          hostWall.start.x + ux * (opening.offset_from_start + opening.width),
                        ),
                        y: Math.round(
                          hostWall.start.y + uy * (opening.offset_from_start + opening.width),
                        ),
                      };
                      const a = mmToScreen(startPt, viewport);
                      const b = mmToScreen(endPt, viewport);
                      return (
                        <line
                          key={`ai-newfloor-opening-${opening.id}`}
                          x1={a.sx}
                          y1={a.sy}
                          x2={b.sx}
                          y2={b.sy}
                          stroke="#22c55e"
                          strokeWidth={5}
                          strokeDasharray="4 2"
                        />
                      );
                    })}
                  </g>
                );
              }
              if (
                !effectivePreviewFloorId ||
                ("floor_id" in op && op.floor_id !== effectivePreviewFloorId)
              ) {
                return null;
              }
              if (op.op === "add_wall") {
                const a = mmToScreen(op.wall.start, viewport);
                const b = mmToScreen(op.wall.end, viewport);
                return (
                  <line
                    key={`ai-op-${idx}`}
                    x1={a.sx}
                    y1={a.sy}
                    x2={b.sx}
                    y2={b.sy}
                    stroke="#22c55e"
                    strokeWidth={6}
                    strokeDasharray="6 3"
                  />
                );
              }
              if (op.op === "update_wall") {
                const a = mmToScreen(op.wall.start, viewport);
                const b = mmToScreen(op.wall.end, viewport);
                const oldWall = previewFloor?.walls.find(
                  (w) => w.id === op.wall.id,
                );
                const oldCenter = oldWall
                  ? mmToScreen(
                      {
                        x: Math.round((oldWall.start.x + oldWall.end.x) / 2),
                        y: Math.round((oldWall.start.y + oldWall.end.y) / 2),
                      },
                      viewport,
                    )
                  : null;
                const newCenter = mmToScreen(
                  {
                    x: Math.round((op.wall.start.x + op.wall.end.x) / 2),
                    y: Math.round((op.wall.start.y + op.wall.end.y) / 2),
                  },
                  viewport,
                );
                return (
                  <g key={`ai-op-${idx}`}>
                    <line
                      x1={a.sx}
                      y1={a.sy}
                      x2={b.sx}
                      y2={b.sy}
                      stroke="#3b82f6"
                      strokeWidth={6}
                    />
                    {oldCenter &&
                      (oldCenter.sx !== newCenter.sx ||
                        oldCenter.sy !== newCenter.sy) && (
                        <line
                          x1={oldCenter.sx}
                          y1={oldCenter.sy}
                          x2={newCenter.sx}
                          y2={newCenter.sy}
                          stroke="#3b82f6"
                          strokeWidth={2}
                          markerEnd="url(#ai-move-arrow)"
                        />
                      )}
                  </g>
                );
              }
              if (op.op === "add_room" || op.op === "update_room") {
                const pts = op.room.polygon
                  .map((p) => {
                    const s = mmToScreen(p, viewport);
                    return `${s.sx},${s.sy}`;
                  })
                  .join(" ");
                const color = op.op === "add_room" ? "#22c55e" : "#3b82f6";
                const oldRoom =
                  op.op === "update_room"
                    ? previewFloor?.rooms.find((r) => r.id === op.room.id)
                    : undefined;
                const oldCenter = oldRoom
                  ? mmToScreen(polygonCenterMm(oldRoom.polygon), viewport)
                  : null;
                const newCenter = mmToScreen(
                  polygonCenterMm(op.room.polygon),
                  viewport,
                );
                return (
                  <g key={`ai-op-${idx}`}>
                    <polygon
                      points={pts}
                      fill={
                        op.op === "add_room"
                          ? "rgba(34, 197, 94, 0.22)"
                          : "rgba(59, 130, 246, 0.22)"
                      }
                      stroke={color}
                      strokeWidth={2}
                      strokeDasharray="6 3"
                    />
                    {oldCenter &&
                      (oldCenter.sx !== newCenter.sx ||
                        oldCenter.sy !== newCenter.sy) && (
                        <line
                          x1={oldCenter.sx}
                          y1={oldCenter.sy}
                          x2={newCenter.sx}
                          y2={newCenter.sy}
                          stroke="#3b82f6"
                          strokeWidth={2}
                          markerEnd="url(#ai-move-arrow)"
                        />
                      )}
                  </g>
                );
              }
              if (op.op === "remove_room") {
                const oldRoom = previewFloor?.rooms.find(
                  (r) => r.id === op.room_id,
                );
                if (!oldRoom) return null;
                const pts = oldRoom.polygon
                  .map((p) => {
                    const s = mmToScreen(p, viewport);
                    return `${s.sx},${s.sy}`;
                  })
                  .join(" ");
                return (
                  <polygon
                    key={`ai-op-${idx}`}
                    points={pts}
                    fill="rgba(239, 68, 68, 0.2)"
                    stroke="#ef4444"
                    strokeWidth={2}
                    strokeDasharray="4 4"
                  />
                );
              }
              if (op.op === "remove_wall") {
                const oldWall = previewFloor?.walls.find(
                  (w) => w.id === op.wall_id,
                );
                if (!oldWall) return null;
                const a = mmToScreen(oldWall.start, viewport);
                const b = mmToScreen(oldWall.end, viewport);
                return (
                  <line
                    key={`ai-op-${idx}`}
                    x1={a.sx}
                    y1={a.sy}
                    x2={b.sx}
                    y2={b.sy}
                    stroke="#ef4444"
                    strokeWidth={6}
                    strokeDasharray="4 4"
                  />
                );
              }
              if (op.op === "add_column" || op.op === "update_column") {
                const c = mmToScreen(op.column.position, viewport);
                const color = op.op === "add_column" ? "#22c55e" : "#3b82f6";
                return (
                  <rect
                    key={`ai-op-${idx}`}
                    x={c.sx - 6}
                    y={c.sy - 6}
                    width={12}
                    height={12}
                    fill="none"
                    stroke={color}
                    strokeWidth={2}
                    strokeDasharray="3 2"
                  />
                );
              }
              if (op.op === "remove_column") {
                const oldCol = previewFloor?.columns.find(
                  (c) => c.id === op.column_id,
                );
                if (!oldCol) return null;
                const c = mmToScreen(oldCol.position, viewport);
                return (
                  <rect
                    key={`ai-op-${idx}`}
                    x={c.sx - 6}
                    y={c.sy - 6}
                    width={12}
                    height={12}
                    fill="rgba(239, 68, 68, 0.2)"
                    stroke="#ef4444"
                    strokeWidth={2}
                    strokeDasharray="3 2"
                  />
                );
              }
              if (op.op === "add_stair" || op.op === "update_stair") {
                const pts = op.stair.footprint
                  .map((p) => {
                    const s = mmToScreen(p, viewport);
                    return `${s.sx},${s.sy}`;
                  })
                  .join(" ");
                const color = op.op === "add_stair" ? "#22c55e" : "#3b82f6";
                return (
                  <polygon
                    key={`ai-op-${idx}`}
                    points={pts}
                    fill="none"
                    stroke={color}
                    strokeWidth={2}
                    strokeDasharray="4 3"
                  />
                );
              }
              if (op.op === "remove_stair") {
                const oldStair = previewFloor?.stairs.find(
                  (s) => s.id === op.stair_id,
                );
                if (!oldStair) return null;
                const pts = oldStair.footprint
                  .map((p) => {
                    const s = mmToScreen(p, viewport);
                    return `${s.sx},${s.sy}`;
                  })
                  .join(" ");
                return (
                  <polygon
                    key={`ai-op-${idx}`}
                    points={pts}
                    fill="rgba(239, 68, 68, 0.2)"
                    stroke="#ef4444"
                    strokeWidth={2}
                    strokeDasharray="4 3"
                  />
                );
              }
              if (op.op === "add_opening" || op.op === "update_opening") {
                const opening: Opening = op.opening;
                const wallFromBatch =
                  viewModel.pending_ai_diff?.operations.find(
                    (wop): wop is Extract<typeof wop, { op: "add_wall" | "update_wall" }> =>
                      (wop.op === "add_wall" || wop.op === "update_wall") &&
                      wop.wall.id === opening.wall_id,
                  )?.wall ??
                  viewModel.pending_ai_diff?.operations
                    .filter((fop): fop is Extract<typeof fop, { op: "add_floor" }> => fop.op === "add_floor")
                    .flatMap((fop) => fop.floor.walls)
                    .find((w) => w.id === opening.wall_id);
                const targetWall =
                  wallFromBatch ??
                  previewFloor?.walls.find((w) => w.id === opening.wall_id);
                if (!targetWall) return null;
                const dx = targetWall.end.x - targetWall.start.x;
                const dy = targetWall.end.y - targetWall.start.y;
                const len = Math.hypot(dx, dy);
                if (len <= 0) return null;
                const ux = dx / len;
                const uy = dy / len;
                const startPt = {
                  x: Math.round(targetWall.start.x + ux * opening.offset_from_start),
                  y: Math.round(targetWall.start.y + uy * opening.offset_from_start),
                };
                const endPt = {
                  x: Math.round(
                    targetWall.start.x + ux * (opening.offset_from_start + opening.width),
                  ),
                  y: Math.round(
                    targetWall.start.y + uy * (opening.offset_from_start + opening.width),
                  ),
                };
                const a = mmToScreen(startPt, viewport);
                const b = mmToScreen(endPt, viewport);
                const color = op.op === "add_opening" ? "#22c55e" : "#3b82f6";
                const dtoForDoor: OpeningViewDto = {
                  id: opening.id,
                  wall_id: opening.wall_id,
                  kind: opening.kind,
                  offset_from_start_mm: opening.offset_from_start,
                  width_mm: opening.width,
                  height_mm: opening.height,
                  sill_height_mm: opening.sill_height,
                  swing_side: opening.swing_side,
                  swing_direction: opening.swing_direction,
                  start: startPt,
                  end: endPt,
                  is_locked: false,
                };
                const paths =
                  opening.kind === "hinged_door" ||
                  opening.kind === "double_door" ||
                  opening.kind === "sliding_door"
                    ? renderDoorPaths(dtoForDoor, viewport)
                    : [];
                return (
                  <g key={`ai-op-${idx}`}>
                    <line
                      x1={a.sx}
                      y1={a.sy}
                      x2={b.sx}
                      y2={b.sy}
                      stroke={color}
                      strokeWidth={5}
                      strokeDasharray="4 2"
                    />
                    {paths.map((d, pIdx) => (
                      <path
                        key={`ai-open-path-${idx}-${pIdx}`}
                        d={d}
                        fill="none"
                        stroke={color}
                        strokeWidth={1.5}
                        strokeDasharray="3 2"
                      />
                    ))}
                  </g>
                );
              }
              if (op.op === "remove_opening") {
                const oldOp = previewFloor?.openings.find(
                  (o) => o.id === op.opening_id,
                );
                if (!oldOp) return null;
                const a = mmToScreen(oldOp.start, viewport);
                const b = mmToScreen(oldOp.end, viewport);
                return (
                  <line
                    key={`ai-op-${idx}`}
                    x1={a.sx}
                    y1={a.sy}
                    x2={b.sx}
                    y2={b.sy}
                    stroke="#ef4444"
                    strokeWidth={5}
                    strokeDasharray="3 2"
                  />
                );
              }
              return null;
            })}
          </g>
        )}
      </svg>
      {viewModel.pending_ai_diff &&
        !(
          viewModel.pending_ai_diff.operations.length > 0 &&
          viewModel.pending_ai_diff.operations.every(
            (op) => op.op === "update_design_brief",
          )
        ) && (
          <div className="canvas-diff-floor-bar" aria-label="差分プレビュー階切替">
            {diffFloorTabs.length > 0 && (
              <>
                <span>プレビュー階:</span>
                {diffFloorTabs.map((tab) => (
                  <button
                    key={tab.id}
                    type="button"
                    className={effectivePreviewFloorId === tab.id ? "active" : ""}
                    onClick={() => setPreviewFloorId(tab.id)}
                  >
                    {tab.label}
                  </button>
                ))}
                <span className="diff-bar-sep" aria-hidden="true">|</span>
              </>
            )}
            <button
              type="button"
              className={diffPreviewMode === "before" ? "active" : ""}
              aria-pressed={diffPreviewMode === "before"}
              onClick={() => setDiffPreviewMode("before")}
            >
              変更前
            </button>
            <button
              type="button"
              className={diffPreviewMode === "after" ? "active" : ""}
              aria-pressed={diffPreviewMode === "after"}
              onClick={() => setDiffPreviewMode("after")}
            >
              変更後
            </button>
          </div>
        )}
      {activeTool === "place_stair" && viewModel.floorplan.floors.length < 2 && (
        <div className="canvas-guide-banner" role="alert">
          2F が未作成のため STRUCT-003 エラーが発生し AI 提案がブロックされます。先に [+] で 2F を作成してください。
        </div>
      )}
      <div className="canvas-zoom-controls" aria-label="ズーム操作">
        <button
          type="button"
          aria-label="ズームアウト"
          onClick={() =>
            setViewport({
              pxPerMm: Math.max(0.005, viewport.pxPerMm / 1.25),
            })
          }
        >
          -
        </button>
        <span className="zoom-readout">
          {Math.round(viewport.pxPerMm * 1000)}px/m
        </span>
        <button
          type="button"
          aria-label="ズームイン"
          onClick={() =>
            setViewport({
              pxPerMm: Math.min(0.4, viewport.pxPerMm * 1.25),
            })
          }
        >
          +
        </button>
        <button
          type="button"
          onClick={() => {
            const fit = computeFitViewport(
              viewModel.floorplan.site.boundary,
              viewport.widthPx,
              viewport.heightPx,
            );
            if (fit.pxPerMm !== undefined) {
              setViewport(fit);
            }
          }}
        >
          全体表示
        </button>
      </div>
    </div>
  );
}
