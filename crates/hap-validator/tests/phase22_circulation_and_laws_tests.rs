use hap_model::fixtures::{empty_project, sample_two_story_house};
use hap_model::{
    ALL_DESIGN_PRINCIPLE_AXES, CirculationGoalPriority, CirculationPreferences,
    CirculationTemplateId, DesignBrief, Floor, FloorId, LifestyleCirculationGoal, Mm, ModuleGrid,
    Opening, OpeningId, OpeningKind, Point2, Room, RoomId, RoomKind, SwingDirection, SwingSide,
    Wall, WallId, WallRole,
};
use hap_validator::{
    LifestyleGoalStatus, Severity, ValidationConfig, ValidationProfile,
    analyze_building_circulation, plain_explanation_for_rule, validate_document,
};

fn rect(x0: i64, y0: i64, x1: i64, y1: i64) -> Vec<Point2> {
    vec![
        Point2::new(x0, y0),
        Point2::new(x1, y0),
        Point2::new(x1, y1),
        Point2::new(x0, y1),
    ]
}

fn bp_cfg() -> ValidationConfig {
    ValidationConfig {
        profile: ValidationProfile::BlueprintFull,
        ..ValidationConfig::default()
    }
}

#[test]
fn t_st_04_circ_rules_and_preferences() {
    let mut doc = sample_two_story_house();
    // 玄関ドアを削除すると CIRC-001 Error
    doc.building.floors[0]
        .openings
        .retain(|o| o.id.as_uuid().as_u128() != 501);
    let rep_no_ent = validate_document(&doc, &bp_cfg());
    assert!(
        rep_no_ent
            .diagnostics
            .iter()
            .any(|d| d.rule_id == "CIRC-001" && d.severity == Severity::Error),
        "expected CIRC-001 Error"
    );

    // 浴室と洗面の分離 -> CIRC-002 Warning（分離許容で抑止）
    let mut doc2 = empty_project("circ-bath-wash", ModuleGrid::Meter1000 {});
    let f1_id = FloorId::new_v4();
    let w_ext = Wall {
        id: WallId::new_v4(),
        start: Point2::new(0, 0),
        end: Point2::new(6_000, 0),
        thickness: Mm(150),
        height: Mm(2_900),
        role: WallRole::Exterior,
        is_load_bearing: true,
        material_ref_id: None,
    };
    let w_div_bath = Wall {
        id: WallId::new_v4(),
        start: Point2::new(2_000, 0),
        end: Point2::new(2_000, 2_000),
        thickness: Mm(120),
        height: Mm(2_900),
        role: WallRole::InteriorPartition,
        is_load_bearing: false,
        material_ref_id: None,
    };
    let w_div_toilet = Wall {
        id: WallId::new_v4(),
        start: Point2::new(4_000, 0),
        end: Point2::new(4_000, 2_000),
        thickness: Mm(120),
        height: Mm(2_900),
        role: WallRole::InteriorPartition,
        is_load_bearing: false,
        material_ref_id: None,
    };
    doc2.building.floors.push(Floor {
        id: f1_id,
        floor_index: 1,
        name: "1F".to_string(),
        fl_elevation: Mm(450),
        floor_height: Mm(2_900),
        default_ceiling_height: Mm(2_400),
        rooms: vec![
            Room {
                id: RoomId::new_v4(),
                name: "浴室".to_string(),
                kind: RoomKind::Bathroom,
                polygon: rect(0, 0, 2_000, 2_000),
                ceiling_height_override: None,
                is_void: false,
                finish_ref_id: None,
                notes: String::new(),
            },
            Room {
                id: RoomId::new_v4(),
                name: "LDK".to_string(),
                kind: RoomKind::Living,
                polygon: rect(2_000, 0, 4_000, 4_000),
                ceiling_height_override: None,
                is_void: false,
                finish_ref_id: None,
                notes: String::new(),
            },
            Room {
                id: RoomId::new_v4(),
                name: "洗面".to_string(),
                kind: RoomKind::Washroom,
                polygon: rect(4_000, 2_000, 6_000, 4_000),
                ceiling_height_override: None,
                is_void: false,
                finish_ref_id: None,
                notes: String::new(),
            },
            Room {
                id: RoomId::new_v4(),
                name: "トイレ".to_string(),
                kind: RoomKind::Toilet,
                polygon: rect(4_000, 0, 6_000, 2_000),
                ceiling_height_override: None,
                is_void: false,
                finish_ref_id: None,
                notes: String::new(),
            },
        ],
        walls: vec![w_ext.clone(), w_div_bath.clone(), w_div_toilet.clone()],
        columns: vec![],
        openings: vec![
            Opening {
                id: OpeningId::new_v4(),
                wall_id: w_ext.id,
                kind: OpeningKind::HingedDoor,
                offset_from_start: Mm(2_500),
                width: Mm(900),
                height: Mm(2_100),
                sill_height: Mm(0),
                swing_side: SwingSide::Left,
                swing_direction: SwingDirection::Pull,
            },
            Opening {
                id: OpeningId::new_v4(),
                wall_id: w_div_bath.id,
                kind: OpeningKind::HingedDoor,
                offset_from_start: Mm(400),
                width: Mm(750),
                height: Mm(2_000),
                sill_height: Mm(0),
                swing_side: SwingSide::Left,
                swing_direction: SwingDirection::Pull,
            },
            Opening {
                id: OpeningId::new_v4(),
                wall_id: w_div_toilet.id,
                kind: OpeningKind::HingedDoor,
                offset_from_start: Mm(400),
                width: Mm(750),
                height: Mm(2_000),
                sill_height: Mm(0),
                swing_side: SwingSide::Left,
                swing_direction: SwingDirection::Pull,
            },
        ],
        stairs: vec![],
        fixtures: Vec::new(),
    });

    let rep = validate_document(&doc2, &bp_cfg());
    assert!(
        rep.diagnostics
            .iter()
            .any(|d| d.rule_id == "CIRC-002" && d.severity == Severity::Warning)
    );
    assert!(
        rep.diagnostics
            .iter()
            .any(|d| d.rule_id == "CIRC-004" && d.severity == Severity::Warning)
    );

    // 分離許容 + トイレ厳格化
    doc2.circulation_preferences = CirculationPreferences {
        allow_separate_bath_and_washroom: true,
        strict_toilet_isolation: true,
        lifestyle_goals: vec![
            LifestyleCirculationGoal {
                id: "g-grocery".to_string(),
                template_id: CirculationTemplateId::GroceryToPantry,
                name: "買物搬入".to_string(),
                max_intermediate_rooms: 1,
                max_distance_mm: None,
                priority: CirculationGoalPriority::Prefer,
                rationale: "買物動線".to_string(),
            },
            LifestyleCirculationGoal {
                id: "g-laundry".to_string(),
                template_id: CirculationTemplateId::LaundryFlow,
                name: "洗濯完結".to_string(),
                max_intermediate_rooms: 1,
                max_distance_mm: None,
                priority: CirculationGoalPriority::Prefer,
                rationale: "洗濯動線".to_string(),
            },
        ],
    };
    let rep_pref = validate_document(&doc2, &bp_cfg());
    assert!(!rep_pref.has_rule("CIRC-002"));
    assert!(
        rep_pref
            .diagnostics
            .iter()
            .any(|d| d.rule_id == "CIRC-004" && d.severity == Severity::Error)
    );

    // バルコニーがないため LaundryFlow は NotApplicable
    let circ = analyze_building_circulation(&doc2);
    let laundry = circ
        .lifestyle_goal_results
        .iter()
        .find(|r| r.goal_id == "g-laundry")
        .unwrap();
    assert_eq!(laundry.status, LifestyleGoalStatus::NotApplicable);
}

