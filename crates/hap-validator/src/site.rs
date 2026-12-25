use hap_geometry::{
    abs_double_area, compute_building_legal_areas, compute_floor_legal_areas,
    is_valid_simple_polygon, polygon_contains_polygon, signed_double_area,
};
use hap_model::{Mm, Point2, ProjectDocument, SQM_PER_TSUBO, Site};
use serde::{Deserialize, Serialize};

use crate::diagnostic::{Diagnostic, Severity, ValidationReport};

/// 階別坪数内訳エントリ（`StatusBar` 法規比率バー用）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FloorTsuboEntry {
    pub floor_name: String,
    pub tsubo: f64,
}

/// 建ぺい率・容積率・階別坪数サマリ（`SITE-003/004` と共通算出）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SiteRatioSummary {
    pub building_coverage_percent: f64,
    pub building_coverage_limit_percent: f64,
    pub floor_area_ratio_percent: f64,
    pub floor_area_ratio_limit_percent: f64,
    pub floor_tsubo_breakdown: Vec<FloorTsuboEntry>,
}

/// 建築基準法準拠の建ぺい率・容積率・階別坪数サマリを算出する。
pub fn compute_site_ratio_summary(doc: &ProjectDocument) -> SiteRatioSummary {
    let legal = compute_building_legal_areas(doc);
    let mut floors: Vec<_> = doc.building.floors.iter().collect();
    floors.sort_by_key(|f| f.floor_index);
    let floor_tsubo_breakdown = floors
        .into_iter()
        .map(|f| {
            let fl = compute_floor_legal_areas(f);
            FloorTsuboEntry {
                floor_name: f.name.clone(),
                tsubo: fl.legal_floor_area_m2 / SQM_PER_TSUBO,
            }
        })
        .collect();
    SiteRatioSummary {
        building_coverage_percent: legal.building_coverage_percent,
        building_coverage_limit_percent: doc.site.regulations.building_coverage_limit_percent,
        floor_area_ratio_percent: legal.floor_area_ratio_percent,
        floor_area_ratio_limit_percent: doc.site.regulations.floor_area_ratio_limit_percent,
        floor_tsubo_breakdown,
    }
}

/// Phase 1 単体でも呼び出せる敷地・配置・法規制検査の入力。
#[derive(Debug, Clone)]
pub struct SiteValidationInput<'a> {
    pub site: &'a Site,
    /// 建築面積対象となる建物外周ポリゴン（敷地座標系へ変換済み）
    pub building_footprints: &'a [Vec<Point2>],
    /// 建築面積の 2 倍値（mm²）。通常は全階投影面積または最大階面積の 2 倍。
    pub building_area_double_mm2: i128,
    /// 延床面積（吹抜等除外後）の 2 倍値（mm²）。
    pub total_floor_area_double_mm2: i128,
    /// 建物の最高高さ（GL 基準、mm）。
    pub max_building_elevation: Option<Mm>,
}

/// 割合上限（例: 60.0%）に対し `subject_double * 100 > site_double * limit_percent` を
/// `+1mm²`（倍面積 `+2`）の誤差もなく高精度に判定する。
fn exceeds_percent_limit(subject_double: i128, site_double: i128, limit_percent: f64) -> bool {
    if site_double <= 0 || !limit_percent.is_finite() || limit_percent < 0.0 {
        return true;
    }
    const SCALE: i128 = 1_000_000;
    let scaled_limit = (limit_percent * SCALE as f64).round() as i128;
    subject_double.saturating_mul(100 * SCALE) > site_double.saturating_mul(scaled_limit)
}

