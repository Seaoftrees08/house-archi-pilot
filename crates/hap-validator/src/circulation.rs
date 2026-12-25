use std::collections::{BTreeMap, BTreeSet, VecDeque};

use hap_geometry::{
    classify_opening_semantic_role, compute_stair_geometry, is_valid_simple_polygon,
    opening_endpoints,
};
use hap_model::{
    CardinalSide, CirculationGoalPriority, CirculationTemplateId, Floor, FloorId,
    LifestyleCirculationGoal, OpeningId, OpeningKind, OpeningSemanticRole, Point2, ProjectDocument,
    Room, RoomId, RoomKind, StairId, Wall, WallRole,
};
use serde::{Deserialize, Serialize};

use crate::diagnostic::{Diagnostic, Severity, ValidationReport};
use crate::plan_quality::{collinear_overlap_len_mm, opening_overlaps_edge};

/// 建物全体動線グラフの頂点。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum CirculationNode {
    Exterior,
    Room(FloorId, RoomId),
    Stair(StairId),
}

/// 動線グラフの辺種別。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum CirculationEdgeKind {
    ExteriorDoor,
    ExteriorSweepWindow,
    Door,
    OpenPassage,
    StairEntry,
    StairExit,
}

/// 動線グラフの 1 辺。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CirculationEdge {
    pub from: CirculationNode,
    pub to: CirculationNode,
    pub kind: CirculationEdgeKind,
    pub opening_id: Option<OpeningId>,
    pub clear_width_mm: i64,
    pub portal_point: Point2,
    pub distance_mm: i64,
    pub exterior_side: Option<CardinalSide>,
}

/// 建物全体の統合動線グラフ（`PLAN-003`・`CIRC-001〜004`・生活動線テンプレートの単一正本）。
#[derive(Debug, Clone, Default)]
pub struct BuildingCirculationGraph {
    pub edges: Vec<CirculationEdge>,
    pub adj: BTreeMap<CirculationNode, Vec<usize>>,
    pub room_meta: BTreeMap<RoomId, (FloorId, i32, RoomKind, String, Point2)>,
    pub stair_floors: BTreeMap<StairId, (FloorId, FloorId)>,
}

/// 生活動線テンプレート評価結果のステータス。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum LifestyleGoalStatus {
    Passed,
    Failed,
    NotApplicable,
}

/// 個別生活動線シナリオの決定論評価結果。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LifestyleGoalResult {
    pub goal_id: String,
    pub template_id: CirculationTemplateId,
    pub name: String,
    pub priority: CirculationGoalPriority,
    pub status: LifestyleGoalStatus,
    pub intermediate_rooms: Option<u8>,
    pub max_intermediate_rooms: u8,
    pub distance_mm: Option<i64>,
    pub detail: String,
}

/// 2D 動線オーバーレイ DTO 用辺データ。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CirculationOverlayEdge {
    pub floor_id: String,
    pub from: Point2,
    pub to: Point2,
    pub kind: CirculationEdgeKind,
}

/// 2D 動線オーバーレイ用の到達不能/閉塞ポイント（所属階 ID 付き）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CirculationBlockedPoint {
    pub floor_id: String,
    pub point: Point2,
}

/// 建物全体の動線解析サマリ（オーバーレイ＋生活動線評価）。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BuildingCirculationAnalysis {
    pub edges: Vec<CirculationOverlayEdge>,
    pub blocked_points: Vec<CirculationBlockedPoint>,
    pub unreachable_room_ids: Vec<String>,
    pub lifestyle_goal_results: Vec<LifestyleGoalResult>,
}

fn is_door_kind(kind: OpeningKind) -> bool {
    matches!(
        kind,
        OpeningKind::HingedDoor | OpeningKind::SlidingDoor | OpeningKind::DoubleDoor
    )
}

fn poly_center(poly: &[Point2]) -> Point2 {
    if poly.is_empty() {
        return Point2::new(0, 0);
    }
    let sx: i128 = poly.iter().map(|p| p.x.as_i128()).sum();
    let sy: i128 = poly.iter().map(|p| p.y.as_i128()).sum();
    let n = poly.len() as i128;
    Point2::new((sx / n) as i64, (sy / n) as i64)
}

fn point_dist_mm(a: Point2, b: Point2) -> i64 {
    let dx = (b.x.0 - a.x.0) as f64;
    let dy = (b.y.0 - a.y.0) as f64;
    (dx * dx + dy * dy).sqrt().round() as i64
}

