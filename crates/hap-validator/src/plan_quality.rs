use std::collections::{BTreeMap, BTreeSet, VecDeque};

use hap_geometry::{
    abs_double_area, is_valid_simple_polygon, wall_segments_covered_within_tolerance,
};
use hap_model::{
    ALL_DESIGN_PRINCIPLE_AXES, DesignPrincipleAxis, Floor, FloorId, Mm, Opening, OpeningKind,
    Point2, ProjectDocument, Room, RoomId, RoomKind, StairId, Wall, WallRole,
};
use serde::{Deserialize, Serialize};

use crate::diagnostic::{Diagnostic, Severity, ValidationReport};
use crate::document::ValidationConfig;

/// 階ごとの間取り品質構造化メトリクス（`IncrementalPatch` 非退行判定の正本）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FloorPlanMetrics {
    pub floor_id: FloorId,
    pub internal_void_subcells: usize,
    pub internal_void_area_mm2: i128,
    pub hallway_ratio_pct_x100: u32,
    pub hallway_exceeds_max_habitable: bool,
    pub unreachable_room_ids: BTreeSet<RoomId>,
    pub disconnected_room_ids: BTreeSet<RoomId>,
    pub hard_equipment_violations: BTreeSet<RoomId>,
    pub hard_stair_violations: BTreeSet<StairId>,
    pub narrow_habitable_violations: BTreeSet<RoomId>,
    pub stair_spec_violations: usize,
    pub circulation_rule_violations: usize,
}

impl FloorPlanMetrics {
    pub fn empty(floor_id: FloorId) -> Self {
        Self {
            floor_id,
            internal_void_subcells: 0,
            internal_void_area_mm2: 0,
            hallway_ratio_pct_x100: 0,
            hallway_exceeds_max_habitable: false,
            unreachable_room_ids: BTreeSet::new(),
            disconnected_room_ids: BTreeSet::new(),
            hard_equipment_violations: BTreeSet::new(),
            hard_stair_violations: BTreeSet::new(),
            narrow_habitable_violations: BTreeSet::new(),
            stair_spec_violations: 0,
            circulation_rule_violations: 0,
        }
    }
}

/// ドキュメント全体の間取り品質構造化メトリクス。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PlanMetrics {
    pub floors: BTreeMap<FloorId, FloorPlanMetrics>,
    pub missing_floor_stair_links: usize,
}

/// 決定論的品質スコアの減点内訳。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlanQualityDeduction {
    pub rule_id: String,
    /// 関連する設計思想軸（Phase 1.5b 追加）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub axis: Option<DesignPrincipleAxis>,
    pub points: u8,
    pub reason: String,
}

/// 決定論的間取り品質スコア（0..=100）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlanQualityScore {
    pub total: u8,
    /// 7 軸ごとの適合スコア（0..=100、Phase 1.5b 追加）。
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub axis_scores: BTreeMap<DesignPrincipleAxis, u8>,
    pub deductions: Vec<PlanQualityDeduction>,
}

/// 動線ホップ計測サマリ（`DailyCirculation` 評価・レビュー AI レポート共通）。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CirculationHopsSummary {
    pub entrance_to_washroom: Option<usize>,
    pub washroom_to_living: Option<usize>,
    pub kitchen_to_washroom: Option<usize>,
}

/// `DesignBrief.priority_ranking` の先頭 2 軸に応じて実効しきい値を合成する（より厳格側を採用）。
pub fn effective_config_for_brief(
    doc: &ProjectDocument,
    config: &ValidationConfig,
) -> ValidationConfig {
    let mut effective = config.clone();
    if let Some(brief) = &doc.design_brief {
        let top2 = &brief.priority_ranking[..brief.priority_ranking.len().min(2)];
        if top2.contains(&DesignPrincipleAxis::StructureCost) {
            effective.max_hallway_ratio_percent = effective.max_hallway_ratio_percent.min(15);
        }
        if top2.contains(&DesignPrincipleAxis::StorageFirst) {
            effective.min_storage_ratio_percent = effective.min_storage_ratio_percent.max(14);
        }
    }
    effective
}