/// 建物頂点から真北方向（敷地外向き辺のみ対象）および敷地凹頂点から真南方向（建物外向き北辺のみ対象）の
/// レイ交差により、建物〜敷地境界間の最小北側離隔距離を算出する。
fn min_north_setback_distance(
    site_boundary: &[Point2],
    footprints: &[Vec<Point2>],
    north_azimuth_deg: f64,
) -> Option<f64> {
    if site_boundary.len() < 3 || footprints.is_empty() {
        return None;
    }
    let rad = north_azimuth_deg.to_radians();
    let dx = rad.sin();
    let dy = rad.cos();
    let site_orient_sign = if signed_double_area(site_boundary) >= 0 {
        1.0
    } else {
        -1.0
    };

    let mut min_dist: Option<f64> = None;

    // 1. 建物各頂点から +north_dir 方向へレイを飛ばし、敷地内部から外へ抜ける北側辺（outward_dot > 0）との交点を探索
    for fp in footprints {
        for &p in fp {
            let px = p.x.0 as f64;
            let py = p.y.0 as f64;
            let mut best_t: Option<f64> = None;

            for i in 0..site_boundary.len() {
                let a = site_boundary[i];
                let b = site_boundary[(i + 1) % site_boundary.len()];
                let ax = a.x.0 as f64;
                let ay = a.y.0 as f64;
                let sx = (b.x.0 - a.x.0) as f64;
                let sy = (b.y.0 - a.y.0) as f64;

                let det = dx * (-sy) - dy * (-sx);
                let outward_dot = -det * site_orient_sign;
                if outward_dot <= 1e-12 {
                    continue;
                }
                let rhs_x = ax - px;
                let rhs_y = ay - py;
                let t = (rhs_x * (-sy) - rhs_y * (-sx)) / det;
                let u = (dx * rhs_y - dy * rhs_x) / det;

                if t >= -1e-6 && (-1e-6..=1.0 + 1e-6).contains(&u) {
                    let t_clamped = t.max(0.0);
                    best_t = Some(match best_t {
                        Some(prev) => prev.min(t_clamped),
                        None => t_clamped,
                    });
                }
            }

            if let Some(t) = best_t {
                min_dist = Some(match min_dist {
                    Some(prev) => prev.min(t),
                    None => t,
                });
            }
        }
    }

    // 2. 凹敷地の北側突き出し頂点から -north_dir 方向へレイを飛ばし、建物外向き北辺との交点を探索
    for fp in footprints {
        if fp.len() < 3 {
            continue;
        }
        let fp_orient_sign = if signed_double_area(fp) >= 0 {
            1.0
        } else {
            -1.0
        };
        for &sv in site_boundary {
            let vx = sv.x.0 as f64;
            let vy = sv.y.0 as f64;

            for i in 0..fp.len() {
                let a = fp[i];
                let b = fp[(i + 1) % fp.len()];
                let ax = a.x.0 as f64;
                let ay = a.y.0 as f64;
                let sx = (b.x.0 - a.x.0) as f64;
                let sy = (b.y.0 - a.y.0) as f64;

                let det = (-dx) * (-sy) - (-dy) * (-sx);
                let outward_north_dot = det * fp_orient_sign;
                if outward_north_dot <= 1e-12 {
                    continue;
                }
                let rhs_x = ax - vx;
                let rhs_y = ay - vy;
                let t = (rhs_x * (-sy) - rhs_y * (-sx)) / det;
                let u = ((-dx) * rhs_y - (-dy) * rhs_x) / det;

                if t >= -1e-6 && (-1e-6..=1.0 + 1e-6).contains(&u) {
                    let t_clamped = t.max(0.0);
                    min_dist = Some(match min_dist {
                        Some(prev) => prev.min(t_clamped),
                        None => t_clamped,
                    });
                }
            }
        }
    }

    min_dist
}

