use hap_model::{
    DesignBrief, DesignPrincipleAxis, Floor, FloorId, Mm, ModuleGrid, Point2, Room, RoomId,
    RoomKind, fixtures::empty_project,
};
use hap_validator::{
    Severity, ValidationConfig, ValidationProfile, score_floorplan_quality, validate_document,
};

fn rect(x0: i64, y0: i64, x1: i64, y1: i64) -> Vec<Point2> {
    vec![
        Point2::new(x0, y0),
        Point2::new(x1, y0),
        Point2::new(x1, y1),
        Point2::new(x0, y1),
    ]
}

fn make_2f_doc(hall_w: i64, hall_h: i64, bed_w: i64, bed_h: i64) -> hap_model::ProjectDocument {
    let mut doc = empty_project("PLAN-002 Boundary Test", ModuleGrid::Shaku910 {});
    doc.building.floors.push(Floor {
        id: FloorId::new_v4(),
        floor_index: 1,
        name: "1F".to_string(),
        fl_elevation: Mm(450),
        floor_height: Mm(2_900),
        default_ceiling_height: Mm(2_400),
        rooms: vec![Room {
            id: RoomId::new_v4(),
            name: "LDK".to_string(),
            kind: RoomKind::Living,
            polygon: rect(0, 0, 9_100, 7_280),
            ceiling_height_override: None,
            is_void: false,
            finish_ref_id: None,
            notes: String::new(),
        }],
        walls: vec![],
        columns: vec![],
        openings: vec![],
        stairs: vec![],
        fixtures: vec![],
    });
    doc.building.floors.push(Floor {
        id: FloorId::new_v4(),
        floor_index: 2,
        name: "2F".to_string(),
        fl_elevation: Mm(3_350),
        floor_height: Mm(2_700),
        default_ceiling_height: Mm(2_400),
        rooms: vec![
            Room {
                id: RoomId::new_v4(),
                name: "2F廊下".to_string(),
                kind: RoomKind::Hallway,
                polygon: rect(0, 0, hall_w, hall_h),
                ceiling_height_override: None,
                is_void: false,
                finish_ref_id: None,
                notes: String::new(),
            },
            Room {
                id: RoomId::new_v4(),
                name: "主寝室".to_string(),
                kind: RoomKind::Bedroom,
                polygon: rect(hall_w, 0, hall_w + bed_w, bed_h),
                ceiling_height_override: None,
                is_void: false,
                finish_ref_id: None,
                notes: String::new(),
            },
        ],
        walls: vec![],
        columns: vec![],
        openings: vec![],
        stairs: vec![],
        fixtures: vec![],
    });
    doc
}

