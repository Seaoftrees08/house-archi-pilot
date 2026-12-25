use std::collections::{BTreeMap, BTreeSet, VecDeque};

use hap_engine::{ChangeSource, EngineError, PatchBatch, PatchEngine, PatchOp};
use hap_model::{
    Floor, FloorId, Mm, Opening, OpeningId, OpeningKind, Point2, ProjectDocument, Roof, RoofKind,
    Room, RoomId, RoomKind, Stair, StairId, SwingDirection, SwingSide, Wall, WallId, WallRole,
};
use hap_validator::geometry::{
    door_sweep_geometry, door_sweep_intersects_polygon, door_sweep_intersects_segment,
    door_sweeps_interfere, wall_segments_covered_within_tolerance,
};
use hap_validator::{Severity, ValidationConfig, ValidationProfile, ValidationReport};

use crate::blueprint::{
    BlueprintCompileError, BlueprintDoor, BlueprintFloor, BlueprintScope, BlueprintStair,
    CompileFloorplanBlueprintArgs, DoorPreference, GridRect, WindowStyle,
};
use crate::budget::CardinalSide;
use crate::zoning::ZoningPlan;

/// コンパイル成功結果。
#[derive(Debug, Clone)]
pub struct BlueprintCompileOutput {
    pub batch: PatchBatch,
    pub report: ValidationReport,
    pub ascii_summary: String,
    pub total_hinged_or_converted_doors: usize,
    pub corner_hugged_doors: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
enum CellOwner {
    Empty,
    Room(usize),
    Stair(usize),
    Void(usize), // 上階階段吹抜（auto or explicit）
}

impl CellOwner {
    fn is_interior_solid(self, rooms: &[CompiledRoomMeta]) -> bool {
        match self {
            Self::Empty => false,
            Self::Stair(_) | Self::Void(_) => true,
            Self::Room(idx) => rooms[idx].kind != RoomKind::Balcony,
        }
    }
}

#[derive(Debug, Clone)]
struct CompiledRoomMeta {
    key: String,
    name: String,
    kind: RoomKind,
    ceiling_height_override: Option<Mm>,
}

struct FloorRaster {
    cols: usize,
    rows: usize,
    cells: Vec<CellOwner>,
    rooms: Vec<CompiledRoomMeta>,
    collisions: BTreeSet<(usize, usize)>,
}

impl FloorRaster {
    fn get(&self, x: isize, y: isize) -> CellOwner {
        if x < 0 || y < 0 || x >= self.cols as isize || y >= self.rows as isize {
            return CellOwner::Empty;
        }
        self.cells[y as usize * self.cols + x as usize]
    }
}

fn check_locks(engine: &PatchEngine, scope: &BlueprintScope) -> Result<(), BlueprintCompileError> {
    let doc = engine.document();
    let locks = &doc.locks;
    match scope {
        BlueprintScope::FullBuilding => {
            let any_lock = locks.site_locked
                || locks.roof_locked
                || !locks.locked_floors.is_empty()
                || !locks.locked_rooms.is_empty()
                || !locks.locked_walls.is_empty()
                || !locks.locked_columns.is_empty()
                || !locks.locked_openings.is_empty()
                || !locks.locked_stairs.is_empty()
                || !locks.locked_fixtures.is_empty();
            if any_lock {
                return Err(BlueprintCompileError::DocumentContainsLockedElement);
            }
        }
        BlueprintScope::FloorOnly { floor_id } => {
            let Some(floor) = doc.building.floors.iter().find(|f| f.id == *floor_id) else {
                return Err(BlueprintCompileError::InvalidInput(format!(
                    "target floor {floor_id} does not exist"
                )));
            };
            let locked = locks.locked_floors.contains(floor_id)
                || floor
                    .rooms
                    .iter()
                    .any(|r| locks.locked_rooms.contains(&r.id))
                || floor
                    .walls
                    .iter()
                    .any(|w| locks.locked_walls.contains(&w.id))
                || floor
                    .columns
                    .iter()
                    .any(|c| locks.locked_columns.contains(&c.id))
                || floor
                    .openings
                    .iter()
                    .any(|o| locks.locked_openings.contains(&o.id))
                || floor
                    .stairs
                    .iter()
                    .any(|s| locks.locked_stairs.contains(&s.id))
                || floor
                    .fixtures
                    .iter()
                    .any(|fx| locks.locked_fixtures.contains(&fx.id))
                || doc.building.floors.iter().any(|f| {
                    f.stairs.iter().any(|s| {
                        (s.from_floor == *floor_id || s.to_floor == *floor_id)
                            && locks.locked_stairs.contains(&s.id)
                    })
                });
            if locked {
                return Err(BlueprintCompileError::FloorContainsLockedElement {
                    floor_id: *floor_id,
                });
            }
        }
    }
    Ok(())
}

fn compute_origin(
    doc: &ProjectDocument,
    scope: &BlueprintScope,
    target_floor_index: i32,
    cell_mm: i64,
) -> (i64, i64) {
    match scope {
        BlueprintScope::FullBuilding => (0, 0),
        BlueprintScope::FloorOnly { .. } => {
            let lower = doc
                .building
                .floors
                .iter()
                .find(|f| f.floor_index == target_floor_index - 1);
            let Some(lf) = lower else {
                return (0, 0);
            };
            let mut min_x = i64::MAX;
            let mut min_y = i64::MAX;
            for r in &lf.rooms {
                for p in &r.polygon {
                    min_x = min_x.min(p.x.0);
                    min_y = min_y.min(p.y.0);
                }
            }
            for w in &lf.walls {
                min_x = min_x.min(w.start.x.0.min(w.end.x.0));
                min_y = min_y.min(w.start.y.0.min(w.end.y.0));
            }
            if min_x == i64::MAX || min_y == i64::MAX {
                (0, 0)
            } else {
                (
                    min_x.div_euclid(cell_mm) * cell_mm,
                    min_y.div_euclid(cell_mm) * cell_mm,
                )
            }
        }
    }
}

fn stair_side_adjacent_cell(rect: &GridRect, side: CardinalSide) -> Vec<(isize, isize)> {
    let mut out = Vec::new();
    match side {
        CardinalSide::South => {
            for x in rect.x..(rect.x + rect.w) {
                out.push((x as isize, rect.y as isize - 1));
            }
        }
        CardinalSide::North => {
            for x in rect.x..(rect.x + rect.w) {
                out.push((x as isize, (rect.y + rect.h) as isize));
            }
        }
        CardinalSide::West => {
            for y in rect.y..(rect.y + rect.h) {
                out.push((rect.x as isize - 1, y as isize));
            }
        }
        CardinalSide::East => {
            for y in rect.y..(rect.y + rect.h) {
                out.push(((rect.x + rect.w) as isize, y as isize));
            }
        }
    }
    out
}

fn is_stair_open_edge(
    a: (usize, usize),
    b: (usize, usize),
    rect: &GridRect,
    side: CardinalSide,
) -> bool {
    // 単位グリッド辺 `(a, b)` が `rect` の `side` 辺上にあるか
    let (ax, ay) = a;
    let (bx, by) = b;
    match side {
        CardinalSide::South => {
            ay == rect.y as usize
                && by == rect.y as usize
                && ax.min(bx) >= rect.x as usize
                && ax.max(bx) <= (rect.x + rect.w) as usize
        }
        CardinalSide::North => {
            ay == (rect.y + rect.h) as usize
                && by == (rect.y + rect.h) as usize
                && ax.min(bx) >= rect.x as usize
                && ax.max(bx) <= (rect.x + rect.w) as usize
        }
        CardinalSide::West => {
            ax == rect.x as usize
                && bx == rect.x as usize
                && ay.min(by) >= rect.y as usize
                && ay.max(by) <= (rect.y + rect.h) as usize
        }
        CardinalSide::East => {
            ax == (rect.x + rect.w) as usize
                && bx == (rect.x + rect.w) as usize
                && ay.min(by) >= rect.y as usize
                && ay.max(by) <= (rect.y + rect.h) as usize
        }
    }
}

/// グリッドセル集合の単純 CCW 外周ポリゴンをトレースする（穴または非連結時は Err）。
fn trace_ccw_polygon(
    cells: &[(usize, usize)],
    origin_x: i64,
    origin_y: i64,
    cell_mm: i64,
) -> Result<Vec<Point2>, String> {
    if cells.is_empty() {
        return Err("empty cell set".to_string());
    }
    let set: BTreeSet<(usize, usize)> = cells.iter().copied().collect();

    // 4近傍連結性確認
    let mut visited = BTreeSet::new();
    let mut q = VecDeque::new();
    let first = cells[0];
    visited.insert(first);
    q.push_back(first);
    while let Some((x, y)) = q.pop_front() {
        for (nx, ny) in [
            (x as isize + 1, y as isize),
            (x as isize - 1, y as isize),
            (x as isize, y as isize + 1),
            (x as isize, y as isize - 1),
        ] {
            if nx >= 0 && ny >= 0 {
                let nc = (nx as usize, ny as usize);
                if set.contains(&nc) && visited.insert(nc) {
                    q.push_back(nc);
                }
            }
        }
    }
    if visited.len() != set.len() {
        return Err("PLAN-004: room cells are disconnected (multiple components)".to_string());
    }

    // CCW 有向境界辺を列挙（内部が左側）
    let mut adj: BTreeMap<(usize, usize), Vec<(usize, usize)>> = BTreeMap::new();
    let mut total_edges = 0usize;
    for &(x, y) in &set {
        if y == 0 || !set.contains(&(x, y - 1)) {
            adj.entry((x, y)).or_default().push((x + 1, y));
            total_edges += 1;
        }
        if !set.contains(&(x + 1, y)) {
            adj.entry((x + 1, y)).or_default().push((x + 1, y + 1));
            total_edges += 1;
        }
        if !set.contains(&(x, y + 1)) {
            adj.entry((x + 1, y + 1)).or_default().push((x, y + 1));
            total_edges += 1;
        }
        if x == 0 || !set.contains(&(x - 1, y)) {
            adj.entry((x, y + 1)).or_default().push((x, y));
            total_edges += 1;
        }
    }

    // サイクル追跡（ピンチ頂点では左回り最小角 = 外周が切れないよう右折優先）
    let mut used: BTreeSet<((usize, usize), (usize, usize))> = BTreeSet::new();
    let mut cycles: Vec<Vec<(usize, usize)>> = Vec::new();
    let all_starts: Vec<(usize, usize)> = adj.keys().copied().collect();

    for start in all_starts {
        loop {
            let next_opt = adj
                .get(&start)
                .and_then(|ns| ns.iter().copied().find(|&n| !used.contains(&(start, n))));
            let Some(first_next) = next_opt else {
                break;
            };
            let mut cycle = vec![start];
            let mut prev = start;
            let mut cur = first_next;
            used.insert((prev, cur));

            let mut steps = 0;
            while cur != start && steps <= total_edges + 2 {
                steps += 1;
                cycle.push(cur);
                let in_dx = cur.0 as isize - prev.0 as isize;
                let in_dy = cur.1 as isize - prev.1 as isize;
                // ピンチ頂点対策: 右折 -> 直進 -> 左折 -> Uターン の順で選択
                let candidates: Vec<(usize, usize)> = adj
                    .get(&cur)
                    .map(|ns| {
                        ns.iter()
                            .copied()
                            .filter(|&n| !used.contains(&(cur, n)))
                            .collect()
                    })
                    .unwrap_or_default();
                if candidates.is_empty() {
                    return Err("incomplete boundary loop".to_string());
                }
                let next = candidates
                    .into_iter()
                    .min_by_key(|&n| {
                        let out_dx = n.0 as isize - cur.0 as isize;
                        let out_dy = n.1 as isize - cur.1 as isize;
                        let cross = in_dx * out_dy - in_dy * out_dx;
                        let dot = in_dx * out_dx + in_dy * out_dy;
                        if cross < 0 {
                            0 // 右折（外側へ回り込み最小ループ分離）
                        } else if dot > 0 {
                            1 // 直進
                        } else if cross > 0 {
                            2 // 左折
                        } else {
                            3
                        }
                    })
                    .unwrap();
                used.insert((cur, next));
                prev = cur;
                cur = next;
            }
            if cur != start {
                return Err("boundary cycle did not close".to_string());
            }
            cycles.push(cycle);
        }
    }

    if cycles.len() != 1 {
        return Err(format!(
            "room polygon must be simple without holes (got {} boundary cycles)",
            cycles.len()
        ));
    }

    // 共線頂点簡約
    let raw = &cycles[0];
    let n = raw.len();
    let mut simplified = Vec::new();
    for i in 0..n {
        let prev = raw[(i + n - 1) % n];
        let curr = raw[i];
        let next = raw[(i + 1) % n];
        let d1x = curr.0 as isize - prev.0 as isize;
        let d1y = curr.1 as isize - prev.1 as isize;
        let d2x = next.0 as isize - curr.0 as isize;
        let d2y = next.1 as isize - curr.1 as isize;
        if d1x * d2y - d1y * d2x != 0 {
            simplified.push(Point2::new(
                origin_x + curr.0 as i64 * cell_mm,
                origin_y + curr.1 as i64 * cell_mm,
            ));
        }
    }
    if simplified.len() < 3 {
        return Err("degenerate simplified polygon".to_string());
    }
    Ok(simplified)
}

/// 1 階分の ASCII グリッドを描画する（AI フィードバック・Evals 共有）。
pub fn render_floor_ascii_grid(
    floor_name: &str,
    cell_mm: i64,
    cols: usize,
    rows: usize,
    cells: &[Option<&str>],
    internal_voids: &BTreeSet<(usize, usize)>,
    collisions: &BTreeSet<(usize, usize)>,
) -> String {
    let mut out = String::new();
    out.push_str(&format!(
        "[{floor_name} ASCII Grid (cell={cell_mm}mm, {cols}x{rows})]\n"
    ));
    out.push_str("   ");
    for x in 0..cols {
        out.push_str(&format!("{x:>2} "));
    }
    out.push('\n');
    for y in (0..rows).rev() {
        out.push_str(&format!("{y:>2} "));
        for x in 0..cols {
            let token = if collisions.contains(&(x, y)) {
                "!"
            } else if internal_voids.contains(&(x, y)) {
                "?"
            } else {
                cells[y * cols + x].unwrap_or(".")
            };
            let short: String = token.chars().take(2).collect();
            out.push_str(&format!("{short:>2} "));
        }
        out.push('\n');
    }
    out
}

fn find_internal_voids_in_raster(raster: &FloorRaster) -> BTreeSet<(usize, usize)> {
    let w = raster.cols + 2;
    let h = raster.rows + 2;
    let mut ext = vec![false; w * h];
    let mut q = VecDeque::new();
    let is_open = |gx: usize, gy: usize| -> bool {
        if gx == 0 || gy == 0 || gx == w - 1 || gy == h - 1 {
            return true;
        }
        let owner = raster.cells[(gy - 1) * raster.cols + (gx - 1)];
        match owner {
            CellOwner::Empty => true,
            CellOwner::Room(idx) => raster.rooms[idx].kind == RoomKind::Balcony,
            _ => false,
        }
    };

    for x in 0..w {
        for y in [0, h - 1] {
            if is_open(x, y) && !ext[y * w + x] {
                ext[y * w + x] = true;
                q.push_back((x, y));
            }
        }
    }
    for y in 0..h {
        for x in [0, w - 1] {
            if is_open(x, y) && !ext[y * w + x] {
                ext[y * w + x] = true;
                q.push_back((x, y));
            }
        }
    }
    while let Some((x, y)) = q.pop_front() {
        for (nx, ny) in [
            (x as isize + 1, y as isize),
            (x as isize - 1, y as isize),
            (x as isize, y as isize + 1),
            (x as isize, y as isize - 1),
        ] {
            if nx < 0 || ny < 0 || nx >= w as isize || ny >= h as isize {
                continue;
            }
            let (ux, uy) = (nx as usize, ny as usize);
            if !ext[uy * w + ux] && is_open(ux, uy) {
                ext[uy * w + ux] = true;
                q.push_back((ux, uy));
            }
        }
    }

    let mut voids = BTreeSet::new();
    for y in 0..raster.rows {
        for x in 0..raster.cols {
            if raster.cells[y * raster.cols + x] == CellOwner::Empty && !ext[(y + 1) * w + (x + 1)]
            {
                voids.insert((x, y));
            }
        }
    }
    voids
}

fn raster_ascii_report(
    bf: &BlueprintFloor,
    raster: &FloorRaster,
    cell_mm: i64,
    voids: &BTreeSet<(usize, usize)>,
) -> String {
    let mut labels: Vec<Option<&str>> = vec![None; raster.cols * raster.rows];
    let mut counts: BTreeMap<usize, usize> = BTreeMap::new();
    for y in 0..raster.rows {
        for x in 0..raster.cols {
            let idx = y * raster.cols + x;
            match raster.cells[idx] {
                CellOwner::Empty => {}
                CellOwner::Room(r) => {
                    labels[idx] = Some(raster.rooms[r].key.as_str());
                    *counts.entry(r).or_insert(0) += 1;
                }
                CellOwner::Stair(_) | CellOwner::Void(_) => {
                    labels[idx] = Some("ST");
                }
            }
        }
    }
    let mut out = render_floor_ascii_grid(
        &bf.name,
        cell_mm,
        raster.cols,
        raster.rows,
        &labels,
        voids,
        &raster.collisions,
    );
    let cell_area_m2 = (cell_mm as f64 / 1000.0).powi(2);
    out.push_str("[Room Metrics]\n");
    for (r_idx, meta) in raster.rooms.iter().enumerate() {
        let c = counts.get(&r_idx).copied().unwrap_or(0);
        let tatami = c as f64 * cell_area_m2 / 1.6562;
        out.push_str(&format!(
            "- {} ({}): {} cells ({tatami:.1}畳)\n",
            meta.key, meta.name, c
        ));
    }
    if !voids.is_empty() {
        let mut adj = BTreeSet::new();
        for &(vx, vy) in voids {
            for (nx, ny) in [
                (vx as isize + 1, vy as isize),
                (vx as isize - 1, vy as isize),
                (vx as isize, vy as isize + 1),
                (vx as isize, vy as isize - 1),
            ] {
                if let CellOwner::Room(r) = raster.get(nx, ny) {
                    adj.insert(raster.rooms[r].key.clone());
                } else if matches!(raster.get(nx, ny), CellOwner::Stair(_) | CellOwner::Void(_)) {
                    adj.insert("ST".to_string());
                }
            }
        }
        let coords: Vec<String> = voids
            .iter()
            .take(20)
            .map(|(x, y)| format!("({x},{y})"))
            .collect();
        let adj_list: Vec<String> = adj.into_iter().collect();
        out.push_str(&format!(
            "- ? (未割当空白): {} cells [{}] 隣接候補=[{}]\n",
            voids.len(),
            coords.join(","),
            adj_list.join(", ")
        ));
    }
    if !raster.collisions.is_empty() {
        let coords: Vec<String> = raster
            .collisions
            .iter()
            .take(20)
            .map(|(x, y)| format!("({x},{y})"))
            .collect();
        out.push_str(&format!("- ! (セル衝突): [{}]\n", coords.join(",")));
    }
    out
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct UnitEdge {
    p0: (usize, usize),
    p1: (usize, usize),
    role: WallRole,
    is_load_bearing: bool,
    side_a: CellOwner,
    side_b: CellOwner,
}

fn edge_matches_door(
    edge: &UnitEdge,
    door: &BlueprintDoor,
    rooms: &[CompiledRoomMeta],
    key_to_idx: &BTreeMap<String, usize>,
) -> bool {
    if door.from == "EXTERIOR" {
        if let Some(&to_idx) = key_to_idx.get(&door.to) {
            let is_to = |o: CellOwner| o == CellOwner::Room(to_idx);
            let is_ext_side = |o: CellOwner| {
                matches!(o, CellOwner::Empty)
                    || matches!(o, CellOwner::Room(i) if rooms[i].kind == RoomKind::Balcony)
            };
            return edge.role == WallRole::Exterior
                && ((is_to(edge.side_a) && is_ext_side(edge.side_b))
                    || (is_to(edge.side_b) && is_ext_side(edge.side_a)));
        }
        return false;
    }
    let (Some(&a), Some(&b)) = (key_to_idx.get(&door.from), key_to_idx.get(&door.to)) else {
        return false;
    };
    (edge.side_a == CellOwner::Room(a) && edge.side_b == CellOwner::Room(b))
        || (edge.side_a == CellOwner::Room(b) && edge.side_b == CellOwner::Room(a))
}

/// 同じ `(role, is_load_bearing)` で連続する単位辺を 1 本の `Wall` へ結合する。
/// また各壁が分離している `CellOwner` ペア（どの部屋同士の壁か）も返す。
struct MergedWall {
    wall: Wall,
    owner_pair: (CellOwner, CellOwner),
    /// 外壁の場合、部屋側から見た外向き方位
    exterior_side: Option<CardinalSide>,
}

fn merge_unit_edges_to_walls(
    edges: &[UnitEdge],
    origin_x: i64,
    origin_y: i64,
    cell_mm: i64,
    floor_height: Mm,
    rooms: &[CompiledRoomMeta],
) -> Vec<MergedWall> {
    // グルーピングキー: (is_horizontal, fixed_coord, role, is_load_bearing, owner_pair_sorted, exterior_side)
    #[derive(PartialEq, Eq, PartialOrd, Ord)]
    struct GroupKey {
        horiz: bool,
        fixed: usize,
        role_ext: bool,
        lb: bool,
        oa: CellOwner,
        ob: CellOwner,
        ext_side: Option<u8>,
    }

    let side_code = |s: Option<CardinalSide>| -> Option<u8> {
        s.map(|c| match c {
            CardinalSide::North => 0,
            CardinalSide::South => 1,
            CardinalSide::East => 2,
            CardinalSide::West => 3,
        })
    };
    let decode_side = |code: Option<u8>| -> Option<CardinalSide> {
        code.map(|c| match c {
            0 => CardinalSide::North,
            1 => CardinalSide::South,
            2 => CardinalSide::East,
            _ => CardinalSide::West,
        })
    };

    let mut groups: BTreeMap<GroupKey, Vec<(usize, usize)>> = BTreeMap::new();
    for e in edges {
        let horiz = e.p0.1 == e.p1.1;
        let (fixed, lo, hi) = if horiz {
            (e.p0.1, e.p0.0.min(e.p1.0), e.p0.0.max(e.p1.0))
        } else {
            (e.p0.0, e.p0.1.min(e.p1.1), e.p0.1.max(e.p1.1))
        };
        let ext_side = if e.role == WallRole::Exterior {
            let a_in = e.side_a.is_interior_solid(rooms);
            if horiz {
                // side_a は南 (y-1)、side_b は北 (y)
                Some(if a_in {
                    CardinalSide::North
                } else {
                    CardinalSide::South
                })
            } else {
                // side_a は西 (x-1)、side_b は東 (x)
                Some(if a_in {
                    CardinalSide::East
                } else {
                    CardinalSide::West
                })
            }
        } else {
            None
        };
        let (oa, ob) = if e.side_a <= e.side_b {
            (e.side_a, e.side_b)
        } else {
            (e.side_b, e.side_a)
        };
        groups
            .entry(GroupKey {
                horiz,
                fixed,
                role_ext: e.role == WallRole::Exterior,
                lb: e.is_load_bearing,
                oa,
                ob,
                ext_side: side_code(ext_side),
            })
            .or_default()
            .push((lo, hi));
    }

    let mut out = Vec::new();
    for (k, mut segs) in groups {
        segs.sort();
        let mut cur_lo = segs[0].0;
        let mut cur_hi = segs[0].1;
        let mut flush = |lo: usize, hi: usize| {
            let (start, end) = if k.horiz {
                (
                    Point2::new(
                        origin_x + lo as i64 * cell_mm,
                        origin_y + k.fixed as i64 * cell_mm,
                    ),
                    Point2::new(
                        origin_x + hi as i64 * cell_mm,
                        origin_y + k.fixed as i64 * cell_mm,
                    ),
                )
            } else {
                (
                    Point2::new(
                        origin_x + k.fixed as i64 * cell_mm,
                        origin_y + lo as i64 * cell_mm,
                    ),
                    Point2::new(
                        origin_x + k.fixed as i64 * cell_mm,
                        origin_y + hi as i64 * cell_mm,
                    ),
                )
            };
            let role = if k.role_ext {
                WallRole::Exterior
            } else {
                WallRole::InteriorPartition
            };
            out.push(MergedWall {
                wall: Wall {
                    id: WallId::new_v4(),
                    start,
                    end,
                    thickness: Mm(if role == WallRole::Exterior { 150 } else { 120 }),
                    height: floor_height,
                    role,
                    is_load_bearing: k.lb,
                    material_ref_id: None,
                },
                owner_pair: (k.oa, k.ob),
                exterior_side: decode_side(k.ext_side),
            });
        };
        for (lo, hi) in segs.into_iter().skip(1) {
            if lo <= cur_hi {
                cur_hi = cur_hi.max(hi);
            } else {
                flush(cur_lo, cur_hi);
                cur_lo = lo;
                cur_hi = hi;
            }
        }
        flush(cur_lo, cur_hi);
    }
    out
}

fn wall_len_mm(w: &Wall) -> i64 {
    let dx = w.end.x.0 - w.start.x.0;
    let dy = w.end.y.0 - w.start.y.0;
    ((dx as f64).powi(2) + (dy as f64).powi(2)).sqrt().round() as i64
}

fn opening_interferes(
    candidate_wall: &Wall,
    candidate: &Opening,
    all_walls: &[Wall],
    stairs: &[Stair],
    existing_openings: &[(Opening, Wall)],
) -> bool {
    let w_len = wall_len_mm(candidate_wall);
    if candidate.offset_from_start.0 < 0
        || candidate.offset_from_start.0 + candidate.width.0 > w_len
    {
        return true;
    }
    // 同一壁上の重複チェック
    let a0 = candidate.offset_from_start.0;
    let a1 = a0 + candidate.width.0;
    for (eo, ew) in existing_openings {
        if ew.id == candidate_wall.id {
            let b0 = eo.offset_from_start.0;
            let b1 = b0 + eo.width.0;
            if a0.max(b0) < a1.min(b1) {
                return true;
            }
        }
    }
    let Some(sweep) = door_sweep_geometry(candidate_wall, candidate) else {
        return false;
    };
    for ow in all_walls {
        if ow.id == candidate_wall.id {
            continue;
        }
        if door_sweep_intersects_segment(&sweep, ow.start, ow.end) {
            return true;
        }
    }
    for st in stairs {
        if door_sweep_intersects_polygon(&sweep, &st.footprint) {
            return true;
        }
    }
    for (eo, ew) in existing_openings {
        if let Some(es) = door_sweep_geometry(ew, eo)
            && door_sweeps_interfere(&sweep, &es)
        {
            return true;
        }
    }
    false
}

/// 隅寄せ→逆端→中央→引き戸変換の順で干渉ゼロのドア候補を探索する。
fn place_door_with_corner_hug(
    wall: &Wall,
    prefer: DoorPreference,
    width_mm: i64,
    height_mm: i64,
    all_walls: &[Wall],
    stairs: &[Stair],
    existing_openings: &[(Opening, Wall)],
) -> Option<(Opening, bool)> {
    let w_len = wall_len_mm(wall);
    let eff_w = width_mm.min(w_len - 40);
    if eff_w < 550 {
        return None;
    }

    let mut candidates: Vec<(Opening, bool)> = Vec::new();
    let push_hinged = |list: &mut Vec<(Opening, bool)>,
                       offset: i64,
                       side: SwingSide,
                       dir: SwingDirection,
                       hugged: bool| {
        if offset >= 0 && offset + eff_w <= w_len {
            let kind = if prefer == DoorPreference::Double && eff_w >= 1_200 {
                OpeningKind::DoubleDoor
            } else {
                OpeningKind::HingedDoor
            };
            list.push((
                Opening {
                    id: OpeningId::new_v4(),
                    wall_id: wall.id,
                    kind,
                    offset_from_start: Mm(offset),
                    width: Mm(eff_w),
                    height: Mm(height_mm),
                    sill_height: Mm(0),
                    swing_side: side,
                    swing_direction: dir,
                },
                hugged,
            ));
        }
    };
    let push_sliding = |list: &mut Vec<(Opening, bool)>, offset: i64, dir: SwingDirection| {
        if offset >= 0 && offset + eff_w <= w_len {
            list.push((
                Opening {
                    id: OpeningId::new_v4(),
                    wall_id: wall.id,
                    kind: OpeningKind::SlidingDoor,
                    offset_from_start: Mm(offset),
                    width: Mm(eff_w),
                    height: Mm(height_mm),
                    sill_height: Mm(0),
                    swing_side: SwingSide::Left,
                    swing_direction: dir,
                },
                false,
            ));
        }
    };

    if prefer == DoorPreference::Sliding {
        let center = ((w_len - eff_w) / 2).max(0);
        for off in [200, (w_len - eff_w - 200).max(0), center] {
            push_sliding(&mut candidates, off, SwingDirection::SlidePositive);
            push_sliding(&mut candidates, off, SwingDirection::SlideNegative);
        }
        // Fallback to hinged if sliding pocket blocked
        for (side, dir) in [
            (SwingSide::Left, SwingDirection::Pull),
            (SwingSide::Right, SwingDirection::Pull),
            (SwingSide::Left, SwingDirection::Push),
            (SwingSide::Right, SwingDirection::Push),
        ] {
            push_hinged(&mut candidates, center, side, dir, false);
        }
    } else if w_len >= eff_w + 600 {
        // 余裕あり: 始点隅 150..300 -> 終点隅 -> 逆開き -> 中央 -> 引き戸
        let margins = [200_i64, 150, 250, 300];
        for m in margins {
            // 1. 始点隅寄せ（標準開き）
            push_hinged(
                &mut candidates,
                m,
                SwingSide::Left,
                SwingDirection::Pull,
                true,
            );
            push_hinged(
                &mut candidates,
                m,
                SwingSide::Right,
                SwingDirection::Pull,
                true,
            );
        }
        for m in margins {
            // 2. 終点隅寄せ（標準開き）
            let off = w_len - eff_w - m;
            push_hinged(
                &mut candidates,
                off,
                SwingSide::Left,
                SwingDirection::Pull,
                true,
            );
            push_hinged(
                &mut candidates,
                off,
                SwingSide::Right,
                SwingDirection::Pull,
                true,
            );
        }
        for m in [200_i64, 150] {
            // 3. 始点/終点隅寄せ（逆開き）
            push_hinged(
                &mut candidates,
                m,
                SwingSide::Left,
                SwingDirection::Push,
                true,
            );
            push_hinged(
                &mut candidates,
                m,
                SwingSide::Right,
                SwingDirection::Push,
                true,
            );
            let off = w_len - eff_w - m;
            push_hinged(
                &mut candidates,
                off,
                SwingSide::Left,
                SwingDirection::Push,
                true,
            );
            push_hinged(
                &mut candidates,
                off,
                SwingSide::Right,
                SwingDirection::Push,
                true,
            );
        }
        // 4. 中央配置
        let center = (w_len - eff_w) / 2;
        for (side, dir) in [
            (SwingSide::Left, SwingDirection::Pull),
            (SwingSide::Right, SwingDirection::Pull),
            (SwingSide::Left, SwingDirection::Push),
            (SwingSide::Right, SwingDirection::Push),
        ] {
            push_hinged(&mut candidates, center, side, dir, false);
        }
        // 5. 引き戸フォールバック
        for off in [200, center, (w_len - eff_w - 200).max(0)] {
            push_sliding(&mut candidates, off, SwingDirection::SlidePositive);
            push_sliding(&mut candidates, off, SwingDirection::SlideNegative);
        }
    } else {
        // 狭い壁 (< width + 600mm): 最初から中央または引き戸を探索
        let center = ((w_len - eff_w) / 2).max(0);
        for (side, dir) in [
            (SwingSide::Left, SwingDirection::Pull),
            (SwingSide::Right, SwingDirection::Pull),
            (SwingSide::Left, SwingDirection::Push),
            (SwingSide::Right, SwingDirection::Push),
        ] {
            push_hinged(&mut candidates, center, side, dir, false);
        }
        for off in [center, 0, (w_len - eff_w).max(0)] {
            push_sliding(&mut candidates, off, SwingDirection::SlidePositive);
            push_sliding(&mut candidates, off, SwingDirection::SlideNegative);
        }
    }

    for (cand, hugged) in candidates {
        if !opening_interferes(wall, &cand, all_walls, stairs, existing_openings) {
            return Some((cand, hugged));
        }
    }
    None
}

fn place_window_on_wall(
    wall: &Wall,
    style: WindowStyle,
    existing_openings: &[(Opening, Wall)],
) -> Option<Opening> {
    let w_len = wall_len_mm(wall);
    let (widths, height_mm, sill_mm, kind): (&[i64], i64, i64, OpeningKind) = match style {
        WindowStyle::SweepWindow => (&[2_560, 1_650, 1_200, 900], 2_000, 0, OpeningKind::Window),
        WindowStyle::StandardWindow => (&[1_650, 1_200, 900, 700], 1_100, 900, OpeningKind::Window),
        WindowStyle::HighSideWindow => (&[1_200, 900, 600], 500, 1_800, OpeningKind::FixedWindow),
        WindowStyle::SmallWindow => (&[600, 450], 600, 1_200, OpeningKind::Window),
    };

    for &width in widths {
        if width + 100 > w_len {
            continue;
        }
        let center = (w_len - width) / 2;
        for off in [center, 150, (w_len - width - 150).max(0)] {
            if off < 0 || off + width > w_len {
                continue;
            }
            let overlap = existing_openings.iter().any(|(eo, ew)| {
                if ew.id != wall.id {
                    return false;
                }
                let b0 = eo.offset_from_start.0;
                let b1 = b0 + eo.width.0;
                off.max(b0) < (off + width).min(b1)
            });
            if !overlap {
                return Some(Opening {
                    id: OpeningId::new_v4(),
                    wall_id: wall.id,
                    kind,
                    offset_from_start: Mm(off),
                    width: Mm(width),
                    height: Mm(height_mm.min(wall.height.0 - sill_mm)),
                    sill_height: Mm(sill_mm),
                    swing_side: SwingSide::Left,
                    swing_direction: SwingDirection::None,
                });
            }
        }
    }
    None
}

fn compute_roof_for_blueprint(
    doc: &ProjectDocument,
    roof_kind: RoofKind,
    top_fl: i64,
    top_fh: i64,
    short_span_mm: i64,
) -> Roof {
    let base_top = top_fl + top_fh;
    let max_h = doc.site.regulations.max_height.map(|m| m.0);
    if roof_kind == RoofKind::Flat {
        return Roof {
            kind: RoofKind::Flat,
            pitch_ratio_tenths: 0,
            eaves_overhang: Mm(0),
            ridge_elevation: Mm(base_top + 300),
            material_ref_id: doc.building.roof.material_ref_id,
        };
    }
    let half_span = (short_span_mm / 2).max(910);
    let mut pitch = 40_u32; // 4寸勾配
    let mut rise = half_span * pitch as i64 / 100;
    if let Some(mh) = max_h
        && base_top + rise > mh
    {
        let allowed_rise = (mh - base_top).max(100);
        pitch = ((allowed_rise * 100) / half_span).clamp(5, 40) as u32;
        rise = (half_span * pitch as i64 / 100).min(mh - base_top).max(100);
    }
    Roof {
        kind: roof_kind,
        pitch_ratio_tenths: pitch,
        eaves_overhang: Mm(450),
        ridge_elevation: Mm(base_top + rise),
        material_ref_id: doc.building.roof.material_ref_id,
    }
}

/// Stage 3: 非対称 Blueprint コンパイラ（7 ステップ決定論パイプライン）。
pub fn compile_floorplan_blueprint(
    engine: &PatchEngine,
    args: &CompileFloorplanBlueprintArgs,
    zoning: Option<&ZoningPlan>,
    validation_config: &ValidationConfig,
) -> Result<BlueprintCompileOutput, BlueprintCompileError> {
    check_locks(engine, &args.scope)?;

    if !matches!(args.subdivision, 1 | 2) {
        return Err(BlueprintCompileError::InvalidInput(format!(
            "subdivision must be 1 or 2, got {}",
            args.subdivision
        )));
    }
    if args.grid_cols == 0 || args.grid_rows == 0 {
        return Err(BlueprintCompileError::InvalidInput(
            "grid_cols and grid_rows must be > 0".to_string(),
        ));
    }
    if args.floors.is_empty() {
        return Err(BlueprintCompileError::InvalidInput(
            "floors must not be empty".to_string(),
        ));
    }

    let doc = engine.document();
    let base_pitch_mm = doc.building.module_grid.pitch_mm().0;
    let cell_mm = base_pitch_mm / args.subdivision as i64;
    let cols = args.grid_cols as usize;
    let rows = args.grid_rows as usize;

    // 範囲チェック: FloorOnly は対象階 1 階のみ
    if let BlueprintScope::FloorOnly { floor_id } = &args.scope {
        let target_floor = doc
            .building
            .floors
            .iter()
            .find(|f| f.id == *floor_id)
            .ok_or_else(|| {
                BlueprintCompileError::InvalidInput(format!("floor {floor_id} not found"))
            })?;
        if args.floors.len() != 1 || args.floors[0].floor_index != target_floor.floor_index {
            return Err(BlueprintCompileError::InvalidInput(format!(
                "floor_only scope requires exactly 1 floor matching floor_index={}",
                target_floor.floor_index
            )));
        }
    }

    let mut sorted_floors: Vec<&BlueprintFloor> = args.floors.iter().collect();
    sorted_floors.sort_by_key(|f| f.floor_index);

    // 既存階マップと再利用 FloorId の決定
    let mut floor_id_by_index: BTreeMap<i32, FloorId> = BTreeMap::new();
    match &args.scope {
        BlueprintScope::FullBuilding => {
            for bf in &sorted_floors {
                if let Some(existing) = doc
                    .building
                    .floors
                    .iter()
                    .find(|f| f.floor_index == bf.floor_index)
                {
                    floor_id_by_index.insert(bf.floor_index, existing.id);
                } else {
                    floor_id_by_index.insert(bf.floor_index, FloorId::new_v4());
                }
            }
        }
        BlueprintScope::FloorOnly { floor_id } => {
            let bf = sorted_floors[0];
            floor_id_by_index.insert(bf.floor_index, *floor_id);
        }
    }

    // 既存下階の階段（FloorOnly で 2F を再設計する場合に吹抜を自動一致させる）
    let mut inherited_stairs_for_upper: Vec<(i32, GridRect)> = Vec::new();
    if let BlueprintScope::FloorOnly { floor_id } = &args.scope {
        let target_fi = sorted_floors[0].floor_index;
        let (ox, oy) = compute_origin(doc, &args.scope, target_fi, cell_mm);
        for f in &doc.building.floors {
            for st in &f.stairs {
                if st.to_floor == *floor_id && !st.footprint.is_empty() {
                    let min_x = st.footprint.iter().map(|p| p.x.0).min().unwrap();
                    let max_x = st.footprint.iter().map(|p| p.x.0).max().unwrap();
                    let min_y = st.footprint.iter().map(|p| p.y.0).min().unwrap();
                    let max_y = st.footprint.iter().map(|p| p.y.0).max().unwrap();
                    let gx = ((min_x - ox) / cell_mm).max(0) as u16;
                    let gy = ((min_y - oy) / cell_mm).max(0) as u16;
                    let gw = ((max_x - min_x) / cell_mm).max(1) as u16;
                    let gh = ((max_y - min_y) / cell_mm).max(1) as u16;
                    inherited_stairs_for_upper.push((
                        target_fi,
                        GridRect {
                            x: gx,
                            y: gy,
                            w: gw,
                            h: gh,
                        },
                    ));
                }
            }
        }
    }

    // Stage 2 ZoningPlan とのハード整合チェック（各階の実占有スパン (used_cols, used_rows) 上限）
    if let Some(zp) = zoning {
        for bf in &sorted_floors {
            if let Some(vol) = zp
                .floor_volumes
                .iter()
                .find(|v| v.floor_index == bf.floor_index)
            {
                let mut min_x = u16::MAX;
                let mut max_x = 0u16;
                let mut min_y = u16::MAX;
                let mut max_y = 0u16;
                let mut include_rect = |r: GridRect| {
                    min_x = min_x.min(r.x);
                    max_x = max_x.max(r.x.saturating_add(r.w));
                    min_y = min_y.min(r.y);
                    max_y = max_y.max(r.y.saturating_add(r.h));
                };
                for r in &bf.rooms {
                    if r.kind != RoomKind::Balcony {
                        for rect in &r.rects {
                            include_rect(*rect);
                        }
                    }
                }
                for st in &args.stairs {
                    if st.from_floor_index == bf.floor_index || st.to_floor_index == bf.floor_index
                    {
                        include_rect(st.rect);
                    }
                }
                for (tfi, rect) in &inherited_stairs_for_upper {
                    if *tfi == bf.floor_index {
                        include_rect(*rect);
                    }
                }
                if min_x < max_x && min_y < max_y {
                    let used_cols = max_x - min_x;
                    let used_rows = max_y - min_y;
                    let max_cols = vol.cols;
                    let max_rows = vol.rows;
                    if used_cols > max_cols || used_rows > max_rows {
                        return Err(BlueprintCompileError::ValidationFailed {
                            rule_ids: vec!["ZONING-VOLUME".to_string()],
                            diagnostics: vec![format!(
                                "{}F Blueprint 実占有範囲 ({}x{}) が確定 ZoningPlan ({}x{}) を超過しています（grid_cols/grid_rows は全階最大サイズで指定し、{}F の占有幅・奥行を {}x{} 以下にしてください）。",
                                bf.floor_index,
                                used_cols,
                                used_rows,
                                max_cols,
                                max_rows,
                                bf.floor_index,
                                max_cols,
                                max_rows
                            )],
                            ascii_grid: String::new(),
                        });
                    }
                }
            }
        }
    }

    // 各階のコンパイル成果
    struct CompiledFloor {
        floor_index: i32,
        floor_id: FloorId,
        name: String,
        fl_elevation: Mm,
        floor_height: Mm,
        default_ceiling_height: Mm,
        rooms: Vec<Room>,
        walls: Vec<Wall>,
        openings: Vec<Opening>,
        stairs: Vec<Stair>,
        ascii: String,
    }

    let mut compiled_floors: Vec<CompiledFloor> = Vec::new();
    let mut prev_floor_wall_segments: Vec<(Point2, Point2)> = Vec::new();
    let mut total_doors = 0usize;
    let mut hugged_doors = 0usize;
    let mut all_ascii = String::new();

    // FloorOnly の場合、既存下階の壁線分を読み込む
    if let BlueprintScope::FloorOnly { .. } = &args.scope {
        let target_fi = sorted_floors[0].floor_index;
        if let Some(lf) = doc
            .building
            .floors
            .iter()
            .find(|f| f.floor_index == target_fi - 1)
        {
            prev_floor_wall_segments = lf.walls.iter().map(|w| (w.start, w.end)).collect();
        }
    }

    for bf in &sorted_floors {
        let floor_id = floor_id_by_index[&bf.floor_index];
        let (origin_x, origin_y) = compute_origin(doc, &args.scope, bf.floor_index, cell_mm);
        let existing_floor = doc.building.floors.iter().find(|f| f.id == floor_id);
        let floor_height = existing_floor.map(|f| f.floor_height).unwrap_or(Mm(2_900));
        let default_ceiling_height = existing_floor
            .map(|f| f.default_ceiling_height)
            .unwrap_or(Mm(2_400));
        let fl_elevation = existing_floor
            .map(|f| f.fl_elevation)
            .unwrap_or(Mm((bf.floor_index - 1) as i64 * 2_900));

        // Step 1: セルラスタライズ & 衝突・連結性・空白チェック
        let mut raster = FloorRaster {
            cols,
            rows,
            cells: vec![CellOwner::Empty; cols * rows],
            rooms: Vec::new(),
            collisions: BTreeSet::new(),
        };
        let mut key_to_idx: BTreeMap<String, usize> = BTreeMap::new();
        let mut room_cells_map: BTreeMap<usize, Vec<(usize, usize)>> = BTreeMap::new();
        let mut errors: Vec<String> = Vec::new();
        let mut rule_ids: Vec<String> = Vec::new();

        for br in &bf.rooms {
            if key_to_idx.contains_key(&br.key) {
                return Err(BlueprintCompileError::InvalidInput(format!(
                    "duplicate room key '{}' on {}",
                    br.key, bf.name
                )));
            }
            if br.rects.is_empty() || br.rects.len() > 4 {
                return Err(BlueprintCompileError::InvalidInput(format!(
                    "room '{}' rects count must be 1..=4",
                    br.key
                )));
            }
            let r_idx = raster.rooms.len();
            key_to_idx.insert(br.key.clone(), r_idx);
            raster.rooms.push(CompiledRoomMeta {
                key: br.key.clone(),
                name: br.name.clone(),
                kind: br.kind,
                ceiling_height_override: br.ceiling_height_override,
            });
            for rect in &br.rects {
                if rect.w == 0 || rect.h == 0 {
                    return Err(BlueprintCompileError::InvalidInput(format!(
                        "room '{}' has zero-size rect",
                        br.key
                    )));
                }
                if (rect.x as usize + rect.w as usize) > cols
                    || (rect.y as usize + rect.h as usize) > rows
                {
                    return Err(BlueprintCompileError::InvalidInput(format!(
                        "room '{}' rect ({},{},{}x{}) exceeds grid {}x{}",
                        br.key, rect.x, rect.y, rect.w, rect.h, cols, rows
                    )));
                }
                for gy in rect.y..(rect.y + rect.h) {
                    for gx in rect.x..(rect.x + rect.w) {
                        let idx = gy as usize * cols + gx as usize;
                        if raster.cells[idx] != CellOwner::Empty {
                            raster.collisions.insert((gx as usize, gy as usize));
                        } else {
                            raster.cells[idx] = CellOwner::Room(r_idx);
                            room_cells_map
                                .entry(r_idx)
                                .or_default()
                                .push((gx as usize, gy as usize));
                        }
                    }
                }
            }
        }

        // 階段（1F: 独立セル、2F: Void 自動割当）
        let mut floor_stairs_from: Vec<(usize, &BlueprintStair)> = Vec::new();
        let mut floor_void_rects: Vec<(usize, GridRect, Option<&BlueprintStair>)> = Vec::new();

        for (s_idx, st) in args.stairs.iter().enumerate() {
            if st.from_floor_index == bf.floor_index {
                floor_stairs_from.push((s_idx, st));
                let rect = st.rect;
                if (rect.x as usize + rect.w as usize) > cols
                    || (rect.y as usize + rect.h as usize) > rows
                {
                    return Err(BlueprintCompileError::InvalidInput(format!(
                        "stair rect exceeds grid {cols}x{rows}"
                    )));
                }
                for gy in rect.y..(rect.y + rect.h) {
                    for gx in rect.x..(rect.x + rect.w) {
                        let idx = gy as usize * cols + gx as usize;
                        if raster.cells[idx] != CellOwner::Empty {
                            raster.collisions.insert((gx as usize, gy as usize));
                        } else {
                            raster.cells[idx] = CellOwner::Stair(s_idx);
                        }
                    }
                }
            }
            if st.to_floor_index == bf.floor_index {
                floor_void_rects.push((s_idx, st.rect, Some(st)));
                let rect = st.rect;
                if (rect.x as usize + rect.w as usize) > cols
                    || (rect.y as usize + rect.h as usize) > rows
                {
                    return Err(BlueprintCompileError::InvalidInput(format!(
                        "stair void rect ({},{},{}x{}) exceeds grid {cols}x{rows} on {}",
                        rect.x, rect.y, rect.w, rect.h, bf.name
                    )));
                }
                for gy in rect.y..(rect.y + rect.h) {
                    for gx in rect.x..(rect.x + rect.w) {
                        let idx = gy as usize * cols + gx as usize;
                        // 既に同じ矩形の明示的 Void 部屋があれば上書き許容、通常部屋なら衝突
                        let is_existing_void = matches!(
                            raster.cells[idx],
                            CellOwner::Room(r) if raster.rooms[r].kind == RoomKind::Void
                        );
                        if raster.cells[idx] != CellOwner::Empty && !is_existing_void {
                            raster.collisions.insert((gx as usize, gy as usize));
                        } else {
                            raster.cells[idx] = CellOwner::Void(s_idx);
                        }
                    }
                }
            }
        }
        // FloorOnly 時の下階既存階段由来の吹抜
        for (idx_off, (tfi, rect)) in inherited_stairs_for_upper.iter().enumerate() {
            if *tfi == bf.floor_index {
                if (rect.x as usize + rect.w as usize) > cols
                    || (rect.y as usize + rect.h as usize) > rows
                {
                    let min_cols = rect.x as usize + rect.w as usize;
                    let min_rows = rect.y as usize + rect.h as usize;
                    return Err(BlueprintCompileError::ValidationFailed {
                        rule_ids: vec!["STAIR-BOUNDS".to_string()],
                        diagnostics: vec![format!(
                            "下階既存階段の吹抜矩形 (x={}, y={}, w={}, h={}) がグリッド {cols}x{rows} の範囲外です。grid_cols >= {min_cols}, grid_rows >= {min_rows} を指定し、その範囲を空きセルにしてください。",
                            rect.x, rect.y, rect.w, rect.h
                        )],
                        ascii_grid: String::new(),
                    });
                }
                let v_id = 1000 + idx_off;
                floor_void_rects.push((v_id, *rect, None));
                for gy in rect.y..(rect.y + rect.h) {
                    for gx in rect.x..(rect.x + rect.w) {
                        let idx = gy as usize * cols + gx as usize;
                        let is_existing_void = matches!(
                            raster.cells[idx],
                            CellOwner::Room(r) if raster.rooms[r].kind == RoomKind::Void
                        );
                        if raster.cells[idx] != CellOwner::Empty && !is_existing_void {
                            raster.collisions.insert((gx as usize, gy as usize));
                        } else {
                            raster.cells[idx] = CellOwner::Void(v_id);
                        }
                    }
                }
            }
        }

        let voids = find_internal_voids_in_raster(&raster);
        let ascii = raster_ascii_report(bf, &raster, cell_mm, &voids);
        all_ascii.push_str(&ascii);

        if !raster.collisions.is_empty() {
            rule_ids.push("BLUEPRINT-COLLISION".to_string());
            errors.push(format!(
                "階 '{}' でセル重複衝突が {} 箇所発生しています（ASCII グリッドの '!' を参照）。",
                bf.name,
                raster.collisions.len()
            ));
        }
        if !voids.is_empty() {
            rule_ids.push("PLAN-001".to_string());
            errors.push(format!(
                "階 '{}' 内部に未割当空白が {} セルあります（ASCII グリッドの '?' を参照）。",
                bf.name,
                voids.len()
            ));
        }

        // Step 2: CCW 外周ポリゴン生成
        let mut built_rooms: Vec<Room> = Vec::new();
        for (r_idx, meta) in raster.rooms.iter().enumerate() {
            let raw_cells = room_cells_map.get(&r_idx).cloned().unwrap_or_default();
            let cells_for_room: Vec<(usize, usize)> = if meta.kind == RoomKind::Void {
                // 階段吹抜（floor_void_rects）に上書き済みのセルのみ除外し、別の居室吹き抜けは保持する
                let remaining: Vec<(usize, usize)> = raw_cells
                    .into_iter()
                    .filter(|&(x, y)| !matches!(raster.cells[y * cols + x], CellOwner::Void(_)))
                    .collect();
                if remaining.is_empty() && !floor_void_rects.is_empty() {
                    continue;
                }
                remaining
            } else {
                raw_cells
            };
            if cells_for_room.is_empty() {
                rule_ids.push("BLUEPRINT-EMPTY-ROOM".to_string());
                errors.push(format!("部屋 '{}' のセルが空です。", meta.name));
                continue;
            }
            match trace_ccw_polygon(&cells_for_room, origin_x, origin_y, cell_mm) {
                Ok(poly) => built_rooms.push(Room {
                    id: RoomId::new_v4(),
                    name: meta.name.clone(),
                    kind: meta.kind,
                    polygon: poly,
                    ceiling_height_override: meta.ceiling_height_override,
                    is_void: meta.kind == RoomKind::Void,
                    finish_ref_id: None,
                    notes: String::new(),
                }),
                Err(msg) => {
                    rule_ids.push("PLAN-004".to_string());
                    errors.push(format!("部屋 '{}' のポリゴン生成失敗: {msg}", meta.name));
                }
            }
        }

        // 上階階段吹抜 Void 部屋を自動生成（0mm 一致）
        for (_, rect, _) in &floor_void_rects {
            let x0 = origin_x + rect.x as i64 * cell_mm;
            let y0 = origin_y + rect.y as i64 * cell_mm;
            let x1 = x0 + rect.w as i64 * cell_mm;
            let y1 = y0 + rect.h as i64 * cell_mm;
            built_rooms.push(Room {
                id: RoomId::new_v4(),
                name: "階段吹抜".to_string(),
                kind: RoomKind::Void,
                polygon: vec![
                    Point2::new(x0, y0),
                    Point2::new(x1, y0),
                    Point2::new(x1, y1),
                    Point2::new(x0, y1),
                ],
                ceiling_height_override: None,
                is_void: true,
                finish_ref_id: None,
                notes: String::new(),
            });
        }

        // 1F Stair オブジェクト生成
        let mut built_stairs: Vec<Stair> = Vec::new();
        for (_, st) in &floor_stairs_from {
            let to_fid = floor_id_by_index
                .get(&st.to_floor_index)
                .copied()
                .or_else(|| {
                    doc.building
                        .floors
                        .iter()
                        .find(|f| f.floor_index == st.to_floor_index)
                        .map(|f| f.id)
                });
            let Some(to_floor) = to_fid else {
                return Err(BlueprintCompileError::InvalidInput(format!(
                    "stair destination floor_index {} not found",
                    st.to_floor_index
                )));
            };
            let x0 = origin_x + st.rect.x as i64 * cell_mm;
            let y0 = origin_y + st.rect.y as i64 * cell_mm;
            let x1 = x0 + st.rect.w as i64 * cell_mm;
            let y1 = y0 + st.rect.h as i64 * cell_mm;
            let short_mm = ((st.rect.w.min(st.rect.h)) as i64 * cell_mm).clamp(750, 910);
            let fp = vec![
                Point2::new(x0, y0),
                Point2::new(x1, y0),
                Point2::new(x1, y1),
                Point2::new(x0, y1),
            ];
            let mut effective_corner = st.corner_style;
            if st.kind == hap_model::StairKind::UShaped
                && st.corner_style == hap_model::StairCornerStyle::FlatLanding
                && st.rect.w.max(st.rect.h) as i64 * cell_mm <= 1_820
            {
                effective_corner = hap_model::StairCornerStyle::Winder2Per90;
            }
            let (rec_steps, rec_riser, rec_tread) =
                hap_validator::geometry::recommended_stair_dimensions(
                    floor_height,
                    st.kind,
                    &fp,
                    effective_corner,
                );
            built_stairs.push(Stair {
                id: StairId::new_v4(),
                kind: st.kind,
                footprint: fp,
                width: Mm(short_mm),
                step_count: rec_steps,
                riser_height: rec_riser,
                tread_depth: rec_tread,
                from_floor: floor_id,
                to_floor,
                entry_side: Some(st.entry_side_1f),
                exit_side: Some(st.exit_side_2f),
                turn_direction: st.turn_direction,
                corner_style: effective_corner,
            });
        }

        // Step 4 (先行検証): 階段乗降クリアランス
        let is_passable_room = |owner: CellOwner| -> bool {
            matches!(
                owner,
                CellOwner::Room(r)
                    if matches!(
                        raster.rooms[r].kind,
                        RoomKind::Hallway | RoomKind::Living | RoomKind::Entrance | RoomKind::Other
                    )
            )
        };
        for (_, st) in &floor_stairs_from {
            let adj = stair_side_adjacent_cell(&st.rect, st.entry_side_1f);
            if !adj
                .iter()
                .any(|&(ax, ay)| is_passable_room(raster.get(ax, ay)))
            {
                rule_ids.push("STRUCT-003".to_string());
                errors.push(format!(
                    "階 '{}' の階段上がり口 ({:?}) が通行可能部屋に接していません。",
                    bf.name, st.entry_side_1f
                ));
            }
        }
        for (_, rect, st_opt) in &floor_void_rects {
            if let Some(st) = st_opt {
                let adj = stair_side_adjacent_cell(rect, st.exit_side_2f);
                if !adj
                    .iter()
                    .any(|&(ax, ay)| is_passable_room(raster.get(ax, ay)))
                {
                    rule_ids.push("STRUCT-003".to_string());
                    errors.push(format!(
                        "階 '{}' の階段上がり切り口 ({:?}) が通行可能部屋に接していません。",
                        bf.name, st.exit_side_2f
                    ));
                }
            }
        }

        if !errors.is_empty() {
            return Err(BlueprintCompileError::ValidationFailed {
                rule_ids,
                diagnostics: errors,
                ascii_grid: all_ascii,
            });
        }

        // Step 3: 単位グリッド境界辺の抽出・属性判定・結合
        let open_passages: Vec<&BlueprintDoor> = bf
            .doors
            .iter()
            .filter(|d| d.prefer == DoorPreference::OpenPassage)
            .collect();

        let mut unit_edges: Vec<UnitEdge> = Vec::new();
        // 水平境界 y = 0..=rows, x = 0..cols
        for y in 0..=rows {
            for x in 0..cols {
                let side_a = raster.get(x as isize, y as isize - 1);
                let side_b = raster.get(x as isize, y as isize);
                let a_in = side_a.is_interior_solid(&raster.rooms);
                let b_in = side_b.is_interior_solid(&raster.rooms);
                if !a_in && !b_in {
                    continue;
                }
                if a_in && b_in && side_a == side_b {
                    continue;
                }
                // 階段開放辺スキップ（通行可能部屋と接する単位辺のみ壁を省略）
                let p0 = (x, y);
                let p1 = (x + 1, y);
                if (floor_stairs_from
                    .iter()
                    .any(|(_, st)| is_stair_open_edge(p0, p1, &st.rect, st.entry_side_1f))
                    || floor_void_rects.iter().any(|(_, rect, st_opt)| {
                        st_opt.is_some_and(|st| is_stair_open_edge(p0, p1, rect, st.exit_side_2f))
                    }))
                    && (is_passable_room(side_a) || is_passable_room(side_b))
                {
                    continue;
                }
                let role = if a_in != b_in {
                    WallRole::Exterior
                } else {
                    WallRole::InteriorPartition
                };
                // 2F 以上は下階壁に被覆されている区間のみ is_load_bearing = true
                let is_load_bearing = if bf.floor_index <= 1 {
                    role == WallRole::Exterior
                } else {
                    let wp0 =
                        Point2::new(origin_x + x as i64 * cell_mm, origin_y + y as i64 * cell_mm);
                    let wp1 = Point2::new(
                        origin_x + (x + 1) as i64 * cell_mm,
                        origin_y + y as i64 * cell_mm,
                    );
                    wall_segments_covered_within_tolerance(
                        wp0,
                        wp1,
                        &prev_floor_wall_segments,
                        Mm(0),
                    )
                };
                let edge = UnitEdge {
                    p0,
                    p1,
                    role,
                    is_load_bearing,
                    side_a,
                    side_b,
                };
                if role == WallRole::InteriorPartition
                    && open_passages
                        .iter()
                        .any(|d| edge_matches_door(&edge, d, &raster.rooms, &key_to_idx))
                {
                    continue;
                }
                // 引き継ぎ階段の吹抜側開放（他側が通行可能部屋なら壁なし）
                if floor_void_rects.iter().any(|(_, rect, st_opt)| {
                    st_opt.is_none()
                        && [
                            CardinalSide::North,
                            CardinalSide::South,
                            CardinalSide::East,
                            CardinalSide::West,
                        ]
                        .iter()
                        .any(|&s| is_stair_open_edge(p0, p1, rect, s))
                }) && (is_passable_room(side_a) || is_passable_room(side_b))
                {
                    continue;
                }
                unit_edges.push(edge);
            }
        }
        // 垂直境界 x = 0..=cols, y = 0..rows
        for x in 0..=cols {
            for y in 0..rows {
                let side_a = raster.get(x as isize - 1, y as isize);
                let side_b = raster.get(x as isize, y as isize);
                let a_in = side_a.is_interior_solid(&raster.rooms);
                let b_in = side_b.is_interior_solid(&raster.rooms);
                if !a_in && !b_in {
                    continue;
                }
                if a_in && b_in && side_a == side_b {
                    continue;
                }
                let p0 = (x, y);
                let p1 = (x, y + 1);
                if (floor_stairs_from
                    .iter()
                    .any(|(_, st)| is_stair_open_edge(p0, p1, &st.rect, st.entry_side_1f))
                    || floor_void_rects.iter().any(|(_, rect, st_opt)| {
                        st_opt.is_some_and(|st| is_stair_open_edge(p0, p1, rect, st.exit_side_2f))
                    }))
                    && (is_passable_room(side_a) || is_passable_room(side_b))
                {
                    continue;
                }
                let role = if a_in != b_in {
                    WallRole::Exterior
                } else {
                    WallRole::InteriorPartition
                };
                let is_load_bearing = if bf.floor_index <= 1 {
                    role == WallRole::Exterior
                } else {
                    let wp0 =
                        Point2::new(origin_x + x as i64 * cell_mm, origin_y + y as i64 * cell_mm);
                    let wp1 = Point2::new(
                        origin_x + x as i64 * cell_mm,
                        origin_y + (y + 1) as i64 * cell_mm,
                    );
                    wall_segments_covered_within_tolerance(
                        wp0,
                        wp1,
                        &prev_floor_wall_segments,
                        Mm(0),
                    )
                };
                let edge = UnitEdge {
                    p0,
                    p1,
                    role,
                    is_load_bearing,
                    side_a,
                    side_b,
                };
                if role == WallRole::InteriorPartition
                    && open_passages
                        .iter()
                        .any(|d| edge_matches_door(&edge, d, &raster.rooms, &key_to_idx))
                {
                    continue;
                }
                if floor_void_rects.iter().any(|(_, rect, st_opt)| {
                    st_opt.is_none()
                        && [
                            CardinalSide::North,
                            CardinalSide::South,
                            CardinalSide::East,
                            CardinalSide::West,
                        ]
                        .iter()
                        .any(|&s| is_stair_open_edge(p0, p1, rect, s))
                }) && (is_passable_room(side_a) || is_passable_room(side_b))
                {
                    continue;
                }
                unit_edges.push(edge);
            }
        }

        let merged_walls = merge_unit_edges_to_walls(
            &unit_edges,
            origin_x,
            origin_y,
            cell_mm,
            floor_height,
            &raster.rooms,
        );
        let built_walls: Vec<Wall> = merged_walls.iter().map(|mw| mw.wall.clone()).collect();

        // Step 5: ドア隅寄せ自動配置
        let mut built_openings: Vec<(Opening, Wall)> = Vec::new();
        for door in &bf.doors {
            if door.prefer == DoorPreference::OpenPassage {
                continue;
            }
            let matching_walls: Vec<&MergedWall> = merged_walls
                .iter()
                .filter(|mw| {
                    if door.from == "EXTERIOR" {
                        let Some(&to_idx) = key_to_idx.get(&door.to) else {
                            return false;
                        };
                        let touches_to = mw.owner_pair.0 == CellOwner::Room(to_idx)
                            || mw.owner_pair.1 == CellOwner::Room(to_idx);
                        mw.wall.role == WallRole::Exterior && touches_to
                    } else if let (Some(&a), Some(&b)) =
                        (key_to_idx.get(&door.from), key_to_idx.get(&door.to))
                    {
                        (mw.owner_pair.0 == CellOwner::Room(a)
                            && mw.owner_pair.1 == CellOwner::Room(b))
                            || (mw.owner_pair.0 == CellOwner::Room(b)
                                && mw.owner_pair.1 == CellOwner::Room(a))
                    } else {
                        false
                    }
                })
                .collect();

            // 玄関ドアは Stage 2 entrance_side 側外壁をハード強制（勝手口等は優先のみ）
            let mut sorted_candidates = matching_walls;
            if door.from == "EXTERIOR" {
                let target_side = zoning.map(|z| z.entrance_side);
                let is_main_entrance = bf.floor_index == 1
                    && key_to_idx
                        .get(&door.to)
                        .is_some_and(|&i| raster.rooms[i].kind == RoomKind::Entrance);
                if is_main_entrance && let Some(req_side) = target_side {
                    sorted_candidates.retain(|mw| mw.exterior_side == Some(req_side));
                    if sorted_candidates.is_empty() {
                        rule_ids.push("ZONING-ENTRANCE".to_string());
                        errors.push(format!(
                            "階 '{}' の玄関ドア ({} -> {}) は確定 ZoningPlan.entrance_side '{}' 側外壁に配置してください。",
                            bf.name,
                            door.from,
                            door.to,
                            req_side.as_str()
                        ));
                        continue;
                    }
                }
                sorted_candidates.sort_by_key(|mw| {
                    let side_match = if target_side.is_some() && mw.exterior_side == target_side {
                        0
                    } else {
                        1
                    };
                    (side_match, -wall_len_mm(&mw.wall))
                });
            } else {
                sorted_candidates.sort_by_key(|mw| -wall_len_mm(&mw.wall));
            }

            if sorted_candidates.is_empty() {
                rule_ids.push("PLAN-003".to_string());
                errors.push(format!(
                    "階 '{}' でドア ({} -> {}) の共有壁が見つかりません。",
                    bf.name, door.from, door.to
                ));
                continue;
            }

            let std_width = if door.from == "EXTERIOR" {
                900
            } else {
                let to_kind = key_to_idx.get(&door.to).map(|&i| raster.rooms[i].kind);
                match to_kind {
                    Some(
                        RoomKind::Toilet
                        | RoomKind::Bathroom
                        | RoomKind::Washroom
                        | RoomKind::Storage,
                    ) => 700,
                    _ => 780,
                }
            };
            let std_height = if door.from == "EXTERIOR" {
                2_100
            } else {
                2_000
            };

            let mut placed = false;
            for mw in sorted_candidates {
                if let Some((op, is_hugged)) = place_door_with_corner_hug(
                    &mw.wall,
                    door.prefer,
                    std_width,
                    std_height,
                    &built_walls,
                    &built_stairs,
                    &built_openings,
                ) {
                    built_openings.push((op, mw.wall.clone()));
                    total_doors += 1;
                    if is_hugged {
                        hugged_doors += 1;
                    }
                    placed = true;
                    break;
                }
            }
            if !placed {
                rule_ids.push("OPEN-004".to_string());
                errors.push(format!(
                    "階 '{}' でドア ({} -> {}) を干渉ゼロで配置できませんでした。",
                    bf.name, door.from, door.to
                ));
            }
        }

        // Step 5b: 玄関外壁ドア自動補完（CIRC-001 回避）
        if bf.floor_index == 1 {
            let has_explicit_ent_door = bf.doors.iter().any(|d| {
                d.from == "EXTERIOR"
                    && key_to_idx
                        .get(&d.to)
                        .is_some_and(|&i| raster.rooms[i].kind == RoomKind::Entrance)
            });
            if !has_explicit_ent_door
                && let Some((ent_idx, _)) = raster
                    .rooms
                    .iter()
                    .enumerate()
                    .find(|(_, m)| m.kind == RoomKind::Entrance)
            {
                let target_side = zoning.map(|z| z.entrance_side);
                let mut ext_candidates: Vec<&MergedWall> = merged_walls
                    .iter()
                    .filter(|mw| {
                        mw.wall.role == WallRole::Exterior
                            && (mw.owner_pair.0 == CellOwner::Room(ent_idx)
                                || mw.owner_pair.1 == CellOwner::Room(ent_idx))
                    })
                    .collect();
                ext_candidates.sort_by_key(|mw| {
                    let side_match = if target_side.is_some() && mw.exterior_side == target_side {
                        0
                    } else {
                        1
                    };
                    (side_match, -wall_len_mm(&mw.wall))
                });
                for mw in ext_candidates {
                    if let Some((op, is_hugged)) = place_door_with_corner_hug(
                        &mw.wall,
                        DoorPreference::Hinged,
                        900,
                        2_100,
                        &built_walls,
                        &built_stairs,
                        &built_openings,
                    ) {
                        built_openings.push((op, mw.wall.clone()));
                        total_doors += 1;
                        if is_hugged {
                            hugged_doors += 1;
                        }
                        break;
                    }
                }
            }
        }

        // Step 6: 窓自動配置
        for win in &bf.windows {
            let Some(&r_idx) = key_to_idx.get(&win.room) else {
                continue;
            };
            let mut ext_candidates: Vec<&MergedWall> = merged_walls
                .iter()
                .filter(|mw| {
                    mw.wall.role == WallRole::Exterior
                        && (mw.owner_pair.0 == CellOwner::Room(r_idx)
                            || mw.owner_pair.1 == CellOwner::Room(r_idx))
                        && mw.exterior_side == Some(win.side)
                })
                .collect();
            ext_candidates.sort_by_key(|mw| -wall_len_mm(&mw.wall));
            for mw in ext_candidates {
                if let Some(op) = place_window_on_wall(&mw.wall, win.style, &built_openings) {
                    built_openings.push((op, mw.wall.clone()));
                    break;
                }
            }
        }

        // Step 6b: 採光 1/7（LAW-002）安全自動補完
        // ・2F以上の非バルコニー外壁では絶対に sill_height=0（掃き出し窓）にしない
        // ・耐力壁の隅角部クリアランス（>= 455mm）を破壊しない範囲で腰高窓のみ補完
        for (r_idx, meta) in raster.rooms.iter().enumerate() {
            if !matches!(meta.kind, RoomKind::Living | RoomKind::Bedroom) {
                continue;
            }
            let room_area_m2 = built_rooms
                .iter()
                .find(|r| r.name == meta.name && r.kind == meta.kind)
                .map(|r| hap_validator::geometry::abs_double_area(&r.polygon) as f64 / 2_000_000.0)
                .unwrap_or(0.0);
            let required_m2 = room_area_m2 / 7.0;
            let mut cur_win_m2: f64 = built_openings
                .iter()
                .filter(|(o, w)| {
                    matches!(o.kind, OpeningKind::Window | OpeningKind::FixedWindow)
                        && w.role == WallRole::Exterior
                        && merged_walls.iter().any(|mw| {
                            mw.wall.id == w.id
                                && (mw.owner_pair.0 == CellOwner::Room(r_idx)
                                    || mw.owner_pair.1 == CellOwner::Room(r_idx))
                        })
                })
                .map(|(o, _)| (o.width.0 as f64 / 1000.0) * (o.height.0 as f64 / 1000.0))
                .sum();
            if cur_win_m2 + 1e-6 >= required_m2 {
                continue;
            }
            let mut ext_candidates: Vec<&MergedWall> = merged_walls
                .iter()
                .filter(|mw| {
                    mw.wall.role == WallRole::Exterior
                        && (mw.owner_pair.0 == CellOwner::Room(r_idx)
                            || mw.owner_pair.1 == CellOwner::Room(r_idx))
                })
                .collect();
            ext_candidates.sort_by_key(|mw| -wall_len_mm(&mw.wall));
            for mw in ext_candidates {
                if cur_win_m2 + 1e-6 >= required_m2 {
                    break;
                }
                let margin = if mw.wall.is_load_bearing { 455 } else { 150 };
                if wall_len_mm(&mw.wall) < 900 + margin * 2 {
                    continue;
                }
                // 2F以上非バルコニーは必ず腰高窓 (sill=900mm) のみ
                if let Some(op) = place_window_on_wall(
                    &mw.wall,
                    WindowStyle::StandardWindow,
                    &built_openings,
                ) {
                    cur_win_m2 +=
                        (op.width.0 as f64 / 1000.0) * (op.height.0 as f64 / 1000.0);
                    built_openings.push((op, mw.wall.clone()));
                }
            }
        }

        if !errors.is_empty() {
            return Err(BlueprintCompileError::ValidationFailed {
                rule_ids,
                diagnostics: errors,
                ascii_grid: all_ascii,
            });
        }

        prev_floor_wall_segments = built_walls.iter().map(|w| (w.start, w.end)).collect();

        compiled_floors.push(CompiledFloor {
            floor_index: bf.floor_index,
            floor_id,
            name: bf.name.clone(),
            fl_elevation,
            floor_height,
            default_ceiling_height,
            rooms: built_rooms,
            walls: built_walls,
            openings: built_openings.into_iter().map(|(o, _)| o).collect(),
            stairs: built_stairs,
            ascii,
        });
    }

    // Step 7: PatchOp を固定順序で組み立てる
    let mut ops: Vec<PatchOp> = Vec::new();

    match &args.scope {
        BlueprintScope::FullBuilding => {
            // 既存要素の削除（依存逆順）
            for f in &doc.building.floors {
                for o in &f.openings {
                    ops.push(PatchOp::RemoveOpening {
                        floor_id: f.id,
                        opening_id: o.id,
                    });
                }
            }
            for f in &doc.building.floors {
                for s in &f.stairs {
                    ops.push(PatchOp::RemoveStair {
                        floor_id: f.id,
                        stair_id: s.id,
                    });
                }
            }
            for f in &doc.building.floors {
                for c in &f.columns {
                    ops.push(PatchOp::RemoveColumn {
                        floor_id: f.id,
                        column_id: c.id,
                    });
                }
            }
            for f in &doc.building.floors {
                for w in &f.walls {
                    ops.push(PatchOp::RemoveWall {
                        floor_id: f.id,
                        wall_id: w.id,
                    });
                }
            }
            for f in &doc.building.floors {
                for r in &f.rooms {
                    ops.push(PatchOp::RemoveRoom {
                        floor_id: f.id,
                        room_id: r.id,
                    });
                }
            }
            // 余剰階の削除（floor_index 降順）
            let keep_ids: BTreeSet<FloorId> =
                compiled_floors.iter().map(|cf| cf.floor_id).collect();
            let mut remove_floors: Vec<(i32, FloorId)> = doc
                .building
                .floors
                .iter()
                .filter(|f| !keep_ids.contains(&f.id))
                .map(|f| (f.floor_index, f.id))
                .collect();
            remove_floors.sort_by_key(|a| std::cmp::Reverse(a.0));
            for (_, fid) in remove_floors {
                ops.push(PatchOp::RemoveFloor { floor_id: fid });
            }
            // 新規階の追加（floor_index 昇順）
            let existing_ids: BTreeSet<FloorId> =
                doc.building.floors.iter().map(|f| f.id).collect();
            for cf in &compiled_floors {
                if !existing_ids.contains(&cf.floor_id) {
                    ops.push(PatchOp::AddFloor {
                        floor: Floor {
                            id: cf.floor_id,
                            floor_index: cf.floor_index,
                            name: cf.name.clone(),
                            fl_elevation: cf.fl_elevation,
                            floor_height: cf.floor_height,
                            default_ceiling_height: cf.default_ceiling_height,
                            rooms: Vec::new(),
                            walls: Vec::new(),
                            columns: Vec::new(),
                            openings: Vec::new(),
                            stairs: Vec::new(),
                            fixtures: Vec::new(),
                        },
                    });
                } else {
                    ops.push(PatchOp::UpdateFloor {
                        floor_id: cf.floor_id,
                        name: Some(cf.name.clone()),
                        fl_elevation: Some(cf.fl_elevation),
                        floor_height: Some(cf.floor_height),
                        default_ceiling_height: Some(cf.default_ceiling_height),
                    });
                }
            }
        }
        BlueprintScope::FloorOnly { floor_id } => {
            if let Some(f) = doc.building.floors.iter().find(|f| f.id == *floor_id) {
                for o in &f.openings {
                    ops.push(PatchOp::RemoveOpening {
                        floor_id: f.id,
                        opening_id: o.id,
                    });
                }
                for s in &f.stairs {
                    ops.push(PatchOp::RemoveStair {
                        floor_id: f.id,
                        stair_id: s.id,
                    });
                }
                // FloorOnly では既存の柱（特にロック済み隣接階と対になる通し柱）を保持する
                for w in &f.walls {
                    ops.push(PatchOp::RemoveWall {
                        floor_id: f.id,
                        wall_id: w.id,
                    });
                }
                for r in &f.rooms {
                    ops.push(PatchOp::RemoveRoom {
                        floor_id: f.id,
                        room_id: r.id,
                    });
                }
            }
        }
    }

    // AddRoom -> AddWall -> AddStair -> AddOpening -> UpdateRoof
    for cf in &compiled_floors {
        for r in &cf.rooms {
            ops.push(PatchOp::AddRoom {
                floor_id: cf.floor_id,
                room: r.clone(),
            });
        }
    }
    for cf in &compiled_floors {
        for w in &cf.walls {
            ops.push(PatchOp::AddWall {
                floor_id: cf.floor_id,
                wall: w.clone(),
            });
        }
    }
    for cf in &compiled_floors {
        for s in &cf.stairs {
            ops.push(PatchOp::AddStair {
                floor_id: cf.floor_id,
                stair: s.clone(),
            });
        }
    }
    for cf in &compiled_floors {
        for o in &cf.openings {
            ops.push(PatchOp::AddOpening {
                floor_id: cf.floor_id,
                opening: o.clone(),
            });
        }
    }

    if let Some(rk) = args.roof_kind
        && let Some(top_cf) = compiled_floors.last()
    {
        let short_span_mm = (cols.min(rows)) as i64 * cell_mm;
        let roof = compute_roof_for_blueprint(
            doc,
            rk,
            top_cf.fl_elevation.0,
            top_cf.floor_height.0,
            short_span_mm,
        );
        ops.push(PatchOp::UpdateRoof { roof });
    }

    let batch = PatchBatch {
        idempotency_key: args.idempotency_key.clone(),
        source: ChangeSource::AiProposal,
        description: args.rationale.clone(),
        operations: ops,
    };

    let full_cfg = ValidationConfig {
        profile: ValidationProfile::BlueprintFull,
        ..validation_config.clone()
    };
    let mut check_engine = engine.clone();
    match &args.scope {
        BlueprintScope::FullBuilding => {
            check_engine.set_validation_config(full_cfg);
            match check_engine.dry_run_with_profile(&batch, ValidationProfile::BlueprintFull) {
                Ok(report) => {
                    let mut summary = String::new();
                    for cf in &compiled_floors {
                        summary.push_str(&cf.ascii);
                    }
                    Ok(BlueprintCompileOutput {
                        batch,
                        report,
                        ascii_summary: summary,
                        total_hinged_or_converted_doors: total_doors,
                        corner_hugged_doors: hugged_doors,
                    })
                }
                Err(EngineError::ValidationFailed(rep)) => {
                    let mut rids = Vec::new();
                    let mut msgs = Vec::new();
                    for d in rep
                        .diagnostics
                        .iter()
                        .filter(|d| d.severity == Severity::Error)
                    {
                        if !rids.contains(&d.rule_id) {
                            rids.push(d.rule_id.clone());
                        }
                        msgs.push(format!("[{}] {}", d.rule_id, d.message));
                    }
                    Err(BlueprintCompileError::ValidationFailed {
                        rule_ids: rids,
                        diagnostics: msgs,
                        ascii_grid: all_ascii,
                    })
                }
                Err(other) => Err(BlueprintCompileError::ValidationFailed {
                    rule_ids: vec!["ENGINE-ERROR".to_string()],
                    diagnostics: vec![other.to_string()],
                    ascii_grid: all_ascii,
                }),
            }
        }
        BlueprintScope::FloorOnly { floor_id } => {
            // 未変更の他階にパッチ前から存在していた PLAN-* エラーのみ記録する
            let before_rep = hap_validator::validate_document(doc, &full_cfg);
            let preexisting_other_floor_plan_errors: BTreeSet<(String, FloorId, Vec<String>)> =
                before_rep
                    .diagnostics
                    .into_iter()
                    .filter(|d| {
                        d.severity == Severity::Error
                            && (d.rule_id.starts_with("PLAN-") || d.rule_id.starts_with("STAIR-"))
                            && d.floor_id.is_some_and(|fid| fid != *floor_id)
                    })
                    .filter_map(|d| d.floor_id.map(|fid| (d.rule_id, fid, d.target_ids)))
                    .collect();

            check_engine.set_validation_config(ValidationConfig {
                profile: ValidationProfile::CoreGeometryOnly,
                ..validation_config.clone()
            });
            if let Err(err) =
                check_engine.apply_with_profile(&batch, ValidationProfile::CoreGeometryOnly)
            {
                return match err {
                    EngineError::ValidationFailed(rep) => {
                        let mut rids = Vec::new();
                        let mut msgs = Vec::new();
                        for d in rep
                            .diagnostics
                            .iter()
                            .filter(|d| d.severity == Severity::Error)
                        {
                            if !rids.contains(&d.rule_id) {
                                rids.push(d.rule_id.clone());
                            }
                            msgs.push(format!("[{}] {}", d.rule_id, d.message));
                        }
                        Err(BlueprintCompileError::ValidationFailed {
                            rule_ids: rids,
                            diagnostics: msgs,
                            ascii_grid: all_ascii,
                        })
                    }
                    other => Err(BlueprintCompileError::ValidationFailed {
                        rule_ids: vec!["ENGINE-ERROR".to_string()],
                        diagnostics: vec![other.to_string()],
                        ascii_grid: all_ascii,
                    }),
                };
            }

            let mut report = hap_validator::validate_document(check_engine.document(), &full_cfg);
            for d in &mut report.diagnostics {
                if d.severity == Severity::Error
                    && (d.rule_id.starts_with("PLAN-") || d.rule_id.starts_with("STAIR-"))
                    && let Some(fid) = d.floor_id
                    && fid != *floor_id
                    && preexisting_other_floor_plan_errors.contains(&(
                        d.rule_id.clone(),
                        fid,
                        d.target_ids.clone(),
                    ))
                {
                    d.severity = Severity::Warning;
                }
            }
            let remaining_errors: Vec<_> = report
                .diagnostics
                .iter()
                .filter(|d| d.severity == Severity::Error)
                .collect();
            if !remaining_errors.is_empty() {
                let mut rids = Vec::new();
                let mut msgs = Vec::new();
                for d in remaining_errors {
                    if !rids.contains(&d.rule_id) {
                        rids.push(d.rule_id.clone());
                    }
                    msgs.push(format!("[{}] {}", d.rule_id, d.message));
                }
                Err(BlueprintCompileError::ValidationFailed {
                    rule_ids: rids,
                    diagnostics: msgs,
                    ascii_grid: all_ascii,
                })
            } else {
                let mut summary = String::new();
                for cf in &compiled_floors {
                    summary.push_str(&cf.ascii);
                }
                Ok(BlueprintCompileOutput {
                    batch,
                    report,
                    ascii_summary: summary,
                    total_hinged_or_converted_doors: total_doors,
                    corner_hugged_doors: hugged_doors,
                })
            }
        }
    }
}