/// `SITE-001` 〜 `SITE-005` の敷地・配置・法規制チェックを実行する。
pub fn validate_site_constraints(input: &SiteValidationInput<'_>) -> ValidationReport {
    let mut report = ValidationReport::default();
    let site = input.site;

    // スカラー制約（真北方位角 [0, 360)、斜線制限パラメータ、接道インデックス等）
    if let Err(err) = site.validate_scalars() {
        report.diagnostics.push(Diagnostic {
            rule_id: "SITE-001".to_string(),
            severity: Severity::Error,
            floor_id: None,
            target_ids: vec!["site".to_string()],
            location: site.boundary.first().copied(),
            message: err.to_string(),
            expected: Some(
                "valid site scalars (azimuth in [0, 360), positive limits, valid road edges)"
                    .to_string(),
            ),
            actual: Some(err.to_string()),
        });
    }

    // SITE-001: 敷地ポリゴン妥当性
    let site_valid = is_valid_simple_polygon(&site.boundary);
    if !site_valid {
        report.diagnostics.push(Diagnostic {
            rule_id: "SITE-001".to_string(),
            severity: Severity::Error,
            floor_id: None,
            target_ids: vec!["site.boundary".to_string()],
            location: site.boundary.first().copied(),
            message: "敷地ポリゴンが不正です（頂点3未満、面積0、または自己交差あり）".to_string(),
            expected: Some("valid simple polygon with >= 3 vertices".to_string()),
            actual: Some(format!("vertices={}", site.boundary.len())),
        });
        return report;
    }

    let site_double_area = abs_double_area(&site.boundary);

    // SITE-002: 建物外周の敷地内包
    for (idx, footprint) in input.building_footprints.iter().enumerate() {
        if !polygon_contains_polygon(&site.boundary, footprint) {
            report.diagnostics.push(Diagnostic {
                rule_id: "SITE-002".to_string(),
                severity: Severity::Error,
                floor_id: None,
                target_ids: vec![format!("building_footprint[{idx}]")],
                location: footprint.first().copied(),
                message: "建物外周が敷地境界をはみ出しています".to_string(),
                expected: Some("footprint contained within site boundary".to_string()),
                actual: Some("outside site boundary".to_string()),
            });
        }
    }

    // SITE-003: 建ぺい率チェック
    let coverage_limit = site.regulations.building_coverage_limit_percent;
    if exceeds_percent_limit(
        input.building_area_double_mm2,
        site_double_area,
        coverage_limit,
    ) {
        let actual_pct =
            (input.building_area_double_mm2 as f64) / (site_double_area as f64) * 100.0;
        report.diagnostics.push(Diagnostic {
            rule_id: "SITE-003".to_string(),
            severity: Severity::Error,
            floor_id: None,
            target_ids: vec!["site.regulations.building_coverage".to_string()],
            location: site.boundary.first().copied(),
            message: format!("建ぺい率上限 ({coverage_limit:.2}%) を超過しています"),
            expected: Some(format!("<= {coverage_limit:.2}%")),
            actual: Some(format!("{actual_pct:.4}%")),
        });
    }

    // SITE-004: 容積率チェック
    let far_limit = site.regulations.floor_area_ratio_limit_percent;
    if exceeds_percent_limit(
        input.total_floor_area_double_mm2,
        site_double_area,
        far_limit,
    ) {
        let actual_pct =
            (input.total_floor_area_double_mm2 as f64) / (site_double_area as f64) * 100.0;
        report.diagnostics.push(Diagnostic {
            rule_id: "SITE-004".to_string(),
            severity: Severity::Error,
            floor_id: None,
            target_ids: vec!["site.regulations.floor_area_ratio".to_string()],
            location: site.boundary.first().copied(),
            message: format!("容積率上限 ({far_limit:.2}%) を超過しています"),
            expected: Some(format!("<= {far_limit:.2}%")),
            actual: Some(format!("{actual_pct:.4}%")),
        });
    }

    // SITE-005: 絶対高さ・簡易斜線制限
    if let Some(elev) = input.max_building_elevation {
        if let Some(max_h) = site.regulations.max_height
            && elev > max_h
        {
            report.diagnostics.push(Diagnostic {
                rule_id: "SITE-005".to_string(),
                severity: Severity::Error,
                floor_id: None,
                target_ids: vec!["roof.ridge_elevation".to_string()],
                location: site.boundary.first().copied(),
                message: format!("絶対高さ制限 ({}mm) を超過しています", max_h.0),
                expected: Some(format!("<= {}mm", max_h.0)),
                actual: Some(format!("{}mm", elev.0)),
            });
        }

        if let Some(slant) = &site.regulations.north_slant
            && slant.slope_ratio.is_finite()
            && slant.slope_ratio > 0.0
            && slant.setback_height.0 >= 0
            && let Some(setback_dist_mm) = min_north_setback_distance(
                &site.boundary,
                input.building_footprints,
                site.north_azimuth_deg,
            )
        {
            let slant_limit_mm =
                slant.setback_height.0 as f64 + setback_dist_mm * slant.slope_ratio;
            if (elev.0 as f64) > slant_limit_mm {
                report.diagnostics.push(Diagnostic {
                    rule_id: "SITE-005".to_string(),
                    severity: Severity::Error,
                    floor_id: None,
                    target_ids: vec!["site.regulations.north_slant".to_string()],
                    location: site.boundary.first().copied(),
                    message: "北側斜線制限を超過しています".to_string(),
                    expected: Some(format!("<= {slant_limit_mm:.1}mm")),
                    actual: Some(format!("{}mm", elev.0)),
                });
            }
        }
    }

    report
}
