import type { ModuleGrid, Point2 } from "../api/types";
import type { ViewportState } from "../store/uiStore";

export interface ScreenPoint {
  sx: number;
  sy: number;
}

/**
 * 右手系建築座標 (+X: 東, +Y: 北, 単位 mm) から SVG スクリーン座標 (+Y: 下) へ変換する純粋関数。
 */
export function mmToScreen(p: Point2, viewport: ViewportState): ScreenPoint {
  return {
    sx: (p.x - viewport.centerMm.x) * viewport.pxPerMm + viewport.widthPx / 2,
    sy: (viewport.centerMm.y - p.y) * viewport.pxPerMm + viewport.heightPx / 2,
  };
}

/**
 * SVG スクリーン座標から右手系建築座標 (mm 整数) へ変換する純粋関数。
 */
export function screenToMm(
  sx: number,
  sy: number,
  viewport: ViewportState,
): Point2 {
  return {
    x: Math.round(
      (sx - viewport.widthPx / 2) / viewport.pxPerMm + viewport.centerMm.x,
    ),
    y: Math.round(
      viewport.centerMm.y - (sy - viewport.heightPx / 2) / viewport.pxPerMm,
    ),
  };
}

export function gridPitchMm(grid: ModuleGrid): number {
  switch (grid.kind) {
    case "shaku910":
      return 910;
    case "meter1000":
      return 1000;
    case "custom":
      return grid.pitch > 0 ? grid.pitch : 910;
  }
}

export function snapMmToGrid(
  point: Point2,
  grid: ModuleGrid,
  enabled: boolean,
): Point2 {
  if (!enabled) return point;
  const pitch = gridPitchMm(grid);
  if (pitch <= 0) return point;
  return {
    x: Math.round(point.x / pitch) * pitch,
    y: Math.round(point.y / pitch) * pitch,
  };
}

export interface GridLines {
  verticals: { mm: number; sx: number; major: boolean }[];
  horizontals: { mm: number; sy: number; major: boolean }[];
}

export function computeGridLines(
  viewport: ViewportState,
  pitchMm: number,
): GridLines {
  if (pitchMm <= 0 || viewport.pxPerMm <= 0) {
    return { verticals: [], horizontals: [] };
  }
  const topLeft = screenToMm(0, 0, viewport);
  const bottomRight = screenToMm(viewport.widthPx, viewport.heightPx, viewport);

  const minX = Math.min(topLeft.x, bottomRight.x);
  const maxX = Math.max(topLeft.x, bottomRight.x);
  const minY = Math.min(topLeft.y, bottomRight.y);
  const maxY = Math.max(topLeft.y, bottomRight.y);

  // 高ズームアウト時に線が過剰生成されないよう間隔を間引く
  let step = pitchMm;
  while (step * viewport.pxPerMm < 14) {
    step *= 2;
  }

  const verticals: { mm: number; sx: number; major: boolean }[] = [];
  const startX = Math.floor(minX / step) * step;
  for (let x = startX; x <= maxX; x += step) {
    const { sx } = mmToScreen({ x, y: 0 }, viewport);
    verticals.push({ mm: x, sx, major: x % (pitchMm * 2) === 0 });
  }

  const horizontals: { mm: number; sy: number; major: boolean }[] = [];
  const startY = Math.floor(minY / step) * step;
  for (let y = startY; y <= maxY; y += step) {
    const { sy } = mmToScreen({ x: 0, y }, viewport);
    horizontals.push({ mm: y, sy, major: y % (pitchMm * 2) === 0 });
  }

  return { verticals, horizontals };
}

/**
 * ポリゴン（主に敷地境界）がキャンバス中央に収まるビューポート設定を計算する。
 */
export function computeFitViewport(
  boundary: Point2[],
  widthPx: number,
  heightPx: number,
  paddingPx = 48,
): Partial<ViewportState> {
  if (boundary.length === 0 || widthPx <= 0 || heightPx <= 0) {
    return {};
  }
  let minX = Infinity;
  let maxX = -Infinity;
  let minY = Infinity;
  let maxY = -Infinity;
  for (const p of boundary) {
    if (p.x < minX) minX = p.x;
    if (p.x > maxX) maxX = p.x;
    if (p.y < minY) minY = p.y;
    if (p.y > maxY) maxY = p.y;
  }
  const spanX = Math.max(1000, maxX - minX);
  const spanY = Math.max(1000, maxY - minY);
  const availW = Math.max(64, widthPx - paddingPx * 2);
  const availH = Math.max(64, heightPx - paddingPx * 2);
  const pxPerMm = Math.min(0.4, Math.max(0.005, Math.min(availW / spanX, availH / spanY)));

  return {
    centerMm: {
      x: Math.round((minX + maxX) / 2),
      y: Math.round((minY + maxY) / 2),
    },
    pxPerMm,
  };
}
