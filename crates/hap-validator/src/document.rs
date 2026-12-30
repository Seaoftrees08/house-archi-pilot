use std::collections::{BTreeMap, HashMap};

use hap_geometry::{
    DoorSweepGeometry, Segment2, abs_double_area, compute_building_legal_areas,
    compute_stair_geometry, distance_sq_i128, door_sweep_geometry, door_sweep_intersects_polygon,
    door_sweep_intersects_segment, door_sweeps_interfere, is_valid_simple_polygon,
    point_in_polygon_inclusive, point_on_segment, polygon_covered_by_union,
    polygons_overlap_positive_area, segments_cross_strictly, translate_polygon,
    wall_segments_covered_within_tolerance,
};
use hap_model::{
    ColumnKind, Floor, FloorId, Mm, OpeningKind, Point2, ProjectDocument, RoomKind,
    StairCornerStyle, StairKind, Wall, WallId,
};
use serde::{Deserialize, Serialize};

use crate::diagnostic::{Diagnostic, Severity, ValidationReport};
use crate::plan_quality::{
    collinear_overlap_len_mm, effective_config_for_brief, is_interior_exterior_wall,
    opening_overlaps_edge, point_in_polygon_strict_scaled_i128, validate_plan_quality,
};
use crate::site::{SiteValidationInput, validate_site_constraints};

fn default_max_hallway_ratio_percent() -> u8 {
    20
}

fn default_hard_max_hallway_ratio_percent() -> u8 {
    32
}

fn default_min_storage_ratio_percent() -> u8 {
    10
}

/// 検証の有効ルール群・強度プロファイル。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum ValidationProfile {
    /// 既存 Milestone 1 互換（`WALL-*` / `PLAN-*` / 強化 `STRUCT-*` 未実行）。
    #[default]
    CoreGeometryOnly,
    /// Blueprint 一括生成・階丸ごと再設計向け（Fail-Closed）。
    BlueprintFull,
    /// 既存図面への AI 部分修正向け（`WALL-*`/強化 `STRUCT-*` は Error、`PLAN-*` は非退行のみ Error）。
    IncrementalPatch,
    /// 人間の手動ドラフト編集・UI 診断一覧表示向け。
    HumanDraft,
}

/// 整合性チェッカ設定。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ValidationConfig {
    /// 上下階壁位置ズレ許容差（規定 `0mm`）。
    pub upper_wall_alignment_tolerance: Mm,
    /// 実用最小面積（mm²、規定 `250_000` = 0.25m²）。
    pub min_room_area_mm2: i128,
    /// 有効ルール群プロファイル（既定: `CoreGeometryOnly`）。
    #[serde(default)]
    pub profile: ValidationProfile,
    /// 階ごとの廊下・ホール面積比率 Warning しきい値（既定: 20 = 20%）。
    #[serde(default = "default_max_hallway_ratio_percent")]
    pub max_hallway_ratio_percent: u8,
    /// 階ごとの廊下・ホール面積比率 Hard Error しきい値（既定: 32 = 32%）。
    #[serde(default = "default_hard_max_hallway_ratio_percent")]
    pub hard_max_hallway_ratio_percent: u8,
    /// 推奨収納率下限（既定: 10 = 10%、Warning 基準）。
    #[serde(default = "default_min_storage_ratio_percent")]
    pub min_storage_ratio_percent: u8,
}

impl Default for ValidationConfig {
    fn default() -> Self {
        Self {
            upper_wall_alignment_tolerance: Mm(0),
            min_room_area_mm2: 250_000,
            profile: ValidationProfile::CoreGeometryOnly,
            max_hallway_ratio_percent: default_max_hallway_ratio_percent(),
            hard_max_hallway_ratio_percent: default_hard_max_hallway_ratio_percent(),
            min_storage_ratio_percent: default_min_storage_ratio_percent(),
        }
    }
}

