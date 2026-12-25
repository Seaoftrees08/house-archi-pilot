use hap_model::{ProjectDocument, RoomKind};
use hap_validator::geometry::{abs_double_area, is_valid_simple_polygon, signed_double_area};
use hap_validator::{ValidationConfig, effective_config_for_brief};
use serde::{Deserialize, Serialize};

fn default_subdivision() -> u8 {
    1
}

pub use hap_model::CardinalSide;

/// 接道辺の算出結果。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ApproachSideInfo {
    pub side: CardinalSide,
    pub road_width_mm: i64,
    pub assumed_default: bool,
}

/// 希望室 1 室分の入力。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RoomBudgetRequest {
    pub name: String,
    pub kind: RoomKind,
    pub floor_index: i32,
    pub desired_tatami: f64,
}

/// Stage 1 `calculate_area_budget` の入力スキーマ。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CalculateAreaBudgetArgs {
    pub target_floors: u8,
    #[serde(default)]
    pub target_total_tsubo: Option<f64>,
    #[serde(default = "default_subdivision")]
    pub subdivision: u8,
    pub desired_rooms: Vec<RoomBudgetRequest>,
}

/// Rust が敷地から決定論算出した方位・法規情報（AI 自己申告禁止）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DerivedSiteInfo {
    pub approach_sides: Vec<ApproachSideInfo>,
    pub primary_daylight_side: CardinalSide,
    pub site_area_m2: f64,
    pub max_building_area_m2: f64,
    pub max_total_floor_area_m2: f64,
    pub max_building_grid: (u16, u16),
    pub cell_mm: i64,
    pub height_limit_warning: Option<String>,
}

/// 推奨外形グリッド候補。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GridCandidate {
    pub label: String,
    pub cols: u16,
    pub rows: u16,
    pub total_cells: usize,
    pub surplus_cells: i64,
    pub surplus_ratio_percent: f64,
}

/// 各階の面積バジェット算出結果。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FloorBudget {
    pub floor_index: i32,
    pub required_room_cells: usize,
    pub stair_cells: usize,
    pub recommended_storage_cells: usize,
    pub max_hallway_cells: usize,
    pub estimated_total_cells: usize,
    pub recommended_grids: Vec<GridCandidate>,
    pub advice: Vec<String>,
    pub room_cell_breakdown: Vec<RoomCellBudget>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RoomCellBudget {
    pub name: String,
    pub kind: RoomKind,
    pub min_cells: usize,
    pub min_note: Option<String>,
}

/// Stage 1 `calculate_area_budget` の決定論出力。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AreaBudgetReport {
    pub derived_site: DerivedSiteInfo,
    pub floor_budgets: Vec<FloorBudget>,
    pub target_floors: u8,
    pub subdivision: u8,
    pub max_hallway_ratio_percent: u8,
    pub notes: Vec<String>,
    /// 目標延床坪数と希望所要室合計セル数が 15% 超乖離している場合の事前警告（Stage 3 リトライ枯渇防止）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub over_budget_warning: Option<String>,
    /// 目標延床坪数に整合するよう調整した総セル数目安。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub adjusted_target_cells: Option<usize>,
}

fn nearest_cardinal(vx: f64, vy: f64) -> CardinalSide {
    let mut best = CardinalSide::South;
    let mut best_dot = f64::NEG_INFINITY;
    for side in [
        CardinalSide::North,
        CardinalSide::South,
        CardinalSide::East,
        CardinalSide::West,
    ] {
        let (sx, sy) = side.unit_vector();
        let dot = vx * sx + vy * sy;
        if dot > best_dot {
            best_dot = dot;
            best = side;
        }
    }
    best
}