fn nearest_exterior_side(floor: &Floor, wall: &Wall, pt: Point2) -> Option<CardinalSide> {
    let dx = (wall.end.x.0 - wall.start.x.0) as f64;
    let dy = (wall.end.y.0 - wall.start.y.0) as f64;
    let len = (dx * dx + dy * dy).sqrt();
    if len <= 1.0 {
        return None;
    }
    let n1 = (-dy / len, dx / len);
    let n2 = (dy / len, -dx / len);
    let inside = |n: (f64, f64)| -> bool {
        let probe = Point2::new(
            (pt.x.0 as f64 + n.0 * 100.0).round() as i64,
            (pt.y.0 as f64 + n.1 * 100.0).round() as i64,
        );
        floor.rooms.iter().any(|r| {
            !r.is_void
                && r.kind != RoomKind::Balcony
                && is_valid_simple_polygon(&r.polygon)
                && hap_geometry::point_in_polygon_inclusive(probe, &r.polygon)
        })
    };
    let (ox, oy) = if inside(n1) && !inside(n2) { n2 } else { n1 };
    [
        (CardinalSide::North, 0.0, 1.0),
        (CardinalSide::South, 0.0, -1.0),
        (CardinalSide::East, 1.0, 0.0),
        (CardinalSide::West, -1.0, 0.0),
    ]
    .into_iter()
    .max_by(|a, b| (ox * a.1 + oy * a.2).total_cmp(&(ox * b.1 + oy * b.2)))
    .map(|x| x.0)
}

fn push_edge(graph: &mut BuildingCirculationGraph, edge: CirculationEdge) {
    let idx = graph.edges.len();
    let u = edge.from;
    let v = edge.to;
    graph.edges.push(edge);
    graph.adj.entry(u).or_default().push(idx);
    graph.adj.entry(v).or_default().push(idx);
}

