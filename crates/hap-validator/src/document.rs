use std::collections::HashMap;

use hap_geometry::{
    DoorSweepGeometry, abs_double_area, distance_sq_i128, door_sweep_geometry,
    door_sweep_intersects_polygon, door_sweep_intersects_segment, door_sweeps_interfere,
    is_valid_simple_polygon, polygons_overlap_positive_area, translate_polygon,
    wall_segments_aligned_within_tolerance,
};
use hap_model::{ColumnKind, FloorId, Mm, Point2, ProjectDocument, RoomKind, Wall, WallId};
use serde::{Deserialize, Serialize};

use crate::diagnostic::{Diagnostic, Severity, ValidationReport};
use crate::site::{SiteValidationInput, validate_site_constraints};

/// 整合性チェッカ設定。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ValidationConfig {
    /// 上下階壁位置ズレ許容差（規定 `0mm`）。
    pub upper_wall_alignment_tolerance: Mm,
    /// 実用最小面積（mm²、規定 `250_000` = 0.25m²）。
    pub min_room_area_mm2: i128,
}

impl Default for ValidationConfig {
    fn default() -> Self {
        Self {
            upper_wall_alignment_tolerance: Mm(0),
            min_room_area_mm2: 250_000,
        }
    }
}

/// ドキュメント全体の決定論的整合性検査（`SITE-*`, `ROOM-*`, `DIM-*`, `OPEN-*`, `STRUCT-*`）を実行する。
pub fn validate_document(doc: &ProjectDocument, config: &ValidationConfig) -> ValidationReport {
    let mut report = ValidationReport::default();

    // 1. SITE-* ルール
    let offset = doc.building.building_footprint_offset;
    let mut footprints = Vec::new();
    let mut floor_footprint_areas: Vec<(i32, i128)> = Vec::new();
    let mut total_floor_area_double: i128 = 0;

    for floor in &doc.building.floors {
        let mut floor_non_void_double: i128 = 0;
        let mut floor_total_double: i128 = 0;
        for room in &floor.rooms {
            let area2 = abs_double_area(&room.polygon);
            floor_total_double += area2;
            if !room.is_void && room.kind != RoomKind::Void {
                floor_non_void_double += area2;
            }
            footprints.push(translate_polygon(&room.polygon, offset.x, offset.y));
        }
        total_floor_area_double += floor_non_void_double;
        floor_footprint_areas.push((floor.floor_index, floor_total_double));
    }

    let building_area_double = floor_footprint_areas
        .iter()
        .find(|(idx, _)| *idx == 1)
        .map(|(_, area)| *area)
        .unwrap_or_else(|| {
            floor_footprint_areas
                .iter()
                .map(|(_, a)| *a)
                .max()
                .unwrap_or(0)
        });

    let site_report = validate_site_constraints(&SiteValidationInput {
        site: &doc.site,
        building_footprints: &footprints,
        building_area_double_mm2: building_area_double,
        total_floor_area_double_mm2: total_floor_area_double,
        max_building_elevation: Some(doc.building.roof.ridge_elevation),
    });
    report.diagnostics.extend(site_report.diagnostics);

    // 2. 階ごとの ROOM-* / DIM-* / OPEN-*
    for floor in &doc.building.floors {
        validate_floor_rooms(floor.id, &floor.rooms, config, &mut report);
        validate_floor_dimensions(floor, &mut report);
        validate_floor_openings(floor, &mut report);
    }

    // 3. 上下階 STRUCT-*
    validate_structure(doc, config, &mut report);

    report
}

