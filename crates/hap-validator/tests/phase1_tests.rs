use hap_geometry::abs_double_area;
use hap_model::{Mm, Point2, RoadEdge, Site, SiteRegulations, SlantLimit};
use hap_validator::{SiteValidationInput, validate_site_constraints};

fn base_site() -> Site {
    Site {
        // 10m x 10m = 100 m2
        boundary: vec![
            Point2::new(0, 0),
            Point2::new(10_000, 0),
            Point2::new(10_000, 10_000),
            Point2::new(0, 10_000),
        ],
        north_azimuth_deg: 0.0,
        road_edges: vec![RoadEdge {
            edge_index: 0,
            width: Mm(6_000),
            setback_required: false,
        }],
        regulations: SiteRegulations {
            building_coverage_limit_percent: 60.0,
            floor_area_ratio_limit_percent: 200.0,
            max_height: Some(Mm(10_000)),
            north_slant: None,
        },
    }
}

#[test]
fn t_g02_bowtie_site_triggers_site_001() {
    let mut site = base_site();
    site.boundary = vec![
        Point2::new(0, 0),
        Point2::new(10_000, 10_000),
        Point2::new(10_000, 0),
        Point2::new(0, 10_000),
    ];
    let report = validate_site_constraints(&SiteValidationInput {
        site: &site,
        building_footprints: &[],
        building_area_double_mm2: 0,
        total_floor_area_double_mm2: 0,
        max_building_elevation: None,
    });
    assert!(report.has_errors());
    assert!(report.has_rule("SITE-001"));
}

#[test]
fn t_g03_coverage_far_and_1mm_out_of_bounds() {
    let site = base_site();
    // 60.0 m2 (6000mm x 10000mm) -> 建ぺい率ちょうど 60% でパス
    let exact_60pct = vec![
        Point2::new(0, 0),
        Point2::new(6_000, 0),
        Point2::new(6_000, 10_000),
        Point2::new(0, 10_000),
    ];
    let exact_double = abs_double_area(&exact_60pct);
    let report_ok = validate_site_constraints(&SiteValidationInput {
        site: &site,
        building_footprints: std::slice::from_ref(&exact_60pct),
        building_area_double_mm2: exact_double,
        total_floor_area_double_mm2: 2 * exact_double, // 120 m2 = 120% <= 200%
        max_building_elevation: Some(Mm(9_000)),
    });
    assert!(!report_ok.has_errors());

    // +1 mm2 (倍面積 +2) で SITE-003 エラー
    let report_cov_err = validate_site_constraints(&SiteValidationInput {
        site: &site,
        building_footprints: std::slice::from_ref(&exact_60pct),
        building_area_double_mm2: exact_double + 2,
        total_floor_area_double_mm2: exact_double,
        max_building_elevation: Some(Mm(9_000)),
    });
    assert!(report_cov_err.has_rule("SITE-003"));

    // 敷地外へ 1mm はみ出す外周で SITE-002 エラー
    let out_1mm = vec![
        Point2::new(0, 0),
        Point2::new(10_001, 0),
        Point2::new(10_001, 5_000),
        Point2::new(0, 5_000),
    ];
    let report_oob = validate_site_constraints(&SiteValidationInput {
        site: &site,
        building_footprints: &[out_1mm],
        building_area_double_mm2: 100_010_000,
        total_floor_area_double_mm2: 100_010_000,
        max_building_elevation: Some(Mm(9_000)),
    });
    assert!(report_oob.has_rule("SITE-002"));

    // 容積率超過で SITE-004 エラー (200% = 200 m2 -> double 400_000_000 mm2)
    let report_far = validate_site_constraints(&SiteValidationInput {
        site: &site,
        building_footprints: &[exact_60pct],
        building_area_double_mm2: exact_double,
        total_floor_area_double_mm2: 400_000_002,
        max_building_elevation: Some(Mm(9_000)),
    });
    assert!(report_far.has_rule("SITE-004"));
}