impl BuildingCirculationGraph {
    /// ドキュメント全体から単一の統合動線グラフを構築する。
    pub fn build(doc: &ProjectDocument) -> Self {
        let mut graph = Self::default();
        let floor_by_id: BTreeMap<FloorId, &Floor> =
            doc.building.floors.iter().map(|f| (f.id, f)).collect();

        for floor in &doc.building.floors {
            let active_rooms: Vec<&Room> = floor
                .rooms
                .iter()
                .filter(|r| !r.is_void && r.kind != RoomKind::Void)
                .collect();

            for r in &active_rooms {
                graph.room_meta.insert(
                    r.id,
                    (
                        floor.id,
                        floor.floor_index,
                        r.kind,
                        r.name.clone(),
                        poly_center(&r.polygon),
                    ),
                );
            }

            // 1. Exterior <-> 1F Room
            if floor.floor_index <= 1 {
                for wall in &floor.walls {
                    if wall.role != WallRole::Exterior {
                        continue;
                    }
                    for op in &floor.openings {
                        if op.wall_id != wall.id {
                            continue;
                        }
                        let role = classify_opening_semantic_role(floor, wall, op);
                        let edge_kind = match role {
                            OpeningSemanticRole::EntranceDoor
                            | OpeningSemanticRole::ServiceDoor => {
                                Some(CirculationEdgeKind::ExteriorDoor)
                            }
                            OpeningSemanticRole::SweepWindow => {
                                Some(CirculationEdgeKind::ExteriorSweepWindow)
                            }
                            _ => None,
                        };
                        let Some(kind) = edge_kind else { continue };
                        let (os, oe) = opening_endpoints(wall, op);
                        let portal = Point2::new((os.x.0 + oe.x.0) / 2, (os.y.0 + oe.y.0) / 2);
                        let ext_side = nearest_exterior_side(floor, wall, portal);
                        for r in &active_rooms {
                            if r.polygon.len() < 3 {
                                continue;
                            }
                            let touches = (0..r.polygon.len()).any(|ei| {
                                opening_overlaps_edge(
                                    wall,
                                    op,
                                    r.polygon[ei],
                                    r.polygon[(ei + 1) % r.polygon.len()],
                                    300.0,
                                )
                            });
                            if touches {
                                let rc = poly_center(&r.polygon);
                                push_edge(
                                    &mut graph,
                                    CirculationEdge {
                                        from: CirculationNode::Exterior,
                                        to: CirculationNode::Room(floor.id, r.id),
                                        kind,
                                        opening_id: Some(op.id),
                                        clear_width_mm: op.width.0,
                                        portal_point: portal,
                                        distance_mm: point_dist_mm(portal, rc),
                                        exterior_side: ext_side,
                                    },
                                );
                            }
                        }
                    }
                }
            }

            // 2. Room <-> Room on same floor
            for i in 0..active_rooms.len() {
                let ra = active_rooms[i];
                if ra.polygon.len() < 3 {
                    continue;
                }
                let ca = poly_center(&ra.polygon);
                for rb in active_rooms.iter().skip(i + 1) {
                    if rb.polygon.len() < 3 {
                        continue;
                    }
                    let cb = poly_center(&rb.polygon);
                    let mut best_edge: Option<CirculationEdge> = None;

                    for ei in 0..ra.polygon.len() {
                        let a0 = ra.polygon[ei];
                        let a1 = ra.polygon[(ei + 1) % ra.polygon.len()];
                        for ej in 0..rb.polygon.len() {
                            let b0 = rb.polygon[ej];
                            let b1 = rb.polygon[(ej + 1) % rb.polygon.len()];
                            let ov_len = collinear_overlap_len_mm(a0, a1, b0, b1);
                            if ov_len < 500.0 {
                                continue;
                            }
                            let mut blocked_by_wall = false;
                            let mut found_door: Option<(&hap_model::Opening, Point2)> = None;
                            let is_balcony_pair =
                                ra.kind == RoomKind::Balcony || rb.kind == RoomKind::Balcony;

                            for w in &floor.walls {
                                if collinear_overlap_len_mm(a0, a1, w.start, w.end) >= 500.0
                                    && collinear_overlap_len_mm(b0, b1, w.start, w.end) >= 500.0
                                {
                                    blocked_by_wall = true;
                                    for o in &floor.openings {
                                        if o.wall_id != w.id {
                                            continue;
                                        }
                                        let role = classify_opening_semantic_role(floor, w, o);
                                        let passable = is_door_kind(o.kind)
                                            || (is_balcony_pair
                                                && role == OpeningSemanticRole::SweepWindow);
                                        if passable
                                            && opening_overlaps_edge(w, o, a0, a1, 300.0)
                                            && opening_overlaps_edge(w, o, b0, b1, 300.0)
                                        {
                                            let (os, oe) = opening_endpoints(w, o);
                                            let mid = Point2::new(
                                                (os.x.0 + oe.x.0) / 2,
                                                (os.y.0 + oe.y.0) / 2,
                                            );
                                            found_door = Some((o, mid));
                                            break;
                                        }
                                    }
                                }
                            }

                            if let Some((op, portal)) = found_door {
                                best_edge = Some(CirculationEdge {
                                    from: CirculationNode::Room(floor.id, ra.id),
                                    to: CirculationNode::Room(floor.id, rb.id),
                                    kind: CirculationEdgeKind::Door,
                                    opening_id: Some(op.id),
                                    clear_width_mm: op.width.0,
                                    portal_point: portal,
                                    distance_mm: point_dist_mm(ca, portal)
                                        + point_dist_mm(portal, cb),
                                    exterior_side: None,
                                });
                            } else if !blocked_by_wall && best_edge.is_none() {
                                let mid = Point2::new((a0.x.0 + a1.x.0) / 2, (a0.y.0 + a1.y.0) / 2);
                                best_edge = Some(CirculationEdge {
                                    from: CirculationNode::Room(floor.id, ra.id),
                                    to: CirculationNode::Room(floor.id, rb.id),
                                    kind: CirculationEdgeKind::OpenPassage,
                                    opening_id: None,
                                    clear_width_mm: ov_len.round() as i64,
                                    portal_point: mid,
                                    distance_mm: point_dist_mm(ca, cb),
                                    exterior_side: None,
                                });
                            }
                        }
                    }

                    if let Some(edge) = best_edge {
                        push_edge(&mut graph, edge);
                    }
                }
            }

            // 3. Room <-> Stair
            for stair in &floor.stairs {
                graph
                    .stair_floors
                    .insert(stair.id, (stair.from_floor, stair.to_floor));
                let geom = compute_stair_geometry(stair);
                let sc = poly_center(&stair.footprint);

                if let Some(from_f) = floor_by_id.get(&stair.from_floor) {
                    for r in &from_f.rooms {
                        if r.is_void || r.kind == RoomKind::Void || r.kind == RoomKind::Balcony {
                            continue;
                        }
                        if crate::document::stair_edge_open_for_room(
                            from_f,
                            &stair.footprint,
                            geom.entry_opening_edge,
                            r,
                        ) || (stair.entry_side.is_none()
                            && stair.exit_side.is_none()
                            && (0..stair.footprint.len()).any(|i| {
                                crate::document::stair_edge_open_for_room(
                                    from_f,
                                    &stair.footprint,
                                    hap_geometry::Segment2 {
                                        start: stair.footprint[i],
                                        end: stair.footprint[(i + 1) % stair.footprint.len()],
                                    },
                                    r,
                                )
                            }))
                        {
                            let rc = poly_center(&r.polygon);
                            push_edge(
                                &mut graph,
                                CirculationEdge {
                                    from: CirculationNode::Room(from_f.id, r.id),
                                    to: CirculationNode::Stair(stair.id),
                                    kind: CirculationEdgeKind::StairEntry,
                                    opening_id: None,
                                    clear_width_mm: stair.width.0,
                                    portal_point: Point2::new(
                                        (geom.entry_opening_edge.start.x.0
                                            + geom.entry_opening_edge.end.x.0)
                                            / 2,
                                        (geom.entry_opening_edge.start.y.0
                                            + geom.entry_opening_edge.end.y.0)
                                            / 2,
                                    ),
                                    distance_mm: point_dist_mm(rc, sc),
                                    exterior_side: None,
                                },
                            );
                        }
                    }
                }

                if let Some(to_f) = floor_by_id.get(&stair.to_floor) {
                    for r in &to_f.rooms {
                        if r.is_void || r.kind == RoomKind::Void || r.kind == RoomKind::Balcony {
                            continue;
                        }
                        if crate::document::stair_edge_open_for_room(
                            to_f,
                            &stair.footprint,
                            geom.exit_opening_edge,
                            r,
                        ) || (stair.entry_side.is_none()
                            && stair.exit_side.is_none()
                            && (0..stair.footprint.len()).any(|i| {
                                crate::document::stair_edge_open_for_room(
                                    to_f,
                                    &stair.footprint,
                                    hap_geometry::Segment2 {
                                        start: stair.footprint[i],
                                        end: stair.footprint[(i + 1) % stair.footprint.len()],
                                    },
                                    r,
                                )
                            }))
                        {
                            let rc = poly_center(&r.polygon);
                            push_edge(
                                &mut graph,
                                CirculationEdge {
                                    from: CirculationNode::Stair(stair.id),
                                    to: CirculationNode::Room(to_f.id, r.id),
                                    kind: CirculationEdgeKind::StairExit,
                                    opening_id: None,
                                    clear_width_mm: stair.width.0,
                                    portal_point: Point2::new(
                                        (geom.exit_opening_edge.start.x.0
                                            + geom.exit_opening_edge.end.x.0)
                                            / 2,
                                        (geom.exit_opening_edge.start.y.0
                                            + geom.exit_opening_edge.end.y.0)
                                            / 2,
                                    ),
                                    distance_mm: point_dist_mm(sc, rc),
                                    exterior_side: None,
                                },
                            );
                        }
                    }
                }
            }
        }

        graph
    }