/// 敷地境界と `road_edges`、`north_azimuth_deg`（`0°=+Y北, 90°=+X北, 180°=-Y北, 270°=-X北`）から
/// 接道面（建物ローカル方位）と主採光面（真南に最も近い建物ローカル辺）を決定論算出する。
pub fn derive_site_orientations(
    doc: &ProjectDocument,
) -> (Vec<ApproachSideInfo>, CardinalSide, Vec<String>) {
    let mut notes = Vec::new();
    let boundary = &doc.site.boundary;
    let ccw = signed_double_area(boundary) >= 0;

    // 主採光面: 真北ベクトル (sin θ, cos θ) の逆 = (-sin θ, -cos θ)
    let rad = doc.site.north_azimuth_deg.to_radians();
    let south_x = -rad.sin();
    let south_y = -rad.cos();
    let primary_daylight_side = nearest_cardinal(south_x, south_y);

    let mut approach_sides: Vec<ApproachSideInfo> = Vec::new();
    if boundary.len() >= 3 {
        for road in &doc.site.road_edges {
            if road.edge_index >= boundary.len() {
                continue;
            }
            let a = boundary[road.edge_index];
            let b = boundary[(road.edge_index + 1) % boundary.len()];
            let ex = (b.x.0 - a.x.0) as f64;
            let ey = (b.y.0 - a.y.0) as f64;
            let len = (ex * ex + ey * ey).sqrt();
            if len <= 1e-6 {
                continue;
            }
            // 外向き法線（CCW なら右側 (ey, -ex)）
            let (nx, ny) = if ccw {
                (ey / len, -ex / len)
            } else {
                (-ey / len, ex / len)
            };
            let side = nearest_cardinal(nx, ny);
            if !approach_sides.iter().any(|s| s.side == side) {
                approach_sides.push(ApproachSideInfo {
                    side,
                    road_width_mm: road.width.0,
                    assumed_default: false,
                });
            }
        }
    }

    if approach_sides.is_empty() {
        approach_sides.push(ApproachSideInfo {
            side: CardinalSide::South,
            road_width_mm: 4_000,
            assumed_default: true,
        });
        notes.push("road_edges が未設定のため南側接道 (South) を仮定しました。".to_string());
    }

    (approach_sides, primary_daylight_side, notes)
}

fn max_grid_in_site(doc: &ProjectDocument, cell_mm: i64) -> (u16, u16, f64) {
    let boundary = &doc.site.boundary;
    if !is_valid_simple_polygon(boundary) || cell_mm <= 0 {
        return (10, 8, 100.0);
    }
    let site_area_m2 = abs_double_area(boundary) as f64 / 2_000_000.0;
    let min_x = boundary.iter().map(|p| p.x.0).min().unwrap_or(0);
    let max_x = boundary.iter().map(|p| p.x.0).max().unwrap_or(0);
    let min_y = boundary.iter().map(|p| p.y.0).min().unwrap_or(0);
    let max_y = boundary.iter().map(|p| p.y.0).max().unwrap_or(0);

    // 簡易安全係数: 境界ボックスから 0.5m ずつ内側に余裕を見ず、最大許容グリッドを算出（最終 SITE-002 は Stage 3 で厳密検証）
    let span_x = (max_x - min_x).max(cell_mm);
    let span_y = (max_y - min_y).max(cell_mm);
    let max_cols = (span_x / cell_mm).clamp(4, 30) as u16;
    let max_rows = (span_y / cell_mm).clamp(4, 30) as u16;
    (max_cols, max_rows, site_area_m2)
}

fn pick_best_rect_for_cells(target_cells: usize, max_cols: u16, max_rows: u16) -> (u16, u16) {
    let mut best = (max_cols.clamp(4, 10), max_rows.clamp(4, 8));
    let mut best_score = i64::MAX;
    let target = target_cells.max(16) as i64;

    for cols in 4..=max_cols {
        for rows in 4..=max_rows {
            let cap = cols as i64 * rows as i64;
            if cap < target {
                continue;
            }
            let waste = cap - target;
            // アスペクト比 1:1〜1.5:1 を好む
            let long = cols.max(rows) as f64;
            let short = cols.min(rows) as f64;
            let aspect_penalty = ((long / short - 1.25).abs() * 6.0).round() as i64;
            let score = waste * 2 + aspect_penalty;
            if score < best_score {
                best_score = score;
                best = (cols, rows);
            }
        }
    }
    best
}