fn brief_top2_contains(doc: &ProjectDocument, axis: DesignPrincipleAxis) -> bool {
    doc.design_brief
        .as_ref()
        .is_some_and(|b| b.priority_ranking.iter().take(2).any(|a| *a == axis))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CellClass {
    Empty,
    Room(usize),
    Stair(usize),
    Balcony(usize),
}

struct FloorGridAnalysis {
    sub_cell_mm: i64,
    pitch_mm: i64,
    gx0: i64,
    gy0: i64,
    width: usize,
    height: usize,
    cells: Vec<CellClass>,
    exterior_reachable: Vec<bool>,
    internal_void_indices: Vec<(i64, i64)>,
}

fn floor_div_i64(a: i64, b: i64) -> i64 {
    a.div_euclid(b)
}

fn ceil_div_i64(a: i64, b: i64) -> i64 {
    let q = a.div_euclid(b);
    let r = a.rem_euclid(b);
    if r > 0 { q + 1 } else { q }
}

/// 2 倍整数座標 `(px2, py2)` がポリゴン厳密内部にあるか判定する（境界上は `false`）。
pub(crate) fn point_in_polygon_strict_scaled_i128(
    px2: i128,
    py2: i128,
    polygon: &[Point2],
    scale: i128,
) -> bool {
    let n = polygon.len();
    if n < 3 {
        return false;
    }
    let mut inside = false;
    for i in 0..n {
        let ax = polygon[i].x.as_i128() * scale;
        let ay = polygon[i].y.as_i128() * scale;
        let bx = polygon[(i + 1) % n].x.as_i128() * scale;
        let by = polygon[(i + 1) % n].y.as_i128() * scale;

        // 境界上判定
        let cross = (bx - ax) * (py2 - ay) - (by - ay) * (px2 - ax);
        if cross == 0
            && px2 >= ax.min(bx)
            && px2 <= ax.max(bx)
            && py2 >= ay.min(by)
            && py2 <= ay.max(by)
        {
            return false;
        }

        let crosses_y = (ay > py2) != (by > py2);
        if crosses_y {
            let dy = by - ay;
            let lhs = (px2 - ax) * dy;
            let rhs = (bx - ax) * (py2 - ay);
            let ray_crosses_right = if dy > 0 { lhs < rhs } else { lhs > rhs };
            if ray_crosses_right {
                inside = !inside;
            }
        }
    }
    inside
}

/// 2 線分の共線重複長（mm）を返す（非共線・非重複は 0）。
pub(crate) fn collinear_overlap_len_mm(a0: Point2, a1: Point2, b0: Point2, b1: Point2) -> f64 {
    let ax = a1.x.as_i128() - a0.x.as_i128();
    let ay = a1.y.as_i128() - a0.y.as_i128();
    let bx = b1.x.as_i128() - b0.x.as_i128();
    let by = b1.y.as_i128() - b0.y.as_i128();
    if ax * by - ay * bx != 0 {
        return 0.0;
    }
    let cross = (b0.x.as_i128() - a0.x.as_i128()) * ay - (b0.y.as_i128() - a0.y.as_i128()) * ax;
    if cross != 0 {
        return 0.0;
    }
    if ax.abs() >= ay.abs() {
        let lo_a = a0.x.as_i128().min(a1.x.as_i128());
        let hi_a = a0.x.as_i128().max(a1.x.as_i128());
        let lo_b = b0.x.as_i128().min(b1.x.as_i128());
        let hi_b = b0.x.as_i128().max(b1.x.as_i128());
        let ox = (hi_a.min(hi_b) - lo_a.max(lo_b)).max(0) as f64;
        if ox <= 0.0 || ax == 0 {
            return 0.0;
        }
        let scale = ((ax as f64).powi(2) + (ay as f64).powi(2)).sqrt() / (ax.abs() as f64);
        ox * scale
    } else {
        let lo_a = a0.y.as_i128().min(a1.y.as_i128());
        let hi_a = a0.y.as_i128().max(a1.y.as_i128());
        let lo_b = b0.y.as_i128().min(b1.y.as_i128());
        let hi_b = b0.y.as_i128().max(b1.y.as_i128());
        let oy = (hi_a.min(hi_b) - lo_a.max(lo_b)).max(0) as f64;
        if oy <= 0.0 || ay == 0 {
            return 0.0;
        }
        let scale = ((ax as f64).powi(2) + (ay as f64).powi(2)).sqrt() / (ay.abs() as f64);
        oy * scale
    }
}

pub(crate) fn polygon_overlaps_wall(poly: &[Point2], wall: &Wall, min_overlap_mm: f64) -> bool {
    if poly.len() < 3 {
        return false;
    }
    for i in 0..poly.len() {
        let e0 = poly[i];
        let e1 = poly[(i + 1) % poly.len()];
        if collinear_overlap_len_mm(e0, e1, wall.start, wall.end) >= min_overlap_mm {
            return true;
        }
    }
    false
}

/// 開口部がエッジ `[e0, e1]` と `min_overlap_mm` 以上重なるか（開口の区間端点を用いる）。
pub(crate) fn opening_overlaps_edge(
    wall: &Wall,
    opening: &Opening,
    e0: Point2,
    e1: Point2,
    min_overlap_mm: f64,
) -> bool {
    let dx = (wall.end.x.as_i128() - wall.start.x.as_i128()) as f64;
    let dy = (wall.end.y.as_i128() - wall.start.y.as_i128()) as f64;
    let len = (dx * dx + dy * dy).sqrt();
    if len <= 1.0 {
        return false;
    }
    let ux = dx / len;
    let uy = dy / len;
    let t0 = opening.offset_from_start.0 as f64;
    let t1 = (opening.offset_from_start.0 + opening.width.0) as f64;
    let o_start = Point2::new(
        (wall.start.x.0 as f64 + ux * t0).round() as i64,
        (wall.start.y.0 as f64 + uy * t0).round() as i64,
    );
    let o_end = Point2::new(
        (wall.start.x.0 as f64 + ux * t1).round() as i64,
        (wall.start.y.0 as f64 + uy * t1).round() as i64,
    );
    collinear_overlap_len_mm(e0, e1, o_start, o_end) >= min_overlap_mm
}

fn is_door_opening(kind: OpeningKind) -> bool {
    matches!(
        kind,
        OpeningKind::HingedDoor | OpeningKind::SlidingDoor | OpeningKind::DoubleDoor
    )
}

fn is_window_opening(kind: OpeningKind) -> bool {
    matches!(kind, OpeningKind::Window | OpeningKind::FixedWindow)
}

/// 室内側外壁（バルコニー外周壁を除く）かどうかを判定する。
pub(crate) fn is_interior_exterior_wall(floor: &Floor, wall: &Wall) -> bool {
    if wall.role != WallRole::Exterior {
        return false;
    }
    let touches_interior = floor.rooms.iter().any(|r| {
        r.kind != RoomKind::Balcony
            && is_valid_simple_polygon(&r.polygon)
            && polygon_overlaps_wall(&r.polygon, wall, 1.0)
    }) || floor.stairs.iter().any(|s| {
        is_valid_simple_polygon(&s.footprint) && polygon_overlaps_wall(&s.footprint, wall, 1.0)
    });
    if touches_interior {
        return true;
    }
    let touches_balcony_only = floor.rooms.iter().any(|r| {
        r.kind == RoomKind::Balcony
            && is_valid_simple_polygon(&r.polygon)
            && polygon_overlaps_wall(&r.polygon, wall, 1.0)
    });
    !touches_balcony_only
}

fn edge_blocked_by_exterior_wall(
    p0x2: i128,
    p0y2: i128,
    p1x2: i128,
    p1y2: i128,
    ext_walls: &[&Wall],
) -> bool {
    let mx2 = (p0x2 + p1x2) / 2;
    let my2 = (p0y2 + p1y2) / 2;
    let horizontal_edge = p0y2 == p1y2;
    for w in ext_walls {
        let ax = w.start.x.as_i128() * 2;
        let ay = w.start.y.as_i128() * 2;
        let bx = w.end.x.as_i128() * 2;
        let by = w.end.y.as_i128() * 2;
        if horizontal_edge {
            if ay == by && ay == my2 && mx2 >= ax.min(bx) && mx2 <= ax.max(bx) {
                return true;
            }
        } else if ax == bx && ax == mx2 && my2 >= ay.min(by) && my2 <= ay.max(by) {
            return true;
        }
    }
    false
}

fn analyze_floor_grid(floor: &Floor, pitch_mm: i64) -> Option<FloorGridAnalysis> {
    if pitch_mm <= 0 {
        return None;
    }
    let sub_cell_mm = if pitch_mm % 2 == 0 {
        pitch_mm / 2
    } else {
        pitch_mm
    };

    let mut min_x = i64::MAX;
    let mut max_x = i64::MIN;
    let mut min_y = i64::MAX;
    let mut max_y = i64::MIN;
    let mut has_geom = false;

    for r in &floor.rooms {
        if !is_valid_simple_polygon(&r.polygon) {
            continue;
        }
        for p in &r.polygon {
            min_x = min_x.min(p.x.0);
            max_x = max_x.max(p.x.0);
            min_y = min_y.min(p.y.0);
            max_y = max_y.max(p.y.0);
            has_geom = true;
        }
    }
    for s in &floor.stairs {
        if !is_valid_simple_polygon(&s.footprint) {
            continue;
        }
        for p in &s.footprint {
            min_x = min_x.min(p.x.0);
            max_x = max_x.max(p.x.0);
            min_y = min_y.min(p.y.0);
            max_y = max_y.max(p.y.0);
            has_geom = true;
        }
    }
    let ext_walls: Vec<&Wall> = floor
        .walls
        .iter()
        .filter(|w| is_interior_exterior_wall(floor, w))
        .collect();
    for w in &ext_walls {
        for p in [w.start, w.end] {
            min_x = min_x.min(p.x.0);
            max_x = max_x.max(p.x.0);
            min_y = min_y.min(p.y.0);
            max_y = max_y.max(p.y.0);
            has_geom = true;
        }
    }

    if !has_geom {
        return None;
    }

    let gx0 = floor_div_i64(min_x, sub_cell_mm) - 1;
    let gx1 = ceil_div_i64(max_x, sub_cell_mm);
    let gy0 = floor_div_i64(min_y, sub_cell_mm) - 1;
    let gy1 = ceil_div_i64(max_y, sub_cell_mm);

    let width = (gx1 - gx0 + 1) as usize;
    let height = (gy1 - gy0 + 1) as usize;
    if width == 0 || height == 0 || width.saturating_mul(height) > 250_000 {
        return None;
    }

    let mut cells = vec![CellClass::Empty; width * height];
    let sub_i128 = sub_cell_mm as i128;

    for row in 0..height {
        let sy = gy0 + row as i64;
        let cy2 = (sy as i128) * 2 * sub_i128 + sub_i128;
        for col in 0..width {
            let sx = gx0 + col as i64;
            let cx2 = (sx as i128) * 2 * sub_i128 + sub_i128;
            let idx = row * width + col;

            let mut cls = CellClass::Empty;
            for (r_idx, room) in floor.rooms.iter().enumerate() {
                if room.kind == RoomKind::Balcony || !is_valid_simple_polygon(&room.polygon) {
                    continue;
                }
                if point_in_polygon_strict_scaled_i128(cx2, cy2, &room.polygon, 2) {
                    cls = CellClass::Room(r_idx);
                    break;
                }
            }
            if cls == CellClass::Empty {
                for (s_idx, stair) in floor.stairs.iter().enumerate() {
                    if !is_valid_simple_polygon(&stair.footprint) {
                        continue;
                    }
                    if point_in_polygon_strict_scaled_i128(cx2, cy2, &stair.footprint, 2) {
                        cls = CellClass::Stair(s_idx);
                        break;
                    }
                }
            }
            if cls == CellClass::Empty {
                for (r_idx, room) in floor.rooms.iter().enumerate() {
                    if room.kind != RoomKind::Balcony || !is_valid_simple_polygon(&room.polygon) {
                        continue;
                    }
                    if point_in_polygon_strict_scaled_i128(cx2, cy2, &room.polygon, 2) {
                        cls = CellClass::Balcony(r_idx);
                        break;
                    }
                }
            }
            cells[idx] = cls;
        }
    }

    // 屋外到達 BFS（外周 1 サブセル余白枠から開始、室内占有セルと室内外壁をブロック）
    let mut exterior_reachable = vec![false; width * height];
    let mut queue = VecDeque::new();
    let is_passable_ext = |c: CellClass| matches!(c, CellClass::Empty | CellClass::Balcony(_));

    for col in 0..width {
        for row in [0, height - 1] {
            let idx = row * width + col;
            if is_passable_ext(cells[idx]) && !exterior_reachable[idx] {
                exterior_reachable[idx] = true;
                queue.push_back((col, row));
            }
        }
    }
    for row in 0..height {
        for col in [0, width - 1] {
            let idx = row * width + col;
            if is_passable_ext(cells[idx]) && !exterior_reachable[idx] {
                exterior_reachable[idx] = true;
                queue.push_back((col, row));
            }
        }
    }

    while let Some((col, row)) = queue.pop_front() {
        let sx = (gx0 + col as i64) as i128;
        let sy = (gy0 + row as i64) as i128;

        let neighbors: [(isize, isize, i128, i128, i128, i128); 4] = [
            // 東: x = (sx+1)*sub
            (
                1,
                0,
                (sx + 1) * 2 * sub_i128,
                sy * 2 * sub_i128,
                (sx + 1) * 2 * sub_i128,
                (sy + 1) * 2 * sub_i128,
            ),
            // 西: x = sx*sub
            (
                -1,
                0,
                sx * 2 * sub_i128,
                sy * 2 * sub_i128,
                sx * 2 * sub_i128,
                (sy + 1) * 2 * sub_i128,
            ),
            // 北: y = (sy+1)*sub
            (
                0,
                1,
                sx * 2 * sub_i128,
                (sy + 1) * 2 * sub_i128,
                (sx + 1) * 2 * sub_i128,
                (sy + 1) * 2 * sub_i128,
            ),
            // 南: y = sy*sub
            (
                0,
                -1,
                sx * 2 * sub_i128,
                sy * 2 * sub_i128,
                (sx + 1) * 2 * sub_i128,
                sy * 2 * sub_i128,
            ),
        ];

        for (dc, dr, e0x2, e0y2, e1x2, e1y2) in neighbors {
            let nc = col as isize + dc;
            let nr = row as isize + dr;
            if nc < 0 || nc >= width as isize || nr < 0 || nr >= height as isize {
                continue;
            }
            let n_idx = nr as usize * width + nc as usize;
            if exterior_reachable[n_idx] || !is_passable_ext(cells[n_idx]) {
                continue;
            }
            if edge_blocked_by_exterior_wall(e0x2, e0y2, e1x2, e1y2, &ext_walls) {
                continue;
            }
            exterior_reachable[n_idx] = true;
            queue.push_back((nc as usize, nr as usize));
        }
    }

    let mut internal_void_indices = Vec::new();
    for row in 0..height {
        for col in 0..width {
            let idx = row * width + col;
            if cells[idx] == CellClass::Empty && !exterior_reachable[idx] {
                internal_void_indices.push((gx0 + col as i64, gy0 + row as i64));
            }
        }
    }

    Some(FloorGridAnalysis {
        sub_cell_mm,
        pitch_mm,
        gx0,
        gy0,
        width,
        height,
        cells,
        exterior_reachable,
        internal_void_indices,
    })
}

/// セル集合の 4 近傍連結成分数を返し、各成分の代表座標も返す。
fn connected_components(cells: &[(i64, i64)]) -> Vec<(i64, i64)> {
    if cells.is_empty() {
        return Vec::new();
    }
    let cell_set: BTreeSet<(i64, i64)> = cells.iter().copied().collect();
    let mut visited: BTreeSet<(i64, i64)> = BTreeSet::new();
    let mut reps = Vec::new();
    for &start in cells {
        if !visited.insert(start) {
            continue;
        }
        reps.push(start);
        let mut q = VecDeque::new();
        q.push_back(start);
        while let Some((x, y)) = q.pop_front() {
            for (nx, ny) in [(x + 1, y), (x - 1, y), (x, y + 1), (x, y - 1)] {
                if cell_set.contains(&(nx, ny)) && visited.insert((nx, ny)) {
                    q.push_back((nx, ny));
                }
            }
        }
    }
    reps
}

/// 占有サブセル集合に対する最大内接軸平行矩形 `(short_cells, long_cells, rect_area_cells)` を
/// ヒストグラム単調スタック法 `O(W × H)` で算出する。
fn largest_inscribed_rectangle(cells: &[(i64, i64)]) -> (usize, usize, usize) {
    if cells.is_empty() {
        return (0, 0, 0);
    }
    let min_x = cells.iter().map(|c| c.0).min().unwrap();
    let max_x = cells.iter().map(|c| c.0).max().unwrap();
    let min_y = cells.iter().map(|c| c.1).min().unwrap();
    let max_y = cells.iter().map(|c| c.1).max().unwrap();
    let w = (max_x - min_x + 1) as usize;
    let h = (max_y - min_y + 1) as usize;

    let mut occ = vec![false; w * h];
    for &(x, y) in cells {
        occ[(y - min_y) as usize * w + (x - min_x) as usize] = true;
    }

    let mut heights = vec![0usize; w];
    let mut best_area = 0usize;
    let mut best_short = 0usize;
    let mut best_long = 0usize;

    for row in 0..h {
        for col in 0..w {
            if occ[row * w + col] {
                heights[col] += 1;
            } else {
                heights[col] = 0;
            }
        }
        let mut stack: Vec<(usize, usize)> = Vec::new(); // (start_col, height)
        for (col, &cur_h) in heights.iter().chain(std::iter::once(&0)).enumerate() {
            let mut start = col;
            while let Some(&(s_col, s_h)) = stack.last() {
                if s_h > cur_h {
                    stack.pop();
                    let rect_w = col - s_col;
                    let rect_h = s_h;
                    let area = rect_w * rect_h;
                    if area > best_area {
                        best_area = area;
                        best_short = rect_w.min(rect_h);
                        best_long = rect_w.max(rect_h);
                    }
                    start = s_col;
                } else {
                    break;
                }
            }
            if cur_h > 0 {
                stack.push((start, cur_h));
            }
        }
    }

    (best_short, best_long, best_area)
}

fn evaluate_floor_connectivity(
    floor: &Floor,
    all_floors: &[Floor],
) -> (BTreeSet<RoomId>, Vec<RoomId>, Option<String>) {
    let non_void_rooms: Vec<&Room> = floor
        .rooms
        .iter()
        .filter(|r| !r.is_void && r.kind != RoomKind::Void && r.kind != RoomKind::Balcony)
        .collect();
    if non_void_rooms.len() < 2 {
        return (BTreeSet::new(), Vec::new(), None);
    }

    let n = non_void_rooms.len();
    let mut adj: Vec<Vec<usize>> = vec![Vec::new(); n];
    let mut has_exit: Vec<bool> = vec![false; n];

    for i in 0..n {
        let ri = non_void_rooms[i];
        if ri.polygon.len() < 3 {
            continue;
        }
        // 外壁ドアチェック（玄関ドア等）
        for e_idx in 0..ri.polygon.len() {
            let e0 = ri.polygon[e_idx];
            let e1 = ri.polygon[(e_idx + 1) % ri.polygon.len()];
            for w in &floor.walls {
                if w.role == WallRole::Exterior
                    && collinear_overlap_len_mm(e0, e1, w.start, w.end) >= 500.0
                    && floor.openings.iter().any(|o| {
                        o.wall_id == w.id
                            && is_door_opening(o.kind)
                            && opening_overlaps_edge(w, o, e0, e1, 300.0)
                    })
                {
                    has_exit[i] = true;
                }
            }
        }

        for (j, rj) in non_void_rooms.iter().enumerate().skip(i + 1) {
            if rj.polygon.len() < 3 {
                continue;
            }
            let mut connected = false;
            for ei in 0..ri.polygon.len() {
                let a0 = ri.polygon[ei];
                let a1 = ri.polygon[(ei + 1) % ri.polygon.len()];
                for ej in 0..rj.polygon.len() {
                    let b0 = rj.polygon[ej];
                    let b1 = rj.polygon[(ej + 1) % rj.polygon.len()];
                    if collinear_overlap_len_mm(a0, a1, b0, b1) < 500.0 {
                        continue;
                    }
                    let mut blocked_by_solid_wall = false;
                    let mut has_connecting_door = false;
                    for w in &floor.walls {
                        if collinear_overlap_len_mm(a0, a1, w.start, w.end) >= 500.0
                            && collinear_overlap_len_mm(b0, b1, w.start, w.end) >= 500.0
                        {
                            blocked_by_solid_wall = true;
                            if floor.openings.iter().any(|o| {
                                o.wall_id == w.id
                                    && is_door_opening(o.kind)
                                    && opening_overlaps_edge(w, o, a0, a1, 300.0)
                                    && opening_overlaps_edge(w, o, b0, b1, 300.0)
                            }) {
                                has_connecting_door = true;
                            }
                        }
                    }
                    if !blocked_by_solid_wall || has_connecting_door {
                        connected = true;
                        break;
                    }
                }
                if connected {
                    break;
                }
            }
            if connected {
                adj[i].push(j);
                adj[j].push(i);
                has_exit[i] = true;
                has_exit[j] = true;
            }
        }
    }

    let root_idx = if floor.floor_index <= 1 {
        non_void_rooms
            .iter()
            .position(|r| r.kind == RoomKind::Entrance)
            .or_else(|| {
                non_void_rooms
                    .iter()
                    .position(|r| r.kind == RoomKind::Living)
            })
    } else {
        // 2F 以上: 階段到達吹抜に接する Hallway（なければ Living、なければ先頭 Hallway）
        let void_polys: Vec<&[Point2]> = floor
            .rooms
            .iter()
            .filter(|r| r.is_void || r.kind == RoomKind::Void)
            .map(|r| r.polygon.as_slice())
            .collect();
        let stair_adjacent_hall = if !void_polys.is_empty()
            || all_floors
                .iter()
                .any(|f| f.stairs.iter().any(|s| s.to_floor == floor.id))
        {
            non_void_rooms.iter().position(|r| {
                r.kind == RoomKind::Hallway
                    && void_polys.iter().any(|vp| {
                        for ei in 0..r.polygon.len() {
                            let a0 = r.polygon[ei];
                            let a1 = r.polygon[(ei + 1) % r.polygon.len()];
                            for ej in 0..vp.len() {
                                let b0 = vp[ej];
                                let b1 = vp[(ej + 1) % vp.len()];
                                if collinear_overlap_len_mm(a0, a1, b0, b1) >= 500.0 {
                                    return true;
                                }
                            }
                        }
                        false
                    })
            })
        } else {
            None
        };
        stair_adjacent_hall
            .or_else(|| {
                non_void_rooms
                    .iter()
                    .position(|r| r.kind == RoomKind::Hallway)
            })
            .or_else(|| {
                non_void_rooms
                    .iter()
                    .position(|r| r.kind == RoomKind::Living)
            })
    };

    let mut unreachable = BTreeSet::new();
    let origin_name = root_idx.map(|i| non_void_rooms[i].name.clone());

    if let Some(root) = root_idx {
        let mut visited = vec![false; n];
        let mut q = VecDeque::new();
        visited[root] = true;
        q.push_back(root);
        while let Some(cur) = q.pop_front() {
            let cur_kind = non_void_rooms[cur].kind;
            if floor.floor_index >= 2 && cur_kind == RoomKind::Bedroom {
                // 2F以上の個室は通り抜け不可だが、直結する付属収納（CL/WIC）やバルコニーのみ到達可とする
                for &next in &adj[cur] {
                    if !visited[next]
                        && matches!(
                            non_void_rooms[next].kind,
                            RoomKind::Storage | RoomKind::Balcony
                        )
                    {
                        visited[next] = true;
                    }
                }
                continue;
            }
            let can_transit = if floor.floor_index >= 2 {
                matches!(
                    cur_kind,
                    RoomKind::Hallway | RoomKind::Living | RoomKind::Other
                )
            } else {
                !matches!(
                    cur_kind,
                    RoomKind::Bathroom | RoomKind::Toilet | RoomKind::Storage
                )
            };
            if !can_transit {
                continue;
            }
            for &next in &adj[cur] {
                if !visited[next] {
                    visited[next] = true;
                    q.push_back(next);
                }
            }
        }
        for (idx, r) in non_void_rooms.iter().enumerate() {
            if !visited[idx] {
                unreachable.insert(r.id);
            }
        }
    }

    let mut no_exit = Vec::new();
    for (idx, r) in non_void_rooms.iter().enumerate() {
        if !has_exit[idx] {
            no_exit.push(r.id);
            unreachable.insert(r.id);
        }
    }

    (unreachable, no_exit, origin_name)
}

fn evaluate_floor_internal(
    floor: &Floor,
    all_floors: &[Floor],
    pitch_mm: i64,
    config: &ValidationConfig,
    mut report: Option<&mut ValidationReport>,
) -> FloorPlanMetrics {
    let mut metrics = FloorPlanMetrics::empty(floor.id);
    let grid = analyze_floor_grid(floor, pitch_mm);

    // 1. PLAN-001: 内部未割当スペース
    if let Some(ref g) = grid {
        let sub_area_mm2 = (g.sub_cell_mm as i128) * (g.sub_cell_mm as i128);
        metrics.internal_void_subcells = g.internal_void_indices.len();
        metrics.internal_void_area_mm2 = (g.internal_void_indices.len() as i128) * sub_area_mm2;

        if !g.internal_void_indices.is_empty()
            && let Some(rep) = report.as_deref_mut()
        {
            let area_m2 = metrics.internal_void_area_mm2 as f64 / 1_000_000.0;
            let div = (pitch_mm / g.sub_cell_mm).max(1);
            let mut pitch_coords = BTreeSet::new();
            let mut adjacent_names = BTreeSet::new();
            let mut touches_ext = false;

            for &(sx, sy) in &g.internal_void_indices {
                pitch_coords.insert((sx.div_euclid(div), sy.div_euclid(div)));
                let col = (sx - g.gx0) as isize;
                let row = (sy - g.gy0) as isize;
                for (dc, dr) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
                    let nc = col + dc;
                    let nr = row + dr;
                    if nc < 0 || nc >= g.width as isize || nr < 0 || nr >= g.height as isize {
                        continue;
                    }
                    let n_idx = nr as usize * g.width + nc as usize;
                    if g.exterior_reachable[n_idx] {
                        touches_ext = true;
                    }
                    match g.cells[n_idx] {
                        CellClass::Room(r_idx) => {
                            adjacent_names.insert(floor.rooms[r_idx].name.clone());
                        }
                        CellClass::Stair(_) => {
                            adjacent_names.insert("階段".to_string());
                        }
                        _ => {}
                    }
                }
            }
            let coords_str: Vec<String> = pitch_coords
                .iter()
                .take(24)
                .map(|(x, y)| format!("({x},{y})"))
                .collect();
            let adj_str = adjacent_names.into_iter().collect::<Vec<_>>().join(", ");
            let ext_hint = if touches_ext {
                " (外周近接のため屋外 '.' へ凹ませることも可能)"
            } else {
                ""
            };
            rep.diagnostics.push(Diagnostic {
                rule_id: "PLAN-001".to_string(),
                severity: Severity::Error,
                floor_id: Some(floor.id),
                target_ids: vec![floor.id.to_string()],
                location: g
                    .internal_void_indices
                    .first()
                    .map(|&(sx, sy)| Point2::new(sx * g.sub_cell_mm, sy * g.sub_cell_mm)),
                message: format!(
                    "階 '{}' 内部に未割当空白が {:.2}m² ({} subcells) あります。座標=[{}], 隣接候補=[{}]{}",
                    floor.name,
                    area_m2,
                    g.internal_void_indices.len(),
                    coords_str.join(","),
                    adj_str,
                    ext_hint
                ),
                expected: Some("internal_void_area == 0.0m2".to_string()),
                actual: Some(format!("{area_m2:.2}m2")),
            });
        }
    }

    // 2. PLAN-002: 廊下・ホール面積過大
    let mut total_interior_double: i128 = 0;
    let mut hallway_double: i128 = 0;
    let mut max_habitable_double: i128 = 0;
    let mut has_habitable = false;
    for r in &floor.rooms {
        if r.is_void || r.kind == RoomKind::Void || r.kind == RoomKind::Balcony {
            continue;
        }
        if !is_valid_simple_polygon(&r.polygon) {
            continue;
        }
        let area2 = abs_double_area(&r.polygon);
        total_interior_double += area2;
        if r.kind == RoomKind::Hallway {
            hallway_double += area2;
        }
        if matches!(r.kind, RoomKind::Bedroom | RoomKind::Living) {
            has_habitable = true;
            max_habitable_double = max_habitable_double.max(area2);
        }
    }
    if total_interior_double > 0 && hallway_double > 0 {
        let ratio_x100 = ((hallway_double * 10_000) / total_interior_double) as u32;
        metrics.hallway_ratio_pct_x100 = ratio_x100;
        // 008 §5.2: 小面積 2F 以上（実室内面積 < 54.0 m²、2倍面積基準で 108_000_000 mm² 未満）は
        // Warning しきい値を max(max_hallway_ratio_percent, 25) へ自動緩和（Hard 上限は不変）。
        let is_small_upper_floor = floor.floor_index >= 2 && total_interior_double < 108_000_000;
        let warn_threshold_pct = if is_small_upper_floor {
            config.max_hallway_ratio_percent.max(25)
        } else {
            config.max_hallway_ratio_percent
        };
        let hard_threshold_pct = config
            .hard_max_hallway_ratio_percent
            .max(warn_threshold_pct);
        let warn_ratio_x100 = warn_threshold_pct as u32 * 100;
        let hard_ratio_x100 = hard_threshold_pct as u32 * 100;

        let exceeds_max_hab_warn =
            floor.floor_index >= 2 && has_habitable && hallway_double > max_habitable_double;
        let exceeds_max_hab_hard = floor.floor_index >= 2
            && has_habitable
            && hallway_double * 2 > max_habitable_double * 3;
        metrics.hallway_exceeds_max_habitable = exceeds_max_hab_warn;

        let is_hard = ratio_x100 > hard_ratio_x100 || exceeds_max_hab_hard;
        let is_warn = !is_hard && (ratio_x100 > warn_ratio_x100 || exceeds_max_hab_warn);

        if (is_hard || is_warn)
            && let Some(rep) = report.as_deref_mut()
        {
            let ratio_pct = ratio_x100 as f64 / 100.0;
            let hall_tatami = (hallway_double as f64 / 2_000_000.0) / 1.6562;
            let max_hab_tatami = (max_habitable_double as f64 / 2_000_000.0) / 1.6562;
            let candidates: Vec<String> = floor
                .rooms
                .iter()
                .filter(|r| {
                    matches!(
                        r.kind,
                        RoomKind::Bedroom | RoomKind::Living | RoomKind::Storage
                    )
                })
                .map(|r| r.name.clone())
                .collect();
            let reason = if is_hard {
                if exceeds_max_hab_hard && ratio_x100 > hard_ratio_x100 {
                    format!(
                        "廊下比率 {ratio_pct:.1}% > 硬上限 {hard_threshold_pct}% かつ 2F以上廊下 ({hall_tatami:.1}畳) > 最大居室1.5倍 ({max_hab_tatami:.1}畳)"
                    )
                } else if exceeds_max_hab_hard {
                    format!(
                        "2F以上廊下 ({hall_tatami:.1}畳) が最大居室 ({max_hab_tatami:.1}畳) の1.5倍を超過"
                    )
                } else {
                    format!("廊下比率 {ratio_pct:.1}% > 硬上限 {hard_threshold_pct}%")
                }
            } else if exceeds_max_hab_warn && ratio_x100 > warn_ratio_x100 {
                format!(
                    "廊下比率 {ratio_pct:.1}% > 警告上限 {warn_threshold_pct}% かつ 2F以上廊下 ({hall_tatami:.1}畳) > 最大居室 ({max_hab_tatami:.1}畳)"
                )
            } else if exceeds_max_hab_warn {
                format!("2F以上廊下 ({hall_tatami:.1}畳) が最大居室 ({max_hab_tatami:.1}畳) を超過")
            } else {
                format!("廊下比率 {ratio_pct:.1}% > 警告上限 {warn_threshold_pct}%")
            };
            rep.diagnostics.push(Diagnostic {
                rule_id: "PLAN-002".to_string(),
                severity: if is_hard {
                    Severity::Error
                } else {
                    Severity::Warning
                },
                floor_id: Some(floor.id),
                target_ids: floor
                    .rooms
                    .iter()
                    .filter(|r| r.kind == RoomKind::Hallway)
                    .map(|r| r.id.to_string())
                    .collect(),
                location: None,
                message: format!(
                    "階 '{}' の廊下・ホールが過大です（{reason}）。拡張候補=[{}]",
                    floor.name,
                    candidates.join(", ")
                ),
                expected: Some(format!(
                    "<= {warn_threshold_pct}% (硬上限 {hard_threshold_pct}%)"
                )),
                actual: Some(format!("{ratio_pct:.1}% ({hall_tatami:.1}畳)")),
            });
        }
    }

    // 3. PLAN-003: 動線到達性・孤立部屋・寝室貫通
    let (unreachable, no_exit, origin_name) = evaluate_floor_connectivity(floor, all_floors);
    metrics.unreachable_room_ids = unreachable.clone();
    if !unreachable.is_empty()
        && let Some(rep) = report.as_deref_mut()
    {
        let room_names: Vec<String> = floor
            .rooms
            .iter()
            .filter(|r| unreachable.contains(&r.id))
            .map(|r| r.name.clone())
            .collect();
        let origin_label = origin_name.unwrap_or_else(|| "起点".to_string());
        let no_exit_note = if !no_exit.is_empty() {
            format!("（出入口なし: {}件）", no_exit.len())
        } else {
            String::new()
        };
        rep.diagnostics.push(Diagnostic {
            rule_id: "PLAN-003".to_string(),
            severity: Severity::Error,
            floor_id: Some(floor.id),
            target_ids: unreachable.iter().map(|id| id.to_string()).collect(),
            location: None,
            message: format!(
                "階 '{}' で起点 '{}' から他室を通り抜けずに到達できない孤立部屋があります: [{}]{no_exit_note}。共有壁にドアを追加して接続してください。",
                floor.name,
                origin_label,
                room_names.join(", ")
            ),
            expected: Some("all non-void non-balcony rooms reachable".to_string()),
            actual: Some(format!("unreachable={}", unreachable.len())),
        });
    }

    // 4. PLAN-004 / PLAN-005A / PLAN-005B / PLAN-005C(一部)
    if let Some(ref g) = grid {
        let mut room_cells: BTreeMap<usize, Vec<(i64, i64)>> = BTreeMap::new();
        let mut stair_cells: BTreeMap<usize, Vec<(i64, i64)>> = BTreeMap::new();
        for row in 0..g.height {
            for col in 0..g.width {
                let coord = (g.gx0 + col as i64, g.gy0 + row as i64);
                match g.cells[row * g.width + col] {
                    CellClass::Room(idx) | CellClass::Balcony(idx) => {
                        room_cells.entry(idx).or_default().push(coord);
                    }
                    CellClass::Stair(idx) => {
                        stair_cells.entry(idx).or_default().push(coord);
                    }
                    CellClass::Empty => {}
                }
            }
        }

        let p = g.pitch_mm as i128;
        let sub = g.sub_cell_mm as i128;
        let toilet_long_min = (p * 3) / 2;

        // 部屋単位チェック
        for (r_idx, room) in floor.rooms.iter().enumerate() {
            let Some(cells) = room_cells.get(&r_idx) else {
                continue;
            };
            // PLAN-004: 飛び地
            let comps = connected_components(cells);
            if comps.len() >= 2 {
                metrics.disconnected_room_ids.insert(room.id);
                if let Some(rep) = report.as_deref_mut() {
                    let reps_str: Vec<String> =
                        comps.iter().map(|(x, y)| format!("({x},{y})")).collect();
                    rep.diagnostics.push(Diagnostic {
                        rule_id: "PLAN-004".to_string(),
                        severity: Severity::Error,
                        floor_id: Some(floor.id),
                        target_ids: vec![room.id.to_string()],
                        location: Some(Point2::new(comps[0].0 * g.sub_cell_mm, comps[0].1 * g.sub_cell_mm)),
                        message: format!(
                            "階 '{}' の部屋 '{}' が {} 個の非連結領域（飛び地）に分かれています: [{}]",
                            floor.name,
                            room.name,
                            comps.len(),
                            reps_str.join(", ")
                        ),
                        expected: Some("single connected component".to_string()),
                        actual: Some(format!("components={}", comps.len())),
                    });
                }
            }

            let (short_c, long_c, rect_area) = largest_inscribed_rectangle(cells);
            let short_mm = short_c as i128 * sub;
            let long_mm = long_c as i128 * sub;

            // PLAN-005A: 定型設備最小フットプリント
            match room.kind {
                RoomKind::Bathroom => {
                    if short_mm < 2 * p || long_mm < 2 * p {
                        metrics.hard_equipment_violations.insert(room.id);
                        if let Some(rep) = report.as_deref_mut() {
                            rep.diagnostics.push(Diagnostic {
                                rule_id: "PLAN-005A".to_string(),
                                severity: Severity::Error,
                                floor_id: Some(floor.id),
                                target_ids: vec![room.id.to_string()],
                                location: room.polygon.first().copied(),
                                message: format!(
                                    "浴室 '{}' の最大内接矩形が {}x{}mm で最小 2Px2P ({}x{}mm) 未満です",
                                    room.name, short_mm, long_mm, 2 * p, 2 * p
                                ),
                                expected: Some(format!(">= {}x{}mm", 2 * p, 2 * p)),
                                actual: Some(format!("{short_mm}x{long_mm}mm")),
                            });
                        }
                    }
                }
                RoomKind::Toilet => {
                    if short_mm < p || long_mm < toilet_long_min {
                        metrics.hard_equipment_violations.insert(room.id);
                        if let Some(rep) = report.as_deref_mut() {
                            rep.diagnostics.push(Diagnostic {
                                rule_id: "PLAN-005A".to_string(),
                                severity: Severity::Error,
                                floor_id: Some(floor.id),
                                target_ids: vec![room.id.to_string()],
                                location: room.polygon.first().copied(),
                                message: format!(
                                    "トイレ '{}' の最大内接矩形が {}x{}mm で最小 1Px1.5P ({}x{}mm) 未満です",
                                    room.name, short_mm, long_mm, p, toilet_long_min
                                ),
                                expected: Some(format!(">= {}x{}mm", p, toilet_long_min)),
                                actual: Some(format!("{short_mm}x{long_mm}mm")),
                            });
                        }
                    }
                }
                RoomKind::Washroom => {
                    if (short_mm < 2 * p || long_mm < 2 * p)
                        && let Some(rep) = report.as_deref_mut()
                    {
                        rep.diagnostics.push(Diagnostic {
                            rule_id: "PLAN-005A".to_string(),
                            severity: Severity::Warning,
                            floor_id: Some(floor.id),
                            target_ids: vec![room.id.to_string()],
                            location: room.polygon.first().copied(),
                            message: format!(
                                "洗面室 '{}' の最大内接矩形が {}x{}mm で標準 2Px2P 未満です（独立手洗い・セカンド洗面の場合は許容）",
                                room.name, short_mm, long_mm
                            ),
                            expected: Some(format!(">= {}x{}mm (recommended)", 2 * p, 2 * p)),
                            actual: Some(format!("{short_mm}x{long_mm}mm")),
                        });
                    }
                }
                _ => {}
            }

            // PLAN-005B: 居室最小短辺
            if matches!(
                room.kind,
                RoomKind::Living | RoomKind::Bedroom | RoomKind::Kitchen
            ) && short_mm < 2 * p
            {
                metrics.narrow_habitable_violations.insert(room.id);
                if let Some(rep) = report.as_deref_mut() {
                    rep.diagnostics.push(Diagnostic {
                        rule_id: "PLAN-005B".to_string(),
                        severity: Severity::Error,
                        floor_id: Some(floor.id),
                        target_ids: vec![room.id.to_string()],
                        location: room.polygon.first().copied(),
                        message: format!(
                            "居室 '{}' の最大内接短辺が {}mm で最小 2P ({}mm) 未満です",
                            room.name,
                            short_mm,
                            2 * p
                        ),
                        expected: Some(format!("short_side >= {}mm", 2 * p)),
                        actual: Some(format!("{short_mm}mm")),
                    });
                }
            }

            // PLAN-005C ①: Reward Hacking（個室突起: 最大内接矩形占有率 < 80%）
            if room.kind == RoomKind::Bedroom
                && !cells.is_empty()
                && rect_area * 100 < cells.len() * 80
                && let Some(rep) = report.as_deref_mut()
            {
                let occ_pct = (rect_area * 100) as f64 / cells.len() as f64;
                rep.diagnostics.push(Diagnostic {
                    rule_id: "PLAN-005C".to_string(),
                    severity: Severity::Warning,
                    floor_id: Some(floor.id),
                    target_ids: vec![room.id.to_string()],
                    location: room.polygon.first().copied(),
                    message: format!(
                        "個室 '{}' の形状が複雑または突起を含みます（最大内接矩形占有率 {occ_pct:.1}% < 80%）。余りマスは収納化または外周凹みで整形してください。",
                        room.name
                    ),
                    expected: Some("inscribed_rect_ratio >= 80%".to_string()),
                    actual: Some(format!("{occ_pct:.1}%")),
                });
            }
        }

        // 階段 PLAN-005A
        for (s_idx, stair) in floor.stairs.iter().enumerate() {
            let Some(cells) = stair_cells.get(&s_idx) else {
                continue;
            };
            let (short_c, long_c, _) = largest_inscribed_rectangle(cells);
            let short_mm = short_c as i128 * sub;
            let long_mm = long_c as i128 * sub;
            let ok_straight = short_mm >= p && long_mm >= 4 * p;
            let ok_turn = short_mm >= 2 * p && long_mm >= 2 * p;
            if !ok_straight && !ok_turn {
                metrics.hard_stair_violations.insert(stair.id);
                if let Some(rep) = report.as_deref_mut() {
                    rep.diagnostics.push(Diagnostic {
                        rule_id: "PLAN-005A".to_string(),
                        severity: Severity::Error,
                        floor_id: Some(floor.id),
                        target_ids: vec![stair.id.to_string()],
                        location: stair.footprint.first().copied(),
                        message: format!(
                            "階段の最大内接矩形が {}x{}mm で最小 1Px4P ({}x{}mm) または 2Px2P ({}x{}mm) 未満です",
                            short_mm, long_mm, p, 4 * p, 2 * p, 2 * p
                        ),
                        expected: Some(format!(">= {}x{}mm or {}x{}mm", p, 4 * p, 2 * p, 2 * p)),
                        actual: Some(format!("{short_mm}x{long_mm}mm")),
                    });
                }
            }
        }
    }

    // 5. PLAN-005C ②③⑤（階単位ソフト制約）
    if let Some(rep) = report {
        let p2 = (pitch_mm as i128) * (pitch_mm as i128);
        let tiny_storages: Vec<&Room> = floor
            .rooms
            .iter()
            .filter(|r| {
                r.kind == RoomKind::Storage
                    && is_valid_simple_polygon(&r.polygon)
                    && abs_double_area(&r.polygon) <= p2 * 2
            })
            .collect();
        if tiny_storages.len() >= 3 {
            rep.diagnostics.push(Diagnostic {
                rule_id: "PLAN-005C".to_string(),
                severity: Severity::Warning,
                floor_id: Some(floor.id),
                target_ids: tiny_storages.iter().map(|r| r.id.to_string()).collect(),
                location: None,
                message: format!(
                    "階 '{}' に 0.5畳以下の極小収納が {} 室乱立しています。収納をまとめるか隣接居室・屋外余白へ整理してください。",
                    floor.name,
                    tiny_storages.len()
                ),
                expected: Some("<= 2 tiny storages per floor".to_string()),
                actual: Some(format!("count={}", tiny_storages.len())),
            });
        }

        // ③ 騒音隣接（Bedroom <-> Bathroom/Toilet が 600mm 以上共有）
        for (i, ra) in floor.rooms.iter().enumerate() {
            if !is_valid_simple_polygon(&ra.polygon) {
                continue;
            }
            for rb in floor.rooms.iter().skip(i + 1) {
                if !is_valid_simple_polygon(&rb.polygon) {
                    continue;
                }
                let is_noisy = (ra.kind == RoomKind::Bedroom
                    && matches!(rb.kind, RoomKind::Bathroom | RoomKind::Toilet))
                    || (rb.kind == RoomKind::Bedroom
                        && matches!(ra.kind, RoomKind::Bathroom | RoomKind::Toilet));
                if !is_noisy {
                    continue;
                }
                let mut shared = false;
                for ei in 0..ra.polygon.len() {
                    let a0 = ra.polygon[ei];
                    let a1 = ra.polygon[(ei + 1) % ra.polygon.len()];
                    for ej in 0..rb.polygon.len() {
                        let b0 = rb.polygon[ej];
                        let b1 = rb.polygon[(ej + 1) % rb.polygon.len()];
                        if collinear_overlap_len_mm(a0, a1, b0, b1) >= 600.0 {
                            shared = true;
                            break;
                        }
                    }
                    if shared {
                        break;
                    }
                }
                if shared {
                    rep.diagnostics.push(Diagnostic {
                        rule_id: "PLAN-005C".to_string(),
                        severity: Severity::Warning,
                        floor_id: Some(floor.id),
                        target_ids: vec![ra.id.to_string(), rb.id.to_string()],
                        location: None,
                        message: format!(
                            "階 '{}' で '{}' と '{}' が直接壁を共有しており騒音懸念があります。収納(WIC)を緩衝配置する等の改善を検討してください。",
                            floor.name, ra.name, rb.name
                        ),
                        expected: Some("acoustic buffer between bedroom and wet zone".to_string()),
                        actual: Some("direct shared wall >= 600mm".to_string()),
                    });
                }
            }
        }

        // ⑤ 無窓居室（Living / Bedroom）
        for room in &floor.rooms {
            if !matches!(room.kind, RoomKind::Living | RoomKind::Bedroom)
                || !is_valid_simple_polygon(&room.polygon)
            {
                continue;
            }
            let has_window = floor.walls.iter().any(|w| {
                if w.role != WallRole::Exterior {
                    return false;
                }
                floor.openings.iter().any(|o| {
                    if o.wall_id != w.id || !is_window_opening(o.kind) {
                        return false;
                    }
                    (0..room.polygon.len()).any(|ei| {
                        let e0 = room.polygon[ei];
                        let e1 = room.polygon[(ei + 1) % room.polygon.len()];
                        opening_overlaps_edge(w, o, e0, e1, 100.0)
                    })
                })
            });
            if !has_window {
                rep.diagnostics.push(Diagnostic {
                    rule_id: "PLAN-005C".to_string(),
                    severity: Severity::Warning,
                    floor_id: Some(floor.id),
                    target_ids: vec![room.id.to_string()],
                    location: room.polygon.first().copied(),
                    message: format!(
                        "階 '{}' の居室 '{}' に外壁窓が1つもありません。採光・換気のため窓を追加してください。",
                        floor.name, room.name
                    ),
                    expected: Some(">= 1 exterior window".to_string()),
                    actual: Some("0 windows".to_string()),
                });
            }
        }
    }

    metrics
}