    fn neighbors(
        &self,
        node: CirculationNode,
    ) -> impl Iterator<Item = (CirculationNode, &CirculationEdge)> {
        self.adj
            .get(&node)
            .into_iter()
            .flat_map(|idxs| idxs.iter().map(|&i| &self.edges[i]))
            .map(move |e| {
                let next = if e.from == node { e.to } else { e.from };
                (next, e)
            })
    }

    fn room_kind(&self, node: CirculationNode) -> Option<RoomKind> {
        match node {
            CirculationNode::Room(_, rid) => self.room_meta.get(&rid).map(|m| m.2),
            _ => None,
        }
    }

    /// 通り抜けポリシー（`03` §3.2）に基づいて、玄関起点から全館到達不能な部屋 ID を返す。
    pub fn unreachable_rooms_from_entrance(&self) -> BTreeSet<RoomId> {
        let root = self
            .room_meta
            .iter()
            .find(|(_, (_, fi, k, _, _))| *fi <= 1 && *k == RoomKind::Entrance)
            .map(|(rid, (fid, _, _, _, _))| CirculationNode::Room(*fid, *rid))
            .or_else(|| {
                self.adj.get(&CirculationNode::Exterior).and_then(|idxs| {
                    idxs.iter()
                        .map(|&i| &self.edges[i])
                        .find(|e| e.kind == CirculationEdgeKind::ExteriorDoor)
                        .map(|e| e.to)
                })
            });

        let Some(start) = root else {
            return self.room_meta.keys().copied().collect();
        };

        let mut visited: BTreeSet<CirculationNode> = BTreeSet::new();
        let mut q = VecDeque::new();
        visited.insert(start);
        q.push_back(start);

        while let Some(cur) = q.pop_front() {
            let cur_kind = self.room_kind(cur);
            for (next, _edge) in self.neighbors(cur) {
                if next == CirculationNode::Exterior || visited.contains(&next) {
                    continue;
                }
                let next_kind = self.room_kind(next);
                let allowed = match cur_kind {
                    // 終端扱い: Bedroom は付属 Storage / Balcony のみ直結通過可
                    Some(RoomKind::Bedroom) => {
                        matches!(next_kind, Some(RoomKind::Storage | RoomKind::Balcony))
                    }
                    // Bathroom / Toilet / Balcony は終端（ただし Washroom <-> Bathroom 等は許容）
                    Some(RoomKind::Bathroom | RoomKind::Toilet | RoomKind::Balcony) => false,
                    // Storage: 両側接続ウォークスルー等の可能性を許容
                    Some(RoomKind::Storage) => false,
                    // 条件付き中継: Washroom -> Bathroom / Toilet / Storage / Kitchen / Hallway / Living
                    Some(RoomKind::Washroom) => matches!(
                        next_kind,
                        Some(
                            RoomKind::Bathroom
                                | RoomKind::Toilet
                                | RoomKind::Storage
                                | RoomKind::Kitchen
                                | RoomKind::Hallway
                                | RoomKind::Living
                        )
                    ),
                    // Kitchen: Living / Hallway / Storage / Washroom / Balcony
                    Some(RoomKind::Kitchen) => matches!(
                        next_kind,
                        Some(
                            RoomKind::Living
                                | RoomKind::Hallway
                                | RoomKind::Storage
                                | RoomKind::Washroom
                                | RoomKind::Balcony
                        )
                    ),
                    // 自由通過ハブ / Stair
                    _ => true,
                };
                if allowed {
                    visited.insert(next);
                    q.push_back(next);
                }
            }
        }

        self.room_meta
            .iter()
            .filter(|(rid, (fid, _, _, _, _))| {
                !visited.contains(&CirculationNode::Room(*fid, **rid))
            })
            .map(|(rid, _)| *rid)
            .collect()
    }

    /// 任意の 2 頂点集合間の最短経路 `(ホップ数, 経由部屋数, 距離mm)` を返す（BFS）。
    pub fn shortest_path(
        &self,
        starts: &[CirculationNode],
        is_target: impl Fn(CirculationNode) -> bool,
    ) -> Option<(usize, u8, i64)> {
        self.shortest_path_filtered(starts, is_target, |_| true)
    }

