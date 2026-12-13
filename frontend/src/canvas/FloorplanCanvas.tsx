import { useEffect, useRef, useState } from "react";
import type {
  FloorViewDto,
  OpeningViewDto,
  PatchBatch,
  Point2,
  RoomViewDto,
  SelectionTarget,
  ViewModel,
  WallViewDto,
} from "../api/types";
import { useUiStore } from "../store/uiStore";
import {
  computeFitViewport,
  computeGridLines,
  gridPitchMm,
  mmToScreen,
  screenToMm,
  snapMmToGrid,
} from "./coords";
import {
  buildAddColumnBatch,
  buildAddOpeningBatch,
  buildAddRoomBatch,
  buildAddWallBatch,
  buildMoveRoomBatch,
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
  | { kind: "move_room"; pointerId: number; room: RoomViewDto; startMm: Point2 };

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

  const activeTool = useUiStore((s) => s.activeTool);
  const gridSnapEnabled = useUiStore((s) => s.gridSnapEnabled);
  const viewport = useUiStore((s) => s.viewport);
  const ghostPreview = useUiStore((s) => s.ghostPreview);
  const highlightedTargetId = useUiStore((s) => s.highlightedTargetId);
  const setViewport = useUiStore((s) => s.setViewport);
  const setGhostPreview = useUiStore((s) => s.setGhostPreview);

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
    } else if (activeTool === "place_column") {
      onApplyHumanPatch(buildAddColumnBatch(activeFloor.id, mm));
    }
  };

  const handlePointerMove = (e: React.PointerEvent<SVGSVGElement>) => {
    if (drag.kind === "none" || e.pointerId !== drag.pointerId) return;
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
    } else if (drag.kind === "move_room") {
      setGhostPreview({
        kind: "move_room",
        roomId: drag.room.id,
        deltaMm: { x: mm.x - drag.startMm.x, y: mm.y - drag.startMm.y },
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
            buildAddWallBatch(
              activeFloor.id,
              drag.startMm,
              mm,
              activeFloor.floor_height_mm,
            ),
          );
        }
      } else if (drag.kind === "draw_room") {
        if (mm.x !== drag.startMm.x && mm.y !== drag.startMm.y) {
          onApplyHumanPatch(buildAddRoomBatch(activeFloor.id, drag.startMm, mm));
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

        {/* Layer 3: 部屋 */}
        <g data-layer="rooms">
          {activeFloor?.rooms.map((room) => {
            const pts = room.polygon
              .map((p) => {
                const s = mmToScreen(p, viewport);
                return `${s.sx},${s.sy}`;
              })
              .join(" ");
            const center = mmToScreen(polygonCenterMm(room.polygon), viewport);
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
              </g>
            );
          })}
        </g>

        {/* Layer 4: 階段 */}
        <g data-layer="stairs">
          {activeFloor?.stairs.map((stair) => {
            const pts = stair.footprint
              .map((p) => {
                const s = mmToScreen(p, viewport);
                return `${s.sx},${s.sy}`;
              })
              .join(" ");
            return (
              <polygon
                key={stair.id}
                points={pts}
                fill="rgba(168, 85, 247, 0.2)"
                stroke="#c084fc"
                strokeWidth={1.5}
                onPointerDown={(e) => {
                  if (activeTool !== "select" || e.button !== 0 || e.altKey) {
                    return;
                  }
                  e.stopPropagation();
                  onSelectElement({ kind: "stair", id: stair.id });
                }}
              />
            );
          })}
        </g>

        {/* Layer 5: 壁・柱 */}
        <g data-layer="walls-columns">
          {activeFloor?.walls.map((wall: WallViewDto) => {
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
                      buildAddOpeningBatch(activeFloor.id, wall, mm),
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

          {activeFloor?.columns.map((col) => {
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

        {/* Layer 6: 建具 */}
        <g data-layer="openings">
          {activeFloor?.openings.map((opening) => {
            const s = mmToScreen(opening.start, viewport);
            const e = mmToScreen(opening.end, viewport);
            const paths =
              opening.kind === "hinged_door" ||
              opening.kind === "double_door" ||
              opening.kind === "sliding_door"
                ? renderDoorPaths(opening, viewport)
                : [];
            return (
              <g
                key={opening.id}
                onPointerDown={(ev) => {
                  if (activeTool !== "select" || ev.button !== 0 || ev.altKey) {
                    return;
                  }
                  ev.stopPropagation();
                  onSelectElement({ kind: "opening", id: opening.id });
                }}
              >
                <line
                  x1={s.sx}
                  y1={s.sy}
                  x2={e.sx}
                  y2={e.sy}
                  stroke={
                    opening.kind === "window" || opening.kind === "fixed_window"
                      ? "#38bdf8"
                      : "#fb923c"
                  }
                  strokeWidth={4}
                />
                {paths.map((d, idx) => (
                  <path
                    key={`${opening.id}-p-${idx}`}
                    d={d}
                    fill={
                      opening.kind === "sliding_door"
                        ? "none"
                        : "rgba(251, 146, 60, 0.14)"
                    }
                    stroke="#fb923c"
                    strokeWidth={opening.kind === "sliding_door" ? 1.5 : 1}
                    strokeDasharray={
                      opening.kind === "sliding_door" ? undefined : "3 2"
                    }
                  />
                ))}
              </g>
            );
          })}
        </g>

        {/* Layer 7: ドラッグゴースト & ハイライト */}
        <g data-layer="overlay">
          {ghostPreview.kind === "wall" &&
            (() => {
              const s = mmToScreen(ghostPreview.start, viewport);
              const e = mmToScreen(ghostPreview.end, viewport);
              return (
                <line
                  x1={s.sx}
                  y1={s.sy}
                  x2={e.sx}
                  y2={e.sy}
                  stroke="#60a5fa"
                  strokeWidth={4}
                  strokeDasharray="5 3"
                />
              );
            })()}

          {ghostPreview.kind === "room" &&
            (() => {
              const a = mmToScreen(ghostPreview.start, viewport);
              const b = mmToScreen(ghostPreview.end, viewport);
              return (
                <rect
                  x={Math.min(a.sx, b.sx)}
                  y={Math.min(a.sy, b.sy)}
                  width={Math.abs(b.sx - a.sx)}
                  height={Math.abs(b.sy - a.sy)}
                  fill="rgba(59, 130, 246, 0.18)"
                  stroke="#60a5fa"
                  strokeDasharray="5 3"
                />
              );
            })()}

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
        {viewModel.pending_ai_diff && (
          <g data-layer="ai-diff-overlay">
            {viewModel.pending_ai_diff.operations.map((op, idx) => {
              if (
                !activeFloor ||
                ("floor_id" in op && op.floor_id !== activeFloor.id)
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
                const oldWall = activeFloor.walls.find(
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
                    ? activeFloor.rooms.find((r) => r.id === op.room.id)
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
                const oldRoom = activeFloor.rooms.find(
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
                const oldWall = activeFloor.walls.find(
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
                const oldCol = activeFloor.columns.find(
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
                const oldStair = activeFloor.stairs.find(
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
              if (op.op === "remove_opening") {
                const oldOp = activeFloor.openings.find(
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