/// ドキュメント全体の構造化メトリクスを算出する（`IncrementalPatch` 非退行比較用）。
pub fn analyze_plan_metrics(doc: &ProjectDocument, config: &ValidationConfig) -> PlanMetrics {
    let effective = effective_config_for_brief(doc, config);
    let pitch_mm = doc.building.module_grid.pitch_mm().0;
    let mut floors = BTreeMap::new();
    for floor in &doc.building.floors {
        let m = evaluate_floor_internal(floor, &doc.building.floors, pitch_mm, &effective, None);
        floors.insert(floor.id, m);
    }
    let mut sorted: Vec<_> = doc.building.floors.iter().collect();
    sorted.sort_by_key(|f| f.floor_index);
    let mut missing_floor_stair_links = 0usize;
    if sorted.len() >= 2 {
        for pair in sorted.windows(2) {
            let linked = sorted.iter().any(|f| {
                f.stairs.iter().any(|s| {
                    (s.from_floor == pair[0].id && s.to_floor == pair[1].id)
                        || (s.from_floor == pair[1].id && s.to_floor == pair[0].id)
                })
            });
            if !linked {
                missing_floor_stair_links += 1;
            }
        }
    }
    PlanMetrics {
        floors,
        missing_floor_stair_links,
    }
}

/// `PLAN-001` 〜 `PLAN-005C` の検証を実行して `report` へ診断を追記する。
pub(crate) fn validate_plan_quality(
    doc: &ProjectDocument,
    config: &ValidationConfig,
    report: &mut ValidationReport,
) {
    let effective = effective_config_for_brief(doc, config);
    let config = &effective;
    let pitch_mm = doc.building.module_grid.pitch_mm().0;
    let mut total_interior_double: i128 = 0;
    let mut total_storage_double: i128 = 0;
    let mut storage_count = 0usize;

    for floor in &doc.building.floors {
        let _ =
            evaluate_floor_internal(floor, &doc.building.floors, pitch_mm, config, Some(report));
        for r in &floor.rooms {
            if r.is_void || r.kind == RoomKind::Void || r.kind == RoomKind::Balcony {
                continue;
            }
            if !is_valid_simple_polygon(&r.polygon) {
                continue;
            }
            let area2 = abs_double_area(&r.polygon);
            total_interior_double += area2;
            if r.kind == RoomKind::Storage {
                total_storage_double += area2;
                storage_count += 1;
            }
        }
    }

    // PLAN-005C ④: 建物全体の収納率不足
    if total_interior_double > 0 {
        let ratio_pct = (total_storage_double as f64 * 100.0) / total_interior_double as f64;
        if storage_count == 0 || ratio_pct < config.min_storage_ratio_percent as f64 {
            report.diagnostics.push(Diagnostic {
                rule_id: "PLAN-005C".to_string(),
                severity: Severity::Warning,
                floor_id: None,
                target_ids: vec!["building.storage_ratio".to_string()],
                location: None,
                message: format!(
                    "建物全体の収納比率が {ratio_pct:.1}% ({storage_count}室) で推奨下限 {}% 未満です。",
                    config.min_storage_ratio_percent
                ),
                expected: Some(format!(">= {}%", config.min_storage_ratio_percent)),
                actual: Some(format!("{ratio_pct:.1}% ({storage_count} rooms)")),
            });
        }
    }
}