    pub fn shortest_path_filtered(
        &self,
        starts: &[CirculationNode],
        is_target: impl Fn(CirculationNode) -> bool,
        allow_transit: impl Fn(CirculationNode) -> bool,
    ) -> Option<(usize, u8, i64)> {
        let mut best: Option<(usize, u8, i64)> = None;
        let mut dist: BTreeMap<CirculationNode, (usize, i64)> = BTreeMap::new();
        let mut q = VecDeque::new();
        for &s in starts {
            if is_target(s) {
                return Some((0, 0, 0));
            }
            dist.insert(s, (0, 0));
            q.push_back(s);
        }
        while let Some(u) = q.pop_front() {
            let (hops, d_mm) = dist[&u];
            if hops > 0 && is_target(u) {
                let intermediate = hops.saturating_sub(1).min(u8::MAX as usize) as u8;
                let cand = (hops, intermediate, d_mm);
                if best.is_none_or(|b| cand.0 < b.0 || (cand.0 == b.0 && cand.2 < b.2)) {
                    best = Some(cand);
                }
                continue;
            }
            if hops >= 12 || (hops > 0 && !allow_transit(u)) {
                continue;
            }
            for (v, e) in self.neighbors(u) {
                if v == CirculationNode::Exterior {
                    continue;
                }
                let next_d = (hops + 1, d_mm + e.distance_mm);
                let improve = dist.get(&v).is_none_or(|prev| {
                    next_d.0 < prev.0 || (next_d.0 == prev.0 && next_d.1 < prev.1)
                });
                if improve {
                    dist.insert(v, next_d);
                    q.push_back(v);
                }
            }
        }
        best
    }
}

fn name_matches_alias(name: &str, aliases: &[&str]) -> bool {
    let lower = name.to_lowercase();
    aliases.iter().any(|a| lower.contains(&a.to_lowercase()))
}