/// ドキュメント全体の決定論的整合性検査（`SITE-*`, `ROOM-*`, `DIM-*`, `OPEN-*`, `STRUCT-*`, および拡張プロファイルで `WALL-*`, `PLAN-*`）を実行する。
pub fn validate_document(doc: &ProjectDocument, config: &ValidationConfig) -> ValidationReport {
    let effective_config = effective_config_for_brief(doc, config);
    let config = &effective_config;
    let mut report = ValidationReport::default();

    // 1. SITE-* ルール
    let offset = doc.building.building_footprint_offset;
    let mut footprints = Vec::new();
    let mut max_floor_total_double: i128 = 0;
    let mut total_floor_area_double: i128 = 0;

    for floor in &doc.building.floors {
        let mut floor_non_void_double: i128 = 0;
        let mut floor_total_double: i128 = 0;
        for room in &floor.rooms {
            if !is_valid_simple_polygon(&room.polygon) {
                continue;
            }
            let area2 = abs_double_area(&room.polygon);
            floor_total_double += area2;
            if !room.is_void && room.kind != RoomKind::Void {
                floor_non_void_double += area2;
            }
            footprints.push(translate_polygon(&room.polygon, offset.x, offset.y));
        }
        total_floor_area_double += floor_non_void_double;
        max_floor_total_double = max_floor_total_double.max(floor_total_double);
    }

    let extended = config.profile != ValidationProfile::CoreGeometryOnly;
    let (site_building_area_double, site_total_floor_area_double) = if extended {
        let legal = compute_building_legal_areas(doc);
        (
            (legal.building_area_m2 * 2_000_000.0).round() as i128,
            (legal.total_floor_area_m2 * 2_000_000.0).round() as i128,
        )
    } else {
        (max_floor_total_double, total_floor_area_double)
    };

    let site_report = validate_site_constraints(&SiteValidationInput {
        site: &doc.site,
        building_footprints: &footprints,
        building_area_double_mm2: site_building_area_double,
        total_floor_area_double_mm2: site_total_floor_area_double,
        max_building_elevation: Some(doc.building.roof.ridge_elevation),
    });
    report.diagnostics.extend(site_report.diagnostics);

    // 2. 階ごとの ROOM-* / DIM-* / OPEN-* / (拡張) WALL-*
    for floor in &doc.building.floors {
        validate_floor_rooms(floor.id, &floor.rooms, config, &mut report);
        validate_floor_dimensions(floor, &mut report);
        validate_floor_openings(floor, &mut report);
        if extended {
            validate_floor_walls(floor, &mut report);
        }
    }

    // 3. 上下階 STRUCT-*
    validate_structure(doc, config, &mut report);

    // 4. 拡張プロファイル: PLAN-* / CIRC-* / LAW-*
    if extended {
        validate_plan_quality(doc, config, &mut report);
        crate::circulation::validate_building_circulation(doc, &mut report);
        crate::laws::validate_laws_and_balance(doc, &mut report);
    }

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

    // 決定論的順序のため BTreeMap を使用
    let mut openings_by_wall: BTreeMap<WallId, Vec<&hap_model::Opening>> = BTreeMap::new();
    let mut sweeps: Vec<(&hap_model::Opening, &Wall, DoorSweepGeometry)> = Vec::new();

    for opening in &floor.openings {
        let Some(wall) = wall_map.get(&opening.wall_id) else {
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

    // OPEN-003: 同一壁上の建具重複（i128 で安全比較）
    for (wall_id, list) in openings_by_wall {
        for i in 0..list.len() {
            for j in (i + 1)..list.len() {
                let a = list[i];
                let b = list[j];
                let a0 = a.offset_from_start.as_i128();
                let a1 = a0 + a.width.as_i128();
                let b0 = b.offset_from_start.as_i128();
                let b1 = b0 + b.width.as_i128();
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
    let extended = config.profile != ValidationProfile::CoreGeometryOnly;
    let pitch_mm = doc.building.module_grid.pitch_mm().0;

    // STRUCT-001: 上下階壁位置ズレ（＋拡張プロファイルで床オーバーハング＆外壁直下率50%下限）
    for pair in floors.windows(2) {
        let lower = pair[0];
        let upper = pair[1];
        let lower_segments: Vec<(Point2, Point2)> =
            lower.walls.iter().map(|w| (w.start, w.end)).collect();

        if extended {
            let mut lower_union_polys: Vec<&[Point2]> = Vec::new();
            for r in &lower.rooms {
                if r.kind != RoomKind::Balcony && is_valid_simple_polygon(&r.polygon) {
                    lower_union_polys.push(r.polygon.as_slice());
                }
            }
            for s in &lower.stairs {
                if is_valid_simple_polygon(&s.footprint) {
                    lower_union_polys.push(s.footprint.as_slice());
                }
            }

            if !lower_union_polys.is_empty() {
                for u_room in &upper.rooms {
                    if !is_valid_simple_polygon(&u_room.polygon) {
                        continue;
                    }
                    if !polygon_covered_by_union(&u_room.polygon, &lower_union_polys) {
                        if u_room.kind == RoomKind::Balcony {
                            let max_overhang =
                                max_overhang_distance_mm(&u_room.polygon, &lower_union_polys);
                            let severity = if max_overhang <= pitch_mm as f64 + 1e-3 {
                                Severity::Warning
                            } else {
                                Severity::Error
                            };
                            report.diagnostics.push(Diagnostic {
                                rule_id: "STRUCT-001".to_string(),
                                severity,
                                floor_id: Some(upper.id),
                                target_ids: vec![u_room.id.to_string()],
                                location: u_room.polygon.first().copied(),
                                message: format!(
                                    "上階バルコニー '{}' の片持ち突出量が {:.0}mm です（1P={}mm 以内は警告許容、超過はエラー）",
                                    u_room.name, max_overhang, pitch_mm
                                ),
                                expected: Some(format!("overhang <= {pitch_mm}mm")),
                                actual: Some(format!("{max_overhang:.0}mm")),
                            });
                        } else {
                            report.diagnostics.push(Diagnostic {
                                rule_id: "STRUCT-001".to_string(),
                                severity: Severity::Error,
                                floor_id: Some(upper.id),
                                target_ids: vec![u_room.id.to_string()],
                                location: u_room.polygon.first().copied(),
                                message: format!(
                                    "上階 '{}' の部屋 '{}' が下階 '{}' の投影領域からはみ出しています（オーバーハング禁止）",
                                    upper.name, u_room.name, lower.name
                                ),
                                expected: Some("contained within lower floor projection".to_string()),
                                actual: Some("overhang detected".to_string()),
                            });
                        }
                    }
                }
            }
        }

        let mut total_ext_len = 0.0_f64;
        let mut supported_ext_len = 0.0_f64;

        for u_wall in &upper.walls {
            let covered = wall_segments_covered_within_tolerance(
                u_wall.start,
                u_wall.end,
                &lower_segments,
                config.upper_wall_alignment_tolerance,
            );
            if extended && is_interior_exterior_wall(upper, u_wall) {
                let len = segment_length_mm(u_wall.start, u_wall.end);
                total_ext_len += len;
                if covered {
                    supported_ext_len += len;
                }
            }
            if !covered {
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

        if extended && total_ext_len > 0.0 && supported_ext_len < total_ext_len * 0.5 - 1e-6 {
            let ratio_pct = (supported_ext_len * 100.0) / total_ext_len;
            report.diagnostics.push(Diagnostic {
                rule_id: "STRUCT-001".to_string(),
                severity: Severity::Error,
                floor_id: Some(upper.id),
                target_ids: vec![upper.id.to_string()],
                location: None,
                message: format!(
                    "上階 '{}' の外壁直下率が {ratio_pct:.1}% で下限 50% 未満です",
                    upper.name
                ),
                expected: Some("exterior wall support ratio >= 50%".to_string()),
                actual: Some(format!("{ratio_pct:.1}%")),
            });
        }
    }

    // STRUCT-002: 通し柱の縦方向連続性（隣接階でも ColumnKind::Through 必須）
    if floors.len() >= 2 {
        for idx in 0..floors.len() {
            let current = floors[idx];
            for col in &current.columns {
                if col.kind != ColumnKind::Through {
                    continue;
                }
                let check_neighbor =
                    |neighbor: &hap_model::Floor, report: &mut ValidationReport| {
                        let exists = neighbor.columns.iter().any(|nc| {
                            nc.position == col.position && nc.kind == ColumnKind::Through
                        });
                        if !exists {
                            report.diagnostics.push(Diagnostic {
                                rule_id: "STRUCT-002".to_string(),
                                severity: Severity::Error,
                                floor_id: Some(current.id),
                                target_ids: vec![col.id.to_string()],
                                location: Some(col.position),
                                message: format!(
                                    "通し柱が隣接階 '{}' に通し柱として連続配置されていません",
                                    neighbor.name
                                ),
                                expected: Some(format!(
                                    "through column at ({}, {}) on {}",
                                    col.position.x.0, col.position.y.0, neighbor.name
                                )),
                                actual: Some("missing through column".to_string()),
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

    // STAIR-001: 複数階の階段接続必須（拡張プロファイルのみ）
    if extended && floors.len() >= 2 {
        for pair in floors.windows(2) {
            let f_lo = pair[0];
            let f_hi = pair[1];
            let linked = floors.iter().any(|f| {
                f.stairs.iter().any(|s| {
                    (s.from_floor == f_lo.id && s.to_floor == f_hi.id)
                        || (s.from_floor == f_hi.id && s.to_floor == f_lo.id)
                })
            });
            if !linked {
                report.diagnostics.push(Diagnostic {
                    rule_id: "STAIR-001".to_string(),
                    severity: Severity::Error,
                    floor_id: Some(f_lo.id),
                    target_ids: vec![f_lo.id.to_string(), f_hi.id.to_string()],
                    location: None,
                    message: format!(
                        "階 '{}' と '{}' を接続する階段が 1 本もありません",
                        f_lo.name, f_hi.name
                    ),
                    expected: Some("at least 1 stair linking adjacent floors".to_string()),
                    actual: Some("0 stairs".to_string()),
                });
            }
        }
    }

    // STRUCT-003 / STAIR-002 / STAIR-003: 階段の上下階接続整合・種別整合・法規寸法
    for floor in &floors {
        for stair in &floor.stairs {
            let geom = compute_stair_geometry(stair);
            if extended {
                // STAIR-002: 階段種別 × 向き × コーナー整合
                let (min_x, min_y, max_x, max_y) = stair_bbox(&stair.footprint);
                let span_x = max_x - min_x;
                let span_y = max_y - min_y;
                let (len_along_entry, span_perp) = match geom.resolved_entry_side {
                    hap_model::CardinalSide::North | hap_model::CardinalSide::South => {
                        (span_y, span_x)
                    }
                    hap_model::CardinalSide::East | hap_model::CardinalSide::West => {
                        (span_x, span_y)
                    }
                };
                let mut stair002_issues = Vec::new();
                match stair.kind {
                    StairKind::Straight => {
                        if geom.resolved_exit_side != geom.resolved_entry_side.opposite() {
                            stair002_issues
                                .push("直階段の降り口は上がり口の対向方位である必要があります");
                        }
                        if len_along_entry < span_perp {
                            stair002_issues.push("直階段の進行方向長が幅より短くなっています");
                        }
                        if !matches!(
                            stair.corner_style,
                            StairCornerStyle::FlatLanding | StairCornerStyle::MidLanding
                        ) {
                            stair002_issues.push("直階段のコーナー構成は FlatLanding または MidLanding を指定してください");
                        }
                    }
                    StairKind::LShaped => {
                        if !geom
                            .resolved_entry_side
                            .is_perpendicular(geom.resolved_exit_side)
                        {
                            stair002_issues
                                .push("L字階段の降り口は上がり口と直交方位である必要があります");
                        }
                        if !matches!(
                            stair.corner_style,
                            StairCornerStyle::FlatLanding
                                | StairCornerStyle::Winder2Per90
                                | StairCornerStyle::Winder3Per90
                        ) {
                            stair002_issues.push("L字階段のコーナー構成は FlatLanding / Winder2Per90 / Winder3Per90 のみ対応しています");
                        }
                    }
                    StairKind::UShaped => {
                        if geom.resolved_exit_side != geom.resolved_entry_side {
                            stair002_issues
                                .push("U字階段の降り口は上がり口と同一方位である必要があります");
                        }
                        if span_perp < 1_500 {
                            stair002_issues.push("U字階段の幅方向スパンが 2×750mm=1500mm 未満です");
                        }
                        if !matches!(
                            stair.corner_style,
                            StairCornerStyle::FlatLanding
                                | StairCornerStyle::SplitLanding2
                                | StairCornerStyle::Winder2Per90
                                | StairCornerStyle::Winder3Per90
                        ) {
                            stair002_issues.push("U字階段に MidLanding は使用できません");
                        }
                    }
                }
                for msg in stair002_issues {
                    report.diagnostics.push(Diagnostic {
                        rule_id: "STAIR-002".to_string(),
                        severity: Severity::Error,
                        floor_id: Some(floor.id),
                        target_ids: vec![stair.id.to_string()],
                        location: stair.footprint.first().copied(),
                        message: msg.to_string(),
                        expected: Some("consistent kind / entry / exit / corner_style".to_string()),
                        actual: Some(format!(
                            "kind={:?}, entry={:?}, exit={:?}, corner={:?}",
                            stair.kind,
                            geom.resolved_entry_side,
                            geom.resolved_exit_side,
                            stair.corner_style
                        )),
                    });
                }

                // STAIR-003: 建築基準法施行令第23条相当寸法＆物理整合
                if stair.width.0 < 750 {
                    report.diagnostics.push(Diagnostic {
                        rule_id: "STAIR-003".to_string(),
                        severity: Severity::Error,
                        floor_id: Some(floor.id),
                        target_ids: vec![stair.id.to_string()],
                        location: stair.footprint.first().copied(),
                        message: format!(
                            "階段有効幅 ({}mm) が法定最小 750mm 未満です",
                            stair.width.0
                        ),
                        expected: Some(">= 750mm".to_string()),
                        actual: Some(format!("{}mm", stair.width.0)),
                    });
                }
                if stair.riser_height.0 > 230 {
                    report.diagnostics.push(Diagnostic {
                        rule_id: "STAIR-003".to_string(),
                        severity: Severity::Error,
                        floor_id: Some(floor.id),
                        target_ids: vec![stair.id.to_string()],
                        location: stair.footprint.first().copied(),
                        message: format!(
                            "階段蹴上 ({}mm) が法定上限 230mm を超過しています",
                            stair.riser_height.0
                        ),
                        expected: Some("<= 230mm".to_string()),
                        actual: Some(format!("{}mm", stair.riser_height.0)),
                    });
                } else if stair.riser_height.0 > 215 {
                    report.diagnostics.push(Diagnostic {
                        rule_id: "STAIR-003".to_string(),
                        severity: Severity::Warning,
                        floor_id: Some(floor.id),
                        target_ids: vec![stair.id.to_string()],
                        location: stair.footprint.first().copied(),
                        message: format!(
                            "階段蹴上 ({}mm) が快適推奨 215mm 以下を超えています",
                            stair.riser_height.0
                        ),
                        expected: Some("<= 215mm (recommended)".to_string()),
                        actual: Some(format!("{}mm", stair.riser_height.0)),
                    });
                }
                if stair.tread_depth.0 < 150 {
                    report.diagnostics.push(Diagnostic {
                        rule_id: "STAIR-003".to_string(),
                        severity: Severity::Error,
                        floor_id: Some(floor.id),
                        target_ids: vec![stair.id.to_string()],
                        location: stair.footprint.first().copied(),
                        message: format!(
                            "階段踏面 ({}mm) が法定最小 150mm 未満です",
                            stair.tread_depth.0
                        ),
                        expected: Some(">= 150mm".to_string()),
                        actual: Some(format!("{}mm", stair.tread_depth.0)),
                    });
                } else if stair.tread_depth.0 < 200 {
                    report.diagnostics.push(Diagnostic {
                        rule_id: "STAIR-003".to_string(),
                        severity: Severity::Warning,
                        floor_id: Some(floor.id),
                        target_ids: vec![stair.id.to_string()],
                        location: stair.footprint.first().copied(),
                        message: format!(
                            "階段踏面 ({}mm) が快適推奨 200mm 未満です",
                            stair.tread_depth.0
                        ),
                        expected: Some(">= 200mm (recommended)".to_string()),
                        actual: Some(format!("{}mm", stair.tread_depth.0)),
                    });
                }
                if let Some(min_w) = geom.min_winder_tread_at_300mm {
                    if min_w < 150 {
                        report.diagnostics.push(Diagnostic {
                            rule_id: "STAIR-003".to_string(),
                            severity: Severity::Error,
                            floor_id: Some(floor.id),
                            target_ids: vec![stair.id.to_string()],
                            location: stair.footprint.first().copied(),
                            message: format!(
                                "回り段の有効狭い端から300mm位置の踏面 ({min_w}mm) が法定最小 150mm 未満です"
                            ),
                            expected: Some(">= 150mm".to_string()),
                            actual: Some(format!("{min_w}mm")),
                        });
                    } else if min_w < 170 {
                        report.diagnostics.push(Diagnostic {
                            rule_id: "STAIR-003".to_string(),
                            severity: Severity::Warning,
                            floor_id: Some(floor.id),
                            target_ids: vec![stair.id.to_string()],
                            location: stair.footprint.first().copied(),
                            message: format!(
                                "回り段の有効狭い端から300mm位置の踏面 ({min_w}mm) は法定基準を満たしますが、安全上 170mm 以上を推奨します"
                            ),
                            expected: Some(">= 170mm (recommended)".to_string()),
                            actual: Some(format!("{min_w}mm")),
                        });
                    }
                }
                if let Some(from_f) = floor_by_id.get(&stair.from_floor) {
                    let rise_total = (stair.step_count as i64) * stair.riser_height.0;
                    let diff = (rise_total - from_f.floor_height.0).abs();
                    if diff > 30 {
                        report.diagnostics.push(Diagnostic {
                            rule_id: "STAIR-003".to_string(),
                            severity: Severity::Error,
                            floor_id: Some(floor.id),
                            target_ids: vec![stair.id.to_string()],
                            location: stair.footprint.first().copied(),
                            message: format!(
                                "階段の総昇降高 ({rise_total}mm) が階高 ({}mm) と {diff}mm 乖離しています（許容 30mm 以内）",
                                from_f.floor_height.0
                            ),
                            expected: Some(format!("{}mm ± 30mm", from_f.floor_height.0)),
                            actual: Some(format!("{rise_total}mm")),
                        });
                    }
                }
                if geom.straight_tread_count > 0 {
                    let avg_tread = geom.straight_run_mm / (geom.straight_tread_count as i64);
                    if avg_tread < 150 {
                        report.diagnostics.push(Diagnostic {
                            rule_id: "STAIR-003".to_string(),
                            severity: Severity::Error,
                            floor_id: Some(floor.id),
                            target_ids: vec![stair.id.to_string()],
                            location: stair.footprint.first().copied(),
                            message: format!(
                                "直線踏面平均長 ({avg_tread}mm) が法定最小 150mm 未満です（延長不足または段数過多）"
                            ),
                            expected: Some(">= 150mm".to_string()),
                            actual: Some(format!("{avg_tread}mm")),
                        });
                    }
                }
            }

            let Some(from_f) = floor_by_id.get(&stair.from_floor) else {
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

            let void_polys: Vec<&[Point2]> = to_f
                .rooms
                .iter()
                .filter(|r| r.is_void || r.kind == RoomKind::Void)
                .map(|r| r.polygon.as_slice())
                .collect();
            let covered_by_void = polygon_covered_by_union(&stair.footprint, &void_polys);
            let collides_with_habitable_room = to_f.rooms.iter().any(|r| {
                !r.is_void
                    && r.kind != RoomKind::Void
                    && polygons_overlap_positive_area(&r.polygon, &stair.footprint)
            });
            if !covered_by_void || collides_with_habitable_room {
                report.diagnostics.push(Diagnostic {
                    rule_id: "STRUCT-003".to_string(),
                    severity: Severity::Error,
                    floor_id: Some(to_f.id),
                    target_ids: vec![stair.id.to_string()],
                    location: stair.footprint.first().copied(),
                    message: format!(
                        "階段の到達階 '{}' に階段全体を覆う吹抜/開口がなく床と整合していません",
                        to_f.name
                    ),
                    expected: Some("void opening covering full stair without room collision".to_string()),
                    actual: Some(format!(
                        "covered_by_void={covered_by_void}, collision={collides_with_habitable_room}"
                    )),
                });
            }

            if extended {
                let has_explicit_sides = stair.entry_side.is_some() || stair.exit_side.is_some();
                let entry_ok = if has_explicit_sides {
                    has_stair_edge_clearance(from_f, &stair.footprint, geom.entry_opening_edge)
                } else {
                    has_stair_edge_clearance(from_f, &stair.footprint, geom.entry_opening_edge)
                        || has_any_stair_edge_clearance(from_f, &stair.footprint)
                };
                if !entry_ok {
                    report.diagnostics.push(Diagnostic {
                        rule_id: "STRUCT-003".to_string(),
                        severity: Severity::Error,
                        floor_id: Some(from_f.id),
                        target_ids: vec![stair.id.to_string()],
                        location: Some(geom.entry_opening_edge.start),
                        message: format!(
                            "階段の下階 '{}' 指定上がり口が幅 750mm 以上開放され通行可能部屋に接していません",
                            from_f.name
                        ),
                        expected: Some(">= 750mm clear access at entry_opening_edge".to_string()),
                        actual: Some("blocked stair entry".to_string()),
                    });
                }
                let exit_ok = if has_explicit_sides {
                    has_stair_edge_clearance(to_f, &stair.footprint, geom.exit_opening_edge)
                } else {
                    has_stair_edge_clearance(to_f, &stair.footprint, geom.exit_opening_edge)
                        || has_any_stair_edge_clearance(to_f, &stair.footprint)
                };
                if !exit_ok {
                    report.diagnostics.push(Diagnostic {
                        rule_id: "STRUCT-003".to_string(),
                        severity: Severity::Error,
                        floor_id: Some(to_f.id),
                        target_ids: vec![stair.id.to_string()],
                        location: Some(geom.exit_opening_edge.start),
                        message: format!(
                            "階段の到達階 '{}' 指定上がり切り口が幅 750mm 以上開放され通行可能部屋に接していません",
                            to_f.name
                        ),
                        expected: Some(">= 750mm clear access at exit_opening_edge".to_string()),
                        actual: Some("blocked stair exit".to_string()),
                    });
                }
            }
        }
    }
}

fn segment_length_mm(a: Point2, b: Point2) -> f64 {
    let dx = (b.x.0 - a.x.0) as f64;
    let dy = (b.y.0 - a.y.0) as f64;
    (dx * dx + dy * dy).sqrt()
}

fn point_to_segment_dist_mm(px: f64, py: f64, a: Point2, b: Point2) -> f64 {
    let ax = a.x.0 as f64;
    let ay = a.y.0 as f64;
    let abx = b.x.0 as f64 - ax;
    let aby = b.y.0 as f64 - ay;
    let len_sq = abx * abx + aby * aby;
    if len_sq <= 1e-12 {
        return ((px - ax).powi(2) + (py - ay).powi(2)).sqrt();
    }
    let t = (((px - ax) * abx + (py - ay) * aby) / len_sq).clamp(0.0, 1.0);
    let cx = ax + abx * t;
    let cy = ay + aby * t;
    ((px - cx).powi(2) + (py - cy).powi(2)).sqrt()
}

fn max_overhang_distance_mm(poly: &[Point2], lower_polys: &[&[Point2]]) -> f64 {
    let mut max_dist = 0.0_f64;
    let n = poly.len();
    for i in 0..n {
        let a = poly[i];
        let b = poly[(i + 1) % n];
        let len = segment_length_mm(a, b);
        let steps = ((len / 100.0).ceil() as usize).clamp(1, 32);
        for s in 0..steps {
            let t = s as f64 / steps as f64;
            let px = a.x.0 as f64 + (b.x.0 - a.x.0) as f64 * t;
            let py = a.y.0 as f64 + (b.y.0 - a.y.0) as f64 * t;
            let pt = Point2::new(px.round() as i64, py.round() as i64);
            if lower_polys
                .iter()
                .any(|lp| point_in_polygon_inclusive(pt, lp))
            {
                continue;
            }
            let mut min_d = f64::MAX;
            for lp in lower_polys {
                for j in 0..lp.len() {
                    let d = point_to_segment_dist_mm(px, py, lp[j], lp[(j + 1) % lp.len()]);
                    if d < min_d {
                        min_d = d;
                    }
                }
            }
            if min_d.is_finite() && min_d > max_dist {
                max_dist = min_d;
            }
        }
    }
    max_dist
}

fn project_interval_on_edge(a: Point2, b: Point2, s0: Point2, s1: Point2) -> Option<(f64, f64)> {
    let ax = a.x.as_i128();
    let ay = a.y.as_i128();
    let dx = b.x.as_i128() - ax;
    let dy = b.y.as_i128() - ay;
    let sx = s1.x.as_i128() - s0.x.as_i128();
    let sy = s1.y.as_i128() - s0.y.as_i128();
    if dx * sy - dy * sx != 0 {
        return None;
    }
    let cross = (s0.x.as_i128() - ax) * dy - (s0.y.as_i128() - ay) * dx;
    if cross != 0 {
        return None;
    }
    let len = ((dx as f64).powi(2) + (dy as f64).powi(2)).sqrt();
    if len <= 1e-6 {
        return None;
    }
    let ux = dx as f64 / len;
    let uy = dy as f64 / len;
    let p0 = (s0.x.as_i128() - ax) as f64 * ux + (s0.y.as_i128() - ay) as f64 * uy;
    let p1 = (s1.x.as_i128() - ax) as f64 * ux + (s1.y.as_i128() - ay) as f64 * uy;
    let lo = p0.min(p1).max(0.0);
    let hi = p0.max(p1).min(len);
    if hi > lo + 1e-3 { Some((lo, hi)) } else { None }
}

fn merge_intervals(mut intervals: Vec<(f64, f64)>) -> Vec<(f64, f64)> {
    if intervals.is_empty() {
        return intervals;
    }
    intervals.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut merged: Vec<(f64, f64)> = Vec::new();
    for (lo, hi) in intervals {
        if let Some(last) = merged.last_mut()
            && lo <= last.1 + 1e-3
        {
            if hi > last.1 {
                last.1 = hi;
            }
        } else {
            merged.push((lo, hi));
        }
    }
    merged
}

fn subtract_intervals(base: (f64, f64), subs: &[(f64, f64)]) -> Vec<(f64, f64)> {
    let mut remaining = vec![base];
    for &(slo, shi) in subs {
        let mut next = Vec::new();
        for (lo, hi) in remaining {
            if shi <= lo + 1e-3 || slo >= hi - 1e-3 {
                next.push((lo, hi));
            } else {
                if slo > lo + 1e-3 {
                    next.push((lo, slo));
                }
                if shi < hi - 1e-3 {
                    next.push((shi, hi));
                }
            }
        }
        remaining = next;
    }
    remaining
}

fn segment_polygon_covered_intervals(
    sx: f64,
    sy: f64,
    ux: f64,
    uy: f64,
    lo: f64,
    hi: f64,
    poly: &[Point2],
) -> Vec<(f64, f64)> {
    let mut ts = vec![lo, hi];
    for j in 0..poly.len() {
        let r0 = poly[j];
        let r1 = poly[(j + 1) % poly.len()];
        let ex = (r1.x.0 - r0.x.0) as f64;
        let ey = (r1.y.0 - r0.y.0) as f64;
        let det = ux * ey - uy * ex;
        if det.abs() <= 1e-9 {
            continue;
        }
        let rx = r0.x.0 as f64 - sx;
        let ry = r0.y.0 as f64 - sy;
        let t = (rx * ey - ry * ex) / det;
        let s = (rx * uy - ry * ux) / det;
        if (-1e-6..=1.0 + 1e-6).contains(&s) && t > lo + 1e-3 && t < hi - 1e-3 {
            ts.push(t);
        }
    }
    ts.sort_by(|a, b| a.total_cmp(b));
    ts.dedup_by(|a, b| (*a - *b).abs() <= 1e-3);

    let mut covered = Vec::new();
    for pair in ts.windows(2) {
        let t0 = pair[0];
        let t1 = pair[1];
        if t1 - t0 <= 1e-3 {
            continue;
        }
        let tm = 0.5 * (t0 + t1);
        let pm = Point2::new((sx + ux * tm).round() as i64, (sy + uy * tm).round() as i64);
        if point_in_polygon_inclusive(pm, poly) {
            covered.push((t0, t1));
        }
    }
    covered
}

fn stair_bbox(footprint: &[Point2]) -> (i64, i64, i64, i64) {
    let mut min_x = i64::MAX;
    let mut max_x = i64::MIN;
    let mut min_y = i64::MAX;
    let mut max_y = i64::MIN;
    for p in footprint {
        min_x = min_x.min(p.x.0);
        max_x = max_x.max(p.x.0);
        min_y = min_y.min(p.y.0);
        max_y = max_y.max(p.y.0);
    }
    if min_x == i64::MAX {
        (0, 0, 0, 0)
    } else {
        (min_x, min_y, max_x, max_y)
    }
}

fn has_any_stair_edge_clearance(floor: &Floor, footprint: &[Point2]) -> bool {
    let n = footprint.len();
    for i in 0..n {
        let edge = Segment2 {
            start: footprint[i],
            end: footprint[(i + 1) % n],
        };
        if has_stair_edge_clearance(floor, footprint, edge) {
            return true;
        }
    }
    false
}

struct StairEdgeOpenIntervals {
    sx: f64,
    sy: f64,
    ux: f64,
    uy: f64,
    open_ivs: Vec<(f64, f64)>,
}

fn stair_edge_open_intervals(
    floor: &Floor,
    footprint: &[Point2],
    edge: Segment2,
) -> Option<StairEdgeOpenIntervals> {
    if !is_valid_simple_polygon(footprint) {
        return None;
    }
    let e0 = edge.start;
    let e1 = edge.end;
    let edge_len = segment_length_mm(e0, e1);
    if edge_len < 750.0 - 1e-3 {
        return None;
    }
    let ux = (e1.x.0 - e0.x.0) as f64 / edge_len;
    let uy = (e1.y.0 - e0.y.0) as f64 / edge_len;
    let mx = 0.5 * (e0.x.0 + e1.x.0) as f64;
    let my = 0.5 * (e0.y.0 + e1.y.0) as f64;
    let (nx, ny) = [(-uy, ux), (uy, -ux)]
        .into_iter()
        .find(|&(cx, cy)| {
            let probe = Point2::new(
                (mx + cx * 100.0).round() as i64,
                (my + cy * 100.0).round() as i64,
            );
            !point_in_polygon_inclusive(probe, footprint)
        })
        .unwrap_or((0.0, 0.0));
    if nx == 0.0 && ny == 0.0 {
        return None;
    }

    let mut blocked: Vec<(f64, f64)> = Vec::new();
    for wall in &floor.walls {
        let Some((w_lo, w_hi)) = project_interval_on_edge(e0, e1, wall.start, wall.end) else {
            continue;
        };
        if w_hi <= w_lo + 1e-3 {
            continue;
        }
        let mut door_cuts = Vec::new();
        let w_len = segment_length_mm(wall.start, wall.end);
        if w_len > 1.0 {
            let wux = (wall.end.x.0 - wall.start.x.0) as f64 / w_len;
            let wuy = (wall.end.y.0 - wall.start.y.0) as f64 / w_len;
            for op in &floor.openings {
                if op.wall_id != wall.id
                    || !matches!(
                        op.kind,
                        OpeningKind::HingedDoor
                            | OpeningKind::SlidingDoor
                            | OpeningKind::DoubleDoor
                    )
                {
                    continue;
                }
                let t0 = op.offset_from_start.0 as f64;
                let t1 = (op.offset_from_start.0 + op.width.0) as f64;
                let o_start = Point2::new(
                    (wall.start.x.0 as f64 + wux * t0).round() as i64,
                    (wall.start.y.0 as f64 + wuy * t0).round() as i64,
                );
                let o_end = Point2::new(
                    (wall.start.x.0 as f64 + wux * t1).round() as i64,
                    (wall.start.y.0 as f64 + wuy * t1).round() as i64,
                );
                if opening_overlaps_edge(wall, op, e0, e1, 1.0)
                    && let Some(d_iv) = project_interval_on_edge(e0, e1, o_start, o_end)
                {
                    door_cuts.push(d_iv);
                }
            }
        }
        blocked.extend(subtract_intervals((w_lo, w_hi), &door_cuts));
    }

    let open_ivs = subtract_intervals((0.0, edge_len), &merge_intervals(blocked));
    let sx = e0.x.0 as f64 + nx * 100.0;
    let sy = e0.y.0 as f64 + ny * 100.0;
    Some(StairEdgeOpenIntervals {
        sx,
        sy,
        ux,
        uy,
        open_ivs,
    })
}

/// 階段の指定乗降辺 `edge` が壁閉塞（ドア除く）なしで幅 750mm 以上 `room` へ開放接続しているか判定する。
pub(crate) fn stair_edge_open_for_room(
    floor: &Floor,
    footprint: &[Point2],
    edge: Segment2,
    room: &hap_model::Room,
) -> bool {
    if room.is_void || !is_valid_simple_polygon(&room.polygon) {
        return false;
    }
    let Some(StairEdgeOpenIntervals {
        sx,
        sy,
        ux,
        uy,
        open_ivs,
    }) = stair_edge_open_intervals(floor, footprint, edge)
    else {
        return false;
    };
    for (lo, hi) in open_ivs {
        if hi - lo < 750.0 - 1e-3 {
            continue;
        }
        let covered = segment_polygon_covered_intervals(sx, sy, ux, uy, lo, hi, &room.polygon);
        if merge_intervals(covered)
            .iter()
            .any(|(clo, chi)| chi - clo >= 750.0 - 1e-3)
        {
            return true;
        }
    }
    false
}

fn has_stair_edge_clearance(floor: &Floor, footprint: &[Point2], edge: Segment2) -> bool {
    let Some(StairEdgeOpenIntervals {
        sx,
        sy,
        ux,
        uy,
        open_ivs,
    }) = stair_edge_open_intervals(floor, footprint, edge)
    else {
        return false;
    };
    for (lo, hi) in open_ivs {
        if hi - lo < 750.0 - 1e-3 {
            continue;
        }
        let mut passable_covered = Vec::new();
        for room in &floor.rooms {
            if room.is_void
                || !matches!(
                    room.kind,
                    RoomKind::Hallway | RoomKind::Living | RoomKind::Entrance | RoomKind::Other
                )
                || !is_valid_simple_polygon(&room.polygon)
            {
                continue;
            }
            passable_covered.extend(segment_polygon_covered_intervals(
                sx,
                sy,
                ux,
                uy,
                lo,
                hi,
                &room.polygon,
            ));
        }
        if merge_intervals(passable_covered)
            .iter()
            .any(|(clo, chi)| chi - clo >= 750.0 - 1e-3)
        {
            return true;
        }
    }
    false
}

/// `WALL-001`〜`WALL-003` の壁幾何整合チェックを実行する。
fn validate_floor_walls(floor: &Floor, report: &mut ValidationReport) {
    // WALL-002: 重複壁（同一階内で共線重複 >= 100mm）
    for i in 0..floor.walls.len() {
        for j in (i + 1)..floor.walls.len() {
            let wa = &floor.walls[i];
            let wb = &floor.walls[j];
            let ov = collinear_overlap_len_mm(wa.start, wa.end, wb.start, wb.end);
            if ov >= 100.0 - 1e-3 {
                report.diagnostics.push(Diagnostic {
                    rule_id: "WALL-002".to_string(),
                    severity: Severity::Error,
                    floor_id: Some(floor.id),
                    target_ids: vec![wa.id.to_string(), wb.id.to_string()],
                    location: Some(wa.start),
                    message: format!(
                        "階 '{}' で壁同士が同一直線上で {ov:.0}mm 重複しています",
                        floor.name
                    ),
                    expected: Some("collinear overlap < 100mm".to_string()),
                    actual: Some(format!("{ov:.0}mm")),
                });
            }
        }
    }

    // WALL-003: 部屋貫通壁（非吹抜部屋ポリゴンの厳密内部を通る壁）
    for wall in &floor.walls {
        for room in &floor.rooms {
            if room.is_void
                || room.kind == RoomKind::Void
                || !is_valid_simple_polygon(&room.polygon)
            {
                continue;
            }
            if wall_penetrates_polygon(wall.start, wall.end, &room.polygon) {
                report.diagnostics.push(Diagnostic {
                    rule_id: "WALL-003".to_string(),
                    severity: Severity::Error,
                    floor_id: Some(floor.id),
                    target_ids: vec![wall.id.to_string(), room.id.to_string()],
                    location: Some(wall.start),
                    message: format!(
                        "階 '{}' で壁が部屋 '{}' の内部を貫通しています",
                        floor.name, room.name
                    ),
                    expected: Some("wall lies on room boundaries or outside".to_string()),
                    actual: Some("penetrates room interior".to_string()),
                });
            }
        }
    }

    // WALL-001: 室内外壁閉合（バルコニー外周壁は除外、共線マージ＋T字分割正規化）
    let mut interior_polys: Vec<&[Point2]> = Vec::new();
    let mut has_interior_room = false;
    for r in &floor.rooms {
        if r.kind != RoomKind::Balcony && is_valid_simple_polygon(&r.polygon) {
            if !r.is_void && r.kind != RoomKind::Void {
                has_interior_room = true;
            }
            interior_polys.push(r.polygon.as_slice());
        }
    }
    for s in &floor.stairs {
        if is_valid_simple_polygon(&s.footprint) {
            interior_polys.push(s.footprint.as_slice());
        }
    }
    if !has_interior_room {
        return;
    }

    let ext_segments: Vec<(Point2, Point2)> = floor
        .walls
        .iter()
        .filter(|w| is_interior_exterior_wall(floor, w))
        .map(|w| (w.start, w.end))
        .collect();

    if ext_segments.is_empty() {
        report.diagnostics.push(Diagnostic {
            rule_id: "WALL-001".to_string(),
            severity: Severity::Error,
            floor_id: Some(floor.id),
            target_ids: vec![floor.id.to_string()],
            location: None,
            message: format!("階 '{}' に室内側外壁が存在しません", floor.name),
            expected: Some("closed exterior wall loop".to_string()),
            actual: Some("0 exterior walls".to_string()),
        });
        return;
    }

    // 1) 共線マージ＋T字分割正規化後の全頂点次数が偶数であること
    let merged = merge_collinear_segments(&ext_segments);
    let split = split_segments_at_t_junctions(&merged);
    let mut degree: BTreeMap<(i64, i64), usize> = BTreeMap::new();
    for &(a, b) in &split {
        if a == b {
            continue;
        }
        *degree.entry((a.x.0, a.y.0)).or_insert(0) += 1;
        *degree.entry((b.x.0, b.y.0)).or_insert(0) += 1;
    }
    let odd_vertices: Vec<(i64, i64)> = degree
        .into_iter()
        .filter(|(_, deg)| deg % 2 != 0)
        .map(|(pt, _)| pt)
        .collect();

    if !odd_vertices.is_empty() {
        report.diagnostics.push(Diagnostic {
            rule_id: "WALL-001".to_string(),
            severity: Severity::Error,
            floor_id: Some(floor.id),
            target_ids: vec![floor.id.to_string()],
            location: odd_vertices.first().map(|&(x, y)| Point2::new(x, y)),
            message: format!(
                "階 '{}' の室内側外壁が閉合していません（奇数次数頂点 {} 箇所）",
                floor.name,
                odd_vertices.len()
            ),
            expected: Some("all vertices have even degree (closed loop)".to_string()),
            actual: Some(format!("odd_vertices={}", odd_vertices.len())),
        });
        return;
    }

    // 2) 室内領域外周辺に外壁抜け（>= 100mm）がないこと
    for (i, poly) in interior_polys.iter().enumerate() {
        let orient_sign = if hap_geometry::signed_double_area(poly) >= 0 {
            1.0_f64
        } else {
            -1.0_f64
        };
        for e in 0..poly.len() {
            let e0 = poly[e];
            let e1 = poly[(e + 1) % poly.len()];
            let len = segment_length_mm(e0, e1);
            if len < 100.0 {
                continue;
            }
            let mut covered: Vec<(f64, f64)> = Vec::new();
            for (j, other) in interior_polys.iter().enumerate() {
                if i == j {
                    continue;
                }
                for oe in 0..other.len() {
                    if let Some(iv) =
                        project_interval_on_edge(e0, e1, other[oe], other[(oe + 1) % other.len()])
                    {
                        covered.push(iv);
                    }
                }
            }
            for &(wa, wb) in &ext_segments {
                if let Some(iv) = project_interval_on_edge(e0, e1, wa, wb) {
                    covered.push(iv);
                }
            }
            let gaps = subtract_intervals((0.0, len), &merge_intervals(covered));
            let ux = (e1.x.0 - e0.x.0) as f64 / len;
            let uy = (e1.y.0 - e0.y.0) as f64 / len;
            // CCW ポリゴンで外向き法線は (uy, -ux)
            let out_nx = uy * orient_sign;
            let out_ny = -ux * orient_sign;
            for (glo, ghi) in gaps {
                if ghi - glo < 100.0 - 1e-3 {
                    continue;
                }
                // 辺中点を外向きに 1mm ずらした点が他室内部、または閉合外壁ループ内の内部空白（PLAN-001 担当）なら除外
                let mid_t = (glo + ghi) / (2.0 * len);
                let mx = e0.x.0 as f64 + (e1.x.0 - e0.x.0) as f64 * mid_t;
                let my = e0.y.0 as f64 + (e1.y.0 - e0.y.0) as f64 * mid_t;
                let ox2 = ((mx + out_nx) * 2.0).round() as i128;
                let oy2 = ((my + out_ny) * 2.0).round() as i128;
                let inside_other = interior_polys.iter().enumerate().any(|(j, other)| {
                    j != i && point_in_polygon_strict_scaled_i128(ox2, oy2, other, 2)
                });
                if inside_other || point_inside_closed_segments_scaled(ox2, oy2, &split, 2) {
                    continue;
                }
                report.diagnostics.push(Diagnostic {
                    rule_id: "WALL-001".to_string(),
                    severity: Severity::Error,
                    floor_id: Some(floor.id),
                    target_ids: vec![floor.id.to_string()],
                    location: Some(e0),
                    message: format!(
                        "階 '{}' の室内外周に {:.0}mm の外壁抜けがあります",
                        floor.name,
                        ghi - glo
                    ),
                    expected: Some("full exterior wall coverage".to_string()),
                    actual: Some(format!("gap={:.0}mm", ghi - glo)),
                });
                return;
            }
        }
    }
}

/// 閉ループ（全頂点偶数次数）をなす線分群に対し、スケール済み点 `(px, py)` が厳密内部にあるか Ray Casting で判定する。
fn point_inside_closed_segments_scaled(
    px: i128,
    py: i128,
    segments: &[(Point2, Point2)],
    scale: i128,
) -> bool {
    let mut inside = false;
    for &(a, b) in segments {
        let ax = a.x.as_i128() * scale;
        let ay = a.y.as_i128() * scale;
        let bx = b.x.as_i128() * scale;
        let by = b.y.as_i128() * scale;
        let cross = (bx - ax) * (py - ay) - (by - ay) * (px - ax);
        if cross == 0
            && px >= ax.min(bx)
            && px <= ax.max(bx)
            && py >= ay.min(by)
            && py <= ay.max(by)
        {
            return false;
        }
        let crosses_y = (ay > py) != (by > py);
        if crosses_y {
            let dy = by - ay;
            let lhs = (px - ax) * dy;
            let rhs = (bx - ax) * (py - ay);
            let ray_crosses_right = if dy > 0 { lhs < rhs } else { lhs > rhs };
            if ray_crosses_right {
                inside = !inside;
            }
        }
    }
    inside
}

fn wall_penetrates_polygon(a: Point2, b: Point2, poly: &[Point2]) -> bool {
    let n = poly.len();
    for i in 0..n {
        if segments_cross_strictly(a, b, poly[i], poly[(i + 1) % n]) {
            return true;
        }
    }
    let dx = b.x.as_i128() - a.x.as_i128();
    let dy = b.y.as_i128() - a.y.as_i128();
    let mut inner: Vec<(i128, Point2)> = Vec::new();
    for &v in poly {
        if v != a && v != b && point_on_segment(v, a, b) {
            let proj = (v.x.as_i128() - a.x.as_i128()) * dx + (v.y.as_i128() - a.y.as_i128()) * dy;
            inner.push((proj, v));
        }
    }
    inner.sort_by_key(|(p, _)| *p);
    inner.dedup_by_key(|(_, v)| *v);
    let mut pts = Vec::with_capacity(inner.len() + 2);
    pts.push(a);
    for (_, v) in inner {
        pts.push(v);
    }
    pts.push(b);
    for seg in pts.windows(2) {
        let mx2 = seg[0].x.as_i128() + seg[1].x.as_i128();
        let my2 = seg[0].y.as_i128() + seg[1].y.as_i128();
        if point_in_polygon_strict_scaled_i128(mx2, my2, poly, 2) {
            return true;
        }
    }
    false
}

fn gcd_i128(mut a: i128, mut b: i128) -> i128 {
    a = a.abs();
    b = b.abs();
    while b != 0 {
        let t = a % b;
        a = b;
        b = t;
    }
    a.max(1)
}

fn canonical_line_key(a: Point2, b: Point2) -> (i128, i128, i128) {
    let mut dx = b.x.as_i128() - a.x.as_i128();
    let mut dy = b.y.as_i128() - a.y.as_i128();
    let g = gcd_i128(dx, dy);
    dx /= g;
    dy /= g;
    if dx < 0 || (dx == 0 && dy < 0) {
        dx = -dx;
        dy = -dy;
    }
    // 法線方向 (dy, -dx) との内積を切片キーにする
    let c = a.x.as_i128() * dy - a.y.as_i128() * dx;
    (dx, dy, c)
}

fn merge_collinear_segments(segments: &[(Point2, Point2)]) -> Vec<(Point2, Point2)> {
    type LineKey = (i128, i128, i128);
    type LineSpan = (i128, Point2, i128, Point2);
    let mut groups: BTreeMap<LineKey, Vec<LineSpan>> = BTreeMap::new();
    for &(a, b) in segments {
        if a == b {
            continue;
        }
        let key = canonical_line_key(a, b);
        let (dx, dy, _) = key;
        let pa = a.x.as_i128() * dx + a.y.as_i128() * dy;
        let pb = b.x.as_i128() * dx + b.y.as_i128() * dy;
        if pa <= pb {
            groups.entry(key).or_default().push((pa, a, pb, b));
        } else {
            groups.entry(key).or_default().push((pb, b, pa, a));
        }
    }
    let mut out = Vec::new();
    for (_, mut list) in groups {
        list.sort_by_key(|(lo, _, hi, _)| (*lo, *hi));
        let mut cur_lo = list[0].0;
        let mut cur_p0 = list[0].1;
        let mut cur_hi = list[0].2;
        let mut cur_p1 = list[0].3;
        for (lo, p0, hi, p1) in list.into_iter().skip(1) {
            if lo <= cur_hi {
                if hi > cur_hi {
                    cur_hi = hi;
                    cur_p1 = p1;
                }
            } else {
                out.push((cur_p0, cur_p1));
                cur_lo = lo;
                cur_p0 = p0;
                cur_hi = hi;
                cur_p1 = p1;
            }
        }
        let _ = cur_lo;
        out.push((cur_p0, cur_p1));
    }
    out
}

fn split_segments_at_t_junctions(segments: &[(Point2, Point2)]) -> Vec<(Point2, Point2)> {
    let mut vertices: Vec<Point2> = Vec::with_capacity(segments.len() * 2);
    for &(a, b) in segments {
        vertices.push(a);
        vertices.push(b);
    }
    vertices.sort_by_key(|p| (p.x.0, p.y.0));
    vertices.dedup();

    let mut out_set: std::collections::BTreeSet<((i64, i64), (i64, i64))> =
        std::collections::BTreeSet::new();
    for &(a, b) in segments {
        let dx = b.x.as_i128() - a.x.as_i128();
        let dy = b.y.as_i128() - a.y.as_i128();
        let mut pts: Vec<(i128, Point2)> = Vec::new();
        for &v in &vertices {
            if point_on_segment(v, a, b) {
                let proj =
                    (v.x.as_i128() - a.x.as_i128()) * dx + (v.y.as_i128() - a.y.as_i128()) * dy;
                pts.push((proj, v));
            }
        }
        pts.sort_by_key(|(p, _)| *p);
        pts.dedup_by_key(|(_, v)| *v);
        for w in pts.windows(2) {
            let p0 = (w[0].1.x.0, w[0].1.y.0);
            let p1 = (w[1].1.x.0, w[1].1.y.0);
            if p0 != p1 {
                if p0 <= p1 {
                    out_set.insert((p0, p1));
                } else {
                    out_set.insert((p1, p0));
                }
            }
        }
    }
    out_set
        .into_iter()
        .map(|((x0, y0), (x1, y1))| (Point2::new(x0, y0), Point2::new(x1, y1)))
        .collect()
}
