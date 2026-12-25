use hap_geometry::{abs_double_area, analyze_balcony_legal, is_valid_simple_polygon};
use hap_model::{OpeningKind, ProjectDocument, Room, RoomKind, SQM_PER_TSUBO, WallRole};

use crate::diagnostic::{Diagnostic, Severity, ValidationReport};
use crate::plan_quality::opening_overlaps_edge;

fn is_window_kind(kind: OpeningKind) -> bool {
    matches!(kind, OpeningKind::Window | OpeningKind::FixedWindow)
}

/// 部屋ポリゴンの最大内接軸平行矩形 `(short_mm, long_mm)` を簡易グリッド走査（100mm刻み相当）で決定論算出する。
pub fn room_largest_inscribed_rect_mm(room: &Room) -> (i64, i64) {
    if !is_valid_simple_polygon(&room.polygon) {
        return (0, 0);
    }
    let min_x = room.polygon.iter().map(|p| p.x.0).min().unwrap_or(0);
    let max_x = room.polygon.iter().map(|p| p.x.0).max().unwrap_or(0);
    let min_y = room.polygon.iter().map(|p| p.y.0).min().unwrap_or(0);
    let max_y = room.polygon.iter().map(|p| p.y.0).max().unwrap_or(0);
    let span_x = (max_x - min_x).max(0);
    let span_y = (max_y - min_y).max(0);
    if span_x == 0 || span_y == 0 {
        return (0, 0);
    }

    // 4頂点軸平行矩形は高速パス
    if room.polygon.len() == 4
        && (abs_double_area(&room.polygon) - (span_x as i128 * span_y as i128 * 2)).abs() <= 2
    {
        return (span_x.min(span_y), span_x.max(span_y));
    }

    let step = (span_x.max(span_y) / 24).clamp(100, 455);
    let cols = ((span_x + step - 1) / step).max(1) as usize;
    let rows = ((span_y + step - 1) / step).max(1) as usize;
    let mut occ = vec![false; cols * rows];
    for r in 0..rows {
        let cy = min_y + (r as i64) * step + step / 2;
        for c in 0..cols {
            let cx = min_x + (c as i64) * step + step / 2;
            occ[r * cols + c] = hap_geometry::point_in_polygon_inclusive(
                hap_model::Point2::new(cx, cy),
                &room.polygon,
            );
        }
    }

    let mut heights = vec![0usize; cols];
    let mut best_area = 0i128;
    let mut best_short = 0i64;
    let mut best_long = 0i64;
    for r in 0..rows {
        for c in 0..cols {
            heights[c] = if occ[r * cols + c] { heights[c] + 1 } else { 0 };
        }
        let mut stack: Vec<(usize, usize)> = Vec::new();
        for (c, &h) in heights.iter().chain(std::iter::once(&0)).enumerate() {
            let mut start = c;
            while let Some(&(sc, sh)) = stack.last() {
                if sh > h {
                    stack.pop();
                    let w_mm = ((c - sc) as i64) * step;
                    let h_mm = (sh as i64) * step;
                    let area = (w_mm as i128) * (h_mm as i128);
                    if area > best_area {
                        best_area = area;
                        best_short = w_mm.min(h_mm);
                        best_long = w_mm.max(h_mm);
                    }
                    start = sc;
                } else {
                    break;
                }
            }
            if h > 0 {
                stack.push((start, h));
            }
        }
    }
    (best_short, best_long)
}

fn extract_target_tsubo_from_brief(doc: &ProjectDocument) -> Option<f64> {
    let brief = doc.design_brief.as_ref()?;
    for item in brief
        .must_haves
        .iter()
        .chain(std::iter::once(&brief.tradeoff_summary))
    {
        // 例: "延床32坪", "30坪", "35.5坪"
        let bytes = item.as_bytes();
        let chars: Vec<char> = item.chars().collect();
        let _ = bytes;
        for (idx, &ch) in chars.iter().enumerate() {
            if ch == '坪' {
                let mut start = idx;
                while start > 0 && (chars[start - 1].is_ascii_digit() || chars[start - 1] == '.') {
                    start -= 1;
                }
                if start < idx {
                    let s: String = chars[start..idx].iter().collect();
                    if let Ok(val) = s.parse::<f64>()
                        && (10.0..=150.0).contains(&val)
                    {
                        return Some(val);
                    }
                }
            }
        }
    }
    None
}