fn evaluate_lifestyle_goal(
    graph: &BuildingCirculationGraph,
    goal: &LifestyleCirculationGoal,
) -> LifestyleGoalResult {
    let rooms_matching = |pred: &dyn Fn(RoomKind, i32, &str) -> bool| -> Vec<CirculationNode> {
        graph
            .room_meta
            .iter()
            .filter(|(_, (_, fi, k, n, _))| pred(*k, *fi, n))
            .map(|(rid, (fid, _, _, _, _))| CirculationNode::Room(*fid, *rid))
            .collect()
    };

    let (starts, targets): (Vec<CirculationNode>, Vec<CirculationNode>) = match goal.template_id {
        CirculationTemplateId::ReturnHandwash => (
            rooms_matching(&|k, _, n| {
                k == RoomKind::Entrance
                    || name_matches_alias(n, &["玄関", "SCL", "シューズクローク"])
            }),
            rooms_matching(&|k, _, n| {
                k == RoomKind::Washroom || name_matches_alias(n, &["洗面", "手洗", "ランドリー"])
            }),
        ),
        CirculationTemplateId::ToiletToWashroom => (
            rooms_matching(&|k, _, _| k == RoomKind::Toilet),
            rooms_matching(&|k, _, n| {
                k == RoomKind::Washroom || name_matches_alias(n, &["洗面", "手洗"])
            }),
        ),
        CirculationTemplateId::GroceryToPantry => {
            let mut s = rooms_matching(&|k, _, _| k == RoomKind::Entrance);
            // 接道側アプローチ外壁ドア/掃き出し窓のある部屋も始点に含める
            if let Some(ext_idxs) = graph.adj.get(&CirculationNode::Exterior) {
                for &idx in ext_idxs {
                    let e = &graph.edges[idx];
                    if matches!(
                        e.kind,
                        CirculationEdgeKind::ExteriorDoor
                            | CirculationEdgeKind::ExteriorSweepWindow
                    ) && !s.contains(&e.to)
                    {
                        s.push(e.to);
                    }
                }
            }
            let t = rooms_matching(&|k, _, n| {
                name_matches_alias(n, &["パントリー", "食品庫", "食料庫"]) || k == RoomKind::Kitchen
            });
            (s, t)
        }
        CirculationTemplateId::LaundryFlow => (
            rooms_matching(&|k, _, n| {
                k == RoomKind::Washroom || name_matches_alias(n, &["洗面", "脱衣", "ランドリー"])
            }),
            rooms_matching(&|k, _, n| {
                k == RoomKind::Balcony
                    || name_matches_alias(
                        n,
                        &["バルコニー", "サンルーム", "ファミクロ", "室内干し"],
                    )
            }),
        ),
        CirculationTemplateId::GuestSeparation => (
            rooms_matching(&|k, _, _| k == RoomKind::Entrance),
            rooms_matching(&|k, fi, _| fi <= 1 && matches!(k, RoomKind::Living | RoomKind::Toilet)),
        ),
        CirculationTemplateId::OneFloorAging => (
            rooms_matching(&|k, fi, _| fi <= 1 && k == RoomKind::Bedroom),
            rooms_matching(&|k, fi, _| {
                fi <= 1 && matches!(k, RoomKind::Toilet | RoomKind::Bathroom | RoomKind::Living)
            }),
        ),
    };

    if matches!(
        goal.template_id,
        CirculationTemplateId::GuestSeparation | CirculationTemplateId::OneFloorAging
    ) {
        let (starts, groups, is_guest) = match goal.template_id {
            CirculationTemplateId::GuestSeparation => {
                let s = rooms_matching(&|k, _, _| k == RoomKind::Entrance);
                let living = rooms_matching(&|k, fi, _| fi <= 1 && k == RoomKind::Living);
                let toilet = rooms_matching(&|k, fi, _| fi <= 1 && k == RoomKind::Toilet);
                (s, vec![("LDK", living), ("トイレ", toilet)], true)
            }
            CirculationTemplateId::OneFloorAging => {
                let s = rooms_matching(&|k, fi, _| fi <= 1 && k == RoomKind::Bedroom);
                let toilet = rooms_matching(&|k, fi, _| fi <= 1 && k == RoomKind::Toilet);
                let bath = rooms_matching(&|k, fi, _| fi <= 1 && k == RoomKind::Bathroom);
                let living = rooms_matching(&|k, fi, _| fi <= 1 && k == RoomKind::Living);
                (
                    s,
                    vec![("トイレ", toilet), ("浴室", bath), ("LDK", living)],
                    false,
                )
            }
            _ => unreachable!(),
        };
        let active_groups: Vec<(&str, Vec<CirculationNode>)> =
            groups.into_iter().filter(|(_, v)| !v.is_empty()).collect();
        if starts.is_empty() || active_groups.is_empty() {
            return LifestyleGoalResult {
                goal_id: goal.id.clone(),
                template_id: goal.template_id,
                name: goal.name.clone(),
                priority: goal.priority,
                status: LifestyleGoalStatus::NotApplicable,
                intermediate_rooms: None,
                max_intermediate_rooms: goal.max_intermediate_rooms,
                distance_mm: None,
                detail: "該当する起点・終点の部屋が図面に存在しないため評価対象外（非減点）"
                    .to_string(),
            };
        }

        let mut worst_inter = 0u8;
        let mut worst_dist = 0i64;
        let mut failures = Vec::new();
        for (label, tgt_list) in active_groups {
            let tgt_set: BTreeSet<CirculationNode> = tgt_list.into_iter().collect();
            let path = graph.shortest_path_filtered(
                &starts,
                |n| tgt_set.contains(&n),
                |n| {
                    if is_guest {
                        !matches!(
                            graph.room_kind(n),
                            Some(RoomKind::Bedroom | RoomKind::Washroom | RoomKind::Bathroom)
                        )
                    } else {
                        matches!(n, CirculationNode::Room(_, rid) if graph.room_meta.get(&rid).is_some_and(|m| m.1 <= 1))
                    }
                },
            );
            match path {
                Some((_hops, inter, dist_mm)) => {
                    worst_inter = worst_inter.max(inter);
                    worst_dist = worst_dist.max(dist_mm);
                    let dist_ok = goal.max_distance_mm.is_none_or(|max_d| dist_mm <= max_d);
                    if inter > goal.max_intermediate_rooms || !dist_ok {
                        failures.push(format!("{label}: 経由{inter}室/{dist_mm}mm"));
                    }
                }
                None => failures.push(format!("{label}: 制約を満たす経路なし")),
            }
        }
        let passed = failures.is_empty();
        return LifestyleGoalResult {
            goal_id: goal.id.clone(),
            template_id: goal.template_id,
            name: goal.name.clone(),
            priority: goal.priority,
            status: if passed {
                LifestyleGoalStatus::Passed
            } else {
                LifestyleGoalStatus::Failed
            },
            intermediate_rooms: if passed { Some(worst_inter) } else { None },
            max_intermediate_rooms: goal.max_intermediate_rooms,
            distance_mm: if passed { Some(worst_dist) } else { None },
            detail: if passed {
                format!(
                    "全対象室を条件内で接続（最大経由 {worst_inter} 室・最大距離 {worst_dist}mm）"
                )
            } else {
                format!("未達: {}", failures.join(", "))
            },
        };
    }

    if starts.is_empty() || targets.is_empty() {
        return LifestyleGoalResult {
            goal_id: goal.id.clone(),
            template_id: goal.template_id,
            name: goal.name.clone(),
            priority: goal.priority,
            status: LifestyleGoalStatus::NotApplicable,
            intermediate_rooms: None,
            max_intermediate_rooms: goal.max_intermediate_rooms,
            distance_mm: None,
            detail: "該当する起点・終点の部屋が図面に存在しないため評価対象外（非減点）"
                .to_string(),
        };
    }

    let target_set: BTreeSet<CirculationNode> = targets.into_iter().collect();
    match graph.shortest_path(&starts, |n| target_set.contains(&n)) {
        Some((_hops, inter, dist_mm)) => {
            let dist_ok = goal.max_distance_mm.is_none_or(|max_d| dist_mm <= max_d);
            let passed = inter <= goal.max_intermediate_rooms && dist_ok;
            LifestyleGoalResult {
                goal_id: goal.id.clone(),
                template_id: goal.template_id,
                name: goal.name.clone(),
                priority: goal.priority,
                status: if passed {
                    LifestyleGoalStatus::Passed
                } else {
                    LifestyleGoalStatus::Failed
                },
                intermediate_rooms: Some(inter),
                max_intermediate_rooms: goal.max_intermediate_rooms,
                distance_mm: Some(dist_mm),
                detail: if passed {
                    format!(
                        "経由 {inter} 室（上限 {} 室）・距離 {dist_mm}mm で達成",
                        goal.max_intermediate_rooms
                    )
                } else {
                    format!(
                        "経由 {inter} 室（上限 {} 室）・距離 {dist_mm}mm で目標超過",
                        goal.max_intermediate_rooms
                    )
                },
            }
        }
        None => LifestyleGoalResult {
            goal_id: goal.id.clone(),
            template_id: goal.template_id,
            name: goal.name.clone(),
            priority: goal.priority,
            status: LifestyleGoalStatus::Failed,
            intermediate_rooms: None,
            max_intermediate_rooms: goal.max_intermediate_rooms,
            distance_mm: None,
            detail: "対象室間の接続経路が見つかりません".to_string(),
        },
    }
}