fn validate_floor_rooms(
    floor_id: FloorId,
    rooms: &[hap_model::Room],
    config: &ValidationConfig,
    report: &mut ValidationReport,
) {
    for room in rooms {
        // ROOM-001: ポリゴン閉合・自己交差
        if !is_valid_simple_polygon(&room.polygon) {
            report.diagnostics.push(Diagnostic {
                rule_id: "ROOM-001".to_string(),
                severity: Severity::Error,
                floor_id: Some(floor_id),
                target_ids: vec![room.id.to_string()],
                location: room.polygon.first().copied(),
                message: format!(
                    "部屋 '{}' のポリゴンが未閉合または自己交差しています",
                    room.name
                ),
                expected: Some("valid simple polygon".to_string()),
                actual: Some(format!("vertices={}", room.polygon.len())),
            });
            continue;
        }

        // ROOM-002: 最小面積チェック
        let double_area = abs_double_area(&room.polygon);
        if double_area < config.min_room_area_mm2 * 2 {
            let area_m2 = double_area as f64 / 2_000_000.0;
            let min_m2 = config.min_room_area_mm2 as f64 / 1_000_000.0;
            report.diagnostics.push(Diagnostic {
                rule_id: "ROOM-002".to_string(),
                severity: Severity::Error,
                floor_id: Some(floor_id),
                target_ids: vec![room.id.to_string()],
                location: room.polygon.first().copied(),
                message: format!(
                    "部屋 '{}' の面積 ({area_m2:.3}m²) が最小基準未満です",
                    room.name
                ),
                expected: Some(format!(">= {min_m2:.3}m2")),
                actual: Some(format!("{area_m2:.3}m2")),
            });
        }
    }

    // ROOM-003: 同一階内の部屋重複（辺共有のみ除く）
    for i in 0..rooms.len() {
        for j in (i + 1)..rooms.len() {
            if polygons_overlap_positive_area(&rooms[i].polygon, &rooms[j].polygon) {
                report.diagnostics.push(Diagnostic {
                    rule_id: "ROOM-003".to_string(),
                    severity: Severity::Error,
                    floor_id: Some(floor_id),
                    target_ids: vec![rooms[i].id.to_string(), rooms[j].id.to_string()],
                    location: rooms[j].polygon.first().copied(),
                    message: format!(
                        "部屋 '{}' と '{}' が同一階内で重複しています",
                        rooms[i].name, rooms[j].name
                    ),
                    expected: Some("non-overlapping room polygons".to_string()),
                    actual: Some("positive overlap area".to_string()),
                });
            }
        }
    }
}

fn validate_floor_dimensions(floor: &hap_model::Floor, report: &mut ValidationReport) {
    // DIM-001: 階高の正値性
    if floor.floor_height.0 <= 0 {
        report.diagnostics.push(Diagnostic {
            rule_id: "DIM-001".to_string(),
            severity: Severity::Error,
            floor_id: Some(floor.id),
            target_ids: vec![floor.id.to_string()],
            location: None,
            message: format!("階 '{}' の階高が 0 以下です", floor.name),
            expected: Some("> 0mm".to_string()),
            actual: Some(format!("{}mm", floor.floor_height.0)),
        });
    }

    // DIM-002: 標準天井高と階高の整合
    if floor.default_ceiling_height.0 <= 0 || floor.default_ceiling_height > floor.floor_height {
        report.diagnostics.push(Diagnostic {
            rule_id: "DIM-002".to_string(),
            severity: Severity::Error,
            floor_id: Some(floor.id),
            target_ids: vec![floor.id.to_string()],
            location: None,
            message: format!("階 '{}' の標準天井高が階高と整合していません", floor.name),
            expected: Some(format!("0 < ceiling <= {}mm", floor.floor_height.0)),
            actual: Some(format!("{}mm", floor.default_ceiling_height.0)),
        });
    }

    for room in &floor.rooms {
        if let Some(ch) = room.ceiling_height_override
            && (ch.0 <= 0 || ch > floor.floor_height)
        {
            report.diagnostics.push(Diagnostic {
                rule_id: "DIM-002".to_string(),
                severity: Severity::Error,
                floor_id: Some(floor.id),
                target_ids: vec![room.id.to_string()],
                location: room.polygon.first().copied(),
                message: format!(
                    "部屋 '{}' の天井高上書き値が階高を超過しています",
                    room.name
                ),
                expected: Some(format!("0 < ceiling <= {}mm", floor.floor_height.0)),
                actual: Some(format!("{}mm", ch.0)),
            });
        }
    }

    let wall_map: HashMap<WallId, &Wall> = floor.walls.iter().map(|w| (w.id, w)).collect();

    for wall in &floor.walls {
        if wall.start == wall.end || wall.thickness.0 <= 0 || wall.height.0 <= 0 {
            report.diagnostics.push(Diagnostic {
                rule_id: "DIM-001".to_string(),
                severity: Severity::Error,
                floor_id: Some(floor.id),
                target_ids: vec![wall.id.to_string()],
                location: Some(wall.start),
                message: "壁の長さ・壁厚・壁高のいずれかが 0 以下です".to_string(),
                expected: Some("length > 0, thickness > 0, height > 0".to_string()),
                actual: Some(format!(
                    "thickness={}mm, height={}mm",
                    wall.thickness.0, wall.height.0
                )),
            });
        }
    }

    for opening in &floor.openings {
        if opening.width.0 <= 0 || opening.height.0 <= 0 || opening.sill_height.0 < 0 {
            report.diagnostics.push(Diagnostic {
                rule_id: "DIM-001".to_string(),
                severity: Severity::Error,
                floor_id: Some(floor.id),
                target_ids: vec![opening.id.to_string()],
                location: None,
                message: "建具の幅・高さ・下端高さが不正です".to_string(),
                expected: Some("width > 0, height > 0, sill_height >= 0".to_string()),
                actual: Some(format!(
                    "width={}mm, height={}mm, sill={}mm",
                    opening.width.0, opening.height.0, opening.sill_height.0
                )),
            });
        }

        // DIM-003: sill_height + Opening.height <= Wall.height
        if let Some(wall) = wall_map.get(&opening.wall_id) {
            let top = opening.sill_height.as_i128() + opening.height.as_i128();
            if top > wall.height.as_i128() {
                report.diagnostics.push(Diagnostic {
                    rule_id: "DIM-003".to_string(),
                    severity: Severity::Error,
                    floor_id: Some(floor.id),
                    target_ids: vec![opening.id.to_string(), wall.id.to_string()],
                    location: Some(wall.start),
                    message: "建具の上端高さが所属壁の高さを超過しています".to_string(),
                    expected: Some(format!("<= {}mm", wall.height.0)),
                    actual: Some(format!("{top}mm")),
                });
            }
        }
    }
}