fn desired_room_cells(
    room: &RoomBudgetRequest,
    cell_mm: i64,
    subdivision: u8,
) -> (usize, Option<String>) {
    let cell_area_m2 = (cell_mm as f64 / 1000.0).powi(2);
    let desired_m2 = room.desired_tatami.max(0.5) * 1.6562;
    let raw_cells = (desired_m2 / cell_area_m2).ceil() as usize;
    let s = subdivision as usize;
    let min_scale = s * s; // 1P = s*s cells

    match room.kind {
        RoomKind::Bathroom => {
            let min_cells = 4 * min_scale; // 2x2P
            let note = if raw_cells < min_cells {
                Some(format!("浴室最小2x2P={min_cells}マスへ自動補正"))
            } else {
                None
            };
            (raw_cells.max(min_cells), note)
        }
        RoomKind::Toilet => {
            let min_cells = if subdivision == 1 { 2 } else { 6 }; // 1x2P or 1x1.5P(2x3)
            let note = if raw_cells < min_cells {
                Some(format!("トイレ最小={min_cells}マスへ自動補正"))
            } else {
                None
            };
            (raw_cells.max(min_cells), note)
        }
        RoomKind::Living | RoomKind::Bedroom | RoomKind::Kitchen => {
            let min_cells = 4 * min_scale;
            (raw_cells.max(min_cells), None)
        }
        _ => (raw_cells.max(min_scale), None),
    }
}