fn rooms_share_wall(a: &Room, b: &Room, min_overlap_mm: f64) -> bool {
    if !is_valid_simple_polygon(&a.polygon) || !is_valid_simple_polygon(&b.polygon) {
        return false;
    }
    for ei in 0..a.polygon.len() {
        let a0 = a.polygon[ei];
        let a1 = a.polygon[(ei + 1) % a.polygon.len()];
        for ej in 0..b.polygon.len() {
            let b0 = b.polygon[ej];
            let b1 = b.polygon[(ej + 1) % b.polygon.len()];
            if collinear_overlap_len_mm(a0, a1, b0, b1) >= min_overlap_mm {
                return true;
            }
        }
    }
    false
}

fn build_floor_door_graph(floor: &Floor) -> (Vec<&Room>, Vec<Vec<usize>>) {
    let rooms: Vec<&Room> = floor
        .rooms
        .iter()
        .filter(|r| !r.is_void && r.kind != RoomKind::Void && r.kind != RoomKind::Balcony)
        .collect();
    let n = rooms.len();
    let mut adj: Vec<Vec<usize>> = vec![Vec::new(); n];
    for i in 0..n {
        let ri = rooms[i];
        if ri.polygon.len() < 3 {
            continue;
        }
        for (j, rj) in rooms.iter().enumerate().skip(i + 1) {
            if rj.polygon.len() < 3 {
                continue;
            }
            let mut connected = false;
            for ei in 0..ri.polygon.len() {
                let a0 = ri.polygon[ei];
                let a1 = ri.polygon[(ei + 1) % ri.polygon.len()];
                for ej in 0..rj.polygon.len() {
                    let b0 = rj.polygon[ej];
                    let b1 = rj.polygon[(ej + 1) % rj.polygon.len()];
                    if collinear_overlap_len_mm(a0, a1, b0, b1) < 500.0 {
                        continue;
                    }
                    let mut blocked = false;
                    let mut has_door = false;
                    for w in &floor.walls {
                        if collinear_overlap_len_mm(a0, a1, w.start, w.end) >= 500.0
                            && collinear_overlap_len_mm(b0, b1, w.start, w.end) >= 500.0
                        {
                            blocked = true;
                            if floor.openings.iter().any(|o| {
                                o.wall_id == w.id
                                    && is_door_opening(o.kind)
                                    && opening_overlaps_edge(w, o, a0, a1, 300.0)
                                    && opening_overlaps_edge(w, o, b0, b1, 300.0)
                            }) {
                                has_door = true;
                            }
                        }
                    }
                    if !blocked || has_door {
                        connected = true;
                        break;
                    }
                }
                if connected {
                    break;
                }
            }
            if connected {
                adj[i].push(j);
                adj[j].push(i);
            }
        }
    }
    (rooms, adj)
}

