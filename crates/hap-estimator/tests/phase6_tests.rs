use hap_estimator::{EstimatorError, estimate_project};
use hap_model::fixtures::empty_project;
use hap_model::{
    ConstructionMethod, EstimateGrade, EstimateProfile, Floor, FloorId, Mm, ModuleGrid, Point2,
    Room, RoomId, RoomKind,
};

fn rect(x0: i64, y0: i64, x1: i64, y1: i64) -> Vec<Point2> {
    vec![
        Point2::new(x0, y0),
        Point2::new(x1, y0),
        Point2::new(x1, y1),
        Point2::new(x0, y1),
    ]
}

#[test]
fn t_c01_exact_100sqm_standard_wood_estimate_and_grade_switching() {
    let mut doc = empty_project("100平米モデル", ModuleGrid::Meter1000 {});
    doc.metadata.estimate_profile.grade = EstimateGrade::Standard;
    doc.building.construction_method = ConstructionMethod::WoodPostAndBeam;
    doc.building.floors.push(Floor {
        id: FloorId::new_v4(),
        floor_index: 1,
        name: "1F".to_string(),
        fl_elevation: Mm(450),
        floor_height: Mm(2_900),
        default_ceiling_height: Mm(2_400),
        rooms: vec![Room {
            id: RoomId::new_v4(),
            name: "主空間".to_string(),
            kind: RoomKind::Living,
            polygon: rect(0, 0, 10_000, 10_000),
            ceiling_height_override: None,
            is_void: false,
            finish_ref_id: None,
            notes: String::new(),
        }],
        walls: vec![],
        columns: vec![],
        openings: vec![],
        stairs: vec![],
        fixtures: Vec::new(),
    });

    let est = estimate_project(&doc).expect("estimate must succeed");
    assert!((est.total_floor_area_m2 - 100.0).abs() < 1e-12);
    assert!((est.tsubo - 30.25).abs() < 1e-12);
    assert_eq!(est.estimated_price_jpy, 22_687_500);

    // グレード切替・単価上書き・工法係数
    doc.metadata.estimate_profile.grade = EstimateGrade::HighGrade;
    let est_high = estimate_project(&doc).unwrap();
    assert_eq!(est_high.estimated_price_jpy, 30_250_000);

    doc.metadata
        .estimate_profile
        .unit_price_override_jpy_per_tsubo = Some(800_000);
    doc.building.construction_method = ConstructionMethod::Rc;
    let est_override = estimate_project(&doc).unwrap();
    assert_eq!(est_override.estimated_price_jpy, 32_670_000); // 30.25 * 800_000 * 1.35
}

#[test]
fn t_c02_zero_rooms_and_void_area_factor() {
    let mut doc = empty_project("空モデル", ModuleGrid::Shaku910 {});
    let est0 = estimate_project(&doc).expect("0 rooms must succeed");
    assert_eq!(est0.total_floor_area_m2, 0.0);
    assert_eq!(est0.estimated_price_jpy, 0);
    assert!(est0.tsubo.is_finite());

    // 吹抜を追加しても延床面積には入らず、施工面積にのみ factor=0.5 で算入される
    doc.building.floors.push(Floor {
        id: FloorId::new_v4(),
        floor_index: 2,
        name: "2F".to_string(),
        fl_elevation: Mm(3_350),
        floor_height: Mm(2_700),
        default_ceiling_height: Mm(2_400),
        rooms: vec![Room {
            id: RoomId::new_v4(),
            name: "吹抜".to_string(),
            kind: RoomKind::Void,
            polygon: rect(0, 0, 10_000, 10_000),
            ceiling_height_override: None,
            is_void: true,
            finish_ref_id: None,
            notes: String::new(),
        }],
        walls: vec![],
        columns: vec![],
        openings: vec![],
        stairs: vec![],
        fixtures: Vec::new(),
    });

    let est_void = estimate_project(&doc).unwrap();
    assert_eq!(est_void.total_floor_area_m2, 0.0);
    assert!((est_void.total_void_area_m2 - 100.0).abs() < 1e-12);
    assert!((est_void.construction_area_m2 - 50.0).abs() < 1e-12);
    assert_eq!(est_void.estimated_price_jpy, 11_343_750);
}

#[test]
fn t_c03_invalid_void_factor_and_large_area_safety() {
    for bad in [-0.1, 1.1, f64::NAN, f64::INFINITY] {
        let mut doc = empty_project("異常係数", ModuleGrid::Shaku910 {});
        doc.metadata.estimate_profile.void_area_factor = bad;
        let err = estimate_project(&doc).expect_err("invalid factor must fail");
        assert!(matches!(err, EstimatorError::InvalidVoidFactor(_)));
    }

    // 負の単価設定は JSON デシリアライズで拒否されること
    let neg_price_json = r#"{
        "grade": "standard",
        "unit_price_override_jpy_per_tsubo": -100,
        "void_area_factor": 0.5
    }"#;
    assert!(serde_json::from_str::<EstimateProfile>(neg_price_json).is_err());

    // 異常大面積による概算額 u64 オーバーフロー（価格が 2^64 近傍を超過）で NumericOverflow を返すこと
    let mut doc_huge = empty_project("超大面積", ModuleGrid::Meter1000 {});
    doc_huge
        .metadata
        .estimate_profile
        .unit_price_override_jpy_per_tsubo = Some(u64::MAX / 2);
    doc_huge.building.floors.push(Floor {
        id: FloorId::new_v4(),
        floor_index: 1,
        name: "1F".to_string(),
        fl_elevation: Mm(450),
        floor_height: Mm(2_900),
        default_ceiling_height: Mm(2_400),
        rooms: vec![Room {
            id: RoomId::new_v4(),
            name: "巨大空間".to_string(),
            kind: RoomKind::Living,
            polygon: rect(0, 0, 1_000_000, 1_000_000),
            ceiling_height_override: None,
            is_void: false,
            finish_ref_id: None,
            notes: String::new(),
        }],
        walls: vec![],
        columns: vec![],
        openings: vec![],
        stairs: vec![],
        fixtures: Vec::new(),
    });
    assert!(matches!(
        estimate_project(&doc_huge),
        Err(EstimatorError::NumericOverflow)
    ));
}
