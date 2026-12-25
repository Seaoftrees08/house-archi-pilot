use std::cmp::Ordering;
use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use crate::{
    ColumnId, FixtureId, FloorId, OpeningId, Point2, ProjectDocument, RoomId, StairId, Wall, WallId,
};

/// 3 階層（階・部屋・個別部材）＋敷地/屋根のロック管理セット。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LockSet {
    pub locked_floors: BTreeSet<FloorId>,
    pub locked_rooms: BTreeSet<RoomId>,
    pub locked_walls: BTreeSet<WallId>,
    pub locked_columns: BTreeSet<ColumnId>,
    pub locked_openings: BTreeSet<OpeningId>,
    pub locked_stairs: BTreeSet<StairId>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub locked_fixtures: BTreeSet<FixtureId>,
    pub site_locked: bool,
    pub roof_locked: bool,
}

/// ロック判定・ロック操作対象。
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    content = "id",
    rename_all = "snake_case",
    deny_unknown_fields
)]
pub enum LockTarget {
    Site,
    Roof,
    Floor(FloorId),
    Room(RoomId),
    Wall(WallId),
    Column(ColumnId),
    Opening(OpeningId),
    Stair(StairId),
    Fixture(FixtureId),
}

/// AI の `get_locked_elements` ツール等で利用する解決済み有効ロック一覧。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ResolvedLocks {
    pub site_locked: bool,
    pub roof_locked: bool,
    pub floor_ids: BTreeSet<FloorId>,
    pub room_ids: BTreeSet<RoomId>,
    pub wall_ids: BTreeSet<WallId>,
    pub column_ids: BTreeSet<ColumnId>,
    pub opening_ids: BTreeSet<OpeningId>,
    pub stair_ids: BTreeSet<StairId>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub fixture_ids: BTreeSet<FixtureId>,
}

impl LockSet {
    /// 指定した対象に有効なロック（直接ロックまたは階・部屋・壁からの継承ロック）がかかっているか判定する。
    pub fn is_effectively_locked(&self, doc: &ProjectDocument, target: &LockTarget) -> bool {
        match target {
            LockTarget::Site => self.site_locked,
            LockTarget::Roof => self.roof_locked,
            LockTarget::Floor(floor_id) => self.locked_floors.contains(floor_id),
            LockTarget::Room(room_id) => {
                if self.locked_rooms.contains(room_id) {
                    return true;
                }
                doc.building
                    .floors
                    .iter()
                    .find(|f| f.rooms.iter().any(|r| &r.id == room_id))
                    .is_some_and(|f| self.locked_floors.contains(&f.id))
            }
            LockTarget::Wall(wall_id) => self.is_wall_effectively_locked(doc, *wall_id),
            LockTarget::Column(col_id) => {
                if self.locked_columns.contains(col_id) {
                    return true;
                }
                for floor in &doc.building.floors {
                    if let Some(col) = floor.columns.iter().find(|c| &c.id == col_id) {
                        if self.locked_floors.contains(&floor.id) {
                            return true;
                        }
                        for room in &floor.rooms {
                            if self.locked_rooms.contains(&room.id)
                                && point_on_polygon_boundary(col.position, &room.polygon)
                            {
                                return true;
                            }
                        }
                        return false;
                    }
                }
                false
            }
            LockTarget::Opening(opening_id) => {
                if self.locked_openings.contains(opening_id) {
                    return true;
                }
                for floor in &doc.building.floors {
                    if let Some(opening) = floor.openings.iter().find(|o| &o.id == opening_id) {
                        if self.locked_floors.contains(&floor.id) {
                            return true;
                        }
                        return self.is_wall_effectively_locked(doc, opening.wall_id);
                    }
                }
                false
            }
            LockTarget::Stair(stair_id) => {
                if self.locked_stairs.contains(stair_id) {
                    return true;
                }
                for floor in &doc.building.floors {
                    if let Some(stair) = floor.stairs.iter().find(|s| &s.id == stair_id) {
                        return self.locked_floors.contains(&floor.id)
                            || self.locked_floors.contains(&stair.from_floor)
                            || self.locked_floors.contains(&stair.to_floor);
                    }
                }
                false
            }
            LockTarget::Fixture(fixture_id) => {
                if self.locked_fixtures.contains(fixture_id) {
                    return true;
                }
                for floor in &doc.building.floors {
                    if let Some(fx) = floor.fixtures.iter().find(|fx| &fx.id == fixture_id) {
                        return self.locked_floors.contains(&floor.id)
                            || fx
                                .room_id
                                .is_some_and(|rid| self.locked_rooms.contains(&rid));
                    }
                }
                false
            }
        }
    }