/// Stage 1: 敷地読み・面積バジェット・推奨外形グリッド候補を決定論計算する。
pub fn calculate_area_budget(
    doc: &ProjectDocument,
    args: &CalculateAreaBudgetArgs,
    config: &ValidationConfig,
) -> Result<AreaBudgetReport, String> {
    let effective_cfg = effective_config_for_brief(doc, config);
    let config = &effective_cfg;
    if !(1..=3).contains(&args.target_floors) {
        return Err(format!(
            "target_floors must be 1..=3, got {}",
            args.target_floors
        ));
    }
    if !matches!(args.subdivision, 1 | 2) {
        return Err(format!(
            "subdivision must be 1 or 2, got {}",
            args.subdivision
        ));
    }

    let base_pitch_mm = doc.building.module_grid.pitch_mm().0;
    if base_pitch_mm <= 0 {
        return Err("module_grid pitch must be positive".to_string());
    }
    let cell_mm = base_pitch_mm / args.subdivision as i64;
    let cell_area_m2 = (cell_mm as f64 / 1000.0).powi(2);

    let (approach_sides, primary_daylight_side, mut notes) = derive_site_orientations(doc);
    let (max_cols, max_rows, site_area_m2) = max_grid_in_site(doc, cell_mm);
    let max_building_area_m2 =
        site_area_m2 * (doc.site.regulations.building_coverage_limit_percent / 100.0);
    let max_total_floor_area_m2 =
        site_area_m2 * (doc.site.regulations.floor_area_ratio_limit_percent / 100.0);

    // 絶対高さチェック（北側斜線は Non-Goal、Stage 3 の SITE-005 で検証）
    let estimated_height_mm = args.target_floors as i64 * 2_900 + 1_500;
    let height_limit_warning = doc.site.regulations.max_height.and_then(|max_h| {
        if estimated_height_mm > max_h.0 {
            Some(format!(
                "標準階高目安 ({estimated_height_mm}mm) が絶対高さ制限 ({}mm) を超過する可能性があります。Flat屋根/緩勾配または階数調整を検討してください。",
                max_h.0
            ))
        } else {
            None
        }
    });

    if let Some(tsubo) = args.target_total_tsubo {
        let target_m2 = tsubo * 3.305785;
        if target_m2 > max_total_floor_area_m2 {
            notes.push(format!(
                "目標延床面積 ({target_m2:.1}m²) が容積率上限 ({max_total_floor_area_m2:.1}m²) を超過しています。"
            ));
        }
    }

    let max_building_cells = ((max_building_area_m2 / cell_area_m2).floor() as usize).max(16);
    let s = args.subdivision as usize;
    let stair_cells_base = if args.target_floors >= 2 {
        4 * s * s
    } else {
        0
    };

    let mut floor_budgets = Vec::new();
    let mut f1_full_grid: Option<(u16, u16)> = None;

    for fi in 1..=(args.target_floors as i32) {
        let floor_rooms: Vec<&RoomBudgetRequest> = args
            .desired_rooms
            .iter()
            .filter(|r| r.floor_index == fi)
            .collect();

        let mut req_cells = 0usize;
        let mut storage_cells = 0usize;
        let mut breakdown = Vec::new();
        for room in floor_rooms {
            let (c, note) = desired_room_cells(room, cell_mm, args.subdivision);
            req_cells += c;
            if room.kind == RoomKind::Storage {
                storage_cells += c;
            }
            breakdown.push(RoomCellBudget {
                name: room.name.clone(),
                kind: room.kind,
                min_cells: c,
                min_note: note,
            });
        }

        let stair_cells = stair_cells_base;
        let rec_storage_ratio = config.min_storage_ratio_percent.max(12) as f64 / 100.0;
        let min_rec_storage = ((req_cells as f64) * rec_storage_ratio).ceil() as usize;
        let recommended_storage_cells = min_rec_storage.saturating_sub(storage_cells);
        let core_cells = req_cells + stair_cells + recommended_storage_cells;
        let max_hall_pct = config.max_hallway_ratio_percent.max(10) as f64;
        let max_hallway_cells = ((core_cells as f64 * (max_hall_pct / 100.0))
            / (1.0 - max_hall_pct / 100.0))
            .floor() as usize;
        let estimated_total_cells =
            core_cells + max_hallway_cells.min(core_cells / 4).max(2 * s * s);

        let mut recommended_grids = Vec::new();
        let mut advice = Vec::new();

        // 1F は建ぺい率上限内に収める
        let cap_cols = max_cols;
        let cap_rows = max_rows;
        let (fit_cols, fit_rows) = if fi == 1 {
            let mut best = pick_best_rect_for_cells(estimated_total_cells, cap_cols, cap_rows);
            if (best.0 as usize) * (best.1 as usize) > max_building_cells {
                // 建ぺい率内に収まる最大の矩形を探す
                let side = (max_building_cells as f64).sqrt().floor() as u16;
                best = (side.clamp(4, cap_cols), side.clamp(4, cap_rows));
                advice.push(format!(
                    "1F 所要面積が建ぺい率上限 ({max_building_area_m2:.1}m² ≈ {max_building_cells}マス) に近いため総二階または2F移動を検討してください。"
                ));
            }
            f1_full_grid = Some(best);
            best
        } else {
            let (f1c, f1r) = f1_full_grid.unwrap_or((max_cols, max_rows));
            pick_best_rect_for_cells(estimated_total_cells, f1c, f1r)
        };

        if fi >= 2
            && let Some((f1c, f1r)) = f1_full_grid
        {
            let full_cap = (f1c as usize) * (f1r as usize);
            let full_surplus = full_cap as i64 - core_cells as i64;
            let full_surplus_pct = if full_cap > 0 {
                full_surplus as f64 * 100.0 / full_cap as f64
            } else {
                0.0
            };
            recommended_grids.push(GridCandidate {
                label: "総二階 (1Fと同外形)".to_string(),
                cols: f1c,
                rows: f1r,
                total_cells: full_cap,
                surplus_cells: full_surplus,
                surplus_ratio_percent: (full_surplus_pct * 10.0).round() / 10.0,
            });
            if full_surplus_pct > max_hall_pct {
                let p_cap = (fit_cols as usize) * (fit_rows as usize);
                let p_surplus = p_cap as i64 - core_cells as i64;
                let p_pct = if p_cap > 0 {
                    p_surplus as f64 * 100.0 / p_cap as f64
                } else {
                    0.0
                };
                recommended_grids.push(GridCandidate {
                    label: "部分二階 (推奨縮小)".to_string(),
                    cols: fit_cols,
                    rows: fit_rows,
                    total_cells: p_cap,
                    surplus_cells: p_surplus,
                    surplus_ratio_percent: (p_pct * 10.0).round() / 10.0,
                });
                advice.push(format!(
                    "{fi}F は居室＋収納＋階段で約 {core_cells} マス。総二階 ({f1c}x{f1r}={full_cap}マス) だと {full_surplus} マス ({full_surplus_pct:.1}%) 余るため、部分二階 ({fit_cols}x{fit_rows}={p_cap}マス) への縮小、または外周の屋外 '.'（バルコニー/吹抜）凹み・収納追加を検討してください。"
                ));
            }
        } else {
            let cap = (fit_cols as usize) * (fit_rows as usize);
            let surplus = cap as i64 - core_cells as i64;
            let pct = if cap > 0 {
                surplus as f64 * 100.0 / cap as f64
            } else {
                0.0
            };
            recommended_grids.push(GridCandidate {
                label: "推奨外形グリッド".to_string(),
                cols: fit_cols,
                rows: fit_rows,
                total_cells: cap,
                surplus_cells: surplus,
                surplus_ratio_percent: (pct * 10.0).round() / 10.0,
            });
        }

        floor_budgets.push(FloorBudget {
            floor_index: fi,
            required_room_cells: req_cells,
            stair_cells,
            recommended_storage_cells,
            max_hallway_cells,
            estimated_total_cells,
            recommended_grids,
            advice,
            room_cell_breakdown: breakdown,
        });
    }

    let total_estimated_cells: usize = floor_budgets
        .iter()
        .map(|fb| fb.estimated_total_cells)
        .sum();
    let (over_budget_warning, adjusted_target_cells) = if let Some(tsubo) = args.target_total_tsubo
    {
        let target_m2 = tsubo * 3.305785;
        let target_cells = (target_m2 / cell_area_m2).round().max(1.0) as usize;
        let diff = (total_estimated_cells as f64 - target_cells as f64).abs();
        if diff / (target_cells as f64) > 0.15 {
            notes.push(format!(
                "目標延床 ({tsubo:.1}坪 ≈ {target_cells}マス) と希望所要室合計 (約 {total_estimated_cells}マス) が 15% 超乖離しています。各室の畳数調整またはトレードオフ確認を推奨します。"
            ));
            (
                Some(format!(
                    "目標 {tsubo:.1}坪 ({target_cells}マス) vs 希望合計 {total_estimated_cells}マス"
                )),
                Some(target_cells),
            )
        } else {
            (None, Some(target_cells))
        }
    } else {
        (None, None)
    };

    Ok(AreaBudgetReport {
        derived_site: DerivedSiteInfo {
            approach_sides,
            primary_daylight_side,
            site_area_m2: (site_area_m2 * 100.0).round() / 100.0,
            max_building_area_m2: (max_building_area_m2 * 100.0).round() / 100.0,
            max_total_floor_area_m2: (max_total_floor_area_m2 * 100.0).round() / 100.0,
            max_building_grid: (max_cols, max_rows),
            cell_mm,
            height_limit_warning,
        },
        floor_budgets,
        target_floors: args.target_floors,
        subdivision: args.subdivision,
        max_hallway_ratio_percent: config.max_hallway_ratio_percent,
        notes,
        over_budget_warning,
        adjusted_target_cells,
    })
}