/// `CIRC-001` 〜 `CIRC-004` の全館静的動線ルール検証を実行して `report` へ追記する。
pub fn validate_building_circulation(doc: &ProjectDocument, report: &mut ValidationReport) {
    let graph = BuildingCirculationGraph::build(doc);
    let prefs = &doc.circulation_preferences;

    // CIRC-001: 玄関の屋外接続必須
    let has_entrance = graph
        .room_meta
        .iter()
        .any(|(_, (_, fi, k, _, _))| *fi <= 1 && *k == RoomKind::Entrance);
    let ext_doors: Vec<&CirculationEdge> = graph
        .adj
        .get(&CirculationNode::Exterior)
        .into_iter()
        .flat_map(|idxs| idxs.iter().map(|&i| &graph.edges[i]))
        .filter(|e| e.kind == CirculationEdgeKind::ExteriorDoor)
        .collect();
    let entrance_connected = if has_entrance {
        ext_doors
            .iter()
            .any(|e| graph.room_kind(e.to) == Some(RoomKind::Entrance))
    } else {
        !ext_doors.is_empty()
    };
    if !graph.room_meta.is_empty() && !entrance_connected {
        report.diagnostics.push(Diagnostic {
            rule_id: "CIRC-001".to_string(),
            severity: Severity::Error,
            floor_id: doc.building.floors.first().map(|f| f.id),
            target_ids: vec!["circulation.entrance_door".to_string()],
            location: None,
            message: "玄関（または1F居室）が外壁ドアで屋外と直接接続していません".to_string(),
            expected: Some("at least 1 exterior door connecting entrance to exterior".to_string()),
            actual: Some("0 exterior entrance doors".to_string()),
        });
    }

    // CIRC-002: 浴室↔洗面脱衣室の直接接続（推奨 Warning、分離許容フラグで抑止）
    if !prefs.allow_separate_bath_and_washroom {
        for floor in &doc.building.floors {
            let baths: Vec<&Room> = floor
                .rooms
                .iter()
                .filter(|r| r.kind == RoomKind::Bathroom)
                .collect();
            let washrooms: Vec<&Room> = floor
                .rooms
                .iter()
                .filter(|r| r.kind == RoomKind::Washroom)
                .collect();
            if baths.is_empty() || washrooms.is_empty() {
                continue;
            }
            for bath in &baths {
                let b_node = CirculationNode::Room(floor.id, bath.id);
                let connected_to_wash = graph.neighbors(b_node).any(|(n, _)| {
                    matches!(n, CirculationNode::Room(fid, rid) if fid == floor.id && washrooms.iter().any(|w| w.id == rid))
                });
                let direct_to_ldk_or_ent = graph.neighbors(b_node).any(|(n, _)| {
                    matches!(
                        graph.room_kind(n),
                        Some(RoomKind::Living | RoomKind::Entrance)
                    )
                });
                if !connected_to_wash || direct_to_ldk_or_ent {
                    report.diagnostics.push(Diagnostic {
                        rule_id: "CIRC-002".to_string(),
                        severity: Severity::Warning,
                        floor_id: Some(floor.id),
                        target_ids: vec![bath.id.to_string()],
                        location: bath.polygon.first().copied(),
                        message: format!(
                            "階 '{}' の浴室 '{}' は洗面脱衣室と直接ドア接続することが推奨されます（分離希望時は設計方針で許容可能）",
                            floor.name, bath.name
                        ),
                        expected: Some("direct door between bathroom and washroom".to_string()),
                        actual: Some("separated or connected directly to LDK/entrance".to_string()),
                    });
                }
            }
        }
    }

    // CIRC-003: 個室・水回りの扉必須（OpenPassage 禁止、Bedroom <-> Storage のみ Warning）
    for edge in &graph.edges {
        if edge.kind != CirculationEdgeKind::OpenPassage {
            continue;
        }
        let (Some(ka), Some(kb)) = (graph.room_kind(edge.from), graph.room_kind(edge.to)) else {
            continue;
        };
        let private_a = matches!(
            ka,
            RoomKind::Bathroom | RoomKind::Toilet | RoomKind::Bedroom
        );
        let private_b = matches!(
            kb,
            RoomKind::Bathroom | RoomKind::Toilet | RoomKind::Bedroom
        );
        if !private_a && !private_b {
            continue;
        }
        let is_bed_storage = (ka == RoomKind::Bedroom && kb == RoomKind::Storage)
            || (kb == RoomKind::Bedroom && ka == RoomKind::Storage);
        let severity = if is_bed_storage {
            Severity::Warning
        } else {
            Severity::Error
        };
        let floor_id = match edge.from {
            CirculationNode::Room(fid, _) => Some(fid),
            _ => None,
        };
        report.diagnostics.push(Diagnostic {
            rule_id: "CIRC-003".to_string(),
            severity,
            floor_id,
            target_ids: [edge.from, edge.to]
                .into_iter()
                .filter_map(|n| match n {
                    CirculationNode::Room(_, rid) => Some(rid.to_string()),
                    _ => None,
                })
                .collect(),
            location: Some(edge.portal_point),
            message: if is_bed_storage {
                "寝室と付属収納が壁なしオープン接続です（建具設置を推奨）".to_string()
            } else {
                "個室・トイレ・浴室に扉がなくオープン接続になっています（プライバシー上、壁とドアが必要です）".to_string()
            },
            expected: Some("door separating private/wet room".to_string()),
            actual: Some("open passage without wall/door".to_string()),
        });
    }

    // CIRC-004: トイレの LDK 直結・寝室経由品質
    let c4_severity = if prefs.strict_toilet_isolation {
        Severity::Error
    } else {
        Severity::Warning
    };
    for (rid, (fid, _, kind, name, center)) in &graph.room_meta {
        if *kind != RoomKind::Toilet {
            continue;
        }
        let t_node = CirculationNode::Room(*fid, *rid);
        let nbrs: Vec<RoomKind> = graph
            .neighbors(t_node)
            .filter_map(|(n, _)| graph.room_kind(n))
            .collect();
        let direct_ldk = nbrs
            .iter()
            .any(|k| matches!(k, RoomKind::Living | RoomKind::Kitchen));
        let only_bedroom = !nbrs.is_empty() && nbrs.iter().all(|k| *k == RoomKind::Bedroom);
        if direct_ldk || only_bedroom {
            report.diagnostics.push(Diagnostic {
                rule_id: "CIRC-004".to_string(),
                severity: c4_severity,
                floor_id: Some(*fid),
                target_ids: vec![rid.to_string()],
                location: Some(*center),
                message: if direct_ldk {
                    format!("トイレ '{name}' が LDK/キッチンへ直結しています（音・匂い・視線の分離推奨）")
                } else {
                    format!("トイレ '{name}' への経路が寝室経由のみになっています")
                },
                expected: Some("buffer via hallway/washroom".to_string()),
                actual: Some("direct LDK/kitchen or bedroom-only access".to_string()),
            });
        }
    }
}

