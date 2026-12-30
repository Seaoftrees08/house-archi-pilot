use hap_model::fixtures::empty_project;
use hap_model::{
    ALL_DESIGN_PRINCIPLE_AXES, DesignBrief, DesignPrincipleAxis, Floor, FloorId, Mm, ModuleGrid,
    Point2, Room, RoomId, RoomKind, Wall, WallId, WallRole,
};
use hap_validator::{
    Severity, ValidationConfig, ValidationProfile, score_floorplan_quality, validate_document,
};

const P: i64 = 910;

fn rect(x0: i64, y0: i64, x1: i64, y1: i64) -> Vec<Point2> {
    vec![
        Point2::new(x0 * P, y0 * P),
        Point2::new(x1 * P, y0 * P),
        Point2::new(x1 * P, y1 * P),
        Point2::new(x0 * P, y1 * P),
    ]
}

fn make_room(name: &str, kind: RoomKind, polygon: Vec<Point2>) -> Room {
    Room {
        id: RoomId::new_v4(),
        name: name.to_string(),
        kind,
        polygon,
        ceiling_height_override: None,
        is_void: false,
        finish_ref_id: None,
        notes: String::new(),
    }
}

fn make_wall(x0: i64, y0: i64, x1: i64, y1: i64, role: WallRole) -> Wall {
    Wall {
        id: WallId::new_v4(),
        start: Point2::new(x0 * P, y0 * P),
        end: Point2::new(x1 * P, y1 * P),
        thickness: Mm(if role == WallRole::Exterior { 150 } else { 120 }),
        height: Mm(2_900),
        role,
        is_load_bearing: role == WallRole::Exterior,
        material_ref_id: None,
    }
}

fn brief_with_first(first: DesignPrincipleAxis) -> DesignBrief {
    let mut ranking = vec![first];
    for a in ALL_DESIGN_PRINCIPLE_AXES {
        if a != first {
            ranking.push(a);
        }
    }
    DesignBrief {
        priority_ranking: ranking,
        must_haves: vec![],
        avoid_list: vec![],
        tradeoff_summary: String::new(),
    }
}

fn make_doc_with_hallway_and_storage() -> hap_model::ProjectDocument {
    // 10x5 = 50 マス
    // 廊下 9マス = 18.0% (> 15%, <= 20%)
    // 収納 6マス = 12.0% (>= 10%, < 14%)
    // 残り 35マス = LDK(25) + 寝室(10)
    let mut doc = empty_project("brief-validator", ModuleGrid::Shaku910 {});
    doc.site.boundary = vec![
        Point2::new(-5_000, -5_000),
        Point2::new(20_000, -5_000),
        Point2::new(20_000, 20_000),
        Point2::new(-5_000, 20_000),
    ];
    doc.building.building_footprint_offset = Point2::new(0, 0);

    let floor = Floor {
        id: FloorId::new_v4(),
        floor_index: 1,
        name: "1F".to_string(),
        fl_elevation: Mm(0),
        floor_height: Mm(2_900),
        default_ceiling_height: Mm(2_400),
        rooms: vec![
            make_room("LDK", RoomKind::Living, rect(0, 0, 5, 5)), // 25
            make_room("寝室", RoomKind::Bedroom, rect(5, 0, 7, 5)), // 10
            make_room("収納", RoomKind::Storage, rect(7, 0, 10, 2)), // 6 (12%)
            make_room("廊下", RoomKind::Hallway, rect(7, 2, 10, 5)), // 9 (18%)
        ],
        walls: vec![
            make_wall(0, 0, 10, 0, WallRole::Exterior),
            make_wall(10, 0, 10, 5, WallRole::Exterior),
            make_wall(10, 5, 0, 5, WallRole::Exterior),
            make_wall(0, 5, 0, 0, WallRole::Exterior),
        ],
        columns: vec![],
        openings: vec![],
        stairs: vec![],
        fixtures: Vec::new(),
    };
    doc.building.floors.push(floor);
    doc
}