#[test]
fn t_g04_height_limit_and_north_slant() {
    let mut site = base_site();
    site.regulations.north_slant = Some(SlantLimit {
        setback_height: Mm(5_000),
        slope_ratio: 1.25,
    });
    let footprint = vec![
        Point2::new(1_000, 1_000),
        Point2::new(7_000, 1_000),
        Point2::new(7_000, 6_000),
        Point2::new(1_000, 6_000),
    ];
    // 北側離隔 = 10_000 - 6_000 = 4_000mm -> 5_000 + 4_000 * 1.25 = 10_000mm
    let report_pass = validate_site_constraints(&SiteValidationInput {
        site: &site,
        building_footprints: std::slice::from_ref(&footprint),
        building_area_double_mm2: abs_double_area(&footprint),
        total_floor_area_double_mm2: abs_double_area(&footprint),
        max_building_elevation: Some(Mm(10_000)),
    });
    assert!(!report_pass.has_errors());

    let report_fail = validate_site_constraints(&SiteValidationInput {
        site: &site,
        building_footprints: std::slice::from_ref(&footprint),
        building_area_double_mm2: abs_double_area(&footprint),
        total_floor_area_double_mm2: abs_double_area(&footprint),
        max_building_elevation: Some(Mm(10_001)),
    });
    assert!(report_fail.has_rule("SITE-005"));

    // max_height を引き上げ、北側斜線制限のみを独立検証（10_000mm パス vs 10_001mm エラー）
    site.regulations.max_height = Some(Mm(20_000));
    let slant_only_pass = validate_site_constraints(&SiteValidationInput {
        site: &site,
        building_footprints: std::slice::from_ref(&footprint),
        building_area_double_mm2: abs_double_area(&footprint),
        total_floor_area_double_mm2: abs_double_area(&footprint),
        max_building_elevation: Some(Mm(10_000)),
    });
    assert!(!slant_only_pass.has_errors());

    let slant_only_fail = validate_site_constraints(&SiteValidationInput {
        site: &site,
        building_footprints: &[footprint],
        building_area_double_mm2: 60_000_000,
        total_floor_area_double_mm2: 60_000_000,
        max_building_elevation: Some(Mm(10_001)),
    });
    assert!(slant_only_fail.has_rule("SITE-005"));

    // レビュー反例: 南側敷地境界 (y=0) に接する建物で北側離隔が 0mm と誤判定されず 4000mm としてパスすること
    let south_touching_fp = vec![
        Point2::new(0, 0),
        Point2::new(6_000, 0),
        Point2::new(6_000, 6_000),
        Point2::new(0, 6_000),
    ];
    let south_touch_pass = validate_site_constraints(&SiteValidationInput {
        site: &site,
        building_footprints: std::slice::from_ref(&south_touching_fp),
        building_area_double_mm2: abs_double_area(&south_touching_fp),
        total_floor_area_double_mm2: abs_double_area(&south_touching_fp),
        max_building_elevation: Some(Mm(10_000)),
    });
    assert!(!south_touch_pass.has_rule("SITE-005"));

    // 副次問題テスト: 北側に南へ突き出た頂点 (x=3000, y=7000) がある凹敷地で建物北辺中間への近接 (1000mm) が SITE-005 検知されること
    let mut notched_site = site.clone();
    notched_site.boundary = vec![
        Point2::new(0, 0),
        Point2::new(10_000, 0),
        Point2::new(10_000, 10_000),
        Point2::new(4_000, 10_000),
        Point2::new(3_000, 7_000),
        Point2::new(2_000, 10_000),
        Point2::new(0, 10_000),
    ];
    // 建物北辺 y=6000 から北側凸頂点 (3000, 7000) までの離隔 = 1000mm -> 上限 5000 + 1000 * 1.25 = 6250mm
    let concave_slant_fail = validate_site_constraints(&SiteValidationInput {
        site: &notched_site,
        building_footprints: &[south_touching_fp],
        building_area_double_mm2: 36_000_000 * 2,
        total_floor_area_double_mm2: 36_000_000 * 2,
        max_building_elevation: Some(Mm(7_000)),
    });
    assert!(concave_slant_fail.has_rule("SITE-005"));
}