#[test]
fn t_st_04_laws_and_balance_six_rules() {
    let mut doc = sample_two_story_house();
    doc.design_brief = Some(DesignBrief {
        priority_ranking: ALL_DESIGN_PRINCIPLE_AXES.to_vec(),
        must_haves: vec!["延床25坪".to_string()], // sample は約40坪なので PLAN-007 発火
        avoid_list: vec![],
        tradeoff_summary: String::new(),
    });
    // 2F にトイレを LDK 真上に追加 -> PLAN-008
    doc.building.floors[1].rooms.push(Room {
        id: RoomId::new_v4(),
        name: "2Fトイレ".to_string(),
        kind: RoomKind::Toilet,
        polygon: rect(4_000, 0, 5_000, 1_820),
        ceiling_height_override: None,
        is_void: false,
        finish_ref_id: None,
        notes: String::new(),
    });
    // 2F に過大バルコニー追加 -> LAW-001
    doc.building.floors[1].rooms.push(Room {
        id: RoomId::new_v4(),
        name: "大バルコニー".to_string(),
        kind: RoomKind::Balcony,
        polygon: rect(0, -2_500, 4_000, 0),
        ceiling_height_override: None,
        is_void: false,
        finish_ref_id: None,
        notes: String::new(),
    });
    // 2F に公平性を欠く子ども部屋 2 室追加 -> PLAN-006 + PLAN-009 (幅1200mm)
    doc.building.floors[1].rooms.push(Room {
        id: RoomId::new_v4(),
        name: "子ども室A".to_string(),
        kind: RoomKind::Bedroom,
        polygon: rect(10_000, 0, 11_200, 3_640),
        ceiling_height_override: None,
        is_void: false,
        finish_ref_id: None,
        notes: String::new(),
    });
    doc.building.floors[1].rooms.push(Room {
        id: RoomId::new_v4(),
        name: "子ども室B".to_string(),
        kind: RoomKind::Bedroom,
        polygon: rect(12_000, 0, 15_000, 3_640),
        ceiling_height_override: None,
        is_void: false,
        finish_ref_id: None,
        notes: String::new(),
    });

    let rep = validate_document(&doc, &bp_cfg());
    assert!(rep.has_rule("LAW-001"), "expected LAW-001");
    assert!(rep.has_rule("LAW-002"), "expected LAW-002");
    assert!(
        rep.diagnostics
            .iter()
            .filter(|d| d.rule_id == "LAW-002")
            .all(|d| d.message.contains("採光補正係数=1.0")),
        "LAW-002 must include simplified disclaimer"
    );
    assert!(rep.has_rule("PLAN-006"), "expected PLAN-006");
    assert!(rep.has_rule("PLAN-007"), "expected PLAN-007");
    assert!(rep.has_rule("PLAN-008"), "expected PLAN-008");
    assert!(rep.has_rule("PLAN-009"), "expected PLAN-009");

    for rule in [
        "CIRC-001", "LAW-001", "LAW-002", "PLAN-006", "PLAN-007", "PLAN-008", "PLAN-009",
    ] {
        assert!(!plain_explanation_for_rule(rule).is_empty());
    }
}