fn shortest_hops(
    rooms: &[&Room],
    adj: &[Vec<usize>],
    from_pred: impl Fn(&Room) -> bool,
    to_pred: impl Fn(&Room) -> bool,
) -> Option<usize> {
    let mut dist = vec![None; rooms.len()];
    let mut q = VecDeque::new();
    for (i, r) in rooms.iter().enumerate() {
        if from_pred(r) {
            dist[i] = Some(0);
            q.push_back(i);
        }
    }
    while let Some(u) = q.pop_front() {
        let d = dist[u].unwrap();
        if to_pred(rooms[u]) && d > 0 {
            return Some(d);
        }
        for &v in &adj[u] {
            if dist[v].is_none() {
                dist[v] = Some(d + 1);
                q.push_back(v);
            }
        }
    }
    None
}

/// 1F 動線ホップ数（`Entrance -> Washroom -> Living`、`Kitchen -> Washroom`）を決定論計測する。
pub fn compute_circulation_hops(doc: &ProjectDocument) -> CirculationHopsSummary {
    let Some(floor) = doc
        .building
        .floors
        .iter()
        .find(|f| f.floor_index == 1)
        .or_else(|| doc.building.floors.first())
    else {
        return CirculationHopsSummary::default();
    };
    let (rooms, adj) = build_floor_door_graph(floor);
    CirculationHopsSummary {
        entrance_to_washroom: shortest_hops(
            &rooms,
            &adj,
            |r| r.kind == RoomKind::Entrance,
            |r| r.kind == RoomKind::Washroom,
        ),
        washroom_to_living: shortest_hops(
            &rooms,
            &adj,
            |r| r.kind == RoomKind::Washroom,
            |r| r.kind == RoomKind::Living,
        ),
        kitchen_to_washroom: shortest_hops(
            &rooms,
            &adj,
            |r| r.kind == RoomKind::Kitchen,
            |r| r.kind == RoomKind::Washroom,
        ),
    }
}

