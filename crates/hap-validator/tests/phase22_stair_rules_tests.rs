use hap_model::fixtures::sample_two_story_house;
use hap_model::{
    CardinalSide, Mm, Point2, StairCornerStyle, StairKind,
};
use hap_validator::{
    Severity, ValidationConfig, ValidationProfile, compute_site_ratio_summary, validate_document,
};

fn bp_cfg() -> ValidationConfig {
    ValidationConfig {
        profile: ValidationProfile::BlueprintFull,
        ..ValidationConfig::default()
    }
}

#[test]
fn t_st_04_stair001_missing_stair_in_two_story_house() {
    let mut doc = sample_two_story_house();
    doc.building.floors[0].stairs.clear();

    let rep = validate_document(&doc, &bp_cfg());
    assert!(
        rep.diagnostics
            .iter()
            .any(|d| d.rule_id == "STAIR-001" && d.severity == Severity::Error),
        "expected STAIR-001 Error, got {:?}",
        rep.diagnostics
    );

    // CoreGeometryOnly では既存互換維持のため STAIR-001 未実行
    let core_rep = validate_document(&doc, &ValidationConfig::default());
    assert!(!core_rep.has_rule("STAIR-001"));
}

#[test]
fn t_st_04_stair002_and_stair003_validation() {
    let mut doc = sample_two_story_house();
    let stair = &mut doc.building.floors[0].stairs[0];
    stair.kind = StairKind::Straight;
    stair.entry_side = Some(CardinalSide::South);
    stair.exit_side = Some(CardinalSide::South); // Straight は対向方位必須
    stair.corner_style = StairCornerStyle::Winder3Per90; // Straight に Winder 不可
    stair.width = Mm(650); // 法定最小 750mm 未満
    stair.riser_height = Mm(250); // 法定上限 230mm 超過
    stair.tread_depth = Mm(130); // 法定最小 150mm 未満

    let rep = validate_document(&doc, &bp_cfg());
    assert!(rep.has_rule("STAIR-002"));
    assert!(
        rep.diagnostics
            .iter()
            .any(|d| d.rule_id == "STAIR-003" && d.severity == Severity::Error)
    );
}

#[test]
fn t_st_04_strict_struct003_checks_designated_opening_edge() {
    let mut doc = sample_two_story_house();
    // sample_two_story_house の階段は [1820, 3640] x [1820, 2730] (X方向が長辺)
    // West 辺から進入し East 辺に出る設定にするが、East 辺 (X=3640) には w1_mid_x 壁がある -> STRUCT-003 検知
    let stair = &mut doc.building.floors[0].stairs[0];
    stair.entry_side = Some(CardinalSide::West);
    stair.exit_side = Some(CardinalSide::East);
    stair.footprint = vec![
        Point2::new(1_820, 1_820),
        Point2::new(3_640, 1_820),
        Point2::new(3_640, 2_730),
        Point2::new(1_820, 2_730),
    ];

    let rep = validate_document(&doc, &bp_cfg());
    assert!(
        rep.diagnostics
            .iter()
            .any(|d| d.rule_id == "STRUCT-003" && d.severity == Severity::Error),
        "expected STRUCT-003 for blocked exit edge, got {:?}",
        rep.diagnostics
    );
}

#[test]
fn t_st_03_site_ratio_summary_matches_validator() {
    let doc = sample_two_story_house();
    let summary = compute_site_ratio_summary(&doc);
    assert_eq!(summary.floor_tsubo_breakdown.len(), 2);
    assert!(summary.building_coverage_percent > 0.0);
    assert!(summary.floor_area_ratio_percent > summary.building_coverage_percent);
}