fn validate_floor_openings(floor: &hap_model::Floor, report: &mut ValidationReport) {
    let wall_map: HashMap<WallId, &Wall> = floor.walls.iter().map(|w| (w.id, w)).collect();

    // 同一壁上の開口リスト（OPEN-003 用）
    let mut openings_by_wall: HashMap<WallId, Vec<&hap_model::Opening>> = HashMap::new();
    // ドア開閉軌跡一覧（OPEN-004 用）
    let mut sweeps: Vec<(&hap_model::Opening, &Wall, DoorSweepGeometry)> = Vec::new();

    for opening in &floor.openings {
        let Some(wall) = wall_map.get(&opening.wall_id) else {
            // OPEN-001: 所属壁の存在整合
            report.diagnostics.push(Diagnostic {
                rule_id: "OPEN-001".to_string(),
                severity: Severity::Error,
                floor_id: Some(floor.id),
                target_ids: vec![opening.id.to_string(), opening.wall_id.to_string()],
                location: None,
                message: "建具が参照する所属壁が同一階に存在しません".to_string(),
                expected: Some("existing wall_id in same floor".to_string()),
                actual: Some(opening.wall_id.to_string()),
            });
            continue;
        };

        // OPEN-002: 壁端はみ出しチェック（i128 平方比較）
        let len_sq = distance_sq_i128(wall.start, wall.end);
        let end_pos = opening.offset_from_start.as_i128() + opening.width.as_i128();
        if opening.offset_from_start.0 < 0 || end_pos < 0 || end_pos * end_pos > len_sq {
            report.diagnostics.push(Diagnostic {
                rule_id: "OPEN-002".to_string(),
                severity: Severity::Error,
                floor_id: Some(floor.id),
                target_ids: vec![opening.id.to_string(), wall.id.to_string()],
                location: Some(wall.start),
                message: "建具が壁の範囲からはみ出しています".to_string(),
                expected: Some("0 <= offset_from_start + width <= wall_length".to_string()),
                actual: Some(format!("end_offset={end_pos}mm")),
            });
        }

        openings_by_wall.entry(wall.id).or_default().push(opening);

        if let Some(sweep) = door_sweep_geometry(wall, opening) {
            // OPEN-004: 他壁（所属壁を除く）との干渉
            for other_wall in &floor.walls {
                if other_wall.id == wall.id {
                    continue;
                }
                if door_sweep_intersects_segment(&sweep, other_wall.start, other_wall.end) {
                    report.diagnostics.push(Diagnostic {
                        rule_id: "OPEN-004".to_string(),
                        severity: Severity::Error,
                        floor_id: Some(floor.id),
                        target_ids: vec![opening.id.to_string(), other_wall.id.to_string()],
                        location: Some(other_wall.start),
                        message: "ドアの開閉軌跡が他の壁と干渉しています".to_string(),
                        expected: Some("no interference with other walls".to_string()),
                        actual: Some("intersects wall".to_string()),
                    });
                }
            }

            // OPEN-004: 階段占有領域との干渉
            for stair in &floor.stairs {
                if door_sweep_intersects_polygon(&sweep, &stair.footprint) {
                    report.diagnostics.push(Diagnostic {
                        rule_id: "OPEN-004".to_string(),
                        severity: Severity::Error,
                        floor_id: Some(floor.id),
                        target_ids: vec![opening.id.to_string(), stair.id.to_string()],
                        location: stair.footprint.first().copied(),
                        message: "ドアの開閉軌跡が階段領域と干渉しています".to_string(),
                        expected: Some("no interference with stair footprint".to_string()),
                        actual: Some("intersects stair".to_string()),
                    });
                }
            }

            sweeps.push((opening, wall, sweep));
        }
    }

    // OPEN-003: 同一壁上の建具重複
    for (wall_id, list) in openings_by_wall {
        for i in 0..list.len() {
            for j in (i + 1)..list.len() {
                let a = list[i];
                let b = list[j];
                let a0 = a.offset_from_start.0;
                let a1 = a0 + a.width.0;
                let b0 = b.offset_from_start.0;
                let b1 = b0 + b.width.0;
                if a0.max(b0) < a1.min(b1) {
                    report.diagnostics.push(Diagnostic {
                        rule_id: "OPEN-003".to_string(),
                        severity: Severity::Error,
                        floor_id: Some(floor.id),
                        target_ids: vec![a.id.to_string(), b.id.to_string(), wall_id.to_string()],
                        location: wall_map.get(&wall_id).map(|w| w.start),
                        message: "同一壁上で建具の配置区間が重複しています".to_string(),
                        expected: Some("disjoint opening intervals".to_string()),
                        actual: Some(format!("[{a0}, {a1}] overlaps [{b0}, {b1}]")),
                    });
                }
            }
        }
    }

    // OPEN-004: 他ドア軌跡同士の干渉
    for i in 0..sweeps.len() {
        for j in (i + 1)..sweeps.len() {
            let (oa, _, sa) = &sweeps[i];
            let (ob, _, sb) = &sweeps[j];
            if door_sweeps_interfere(sa, sb) {
                report.diagnostics.push(Diagnostic {
                    rule_id: "OPEN-004".to_string(),
                    severity: Severity::Error,
                    floor_id: Some(floor.id),
                    target_ids: vec![oa.id.to_string(), ob.id.to_string()],
                    location: None,
                    message: "ドアの開閉軌跡同士が干渉しています".to_string(),
                    expected: Some("disjoint door sweep zones".to_string()),
                    actual: Some("door sweeps intersect".to_string()),
                });
            }
        }
    }
}

