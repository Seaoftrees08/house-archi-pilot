use hap_model::{Floor, Point2, ProjectDocument, RoomId, RoomKind};

use crate::{
    abs_double_area, clip_convex_by_halfplane, convex_area_f64, is_valid_simple_polygon,
    point_in_polygon_strict, subtract_ccw_triangle, triangulate_ear_clipping,
};

/// バルコニーの法規面積算入判定結果（`02` §4.2）。
#[derive(Debug, Clone, PartialEq)]
pub struct BalconyLegalInfo {
    pub room_id: RoomId,
    pub room_name: String,
    pub raw_area_m2: f64,
    pub projection_mm: i64,
    pub open_edge_count: usize,
    /// 三方壁囲い（開放辺 <= 1）のためインナーバルコニー相当として全面積算入か。
    pub is_inner_balcony: bool,
    pub floor_taxable_m2: f64,
    pub floor_exempt_m2: f64,
    pub building_taxable_m2: f64,
}

/// 階ごとの建築基準法準拠面積内訳。
#[derive(Debug, Clone, PartialEq)]
pub struct FloorLegalAreaBreakdown {
    pub regular_room_area_m2: f64,
    pub void_area_m2: f64,
    /// 同一階の非吹抜部屋と重複しない階段純面積（m²）。
    pub stair_area_m2: f64,
    pub balcony_infos: Vec<BalconyLegalInfo>,
    pub balcony_floor_taxable_m2: f64,
    pub balcony_floor_exempt_m2: f64,
    pub balcony_building_taxable_m2: f64,
    /// 法定延床面積算入分（居室 + 階段純面積 + バルコニー2m超過/インナー分）。
    pub legal_floor_area_m2: f64,
    /// 法定建築面積候補（居室 + 階段純面積 + バルコニー1m超過/インナー分）。
    pub legal_building_area_m2: f64,
}

/// 建物全体の建築基準法準拠面積サマリ。
#[derive(Debug, Clone, PartialEq)]
pub struct BuildingLegalAreaSummary {
    pub total_floor_area_m2: f64,
    pub building_area_m2: f64,
    pub site_area_m2: f64,
    pub building_coverage_percent: f64,
    pub floor_area_ratio_percent: f64,
}

/// 外周寸法線（1 辺分）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OuterDimensionLine {
    pub start: Point2,
    pub end: Point2,
    pub length_mm: i64,
    /// `"north" | "south" | "east" | "west"` 相当の方位ラベル。
    pub side_name: &'static str,
    pub offset_mm: i64,
}

/// 対象ポリゴンのうち、除外ポリゴン群 `subtractors` の和集合に覆われていない純面積（mm²）。
fn uncovered_area_mm2(target: &[Point2], subtractors: &[&[Point2]]) -> f64 {
    if !is_valid_simple_polygon(target) {
        return 0.0;
    }
    let mut remaining: Vec<Vec<(f64, f64)>> = triangulate_ear_clipping(target)
        .into_iter()
        .map(|[t0, t1, t2]| {
            vec![
                (t0.x.0 as f64, t0.y.0 as f64),
                (t1.x.0 as f64, t1.y.0 as f64),
                (t2.x.0 as f64, t2.y.0 as f64),
            ]
        })
        .collect();

    for sub in subtractors {
        if !is_valid_simple_polygon(sub) {
            continue;
        }
        for [c0, c1, c2] in triangulate_ear_clipping(sub) {
            let tri = [
                (c0.x.0 as f64, c0.y.0 as f64),
                (c1.x.0 as f64, c1.y.0 as f64),
                (c2.x.0 as f64, c2.y.0 as f64),
            ];
            let mut next = Vec::with_capacity(remaining.len());
            for piece in remaining {
                next.extend(subtract_ccw_triangle(piece, tri));
            }
            remaining = next;
            if remaining.is_empty() {
                return 0.0;
            }
        }
    }

    let _ = clip_convex_by_halfplane; // keep import utilized if refactored
    remaining.iter().map(|p| convex_area_f64(p)).sum()
}

/// 2 つの単純ポリゴンの重複面積（m²）を三角分割・差集合で厳密算出する。
pub fn polygon_overlap_area_m2(a: &[Point2], b: &[Point2]) -> f64 {
    if !is_valid_simple_polygon(a) || !is_valid_simple_polygon(b) {
        return 0.0;
    }
    let area_a_mm2 = abs_double_area(a) as f64 / 2.0;
    let uncovered_mm2 = uncovered_area_mm2(a, &[b]);
    (area_a_mm2 - uncovered_mm2).max(0.0) / 1_000_000.0
}