/// 上下階外壁の直下率（%）を既定許容誤差（`ValidationConfig::default().upper_wall_alignment_tolerance`）で算出する。
/// 単階建物の場合は `None`。
pub fn compute_exterior_wall_support_ratio_percent(doc: &ProjectDocument) -> Option<f64> {
    compute_exterior_wall_support_ratio_percent_with_tolerance(
        doc,
        ValidationConfig::default().upper_wall_alignment_tolerance,
    )
}

/// 上下階外壁の直下率（%）を指定許容誤差で算出する。単階建物の場合は `None`。
pub fn compute_exterior_wall_support_ratio_percent_with_tolerance(
    doc: &ProjectDocument,
    tolerance: Mm,
) -> Option<f64> {
    let mut floors: Vec<&Floor> = doc.building.floors.iter().collect();
    floors.sort_by_key(|f| f.floor_index);
    if floors.len() < 2 {
        return None;
    }
    let mut total_ext = 0.0_f64;
    let mut supported_ext = 0.0_f64;
    for pair in floors.windows(2) {
        let lower_segs: Vec<(Point2, Point2)> =
            pair[0].walls.iter().map(|w| (w.start, w.end)).collect();
        for uw in &pair[1].walls {
            if !is_interior_exterior_wall(pair[1], uw) {
                continue;
            }
            let dx = (uw.end.x.0 - uw.start.x.0) as f64;
            let dy = (uw.end.y.0 - uw.start.y.0) as f64;
            let len = (dx * dx + dy * dy).sqrt();
            total_ext += len;
            if wall_segments_covered_within_tolerance(uw.start, uw.end, &lower_segs, tolerance) {
                supported_ext += len;
            }
        }
    }
    if total_ext <= 0.0 {
        None
    } else {
        Some((supported_ext * 100.0) / total_ext)
    }
}

fn primary_daylight_vector(north_azimuth_deg: f64) -> (f64, f64) {
    let rad = north_azimuth_deg.to_radians();
    let sx = -rad.sin();
    let sy = -rad.cos();
    // 最も近い主方位へスナップ
    let cardinals = [(0.0, 1.0), (0.0, -1.0), (1.0, 0.0), (-1.0, 0.0)];
    cardinals
        .into_iter()
        .max_by(|a, b| (a.0 * sx + a.1 * sy).total_cmp(&(b.0 * sx + b.1 * sy)))
        .unwrap_or((0.0, -1.0))
}