/// 建物全体の動線オーバーレイ DTO データおよび生活動線シナリオ達成一覧を算出する。
pub fn analyze_building_circulation(doc: &ProjectDocument) -> BuildingCirculationAnalysis {
    let graph = BuildingCirculationGraph::build(doc);
    let mut overlay_edges = Vec::new();
    for e in &graph.edges {
        let floor_id = match e.from {
            CirculationNode::Room(fid, _) => Some(fid),
            _ => match e.to {
                CirculationNode::Room(fid, _) => Some(fid),
                _ => None,
            },
        };
        let Some(fid) = floor_id else { continue };
        let from_pt = match e.from {
            CirculationNode::Room(_, rid) => graph
                .room_meta
                .get(&rid)
                .map(|m| m.4)
                .unwrap_or(e.portal_point),
            _ => e.portal_point,
        };
        let to_pt = match e.to {
            CirculationNode::Room(_, rid) => graph
                .room_meta
                .get(&rid)
                .map(|m| m.4)
                .unwrap_or(e.portal_point),
            _ => e.portal_point,
        };
        overlay_edges.push(CirculationOverlayEdge {
            floor_id: fid.to_string(),
            from: from_pt,
            to: to_pt,
            kind: e.kind,
        });
    }

    let unreachable = graph.unreachable_rooms_from_entrance();
    let blocked_points: Vec<CirculationBlockedPoint> = unreachable
        .iter()
        .filter_map(|rid| {
            graph.room_meta.get(rid).map(|m| CirculationBlockedPoint {
                floor_id: m.0.to_string(),
                point: m.4,
            })
        })
        .collect();
    let lifestyle_goal_results: Vec<LifestyleGoalResult> = doc
        .circulation_preferences
        .lifestyle_goals
        .iter()
        .map(|g| evaluate_lifestyle_goal(&graph, g))
        .collect();

    BuildingCirculationAnalysis {
        edges: overlay_edges,
        blocked_points,
        unreachable_room_ids: unreachable.into_iter().map(|id| id.to_string()).collect(),
        lifestyle_goal_results,
    }
}