#[test]
fn t21_02_structure_cost_and_storage_first_tighten_thresholds() {
    let cfg = ValidationConfig {
        profile: ValidationProfile::BlueprintFull,
        ..ValidationConfig::default()
    };

    // 1. Brief なし: 廊下18%は PLAN-002 なし、収納12%は収納不足 Warning なし
    let base_doc = make_doc_with_hallway_and_storage();
    let base_rep = validate_document(&base_doc, &cfg);
    assert!(
        !base_rep.diagnostics.iter().any(|d| d.rule_id == "PLAN-002"),
        "expected no PLAN-002 without StructureCost brief, got {:?}",
        base_rep.diagnostics
    );
    assert!(
        !base_rep
            .diagnostics
            .iter()
            .any(|d| d.rule_id == "PLAN-005C" && d.message.contains("収納比率")),
        "expected no storage ratio warning without StorageFirst brief"
    );

    // 2. StructureCost 1位: 廊下警告上限が 15% へ厳格化され PLAN-002 Warning（008 §5.2: 硬上限32%は不変）
    let mut struct_doc = base_doc.clone();
    struct_doc.design_brief = Some(brief_with_first(DesignPrincipleAxis::StructureCost));
    let struct_rep = validate_document(&struct_doc, &cfg);
    assert!(
        struct_rep
            .diagnostics
            .iter()
            .any(|d| d.rule_id == "PLAN-002" && d.severity == Severity::Warning),
        "expected PLAN-002 Warning with StructureCost #1 (18% > 15% warn, <= 32% hard), got {:?}",
        struct_rep.diagnostics
    );

    // 3. StorageFirst 1位: 推奨収納率が 14% へ厳格化され PLAN-005C Warning
    let mut storage_doc = base_doc.clone();
    storage_doc.design_brief = Some(brief_with_first(DesignPrincipleAxis::StorageFirst));
    let storage_rep = validate_document(&storage_doc, &cfg);
    assert!(
        storage_rep
            .diagnostics
            .iter()
            .any(|d| d.rule_id == "PLAN-005C"
                && d.severity == Severity::Warning
                && d.message.contains("14%")),
        "expected PLAN-005C 14% warning with StorageFirst #1, got {:?}",
        storage_rep.diagnostics
    );

    // 4. 7 軸すべての axis_scores が算出され、優先順位変更でスコアが変わる
    let base_score = score_floorplan_quality(&base_doc, &base_rep);
    assert_eq!(base_score.axis_scores.len(), 7);
    let struct_score = score_floorplan_quality(&struct_doc, &struct_rep);
    assert!(
        struct_score.total < base_score.total,
        "StructureCost #1 should penalize 18% hallway more heavily"
    );
    assert!(
        struct_score
            .deductions
            .iter()
            .any(|d| d.axis == Some(DesignPrincipleAxis::StructureCost))
    );
}

#[test]
fn t21_02_zoning_acoustics_priority_doubles_noise_penalty() {
    let cfg = ValidationConfig {
        profile: ValidationProfile::BlueprintFull,
        ..ValidationConfig::default()
    };
    let mut doc = empty_project("noise-test", ModuleGrid::Shaku910 {});
    doc.site.boundary = vec![
        Point2::new(-5_000, -5_000),
        Point2::new(20_000, -5_000),
        Point2::new(20_000, 20_000),
        Point2::new(-5_000, 20_000),
    ];
    doc.building.building_footprint_offset = Point2::new(0, 0);
    doc.building.floors.push(Floor {
        id: FloorId::new_v4(),
        floor_index: 1,
        name: "1F".to_string(),
        fl_elevation: Mm(0),
        floor_height: Mm(2_900),
        default_ceiling_height: Mm(2_400),
        rooms: vec![
            make_room("寝室", RoomKind::Bedroom, rect(0, 0, 4, 4)),
            make_room("浴室", RoomKind::Bathroom, rect(4, 0, 6, 2)),
            make_room("収納", RoomKind::Storage, rect(4, 2, 6, 4)),
        ],
        walls: vec![
            make_wall(0, 0, 6, 0, WallRole::Exterior),
            make_wall(6, 0, 6, 4, WallRole::Exterior),
            make_wall(6, 4, 0, 4, WallRole::Exterior),
            make_wall(0, 4, 0, 0, WallRole::Exterior),
        ],
        columns: vec![],
        openings: vec![],
        stairs: vec![],
        fixtures: Vec::new(),
    });

    let rep_base = validate_document(&doc, &cfg);
    let score_base = score_floorplan_quality(&doc, &rep_base);
    let base_noise_pts: u8 = score_base
        .deductions
        .iter()
        .filter(|d| d.axis == Some(DesignPrincipleAxis::ZoningAcoustics))
        .map(|d| d.points)
        .sum();

    doc.design_brief = Some(brief_with_first(DesignPrincipleAxis::ZoningAcoustics));
    let rep_z = validate_document(&doc, &cfg);
    let score_z = score_floorplan_quality(&doc, &rep_z);
    let z_noise_pts: u8 = score_z
        .deductions
        .iter()
        .filter(|d| d.axis == Some(DesignPrincipleAxis::ZoningAcoustics))
        .map(|d| d.points)
        .sum();

    assert_eq!(z_noise_pts, base_noise_pts * 2);
}