fn wall_direction_matches_side(wall: &Wall, floor: &Floor, room: &Room, side: (f64, f64)) -> bool {
    // 部屋重心から壁中点へ向かうベクトルが side と一致するか
    if room.polygon.is_empty() {
        return false;
    }
    let cx = room.polygon.iter().map(|p| p.x.0 as f64).sum::<f64>() / room.polygon.len() as f64;
    let cy = room.polygon.iter().map(|p| p.y.0 as f64).sum::<f64>() / room.polygon.len() as f64;
    let mx = (wall.start.x.0 + wall.end.x.0) as f64 / 2.0;
    let my = (wall.start.y.0 + wall.end.y.0) as f64 / 2.0;
    let dx = mx - cx;
    let dy = my - cy;
    let len = (dx * dx + dy * dy).sqrt();
    if len <= 1.0 {
        return false;
    }
    let _ = floor;
    (dx / len) * side.0 + (dy / len) * side.1 >= 0.5
}

fn count_distinct_window_walls(floor: &Floor, room: &Room) -> usize {
    let mut walls_with_window = BTreeSet::new();
    for w in &floor.walls {
        if w.role != WallRole::Exterior {
            continue;
        }
        let has_win = floor.openings.iter().any(|o| {
            o.wall_id == w.id
                && is_window_opening(o.kind)
                && (0..room.polygon.len()).any(|ei| {
                    let e0 = room.polygon[ei];
                    let e1 = room.polygon[(ei + 1) % room.polygon.len()];
                    opening_overlaps_edge(w, o, e0, e1, 100.0)
                })
        });
        if has_win {
            // 辺の向き (水平/垂直 + 位置符号) をまとめてカウント
            let key = if w.start.y == w.end.y {
                (0i32, w.start.y.0)
            } else {
                (1i32, w.start.x.0)
            };
            walls_with_window.insert(key);
        }
    }
    walls_with_window.len()
}

fn count_exterior_corners(floor: &Floor) -> usize {
    // 同一直線上に接続する中継点は角数から除外するため、2 本が直交する端点のみ角として数える
    let mut adj: BTreeMap<(i64, i64), Vec<(i64, i64)>> = BTreeMap::new();
    for w in &floor.walls {
        if !is_interior_exterior_wall(floor, w) {
            continue;
        }
        let a = (w.start.x.0, w.start.y.0);
        let b = (w.end.x.0, w.end.y.0);
        adj.entry(a).or_default().push(b);
        adj.entry(b).or_default().push(a);
    }
    let mut corners = 0usize;
    for (&p, nbrs) in &adj {
        if nbrs.len() == 2 {
            let v1 = (
                nbrs[0].0 as i128 - p.0 as i128,
                nbrs[0].1 as i128 - p.1 as i128,
            );
            let v2 = (
                nbrs[1].0 as i128 - p.0 as i128,
                nbrs[1].1 as i128 - p.1 as i128,
            );
            if v1.0 * v2.1 - v1.1 * v2.0 != 0 {
                corners += 1;
            }
        } else if !nbrs.is_empty() {
            corners += 1;
        }
    }
    corners
}

fn rule_to_axis(rule_id: &str, message: &str) -> Option<DesignPrincipleAxis> {
    match rule_id {
        "PLAN-002" | "PLAN-007" | "LAW-001" | "STRUCT-001" | "STRUCT-002" | "WALL-001"
        | "WALL-002" | "WALL-003" | "STAIR-001" | "STAIR-002" | "STAIR-003" => {
            Some(DesignPrincipleAxis::StructureCost)
        }
        "PLAN-003" | "STRUCT-003" | "CIRC-001" | "CIRC-002" | "CIRC-003" | "CIRC-004" => {
            Some(DesignPrincipleAxis::DailyCirculation)
        }
        "LAW-002" => Some(DesignPrincipleAxis::PassiveSite),
        "PLAN-006" | "PLAN-009" => Some(DesignPrincipleAxis::SpatialComfort),
        "PLAN-008" => Some(DesignPrincipleAxis::ZoningAcoustics),
        "PLAN-005C" => {
            if message.contains("騒音懸念") {
                Some(DesignPrincipleAxis::ZoningAcoustics)
            } else if message.contains("外壁窓が1つもありません") {
                Some(DesignPrincipleAxis::PassiveSite)
            } else if message.contains("収納比率") {
                Some(DesignPrincipleAxis::StorageFirst)
            } else {
                Some(DesignPrincipleAxis::SpatialComfort)
            }
        }
        _ => None,
    }
}

fn brief_rank_weight(doc: &ProjectDocument, axis: DesignPrincipleAxis) -> f64 {
    let Some(brief) = &doc.design_brief else {
        return 0.0;
    };
    match brief.priority_ranking.iter().position(|a| *a == axis) {
        Some(0) => 1.0,
        Some(1) => 0.75,
        Some(2) => 0.5,
        Some(_) => 0.25,
        None => 0.0,
    }
}