fn validate_structure(
    doc: &ProjectDocument,
    config: &ValidationConfig,
    report: &mut ValidationReport,
) {
    let mut floors: Vec<&hap_model::Floor> = doc.building.floors.iter().collect();
    floors.sort_by_key(|f| f.floor_index);

    let floor_by_id: HashMap<FloorId, &hap_model::Floor> =
        floors.iter().map(|f| (f.id, *f)).collect();

    // STRUCT-001: 上下階壁位置ズレ（隣接下階との比較）
    for pair in floors.windows(2) {
        let lower = pair[0];
        let upper = pair[1];
        for u_wall in &upper.walls {
            let aligned = lower.walls.iter().any(|l_wall| {
                wall_segments_aligned_within_tolerance(
                    u_wall.start,
                    u_wall.end,
                    l_wall.start,
                    l_wall.end,
                    config.upper_wall_alignment_tolerance,
                )
            });
            if !aligned {
                let severity = if u_wall.is_load_bearing {
                    Severity::Error
                } else {
                    Severity::Warning
                };
                report.diagnostics.push(Diagnostic {
                    rule_id: "STRUCT-001".to_string(),
                    severity,
                    floor_id: Some(upper.id),
                    target_ids: vec![u_wall.id.to_string()],
                    location: Some(u_wall.start),
                    message: format!(
                        "上階 '{}' の壁直下に下階 '{}' の整合壁がありません",
                        upper.name, lower.name
                    ),
                    expected: Some(format!(
                        "aligned within {}mm",
                        config.upper_wall_alignment_tolerance.0
                    )),
                    actual: Some("misaligned or unsupported".to_string()),
                });
            }
        }
    }

    // STRUCT-002: 通し柱の縦方向連続性
    if floors.len() >= 2 {
        for idx in 0..floors.len() {
            let current = floors[idx];
            for col in &current.columns {
                if col.kind != ColumnKind::Through {
                    continue;
                }
                let check_neighbor =
                    |neighbor: &hap_model::Floor, report: &mut ValidationReport| {
                        let exists = neighbor
                            .columns
                            .iter()
                            .any(|nc| nc.position == col.position);
                        if !exists {
                            report.diagnostics.push(Diagnostic {
                                rule_id: "STRUCT-002".to_string(),
                                severity: Severity::Error,
                                floor_id: Some(current.id),
                                target_ids: vec![col.id.to_string()],
                                location: Some(col.position),
                                message: format!(
                                    "通し柱が隣接階 '{}' に連続配置されていません",
                                    neighbor.name
                                ),
                                expected: Some(format!(
                                    "column at ({}, {}) on {}",
                                    col.position.x.0, col.position.y.0, neighbor.name
                                )),
                                actual: Some("missing column".to_string()),
                            });
                        }
                    };
                if idx + 1 < floors.len() {
                    check_neighbor(floors[idx + 1], report);
                }
                if idx > 0 {
                    check_neighbor(floors[idx - 1], report);
                }
            }
        }
    }

    // STRUCT-003: 階段の上下階接続整合
    for floor in &floors {
        for stair in &floor.stairs {
            let Some(_from_f) = floor_by_id.get(&stair.from_floor) else {
                report.diagnostics.push(Diagnostic {
                    rule_id: "STRUCT-003".to_string(),
                    severity: Severity::Error,
                    floor_id: Some(floor.id),
                    target_ids: vec![stair.id.to_string()],
                    location: stair.footprint.first().copied(),
                    message: "階段の開始階 (from_floor) が存在しません".to_string(),
                    expected: Some("valid from_floor".to_string()),
                    actual: Some(stair.from_floor.to_string()),
                });
                continue;
            };
            let Some(to_f) = floor_by_id.get(&stair.to_floor) else {
                report.diagnostics.push(Diagnostic {
                    rule_id: "STRUCT-003".to_string(),
                    severity: Severity::Error,
                    floor_id: Some(floor.id),
                    target_ids: vec![stair.id.to_string()],
                    location: stair.footprint.first().copied(),
                    message: "階段の到達階 (to_floor) が存在しません".to_string(),
                    expected: Some("valid to_floor".to_string()),
                    actual: Some(stair.to_floor.to_string()),
                });
                continue;
            };
            if stair.from_floor == stair.to_floor {
                report.diagnostics.push(Diagnostic {
                    rule_id: "STRUCT-003".to_string(),
                    severity: Severity::Error,
                    floor_id: Some(floor.id),
                    target_ids: vec![stair.id.to_string()],
                    location: stair.footprint.first().copied(),
                    message: "階段の開始階と到達階が同一です".to_string(),
                    expected: Some("from_floor != to_floor".to_string()),
                    actual: Some(stair.from_floor.to_string()),
                });
                continue;
            }

            // 到達階側の対応平面位置に吹抜/階段開口があり、居室床と衝突していないこと
            let has_void_opening = to_f.rooms.iter().any(|r| {
                (r.is_void || r.kind == RoomKind::Void)
                    && polygons_overlap_positive_area(&r.polygon, &stair.footprint)
            });
            let collides_with_habitable_room = to_f.rooms.iter().any(|r| {
                !r.is_void
                    && r.kind != RoomKind::Void
                    && polygons_overlap_positive_area(&r.polygon, &stair.footprint)
            });
            if !has_void_opening || collides_with_habitable_room {
                report.diagnostics.push(Diagnostic {
                    rule_id: "STRUCT-003".to_string(),
                    severity: Severity::Error,
                    floor_id: Some(to_f.id),
                    target_ids: vec![stair.id.to_string()],
                    location: stair.footprint.first().copied(),
                    message: format!(
                        "階段の到達階 '{}' に適切な吹抜/開口がなく床と整合していません",
                        to_f.name
                    ),
                    expected: Some(
                        "void opening covering stair without room collision".to_string(),
                    ),
                    actual: Some(format!(
                        "has_void={has_void_opening}, collision={collides_with_habitable_room}"
                    )),
                });
            }
        }
    }
}

pub fn wall_length_point2_sq(w: &Wall) -> i128 {
    let _ = Point2::new(0, 0);
    distance_sq_i128(w.start, w.end)
}