    /// ロック状態を更新する（`Human` 操作専用）。
    pub fn set_locked(&mut self, target: &LockTarget, locked: bool) {
        match target {
            LockTarget::Site => self.site_locked = locked,
            LockTarget::Roof => self.roof_locked = locked,
            LockTarget::Floor(id) => update_set(&mut self.locked_floors, *id, locked),
            LockTarget::Room(id) => update_set(&mut self.locked_rooms, *id, locked),
            LockTarget::Wall(id) => update_set(&mut self.locked_walls, *id, locked),
            LockTarget::Column(id) => update_set(&mut self.locked_columns, *id, locked),
            LockTarget::Opening(id) => update_set(&mut self.locked_openings, *id, locked),
            LockTarget::Stair(id) => update_set(&mut self.locked_stairs, *id, locked),
            LockTarget::Fixture(id) => update_set(&mut self.locked_fixtures, *id, locked),
        }
    }

    /// ドキュメント全体の継承解決済みロック一覧を返す。
    pub fn resolve_all(&self, doc: &ProjectDocument) -> ResolvedLocks {
        let mut resolved = ResolvedLocks {
            site_locked: self.site_locked,
            roof_locked: self.roof_locked,
            ..Default::default()
        };

        for floor in &doc.building.floors {
            if self.is_effectively_locked(doc, &LockTarget::Floor(floor.id)) {
                resolved.floor_ids.insert(floor.id);
            }
            for room in &floor.rooms {
                if self.is_effectively_locked(doc, &LockTarget::Room(room.id)) {
                    resolved.room_ids.insert(room.id);
                }
            }
            for wall in &floor.walls {
                if self.is_effectively_locked(doc, &LockTarget::Wall(wall.id)) {
                    resolved.wall_ids.insert(wall.id);
                }
            }
            for col in &floor.columns {
                if self.is_effectively_locked(doc, &LockTarget::Column(col.id)) {
                    resolved.column_ids.insert(col.id);
                }
            }
            for opening in &floor.openings {
                if self.is_effectively_locked(doc, &LockTarget::Opening(opening.id)) {
                    resolved.opening_ids.insert(opening.id);
                }
            }
            for stair in &floor.stairs {
                if self.is_effectively_locked(doc, &LockTarget::Stair(stair.id)) {
                    resolved.stair_ids.insert(stair.id);
                }
            }
            for fixture in &floor.fixtures {
                if self.is_effectively_locked(doc, &LockTarget::Fixture(fixture.id)) {
                    resolved.fixture_ids.insert(fixture.id);
                }
            }
        }

        resolved
    }

    fn is_wall_effectively_locked(&self, doc: &ProjectDocument, wall_id: WallId) -> bool {
        if self.locked_walls.contains(&wall_id) {
            return true;
        }
        for floor in &doc.building.floors {
            if let Some(wall) = floor.walls.iter().find(|w| w.id == wall_id) {
                if self.locked_floors.contains(&floor.id) {
                    return true;
                }
                for room in &floor.rooms {
                    if self.locked_rooms.contains(&room.id)
                        && wall_touches_room_boundary(wall, &room.polygon)
                    {
                        return true;
                    }
                }
                return false;
            }
        }
        false
    }
}

fn update_set<T: Ord>(set: &mut BTreeSet<T>, id: T, locked: bool) {
    if locked {
        set.insert(id);
    } else {
        set.remove(&id);
    }
}

/// 符号なし 128bit x 128bit -> 256bit 積 `(hi, lo)`。
fn mul_u128_wide(a: u128, b: u128) -> (u128, u128) {
    let a_lo = a & 0xFFFF_FFFF_FFFF_FFFF;
    let a_hi = a >> 64;
    let b_lo = b & 0xFFFF_FFFF_FFFF_FFFF;
    let b_hi = b >> 64;

    let p0 = a_lo * b_lo;
    let p1 = a_lo * b_hi;
    let p2 = a_hi * b_lo;
    let p3 = a_hi * b_hi;

    let mid = (p0 >> 64) + (p1 & 0xFFFF_FFFF_FFFF_FFFF) + (p2 & 0xFFFF_FFFF_FFFF_FFFF);
    let lo = (p0 & 0xFFFF_FFFF_FFFF_FFFF) | (mid << 64);
    let hi = p3 + (p1 >> 64) + (p2 >> 64) + (mid >> 64);
    (hi, lo)
}