fn collinear_segment_overlap_mm(a: Point2, b: Point2, c: Point2, d: Point2) -> f64 {
    let abx = (b.x.0 - a.x.0) as f64;
    let aby = (b.y.0 - a.y.0) as f64;
    let len = (abx * abx + aby * aby).sqrt();
    if len <= 1.0 {
        return 0.0;
    }
    let ux = abx / len;
    let uy = aby / len;
    // c, d が直線 ab 上から 50mm 以内にあるか
    let dc_perp = (((c.x.0 - a.x.0) as f64) * (-uy) + ((c.y.0 - a.y.0) as f64) * ux).abs();
    let dd_perp = (((d.x.0 - a.x.0) as f64) * (-uy) + ((d.y.0 - a.y.0) as f64) * ux).abs();
    if dc_perp > 50.0 || dd_perp > 50.0 {
        return 0.0;
    }
    let t0 = (c.x.0 - a.x.0) as f64 * ux + (c.y.0 - a.y.0) as f64 * uy;
    let t1 = (d.x.0 - a.x.0) as f64 * ux + (d.y.0 - a.y.0) as f64 * uy;
    let lo = t0.min(t1).max(0.0);
    let hi = t0.max(t1).min(len);
    (hi - lo).max(0.0)
}

fn edge_interior_contact_len_mm(floor: &Floor, room_id: RoomId, a: Point2, b: Point2) -> f64 {
    let dx = (b.x.0 - a.x.0) as f64;
    let dy = (b.y.0 - a.y.0) as f64;
    let len = (dx * dx + dy * dy).sqrt();
    if len <= 1.0 {
        return 0.0;
    }

    // 1. 室内側部屋ポリゴン辺との共線重複区間をマージして接触長を算出（2室またぎバルコニー対応）
    let ux = dx / len;
    let uy = dy / len;
    let mut intervals: Vec<(f64, f64)> = Vec::new();
    for r in &floor.rooms {
        if r.id == room_id
            || r.is_void
            || r.kind == RoomKind::Void
            || r.kind == RoomKind::Balcony
            || !is_valid_simple_polygon(&r.polygon)
        {
            continue;
        }
        let rn = r.polygon.len();
        for j in 0..rn {
            let c = r.polygon[j];
            let d = r.polygon[(j + 1) % rn];
            if collinear_segment_overlap_mm(a, b, c, d) > 0.0 {
                let t0 = (c.x.0 - a.x.0) as f64 * ux + (c.y.0 - a.y.0) as f64 * uy;
                let t1 = (d.x.0 - a.x.0) as f64 * ux + (d.y.0 - a.y.0) as f64 * uy;
                let lo = t0.min(t1).max(0.0);
                let hi = t0.max(t1).min(len);
                if hi > lo + 1e-3 {
                    intervals.push((lo, hi));
                }
            }
        }
    }
    if !intervals.is_empty() {
        intervals.sort_by(|x, y| x.0.total_cmp(&y.0));
        let mut merged_len = 0.0;
        let (mut cur_lo, mut cur_hi) = intervals[0];
        for &(lo, hi) in &intervals[1..] {
            if lo <= cur_hi + 1.0 {
                cur_hi = cur_hi.max(hi);
            } else {
                merged_len += cur_hi - cur_lo;
                cur_lo = lo;
                cur_hi = hi;
            }
        }
        merged_len += cur_hi - cur_lo;
        if merged_len >= 100.0 {
            return merged_len;
        }
    }

    // 2. フォールバック: 複数サンプル点 (t = 0.25, 0.5, 0.75) の法線プローブ
    let n1 = (-dy / len, dx / len);
    let n2 = (dy / len, -dx / len);
    let mut hits = 0usize;
    for t in [0.25_f64, 0.5_f64, 0.75_f64] {
        let px = a.x.0 as f64 + dx * t;
        let py = a.y.0 as f64 + dy * t;
        let hit = [n1, n2].into_iter().any(|n| {
            let probe = Point2::new(
                (px + n.0 * 50.0).round() as i64,
                (py + n.1 * 50.0).round() as i64,
            );
            floor.rooms.iter().any(|r| {
                r.id != room_id
                    && !r.is_void
                    && r.kind != RoomKind::Void
                    && r.kind != RoomKind::Balcony
                    && is_valid_simple_polygon(&r.polygon)
                    && point_in_polygon_strict(probe, &r.polygon)
            })
        });
        if hit {
            hits += 1;
        }
    }
    if hits > 0 {
        (len * (hits as f64 / 3.0)).max(100.0_f64.min(len))
    } else {
        0.0
    }
}