#[test]
fn review_fix_support_tolerance_kitchen_storage_and_weighted_total() {
    use hap_model::Wall;
    use hap_validator::compute_exterior_wall_support_ratio_percent_with_tolerance;

    let mut doc = empty_project("review-fix-val", ModuleGrid::Shaku910 {});
    doc.site.boundary = vec![
        Point2::new(-5_000, -5_000),
        Point2::new(20_000, -5_000),
        Point2::new(20_000, 20_000),
        Point2::new(-5_000, 20_000),
    ];
    doc.building.building_footprint_offset = Point2::new(0, 0);
    doc.building.floors.push(Floor {
        id: FloorId::new_v4(),
        floor_index: 1,
        name: "1F".to_string(),
        fl_elevation: Mm(0),
        floor_height: Mm(2_900),
        default_ceiling_height: Mm(2_400),
        rooms: vec![
            make_room("LDK", RoomKind::Living, rect(0, 0, 4, 4)),
            make_room("キッチン", RoomKind::Kitchen, rect(4, 0, 6, 2)),
            make_room("寝室", RoomKind::Bedroom, rect(4, 2, 6, 4)),
        ],
        walls: vec![
            make_wall(0, 0, 6, 0, WallRole::Exterior),
            make_wall(6, 0, 6, 4, WallRole::Exterior),
            make_wall(6, 4, 0, 4, WallRole::Exterior),
            make_wall(0, 4, 0, 0, WallRole::Exterior),
        ],
        columns: vec![],
        openings: vec![],
        stairs: vec![],
        fixtures: Vec::new(),
    });
    // 2F外壁を 1F から 10mm ずらす
    doc.building.floors.push(Floor {
        id: FloorId::new_v4(),
        floor_index: 2,
        name: "2F".to_string(),
        fl_elevation: Mm(2_900),
        floor_height: Mm(2_900),
        default_ceiling_height: Mm(2_400),
        rooms: vec![make_room("洋室", RoomKind::Bedroom, rect(0, 0, 6, 4))],
        walls: vec![Wall {
            id: WallId::new_v4(),
            start: Point2::new(0, 10),
            end: Point2::new(6 * P, 10),
            thickness: Mm(150),
            height: Mm(2_900),
            role: WallRole::Exterior,
            is_load_bearing: true,
            material_ref_id: None,
        }],
        columns: vec![],
        openings: vec![],
        stairs: vec![],
        fixtures: Vec::new(),
    });

    // 許容誤差 0mm -> 0%, 許容誤差 20mm -> 100%
    let r0 = compute_exterior_wall_support_ratio_percent_with_tolerance(&doc, Mm(0)).unwrap();
    let r20 = compute_exterior_wall_support_ratio_percent_with_tolerance(&doc, Mm(20)).unwrap();
    assert_eq!(r0, 0.0);
    assert_eq!(r20, 100.0);

    // DesignBrief あり -> Kitchen 隣接収納なし / LDK-寝室直接隣接 / 直下率不足が total / deductions に反映
    doc.design_brief = Some(brief_with_first(DesignPrincipleAxis::StorageFirst));
    let cfg = ValidationConfig {
        profile: ValidationProfile::BlueprintFull,
        ..ValidationConfig::default()
    };
    let rep = validate_document(&doc, &cfg);
    let score = score_floorplan_quality(&doc, &rep);
    assert!(
        score
            .deductions
            .iter()
            .any(|d| d.rule_id == "SCORE-STORAGE-ADJ" && d.reason.contains("Kitchen")),
        "expected Kitchen adjacent storage deduction, got {:?}",
        score.deductions
    );
    assert!(
        score
            .deductions
            .iter()
            .any(|d| d.rule_id == "SCORE-LDK-BEDROOM"),
        "expected LDK-Bedroom deduction in total, got {:?}",
        score.deductions
    );
    assert!(
        score
            .deductions
            .iter()
            .any(|d| d.rule_id == "SCORE-SUPPORT-RATIO"),
        "expected support ratio deduction in total, got {:?}",
        score.deductions
    );
}