/// 極端な `i64` 座標でも絶対にオーバーフローしない 2D 外積の符号判定（`-1`, `0`, `1`）。
fn orient2d_sign_exact(a: Point2, b: Point2, c: Point2) -> i8 {
    let abx = b.x.as_i128() - a.x.as_i128();
    let aby = b.y.as_i128() - a.y.as_i128();
    let acx = c.x.as_i128() - a.x.as_i128();
    let acy = c.y.as_i128() - a.y.as_i128();

    if let (Some(p1), Some(p2)) = (abx.checked_mul(acy), aby.checked_mul(acx))
        && let Some(diff) = p1.checked_sub(p2)
    {
        return match diff.cmp(&0) {
            Ordering::Greater => 1,
            Ordering::Less => -1,
            Ordering::Equal => 0,
        };
    }

    // 256bit 符号付き積 (s1 * |abx * acy|) - (s2 * |aby * acx|) の比較
    let s1 = (abx.signum() * acy.signum()) as i8;
    let s2 = (aby.signum() * acx.signum()) as i8;
    let mag1 = mul_u128_wide(abx.unsigned_abs(), acy.unsigned_abs());
    let mag2 = mul_u128_wide(aby.unsigned_abs(), acx.unsigned_abs());

    let ord = match (s1, s2) {
        (0, 0) => Ordering::Equal,
        (0, _) => 0.cmp(&s2),
        (_, 0) => s1.cmp(&0),
        (a_s, b_s) if a_s != b_s => a_s.cmp(&b_s),
        (1, 1) => mag1.cmp(&mag2),
        (-1, -1) => mag2.cmp(&mag1),
        _ => unreachable!(),
    };
    match ord {
        Ordering::Greater => 1,
        Ordering::Less => -1,
        Ordering::Equal => 0,
    }
}

fn point_on_segment_i128(p: Point2, a: Point2, b: Point2) -> bool {
    let px = p.x.as_i128();
    let py = p.y.as_i128();
    let min_x = a.x.as_i128().min(b.x.as_i128());
    let max_x = a.x.as_i128().max(b.x.as_i128());
    let min_y = a.y.as_i128().min(b.y.as_i128());
    let max_y = a.y.as_i128().max(b.y.as_i128());
    if px < min_x || px > max_x || py < min_y || py > max_y {
        return false;
    }
    orient2d_sign_exact(a, b, p) == 0
}

fn segments_intersect_or_touch_exact(a1: Point2, a2: Point2, b1: Point2, b2: Point2) -> bool {
    let a_min_x = a1.x.0.min(a2.x.0);
    let a_max_x = a1.x.0.max(a2.x.0);
    let a_min_y = a1.y.0.min(a2.y.0);
    let a_max_y = a1.y.0.max(a2.y.0);
    let b_min_x = b1.x.0.min(b2.x.0);
    let b_max_x = b1.x.0.max(b2.x.0);
    let b_min_y = b1.y.0.min(b2.y.0);
    let b_max_y = b1.y.0.max(b2.y.0);

    if a_max_x < b_min_x || b_max_x < a_min_x || a_max_y < b_min_y || b_max_y < a_min_y {
        return false;
    }

    let o1 = orient2d_sign_exact(a1, a2, b1);
    let o2 = orient2d_sign_exact(a1, a2, b2);
    let o3 = orient2d_sign_exact(b1, b2, a1);
    let o4 = orient2d_sign_exact(b1, b2, a2);

    if ((o1 > 0 && o2 < 0) || (o1 < 0 && o2 > 0)) && ((o3 > 0 && o4 < 0) || (o3 < 0 && o4 > 0)) {
        return true;
    }
    (o1 == 0 && point_on_segment_i128(b1, a1, a2))
        || (o2 == 0 && point_on_segment_i128(b2, a1, a2))
        || (o3 == 0 && point_on_segment_i128(a1, b1, b2))
        || (o4 == 0 && point_on_segment_i128(a2, b1, b2))
}

/// 点がポリゴンの境界線分上にあるか判定する。
pub fn point_on_polygon_boundary(p: Point2, polygon: &[Point2]) -> bool {
    if polygon.len() < 3 {
        return false;
    }
    for i in 0..polygon.len() {
        let a = polygon[i];
        let b = polygon[(i + 1) % polygon.len()];
        if point_on_segment_i128(p, a, b) {
            return true;
        }
    }
    false
}

/// 壁が部屋境界辺と一致・部分重複・端点接続・または交差しているか判定する。
pub fn wall_touches_room_boundary(wall: &Wall, room_polygon: &[Point2]) -> bool {
    if room_polygon.len() < 3 {
        return false;
    }
    for i in 0..room_polygon.len() {
        let e1 = room_polygon[i];
        let e2 = room_polygon[(i + 1) % room_polygon.len()];
        if segments_intersect_or_touch_exact(wall.start, wall.end, e1, e2) {
            return true;
        }
    }
    false
}