/// 建築法規・バランス 6 ルール（`LAW-001`, `LAW-002`, `PLAN-006`〜`PLAN-009`）を実行する。
pub fn validate_laws_and_balance(doc: &ProjectDocument, report: &mut ValidationReport) {
    let mut floors: Vec<_> = doc.building.floors.iter().collect();
    floors.sort_by_key(|f| f.floor_index);

    for floor in &floors {
        let mut interior_area_m2 = 0.0_f64;
        let mut balcony_total_m2 = 0.0_f64;
        for r in &floor.rooms {
            if !is_valid_simple_polygon(&r.polygon) {
                continue;
            }
            let a_m2 = abs_double_area(&r.polygon) as f64 / 2_000_000.0;
            if r.kind == RoomKind::Balcony {
                balcony_total_m2 += a_m2;
                let info = analyze_balcony_legal(floor, r);
                if info.is_inner_balcony || info.projection_mm > 1_000 || info.projection_mm > 2_000
                {
                    report.diagnostics.push(Diagnostic {
                        rule_id: "LAW-001".to_string(),
                        severity: Severity::Warning,
                        floor_id: Some(floor.id),
                        target_ids: vec![r.id.to_string()],
                        location: r.polygon.first().copied(),
                        message: if info.is_inner_balcony {
                            format!(
                                "バルコニー '{}' は三方壁囲い（インナーバルコニー相当）のため、建築面積・延床面積とも全面積({:.1}m²)を算入します",
                                r.name, info.raw_area_m2
                            )
                        } else {
                            format!(
                                "バルコニー '{}' は出幅 {}mm のため、建築面積 +{:.2}m²（1m控除）・延床面積 +{:.2}m²（2m控除）を算入します",
                                r.name,
                                info.projection_mm,
                                info.building_taxable_m2,
                                info.floor_taxable_m2
                            )
                        },
                        expected: Some("open balcony <= 1000mm (or <= 2000mm for FAR)".to_string()),
                        actual: Some(format!("proj={}mm, area={:.2}m2", info.projection_mm, info.raw_area_m2)),
                    });
                }
            } else if !r.is_void && r.kind != RoomKind::Void {
                interior_area_m2 += a_m2;
            }
        }

        // LAW-001: 過大バルコニー（4.5畳≒7.45m²超 または 所属階非吹抜室内面積の25%超）
        if balcony_total_m2 > 4.5 * 1.6562
            || (interior_area_m2 > 0.0 && balcony_total_m2 > interior_area_m2 * 0.25)
        {
            report.diagnostics.push(Diagnostic {
                rule_id: "LAW-001".to_string(),
                severity: Severity::Warning,
                floor_id: Some(floor.id),
                target_ids: vec![floor.id.to_string()],
                location: None,
                message: format!(
                    "階 '{}' のバルコニー合計面積 ({:.1}m²) が過大です（4.5畳超または室内面積の25%超）",
                    floor.name, balcony_total_m2
                ),
                expected: Some("<= 4.5 tatami and <= 25% of floor interior area".to_string()),
                actual: Some(format!("{balcony_total_m2:.1}m2")),
            });
        }

        // LAW-002: 居室採光面積 1/7 簡易目安（採光補正係数=1.0簡易目安 + 換気1/20注記）
        for r in &floor.rooms {
            if !matches!(r.kind, RoomKind::Living | RoomKind::Bedroom)
                || !is_valid_simple_polygon(&r.polygon)
            {
                continue;
            }
            let room_m2 = abs_double_area(&r.polygon) as f64 / 2_000_000.0;
            let mut window_m2 = 0.0_f64;
            let mut openable_m2 = 0.0_f64;
            for w in &floor.walls {
                if w.role != WallRole::Exterior {
                    continue;
                }
                for o in &floor.openings {
                    if o.wall_id != w.id || !is_window_kind(o.kind) {
                        continue;
                    }
                    let overlaps = (0..r.polygon.len()).any(|ei| {
                        opening_overlaps_edge(
                            w,
                            o,
                            r.polygon[ei],
                            r.polygon[(ei + 1) % r.polygon.len()],
                            100.0,
                        )
                    });
                    if overlaps {
                        let a = (o.width.0 as f64 / 1000.0) * (o.height.0 as f64 / 1000.0);
                        window_m2 += a;
                        if o.kind == OpeningKind::Window {
                            openable_m2 += a * 0.5;
                        }
                    }
                }
            }
            let required_light = room_m2 / 7.0;
            if window_m2 + 1e-6 < required_light {
                let vent_note = if openable_m2 + 1e-6 < room_m2 / 20.0 {
                    format!(
                        "（開放可能窓の換気目安1/20={:.2}m²も確認要）",
                        room_m2 / 20.0
                    )
                } else {
                    String::new()
                };
                report.diagnostics.push(Diagnostic {
                    rule_id: "LAW-002".to_string(),
                    severity: Severity::Warning,
                    floor_id: Some(floor.id),
                    target_ids: vec![r.id.to_string()],
                    location: r.polygon.first().copied(),
                    message: format!(
                        "居室 '{}' の窓面積 ({window_m2:.2}m²) が床面積の1/7目安 ({required_light:.2}m²) 未満です{vent_note}。※採光補正係数=1.0の簡易目安のため、隣地離隔・用途地域等を含む正式計算は住宅会社にて確認してください。",
                        r.name
                    ),
                    expected: Some(format!(">= {required_light:.2}m2 (1/7 simplified)")),
                    actual: Some(format!("{window_m2:.2}m2")),
                });
            }
        }

        // PLAN-006: 子ども部屋など同種複数個室の面積公平性（主寝室を除く Bedroom >= 2）
        let child_bedrooms: Vec<(&Room, f64)> = floor
            .rooms
            .iter()
            .filter(|r| {
                r.kind == RoomKind::Bedroom
                    && !r.name.contains("主寝室")
                    && is_valid_simple_polygon(&r.polygon)
            })
            .map(|r| (r, abs_double_area(&r.polygon) as f64 / 2_000_000.0))
            .collect();
        if child_bedrooms.len() >= 2 {
            let min_a = child_bedrooms
                .iter()
                .map(|(_, a)| *a)
                .fold(f64::INFINITY, f64::min);
            let max_a = child_bedrooms
                .iter()
                .map(|(_, a)| *a)
                .fold(0.0_f64, f64::max);
            let diff_m2 = max_a - min_a;
            if diff_m2 > 1.5 * 1.6562 && min_a > 0.0 && (diff_m2 / min_a) > 0.20 {
                report.diagnostics.push(Diagnostic {
                    rule_id: "PLAN-006".to_string(),
                    severity: Severity::Warning,
                    floor_id: Some(floor.id),
                    target_ids: child_bedrooms.iter().map(|(r, _)| r.id.to_string()).collect(),
                    location: None,
                    message: format!(
                        "階 '{}' の複数個室（主寝室除く）で面積差が {:.1}畳（{:.0}%）あり不公平感が生じる恐れがあります",
                        floor.name,
                        diff_m2 / 1.6562,
                        (diff_m2 / min_a) * 100.0
                    ),
                    expected: Some("area gap <= 1.5 tatami or <= 20%".to_string()),
                    actual: Some(format!("{:.1} tatami ({:.0}%)", diff_m2 / 1.6562, (diff_m2 / min_a) * 100.0)),
                });
            }
        }

        // PLAN-009: 居室の最大内接矩形クリアランス（純幾何判定）
        for r in &floor.rooms {
            if !is_valid_simple_polygon(&r.polygon) {
                continue;
            }
            let a_tatami = (abs_double_area(&r.polygon) as f64 / 2_000_000.0) / 1.6562;
            let req = match r.kind {
                RoomKind::Living if a_tatami >= 12.0 => Some((2_730, 3_640)),
                RoomKind::Bedroom if r.name.contains("主寝室") || a_tatami >= 7.5 => {
                    Some((2_730, 2_730))
                }
                RoomKind::Bedroom => Some((1_820, 2_730)),
                _ => None,
            };
            if let Some((req_short, req_long)) = req {
                let (s_mm, l_mm) = room_largest_inscribed_rect_mm(r);
                if s_mm < req_short || l_mm < req_long {
                    report.diagnostics.push(Diagnostic {
                        rule_id: "PLAN-009".to_string(),
                        severity: Severity::Warning,
                        floor_id: Some(floor.id),
                        target_ids: vec![r.id.to_string()],
                        location: r.polygon.first().copied(),
                        message: format!(
                            "居室 '{}' の最大内接矩形 ({s_mm}×{l_mm}mm) が推奨クリアランス ({req_short}×{req_long}mm) 未満です",
                            r.name
                        ),
                        expected: Some(format!(">= {req_short}x{req_long}mm")),
                        actual: Some(format!("{s_mm}x{l_mm}mm")),
                    });
                }
            }
        }
    }

    // PLAN-007: 目標延床坪数との大幅乖離（±15% または ±3.0坪 超）
    if let Some(target_tsubo) = extract_target_tsubo_from_brief(doc) {
        let legal_total_m2 = hap_geometry::compute_building_legal_areas(doc).total_floor_area_m2;
        let actual_tsubo = legal_total_m2 / SQM_PER_TSUBO;
        let diff = (actual_tsubo - target_tsubo).abs();
        if diff > 3.0 || (target_tsubo > 0.0 && diff / target_tsubo > 0.15) {
            report.diagnostics.push(Diagnostic {
                rule_id: "PLAN-007".to_string(),
                severity: Severity::Warning,
                floor_id: None,
                target_ids: vec!["building.target_tsubo".to_string()],
                location: None,
                message: format!(
                    "実測延床面積 ({actual_tsubo:.1}坪) が目標坪数 ({target_tsubo:.1}坪) から {:.1}坪乖離しています",
                    actual_tsubo - target_tsubo
                ),
                expected: Some(format!("{target_tsubo:.1} tsubo ±15% / ±3.0")),
                actual: Some(format!("{actual_tsubo:.1} tsubo")),
            });
        }
    }

    // PLAN-008: 2F以上の水回り直下（LDK / 寝室上）排水音・配管リスク
    for pair in floors.windows(2) {
        let lower = pair[0];
        let upper = pair[1];
        for u_room in &upper.rooms {
            if !matches!(
                u_room.kind,
                RoomKind::Toilet | RoomKind::Bathroom | RoomKind::Washroom
            ) || !is_valid_simple_polygon(&u_room.polygon)
            {
                continue;
            }
            for l_room in &lower.rooms {
                if !matches!(l_room.kind, RoomKind::Living | RoomKind::Bedroom)
                    || !is_valid_simple_polygon(&l_room.polygon)
                {
                    continue;
                }
                if hap_geometry::polygon_overlap_area_m2(&u_room.polygon, &l_room.polygon)
                    >= 0.25 - 1e-6
                {
                    report.diagnostics.push(Diagnostic {
                        rule_id: "PLAN-008".to_string(),
                        severity: Severity::Warning,
                        floor_id: Some(upper.id),
                        target_ids: vec![u_room.id.to_string(), l_room.id.to_string()],
                        location: u_room.polygon.first().copied(),
                        message: format!(
                            "上階 '{}' の水回り '{}' が下階 '{}' の '{}' の真上に配置されています（排水音・配管リスク）",
                            upper.name, u_room.name, lower.name, l_room.name
                        ),
                        expected: Some("wet rooms stacked above wet/storage/hallway".to_string()),
                        actual: Some("overlaps lower habitable room".to_string()),
                    });
                }
            }
        }
    }
}