/// 検証済みドキュメントに対する決定論的品質スコア（0..=100）および 7 軸別スコアを算出する。
pub fn score_floorplan_quality(
    doc: &ProjectDocument,
    report: &ValidationReport,
) -> PlanQualityScore {
    let has_brief = doc.design_brief.is_some();
    let struct_priority = brief_top2_contains(doc, DesignPrincipleAxis::StructureCost);
    let storage_priority = brief_top2_contains(doc, DesignPrincipleAxis::StorageFirst);
    let zoning_priority = brief_top2_contains(doc, DesignPrincipleAxis::ZoningAcoustics);
    let flex_priority = brief_top2_contains(doc, DesignPrincipleAxis::FutureFlexibility);

    let mut score: i32 = 100;
    let mut deductions = Vec::new();
    let mut axis_scores: BTreeMap<DesignPrincipleAxis, i32> = ALL_DESIGN_PRINCIPLE_AXES
        .into_iter()
        .map(|a| (a, 100))
        .collect();

    let deduct_axis =
        |map: &mut BTreeMap<DesignPrincipleAxis, i32>, axis: DesignPrincipleAxis, pts: i32| {
            if let Some(v) = map.get_mut(&axis) {
                *v -= pts;
            }
        };

    // DesignBrief 設定時は 7 軸補助減点も順位重み付きで total / deductions に反映する
    let apply_brief_weighted_deduction = |score: &mut i32,
                                          axis_scores: &mut BTreeMap<DesignPrincipleAxis, i32>,
                                          deductions: &mut Vec<PlanQualityDeduction>,
                                          axis: DesignPrincipleAxis,
                                          rule_id: &str,
                                          raw_pts: i32,
                                          reason: String| {
        if raw_pts <= 0 {
            return;
        }
        deduct_axis(axis_scores, axis, raw_pts);
        if has_brief {
            let weighted = ((raw_pts as f64) * brief_rank_weight(doc, axis))
                .round()
                .clamp(0.0, 255.0) as u8;
            if weighted > 0 {
                *score -= weighted as i32;
                deductions.push(PlanQualityDeduction {
                    rule_id: rule_id.to_string(),
                    axis: Some(axis),
                    points: weighted,
                    reason,
                });
            }
        }
    };

    for d in &report.diagnostics {
        let axis = rule_to_axis(&d.rule_id, &d.message);
        let base_pts: u8 = match d.rule_id.as_str() {
            "PLAN-005A" if d.severity == Severity::Warning => 3,
            "PLAN-002" if d.severity == Severity::Warning => {
                if struct_priority {
                    12
                } else {
                    8
                }
            }
            "PLAN-001" | "PLAN-002" | "PLAN-003" | "PLAN-004" | "PLAN-005A" | "PLAN-005B" => 15,
            "PLAN-005C" => {
                if d.message.contains("複雑または突起") || d.message.contains("極小収納")
                {
                    8
                } else if d.message.contains("騒音懸念") {
                    if zoning_priority { 12 } else { 6 }
                } else if d.message.contains("外壁窓が1つもありません") {
                    5
                } else if d.message.contains("収納比率") && storage_priority {
                    8
                } else {
                    4
                }
            }
            "STRUCT-001" if d.severity == Severity::Warning => {
                if struct_priority {
                    6
                } else {
                    3
                }
            }
            "STRUCT-001" => 15,
            "STRUCT-002" | "STRUCT-003" | "WALL-001" | "WALL-002" | "WALL-003" | "STAIR-001"
            | "STAIR-002" | "CIRC-001" => 15,
            "STAIR-003" | "CIRC-003" | "CIRC-004" if d.severity == Severity::Error => 15,
            "STAIR-003" | "CIRC-002" | "CIRC-003" | "CIRC-004" => 3,
            "LAW-001" | "LAW-002" | "PLAN-006" | "PLAN-007" | "PLAN-008" | "PLAN-009" => 4,
            _ if d.severity == Severity::Error => 10,
            _ => 0,
        };
        if base_pts > 0 {
            score -= base_pts as i32;
            if let Some(ax) = axis {
                deduct_axis(&mut axis_scores, ax, base_pts as i32);
            }
            deductions.push(PlanQualityDeduction {
                rule_id: d.rule_id.clone(),
                axis,
                points: base_pts,
                reason: d.message.clone(),
            });
        }
    }

    // 1. StructureCost: 廊下率 + 直下率 + 外周凹凸
    let mut total_interior_double: i128 = 0;
    let mut total_storage_double: i128 = 0;
    for floor in &doc.building.floors {
        let mut total_d: i128 = 0;
        let mut hall_d: i128 = 0;
        for r in &floor.rooms {
            if r.is_void
                || r.kind == RoomKind::Void
                || r.kind == RoomKind::Balcony
                || !is_valid_simple_polygon(&r.polygon)
            {
                continue;
            }
            let a = abs_double_area(&r.polygon);
            total_d += a;
            total_interior_double += a;
            if r.kind == RoomKind::Hallway {
                hall_d += a;
            }
            if r.kind == RoomKind::Storage {
                total_storage_double += a;
            }
        }
        if total_d > 0 {
            let pct = (hall_d as f64 * 100.0) / total_d as f64;
            if pct > 15.0 && pct <= 20.0 {
                let mut pts = (pct - 15.0).ceil() as u8;
                if struct_priority {
                    pts = pts.saturating_mul(2);
                }
                score -= pts as i32;
                deduct_axis(
                    &mut axis_scores,
                    DesignPrincipleAxis::StructureCost,
                    pts as i32,
                );
                deductions.push(PlanQualityDeduction {
                    rule_id: "SCORE-HALLWAY".to_string(),
                    axis: Some(DesignPrincipleAxis::StructureCost),
                    points: pts,
                    reason: format!("階 '{}' の廊下比率が {pct:.1}%（理想15%以下）", floor.name),
                });
            }
        }
        let corners = count_exterior_corners(floor);
        if corners > 4 {
            let extra = (corners - 4) as i32;
            let pen = if struct_priority {
                extra * 4
            } else {
                extra * 2
            };
            apply_brief_weighted_deduction(
                &mut score,
                &mut axis_scores,
                &mut deductions,
                DesignPrincipleAxis::StructureCost,
                "SCORE-CORNERS",
                pen,
                format!("階 '{}' の外周角数が {corners}（箱形4角超過）", floor.name),
            );
        }
    }
    if let Some(support_pct) = compute_exterior_wall_support_ratio_percent(doc)
        && support_pct < 100.0
    {
        let deficit = (100.0 - support_pct) * 0.4;
        let axis_pen = if struct_priority {
            (deficit * 2.0).round() as i32
        } else {
            deficit.round() as i32
        };
        deduct_axis(
            &mut axis_scores,
            DesignPrincipleAxis::StructureCost,
            axis_pen,
        );
        let total_pen = if has_brief {
            ((axis_pen as f64) * brief_rank_weight(doc, DesignPrincipleAxis::StructureCost))
                .round()
                .clamp(0.0, 255.0) as u8
        } else {
            (((100.0 - support_pct) * 0.25).round() as u8).max(1)
        };
        if total_pen > 0 {
            score -= total_pen as i32;
            deductions.push(PlanQualityDeduction {
                rule_id: "SCORE-SUPPORT-RATIO".to_string(),
                axis: Some(DesignPrincipleAxis::StructureCost),
                points: total_pen,
                reason: format!("上階外壁の直下率が {support_pct:.1}%（理想100%）"),
            });
        }
    }

    // 2. StorageFirst: 収納率 & 玄関/キッチン/寝室隣接収納
    if total_interior_double > 0 {
        let storage_pct = (total_storage_double as f64 * 100.0) / total_interior_double as f64;
        let target_pct = if storage_priority { 14.0 } else { 10.0 };
        if storage_pct < target_pct {
            let pen = ((target_pct - storage_pct) * 3.0).ceil() as i32;
            deduct_axis(&mut axis_scores, DesignPrincipleAxis::StorageFirst, pen);
        }
        let has_adj_storage = |target_kind: RoomKind| -> bool {
            doc.building.floors.iter().any(|f| {
                f.rooms.iter().any(|r| {
                    r.kind == target_kind
                        && f.rooms
                            .iter()
                            .any(|s| s.kind == RoomKind::Storage && rooms_share_wall(r, s, 300.0))
                })
            })
        };
        for target_kind in [RoomKind::Entrance, RoomKind::Kitchen, RoomKind::Bedroom] {
            let exists = doc
                .building
                .floors
                .iter()
                .any(|f| f.rooms.iter().any(|r| r.kind == target_kind));
            if exists && !has_adj_storage(target_kind) {
                apply_brief_weighted_deduction(
                    &mut score,
                    &mut axis_scores,
                    &mut deductions,
                    DesignPrincipleAxis::StorageFirst,
                    "SCORE-STORAGE-ADJ",
                    10,
                    format!("{target_kind:?} に隣接する収納がありません"),
                );
            }
        }
    }

    // 3. DailyCirculation: 最短ホップ数評価
    let hops = compute_circulation_hops(doc);
    for (label, h_opt) in [
        ("玄関→洗面", hops.entrance_to_washroom),
        ("洗面→リビング", hops.washroom_to_living),
        ("キッチン→洗面", hops.kitchen_to_washroom),
    ] {
        if let Some(h) = h_opt
            && h > 2
        {
            apply_brief_weighted_deduction(
                &mut score,
                &mut axis_scores,
                &mut deductions,
                DesignPrincipleAxis::DailyCirculation,
                "SCORE-CIRCULATION",
                ((h - 2) * 8) as i32,
                format!("動線 {label} が {h} ホップ（理想2ホップ以内）"),
            );
        }
    }

    // 4. PassiveSite: 主採光面への接道 & 2面窓
    let daylight_vec = primary_daylight_vector(doc.site.north_azimuth_deg);
    for floor in &doc.building.floors {
        for r in &floor.rooms {
            if !matches!(r.kind, RoomKind::Living | RoomKind::Bedroom) {
                continue;
            }
            let touches_daylight = floor.walls.iter().any(|w| {
                w.role == WallRole::Exterior
                    && polygon_overlaps_wall(&r.polygon, w, 500.0)
                    && wall_direction_matches_side(w, floor, r, daylight_vec)
            });
            if !touches_daylight {
                apply_brief_weighted_deduction(
                    &mut score,
                    &mut axis_scores,
                    &mut deductions,
                    DesignPrincipleAxis::PassiveSite,
                    "SCORE-DAYLIGHT",
                    10,
                    format!("居室 '{}' が主採光面外壁に接していません", r.name),
                );
            }
            if r.kind == RoomKind::Living && count_distinct_window_walls(floor, r) < 2 {
                apply_brief_weighted_deduction(
                    &mut score,
                    &mut axis_scores,
                    &mut deductions,
                    DesignPrincipleAxis::PassiveSite,
                    "SCORE-DAYLIGHT",
                    10,
                    format!("LDK '{}' の採光窓が2面未満です", r.name),
                );
            }
        }
    }

    // 5. ZoningAcoustics: LDK <-> Bedroom 直接隣接（PLAN-005C の寝室<->水回りは上で減点済み）
    for floor in &doc.building.floors {
        for (i, ra) in floor.rooms.iter().enumerate() {
            for rb in floor.rooms.iter().skip(i + 1) {
                let ldk_bed = (ra.kind == RoomKind::Living && rb.kind == RoomKind::Bedroom)
                    || (ra.kind == RoomKind::Bedroom && rb.kind == RoomKind::Living);
                if ldk_bed && rooms_share_wall(ra, rb, 600.0) {
                    let pen = if zoning_priority { 16 } else { 8 };
                    apply_brief_weighted_deduction(
                        &mut score,
                        &mut axis_scores,
                        &mut deductions,
                        DesignPrincipleAxis::ZoningAcoustics,
                        "SCORE-LDK-BEDROOM",
                        pen,
                        format!("'{}' と '{}' が直接壁を共有しています", ra.name, rb.name),
                    );
                }
            }
        }
    }

    // 6. FutureFlexibility: 1F 居室有無 & 主要ドア幅
    let has_1f_bedroom = doc
        .building
        .floors
        .iter()
        .any(|f| f.floor_index == 1 && f.rooms.iter().any(|r| r.kind == RoomKind::Bedroom));
    if !doc.building.floors.is_empty() && !has_1f_bedroom {
        apply_brief_weighted_deduction(
            &mut score,
            &mut axis_scores,
            &mut deductions,
            DesignPrincipleAxis::FutureFlexibility,
            "SCORE-FLEXIBILITY",
            if flex_priority { 30 } else { 15 },
            "1F に寝室候補の居室がありません".to_string(),
        );
    }
    let door_target = if flex_priority { 850 } else { 780 };
    let mut narrow_doors = 0i32;
    for floor in &doc.building.floors {
        for o in &floor.openings {
            if is_door_opening(o.kind) && o.width.0 < door_target {
                narrow_doors += 1;
            }
        }
    }
    if narrow_doors > 0 {
        apply_brief_weighted_deduction(
            &mut score,
            &mut axis_scores,
            &mut deductions,
            DesignPrincipleAxis::FutureFlexibility,
            "SCORE-FLEXIBILITY",
            (narrow_doors * 5).min(30),
            format!("有効幅 {door_target}mm 未満のドアが {narrow_doors} 箇所あります"),
        );
    }

    // 7. SpatialComfort: LDK 2面窓 / 吹抜 / 天井高変化
    let has_void_or_high_ceiling = doc.building.floors.iter().any(|f| {
        f.rooms
            .iter()
            .any(|r| r.is_void || r.kind == RoomKind::Void || r.ceiling_height_override.is_some())
    });
    if !doc.building.floors.is_empty() && !has_void_or_high_ceiling {
        apply_brief_weighted_deduction(
            &mut score,
            &mut axis_scores,
            &mut deductions,
            DesignPrincipleAxis::SpatialComfort,
            "SCORE-COMFORT",
            10,
            "吹抜または天井高の変化がありません".to_string(),
        );
    }
    for floor in &doc.building.floors {
        for r in &floor.rooms {
            if r.kind == RoomKind::Living && count_distinct_window_walls(floor, r) < 2 {
                apply_brief_weighted_deduction(
                    &mut score,
                    &mut axis_scores,
                    &mut deductions,
                    DesignPrincipleAxis::SpatialComfort,
                    "SCORE-COMFORT",
                    10,
                    format!("LDK '{}' の2面窓がありません", r.name),
                );
            }
        }
    }

    // 8. Lifestyle circulation goals (Slice B-2: NotApplicable/Passed = 0 deduction)
    let circ = crate::circulation::analyze_building_circulation(doc);
    for gr in &circ.lifestyle_goal_results {
        if gr.status == crate::circulation::LifestyleGoalStatus::Failed {
            let pts: i32 = match gr.priority {
                hap_model::CirculationGoalPriority::Must => 8,
                hap_model::CirculationGoalPriority::Prefer => 4,
            };
            score -= pts;
            deduct_axis(&mut axis_scores, DesignPrincipleAxis::DailyCirculation, pts);
            deductions.push(PlanQualityDeduction {
                rule_id: "SCORE-LIFESTYLE-CIRC".to_string(),
                axis: Some(DesignPrincipleAxis::DailyCirculation),
                points: pts as u8,
                reason: format!("生活動線「{}」未達: {}", gr.name, gr.detail),
            });
        }
    }

    let clamped_axes = axis_scores
        .into_iter()
        .map(|(k, v)| (k, v.clamp(0, 100) as u8))
        .collect();

    PlanQualityScore {
        total: score.clamp(0, 100) as u8,
        axis_scores: clamped_axes,
        deductions,
    }
}
