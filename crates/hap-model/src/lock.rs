use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use crate::{ColumnId, FloorId, OpeningId, Point2, ProjectDocument, RoomId, StairId, Wall, WallId};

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

fn orient2d_i128(a: Point2, b: Point2, c: Point2) -> i128 {
    let abx = b.x.as_i128() - a.x.as_i128();
    let aby = b.y.as_i128() - a.y.as_i128();
    let acx = c.x.as_i128() - a.x.as_i128();
    let acy = c.y.as_i128() - a.y.as_i128();
    abx * acy - aby * acx
}

fn point_on_segment_i128(p: Point2, a: Point2, b: Point2) -> bool {
    if orient2d_i128(a, b, p) != 0 {
        return false;
    }
    let px = p.x.as_i128();
    let py = p.y.as_i128();
    px >= a.x.as_i128().min(b.x.as_i128())
        && px <= a.x.as_i128().max(b.x.as_i128())
        && py >= a.y.as_i128().min(b.y.as_i128())
        && py <= a.y.as_i128().max(b.y.as_i128())
}

fn point_on_polygon_boundary(p: Point2, polygon: &[Point2]) -> bool {
    if polygon.len() < 2 {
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

/// 壁が部屋境界辺と一致・部分重複・または端点接続しているか判定する。
pub fn wall_touches_room_boundary(wall: &Wall, room_polygon: &[Point2]) -> bool {
    if room_polygon.len() < 2 {
        return false;
    }
    for i in 0..room_polygon.len() {
        let e1 = room_polygon[i];
        let e2 = room_polygon[(i + 1) % room_polygon.len()];
        // 壁の端点が部屋境界辺上に載る場合（一致・接続を含む）
        if point_on_segment_i128(wall.start, e1, e2) || point_on_segment_i128(wall.end, e1, e2) {
            return true;
        }
        // 部屋境界の頂点が壁線分上に載る場合（部屋辺の延長に壁が載る場合）
        if point_on_segment_i128(e1, wall.start, wall.end)
            || point_on_segment_i128(e2, wall.start, wall.end)
        {
            return true;
        }
    }
    false
}