/// バルコニーの開放辺数・出幅（mm）・インナーバルコニー判定を行う。
pub fn analyze_balcony_legal(floor: &Floor, room: &hap_model::Room) -> BalconyLegalInfo {
    let raw_area_m2 = if is_valid_simple_polygon(&room.polygon) {
        abs_double_area(&room.polygon) as f64 / 2_000_000.0
    } else {
        0.0
    };

    let n = room.polygon.len();
    let mut open_edge_count = 0usize;
    let mut min_x = i64::MAX;
    let mut max_x = i64::MIN;
    let mut min_y = i64::MAX;
    let mut max_y = i64::MIN;
    for p in &room.polygon {
        min_x = min_x.min(p.x.0);
        max_x = max_x.max(p.x.0);
        min_y = min_y.min(p.y.0);
        max_y = max_y.max(p.y.0);
    }

    let mut interior_edge_is_horiz = None;
    let mut best_interior_contact_len = 0.0_f64;
    for i in 0..n {
        let a = room.polygon[i];
        let b = room.polygon[(i + 1) % n];
        let contact_len = edge_interior_contact_len_mm(floor, room.id, a, b);
        if contact_len >= 100.0 {
            if contact_len > best_interior_contact_len {
                best_interior_contact_len = contact_len;
                interior_edge_is_horiz = Some((a.y.0 - b.y.0).abs() <= (a.x.0 - b.x.0).abs());
            }
        } else {
            open_edge_count += 1;
        }
    }

    let span_x = (max_x - min_x).max(0);
    let span_y = (max_y - min_y).max(0);
    let projection_mm = match interior_edge_is_horiz {
        Some(true) => span_y,
        Some(false) => span_x,
        None => span_x.min(span_y),
    };

    // 三方壁囲い（開放辺 1 辺以下）はインナーバルコニー相当として 100% 算入
    let is_inner_balcony = open_edge_count <= 1;

    let (floor_taxable_m2, building_taxable_m2) = if is_inner_balcony {
        (raw_area_m2, raw_area_m2)
    } else {
        let floor_ratio = if projection_mm > 2_000 {
            ((projection_mm - 2_000) as f64 / projection_mm as f64).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let bldg_ratio = if projection_mm > 1_000 {
            ((projection_mm - 1_000) as f64 / projection_mm as f64).clamp(0.0, 1.0)
        } else {
            0.0
        };
        (raw_area_m2 * floor_ratio, raw_area_m2 * bldg_ratio)
    };
    let floor_exempt_m2 = (raw_area_m2 - floor_taxable_m2).max(0.0);

    BalconyLegalInfo {
        room_id: room.id,
        room_name: room.name.clone(),
        raw_area_m2,
        projection_mm,
        open_edge_count,
        is_inner_balcony,
        floor_taxable_m2,
        floor_exempt_m2,
        building_taxable_m2,
    }
}

/// 階ごとの建築基準法準拠面積内訳（階段二重計上防止＋バルコニー 1m/2m 分離）を算出する。
pub fn compute_floor_legal_areas(floor: &Floor) -> FloorLegalAreaBreakdown {
    let mut regular_double: i128 = 0;
    let mut void_double: i128 = 0;
    let mut non_void_room_polys: Vec<&[Point2]> = Vec::new();
    let mut balcony_infos = Vec::new();
    let mut balcony_floor_taxable_m2 = 0.0_f64;
    let mut balcony_floor_exempt_m2 = 0.0_f64;
    let mut balcony_building_taxable_m2 = 0.0_f64;

    for room in &floor.rooms {
        if !is_valid_simple_polygon(&room.polygon) {
            continue;
        }
        let area2 = abs_double_area(&room.polygon);
        if room.is_void || room.kind == RoomKind::Void {
            void_double += area2;
        } else if room.kind == RoomKind::Balcony {
            let info = analyze_balcony_legal(floor, room);
            balcony_floor_taxable_m2 += info.floor_taxable_m2;
            balcony_floor_exempt_m2 += info.floor_exempt_m2;
            balcony_building_taxable_m2 += info.building_taxable_m2;
            balcony_infos.push(info);
        } else {
            regular_double += area2;
            non_void_room_polys.push(room.polygon.as_slice());
        }
    }

    // 同一階の非吹抜部屋と重複しない階段純面積のみ算入
    let mut stair_mm2 = 0.0_f64;
    for stair in &floor.stairs {
        if stair.from_floor == floor.id && is_valid_simple_polygon(&stair.footprint) {
            stair_mm2 += uncovered_area_mm2(&stair.footprint, &non_void_room_polys);
        }
    }
    let stair_area_m2 = stair_mm2 / 1_000_000.0;
    let regular_room_area_m2 = regular_double as f64 / 2_000_000.0;
    let void_area_m2 = void_double as f64 / 2_000_000.0;

    FloorLegalAreaBreakdown {
        regular_room_area_m2,
        void_area_m2,
        stair_area_m2,
        balcony_infos,
        balcony_floor_taxable_m2,
        balcony_floor_exempt_m2,
        balcony_building_taxable_m2,
        legal_floor_area_m2: regular_room_area_m2 + stair_area_m2 + balcony_floor_taxable_m2,
        legal_building_area_m2: regular_room_area_m2 + stair_area_m2 + balcony_building_taxable_m2,
    }
}

/// 建物全体の建築基準法準拠面積・建ぺい率・容積率サマリを算出する（`SITE-003/004` と `StatusBar` 共通）。
pub fn compute_building_legal_areas(doc: &ProjectDocument) -> BuildingLegalAreaSummary {
    let site_area_m2 = if is_valid_simple_polygon(&doc.site.boundary) {
        abs_double_area(&doc.site.boundary) as f64 / 2_000_000.0
    } else {
        0.0
    };

    let mut total_floor_area_m2 = 0.0_f64;
    let mut building_area_m2 = 0.0_f64;
    for floor in &doc.building.floors {
        let br = compute_floor_legal_areas(floor);
        total_floor_area_m2 += br.legal_floor_area_m2;
        building_area_m2 = building_area_m2.max(br.legal_building_area_m2);
    }

    let building_coverage_percent = if site_area_m2 > 0.0 {
        building_area_m2 / site_area_m2 * 100.0
    } else {
        0.0
    };
    let floor_area_ratio_percent = if site_area_m2 > 0.0 {
        total_floor_area_m2 / site_area_m2 * 100.0
    } else {
        0.0
    };

    BuildingLegalAreaSummary {
        total_floor_area_m2,
        building_area_m2,
        site_area_m2,
        building_coverage_percent,
        floor_area_ratio_percent,
    }
}

/// 建物外周 4 辺の寸法線 DTO 用データを算出する。
pub fn compute_floor_outer_dimensions(floor: &Floor) -> Vec<OuterDimensionLine> {
    let mut min_x = i64::MAX;
    let mut max_x = i64::MIN;
    let mut min_y = i64::MAX;
    let mut max_y = i64::MIN;
    let mut has_geom = false;

    for r in &floor.rooms {
        for p in &r.polygon {
            min_x = min_x.min(p.x.0);
            max_x = max_x.max(p.x.0);
            min_y = min_y.min(p.y.0);
            max_y = max_y.max(p.y.0);
            has_geom = true;
        }
    }
    for s in &floor.stairs {
        for p in &s.footprint {
            min_x = min_x.min(p.x.0);
            max_x = max_x.max(p.x.0);
            min_y = min_y.min(p.y.0);
            max_y = max_y.max(p.y.0);
            has_geom = true;
        }
    }
    for w in &floor.walls {
        for p in [w.start, w.end] {
            min_x = min_x.min(p.x.0);
            max_x = max_x.max(p.x.0);
            min_y = min_y.min(p.y.0);
            max_y = max_y.max(p.y.0);
            has_geom = true;
        }
    }

    if !has_geom || max_x <= min_x || max_y <= min_y {
        return Vec::new();
    }

    let offset_mm = 700;
    vec![
        OuterDimensionLine {
            start: Point2::new(min_x, min_y),
            end: Point2::new(max_x, min_y),
            length_mm: max_x - min_x,
            side_name: "south",
            offset_mm,
        },
        OuterDimensionLine {
            start: Point2::new(min_x, max_y),
            end: Point2::new(max_x, max_y),
            length_mm: max_x - min_x,
            side_name: "north",
            offset_mm,
        },
        OuterDimensionLine {
            start: Point2::new(min_x, min_y),
            end: Point2::new(min_x, max_y),
            length_mm: max_y - min_y,
            side_name: "west",
            offset_mm,
        },
        OuterDimensionLine {
            start: Point2::new(max_x, min_y),
            end: Point2::new(max_x, max_y),
            length_mm: max_y - min_y,
            side_name: "east",
            offset_mm,
        },
    ]
}