#[test]
fn plan002_small_upper_floor_relaxes_warning_to_25_and_keeps_hard_cap_32() {
    let cfg = ValidationConfig {
        profile: ValidationProfile::BlueprintFull,
        ..Default::default()
    };

    // 1. 小面積 2F (< 54.0 m2): 廊下 22.8% -> 25% 緩和範囲内のため PLAN-002 非発火
    // total = 10_000 * 5_000 = 50.0 m2 (< 54.0 m2), hall = 2_280 * 5_000 = 11.4 m2 (22.8%)
    let doc_228 = make_2f_doc(2_280, 5_000, 7_720, 5_000);
    let rep_228 = validate_document(&doc_228, &cfg);
    assert!(
        !rep_228.diagnostics.iter().any(|d| d.rule_id == "PLAN-002"),
        "expected no PLAN-002 at 22.8% on small 2F, got {:?}",
        rep_228.diagnostics
    );

    // 2. 小面積 2F: 廊下 26.0% -> Warning (-8点)
    let doc_260 = make_2f_doc(2_600, 5_000, 7_400, 5_000);
    let rep_260 = validate_document(&doc_260, &cfg);
    let diag_260 = rep_260
        .diagnostics
        .iter()
        .find(|d| d.rule_id == "PLAN-002")
        .expect("expected PLAN-002 Warning at 26%");
    assert_eq!(diag_260.severity, Severity::Warning);
    let score_260 = score_floorplan_quality(&doc_260, &rep_260);
    let ded_260 = score_260
        .deductions
        .iter()
        .find(|d| d.rule_id == "PLAN-002")
        .expect("PLAN-002 deduction");
    assert_eq!(ded_260.points, 8);

    // 3. StructureCost 上位2軸時: Warning 減点は -12 点
    let mut doc_struct = doc_260.clone();
    doc_struct.design_brief = Some(DesignBrief {
        priority_ranking: vec![
            DesignPrincipleAxis::StructureCost,
            DesignPrincipleAxis::StorageFirst,
            DesignPrincipleAxis::DailyCirculation,
            DesignPrincipleAxis::ZoningAcoustics,
            DesignPrincipleAxis::PassiveSite,
            DesignPrincipleAxis::SpatialComfort,
            DesignPrincipleAxis::FutureFlexibility,
        ],
        must_haves: vec![],
        avoid_list: vec![],
        tradeoff_summary: String::new(),
    });
    let rep_struct = validate_document(&doc_struct, &cfg);
    let score_struct = score_floorplan_quality(&doc_struct, &rep_struct);
    let ded_struct = score_struct
        .deductions
        .iter()
        .find(|d| d.rule_id == "PLAN-002")
        .expect("PLAN-002 deduction under StructureCost");
    assert_eq!(ded_struct.points, 12);

    // 4. 小面積 2F: 廊下 35.0% (> 32% 硬上限) -> Error (-15点)
    let doc_350 = make_2f_doc(3_500, 5_000, 6_500, 5_000);
    let rep_350 = validate_document(&doc_350, &cfg);
    let diag_350 = rep_350
        .diagnostics
        .iter()
        .find(|d| d.rule_id == "PLAN-002")
        .expect("expected PLAN-002 Error at 35%");
    assert_eq!(diag_350.severity, Severity::Error);
    let score_350 = score_floorplan_quality(&doc_350, &rep_350);
    let ded_350 = score_350
        .deductions
        .iter()
        .find(|d| d.rule_id == "PLAN-002")
        .expect("PLAN-002 deduction at 35%");
    assert_eq!(ded_350.points, 15);
}

#[test]
fn plan002_upper_floor_hallway_vs_max_habitable_two_tier() {
    let cfg = ValidationConfig {
        profile: ValidationProfile::BlueprintFull,
        ..Default::default()
    };

    // 複数小居室を置いて、廊下比率は 32% 以下だが最大居室比が 1.2x (Warning) / 1.6x (Error) になる 2F
    let build_doc = |hall_area_w: i64, bed_w: i64, extra_beds: usize| {
        let mut doc = make_2f_doc(hall_area_w, 4_000, bed_w, 4_000);
        for i in 0..extra_beds {
            let x0 = hall_area_w + bed_w + (i as i64) * 3_000;
            doc.building.floors[1].rooms.push(Room {
                id: RoomId::new_v4(),
                name: format!("洋室{}", i + 2),
                kind: RoomKind::Bedroom,
                polygon: rect(x0, 0, x0 + 3_000, 4_000),
                ceiling_height_override: None,
                is_void: false,
                finish_ref_id: None,
                notes: String::new(),
            });
        }
        doc
    };

    // 1.2x: hall = 3600x4000, max_hab = 3000x4000 -> ratio 1.2x (<=1.5x), hallway ratio = 3.6/15.6 = 23% (small? no 62.4m2)
    // Error 条件 (1.5x超) ではないため Warning
    let doc_warn = build_doc(3_600, 3_000, 3);
    let rep_warn = validate_document(&doc_warn, &cfg);
    let diag_warn = rep_warn
        .diagnostics
        .iter()
        .find(|d| d.rule_id == "PLAN-002")
        .expect("expected PLAN-002 Warning for 1.2x max habitable");
    assert_eq!(diag_warn.severity, Severity::Warning);

    // 1.6x: hall = 4800x4000, max_hab = 3000x4000 -> ratio 1.6x (>1.5x) -> Error
    let doc_err = build_doc(4_800, 3_000, 3);
    let rep_err = validate_document(&doc_err, &cfg);
    let diag_err = rep_err
        .diagnostics
        .iter()
        .find(|d| d.rule_id == "PLAN-002")
        .expect("expected PLAN-002 Error for 1.6x max habitable");
    assert_eq!(diag_err.severity, Severity::Error);
}
