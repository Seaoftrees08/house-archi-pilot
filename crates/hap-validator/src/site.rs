use hap_geometry::{abs_double_area, is_valid_simple_polygon, polygon_contains_polygon};
use hap_model::{Mm, Point2, Site};

use crate::diagnostic::{Diagnostic, Severity, ValidationReport};

/// Phase 1 単体でも呼び出せる敷地・配置・法規制検査の入力。
#[derive(Debug, Clone)]
pub struct SiteValidationInput<'a> {
    pub site: &'a Site,
    /// 建築面積対象となる建物外周ポリゴン（敷地座標系へ変換済み）
    pub building_footprints: &'a [Vec<Point2>],
    /// 建築面積の 2 倍値（mm²）。通常は最大階外周または投影外周の 2 倍面積。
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
    // 1_000_000 分率（ppm）の整数演算で 0.000001% 単位まで誤差なしで比較
    const SCALE: i128 = 1_000_000;
    let scaled_limit = (limit_percent * SCALE as f64).round() as i128;
    subject_double.saturating_mul(100 * SCALE) > site_double.saturating_mul(scaled_limit)
}

/// `SITE-001` 〜 `SITE-005` の敷地・配置・法規制チェックを実行する。
pub fn validate_site_constraints(input: &SiteValidationInput<'_>) -> ValidationReport {
    let mut report = ValidationReport::default();
    let site = input.site;

    // スカラー制約（真北方位角 [0, 360) など）
    if let Err(err) = site.validate_scalars() {
        report.diagnostics.push(Diagnostic {
            rule_id: "SITE-001".to_string(),
            severity: Severity::Error,
            floor_id: None,
            target_ids: vec!["site".to_string()],
            location: site.boundary.first().copied(),
            message: err.to_string(),
            expected: Some("0.0 <= north_azimuth_deg < 360.0 and valid regulations".to_string()),
            actual: Some(format!("{}", site.north_azimuth_deg)),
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

        if let Some(slant) = &site.regulations.north_slant {
            // 敷地最北端 Y と建物最北端 Y の最小水平離隔から簡易北側斜線上限を算出
            let site_max_y = site.boundary.iter().map(|p| p.y.0).max().unwrap_or(0);
            let building_max_y = input
                .building_footprints
                .iter()
                .flat_map(|fp| fp.iter())
                .map(|p| p.y.0)
                .max();
            if let Some(b_max_y) = building_max_y {
                let setback_dist_mm = (site_max_y - b_max_y).max(0) as f64;
                let slant_limit_mm =
                    slant.setback_height.0 as f64 + setback_dist_mm * slant.slope_ratio;
                if (elev.0 as f64) > slant_limit_mm {
                    report.diagnostics.push(Diagnostic {
                        rule_id: "SITE-005".to_string(),
                        severity: Severity::Error,
                        floor_id: None,
                        target_ids: vec!["site.regulations.north_slant".to_string()],
                        location: Some(Point2::new(0, b_max_y)),
                        message: "北側斜線制限を超過しています".to_string(),
                        expected: Some(format!("<= {slant_limit_mm:.1}mm")),
                        actual: Some(format!("{}mm", elev.0)),
                    });
                }
            }
        }
    }

    report
}
