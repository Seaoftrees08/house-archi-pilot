use hap_model::fixtures::{empty_project, sample_two_story_house};
use hap_model::{
    Floor, FloorId, Mm, ModuleGrid, Opening, OpeningId, OpeningKind, Point2, Room, RoomId,
    RoomKind, Stair, StairId, StairKind, SwingDirection, SwingSide, Wall, WallId, WallRole,
};
use hap_validator::{
    Severity, ValidationConfig, ValidationProfile, score_floorplan_quality, validate_document,
};

const P: i64 = 910;

fn rect(cx0: i64, cy0: i64, cx1: i64, cy1: i64) -> Vec<Point2> {
    vec![
        Point2::new(cx0 * P, cy0 * P),
        Point2::new(cx1 * P, cy0 * P),
        Point2::new(cx1 * P, cy1 * P),
        Point2::new(cx0 * P, cy1 * P),
    ]
}

fn make_room(name: &str, kind: RoomKind, poly: Vec<Point2>) -> Room {
    Room {
        id: RoomId::new_v4(),
        name: name.to_string(),
        kind,
        polygon: poly,
        ceiling_height_override: None,
        is_void: kind == RoomKind::Void,
        finish_ref_id: None,
        notes: String::new(),
    }
}

fn make_wall(x0: i64, y0: i64, x1: i64, y1: i64, role: WallRole, lb: bool) -> Wall {
    Wall {
        id: WallId::new_v4(),
        start: Point2::new(x0 * P, y0 * P),
        end: Point2::new(x1 * P, y1 * P),
        thickness: Mm(if role == WallRole::Exterior { 150 } else { 120 }),
        height: Mm(2_900),
        role,
        is_load_bearing: lb,
        material_ref_id: None,
    }
}

fn make_floor(index: i32, name: &str) -> Floor {
    Floor {
        id: FloorId::new_v4(),
        floor_index: index,
        name: name.to_string(),
        fl_elevation: Mm((index - 1) as i64 * 2_900),
        floor_height: Mm(2_900),
        default_ceiling_height: Mm(2_400),
        rooms: Vec::new(),
        walls: Vec::new(),
        columns: Vec::new(),
        openings: Vec::new(),
        stairs: Vec::new(),
        fixtures: Vec::new(),
    }
}

fn make_door(wall_id: WallId, offset_mm: i64, width_mm: i64) -> Opening {
    Opening {
        id: OpeningId::new_v4(),
        wall_id,
        kind: OpeningKind::HingedDoor,
        offset_from_start: Mm(offset_mm),
        width: Mm(width_mm),
        height: Mm(2_000),
        sill_height: Mm(0),
        swing_side: SwingSide::Left,
        swing_direction: SwingDirection::Pull,
    }
}

fn make_window(wall_id: WallId, offset_mm: i64, width_mm: i64) -> Opening {
    Opening {
        id: OpeningId::new_v4(),
        wall_id,
        kind: OpeningKind::Window,
        offset_from_start: Mm(offset_mm),
        width: Mm(width_mm),
        height: Mm(1_100),
        sill_height: Mm(900),
        swing_side: SwingSide::Left,
        swing_direction: SwingDirection::None,
    }
}

fn blueprint_cfg() -> ValidationConfig {
    ValidationConfig {
        profile: ValidationProfile::BlueprintFull,
        ..ValidationConfig::default()
    }
}

fn base_single_floor_doc(floor: Floor) -> hap_model::ProjectDocument {
    let mut doc = empty_project("validator-test", ModuleGrid::Shaku910 {});
    doc.site.boundary = vec![
        Point2::new(-10_000, -10_000),
        Point2::new(30_000, -10_000),
        Point2::new(30_000, 30_000),
        Point2::new(-10_000, 30_000),
    ];
    doc.building.building_footprint_offset = Point2::new(0, 0);
    doc.building.floors.push(floor);
    doc
}

#[test]
fn t_19v_01_plan001_internal_void_vs_l_shape_exterior() {
    // 1) 中央に閉じ込められた 1P x 1P 空白 -> PLAN-001 Error
    let mut f = make_floor(1, "1F");
    f.rooms
        .push(make_room("南室", RoomKind::Living, rect(0, 0, 3, 1)));
    f.rooms
        .push(make_room("北室", RoomKind::Bedroom, rect(0, 2, 3, 3)));
    f.rooms
        .push(make_room("西室", RoomKind::Storage, rect(0, 1, 1, 2)));
    f.rooms
        .push(make_room("東室", RoomKind::Storage, rect(2, 1, 3, 2)));
    f.walls
        .push(make_wall(0, 0, 3, 0, WallRole::Exterior, true));
    f.walls
        .push(make_wall(3, 0, 3, 3, WallRole::Exterior, true));
    f.walls
        .push(make_wall(3, 3, 0, 3, WallRole::Exterior, true));
    f.walls
        .push(make_wall(0, 3, 0, 0, WallRole::Exterior, true));
    let doc = base_single_floor_doc(f);
    let rep = validate_document(&doc, &blueprint_cfg());
    assert!(
        rep.diagnostics
            .iter()
            .any(|d| d.rule_id == "PLAN-001" && d.severity == Severity::Error),
        "expected PLAN-001 error for trapped void, got {:?}",
        rep.diagnostics
    );

    // 2) L字の凹み（外周接続）は屋外判定となり PLAN-001 なし
    let mut f2 = make_floor(1, "1F");
    f2.rooms
        .push(make_room("LDK", RoomKind::Living, rect(0, 0, 4, 2)));
    f2.rooms
        .push(make_room("寝室", RoomKind::Bedroom, rect(0, 2, 2, 4)));
    f2.walls
        .push(make_wall(0, 0, 4, 0, WallRole::Exterior, true));
    f2.walls
        .push(make_wall(4, 0, 4, 2, WallRole::Exterior, true));
    f2.walls
        .push(make_wall(4, 2, 2, 2, WallRole::Exterior, true));
    f2.walls
        .push(make_wall(2, 2, 2, 4, WallRole::Exterior, true));
    f2.walls
        .push(make_wall(2, 4, 0, 4, WallRole::Exterior, true));
    f2.walls
        .push(make_wall(0, 4, 0, 0, WallRole::Exterior, true));
    let doc2 = base_single_floor_doc(f2);
    let rep2 = validate_document(&doc2, &blueprint_cfg());
    assert!(
        !rep2.has_rule("PLAN-001"),
        "L-shape recessed exterior must not trigger PLAN-001, got {:?}",
        rep2.diagnostics
    );
}

#[test]
fn t_19v_02_plan002_hallway_ratio_and_2f_max_habitable() {
    let mut f2 = make_floor(2, "2F");
    // 廊下 16 cells (8畳) vs 最大居室 12 cells (6畳) -> ratio 24% > 20% かつ 廊下 > 最大居室
    f2.rooms
        .push(make_room("2Fホール", RoomKind::Hallway, rect(0, 0, 4, 4))); // 16
    f2.rooms
        .push(make_room("洋室1", RoomKind::Bedroom, rect(4, 0, 8, 3))); // 12
    f2.rooms
        .push(make_room("洋室2", RoomKind::Bedroom, rect(4, 3, 8, 6))); // 12
    let mut doc = base_single_floor_doc(f2);
    let rep = validate_document(&doc, &blueprint_cfg());
    assert!(
        rep.diagnostics
            .iter()
            .any(|d| d.rule_id == "PLAN-002" && d.severity == Severity::Error),
        "expected PLAN-002 error, got {:?}",
        rep.diagnostics
    );

    // 廊下 14% 以下 -> PLAN-002 なし
    let mut f_ok = make_floor(2, "2F");
    f_ok.rooms
        .push(make_room("廊下", RoomKind::Hallway, rect(0, 0, 2, 2))); // 4
    f_ok.rooms
        .push(make_room("主寝室", RoomKind::Bedroom, rect(2, 0, 6, 4))); // 16
    f_ok.rooms
        .push(make_room("洋室", RoomKind::Bedroom, rect(0, 2, 2, 7))); // 10 -> 4/30 = 13.3%
    doc.building.floors = vec![f_ok];
    let rep_ok = validate_document(&doc, &blueprint_cfg());
    assert!(!rep_ok.has_rule("PLAN-002"), "got {:?}", rep_ok.diagnostics);
}

#[test]
fn t_19v_03_plan003_isolated_window_only_and_walkthrough_bedroom() {
    let mut f2 = make_floor(2, "2F");
    f2.rooms
        .push(make_room("ホール", RoomKind::Hallway, rect(0, 0, 2, 2)));
    f2.rooms
        .push(make_room("部屋1", RoomKind::Bedroom, rect(2, 0, 4, 2)));
    f2.rooms
        .push(make_room("部屋2", RoomKind::Bedroom, rect(4, 0, 6, 2)));
    f2.rooms
        .push(make_room("孤立室", RoomKind::Storage, rect(0, 2, 2, 4)));
    let w_h_r1 = make_wall(2, 0, 2, 2, WallRole::InteriorPartition, false);
    let w_r1_r2 = make_wall(4, 0, 4, 2, WallRole::InteriorPartition, false);
    let w_iso = make_wall(0, 2, 2, 2, WallRole::InteriorPartition, false);
    let w_h_r1_id = w_h_r1.id;
    let w_r1_r2_id = w_r1_r2.id;
    let w_iso_id = w_iso.id;
    f2.walls.extend([w_h_r1, w_r1_r2, w_iso]);
    f2.openings.push(make_door(w_h_r1_id, 200, 780));
    f2.openings.push(make_door(w_r1_r2_id, 200, 780)); // 部屋1通り抜け
    f2.openings.push(make_window(w_iso_id, 200, 780)); // 窓のみ

    let doc = base_single_floor_doc(f2);
    let rep = validate_document(&doc, &blueprint_cfg());
    let plan003 = rep
        .diagnostics
        .iter()
        .find(|d| d.rule_id == "PLAN-003" && d.severity == Severity::Error)
        .expect("expected PLAN-003 error");
    assert!(plan003.message.contains("部屋2"));
    assert!(plan003.message.contains("孤立室"));
}

#[test]
fn t_19v_04_plan004_disconnected_room_polygon() {
    // 2つの 2x2P 区画を極細の 10mm 首（サブセル中心を通らない）で繋いだ単純ポリゴン -> PLAN-004 Error
    let mut f = make_floor(1, "1F");
    f.rooms.push(make_room(
        "飛び地収納",
        RoomKind::Storage,
        vec![
            Point2::new(0, 0),
            Point2::new(2 * P, 0),
            Point2::new(2 * P, 2 * P - 10),
            Point2::new(2 * P + 10, 2 * P - 10),
            Point2::new(2 * P + 10, 2 * P - 10),
            Point2::new(2 * P + 10, 2 * P),
            Point2::new(4 * P, 2 * P),
            Point2::new(4 * P, 4 * P),
            Point2::new(2 * P, 4 * P),
            Point2::new(2 * P, 2 * P),
            Point2::new(0, 2 * P),
        ],
    ));
    // Remove duplicate vertex at index 3/4
    f.rooms[0].polygon.remove(3);
    let doc = base_single_floor_doc(f);
    let rep = validate_document(&doc, &blueprint_cfg());
    assert!(
        rep.diagnostics
            .iter()
            .any(|d| d.rule_id == "PLAN-004" && d.severity == Severity::Error),
        "expected PLAN-004 error, got {:?}",
        rep.diagnostics
    );
}

#[test]
fn t_19v_05_plan005a_equipment_minimums() {
    // 1x3P 浴室 Error, 1x1P トイレ Error, 1x2P 階段 Error, 1x1P 洗面 Warning
    let mut f1 = make_floor(1, "1F");
    f1.rooms
        .push(make_room("細長浴室", RoomKind::Bathroom, rect(0, 0, 1, 3)));
    f1.rooms
        .push(make_room("極小トイレ", RoomKind::Toilet, rect(1, 0, 2, 1)));
    f1.rooms
        .push(make_room("独立手洗", RoomKind::Washroom, rect(2, 0, 3, 1)));
    f1.stairs.push(Stair {
        id: StairId::new_v4(),
        kind: StairKind::Straight,
        footprint: rect(3, 0, 4, 2),
        width: Mm(910),
        step_count: 14,
        riser_height: Mm(207),
        tread_depth: Mm(210),
        from_floor: f1.id,
        to_floor: FloorId::new_v4(),
        entry_side: None,
        exit_side: None,
        turn_direction: Default::default(),
        corner_style: Default::default(),
    });
    let doc = base_single_floor_doc(f1);
    let rep = validate_document(&doc, &blueprint_cfg());
    let p5a_errors = rep
        .diagnostics
        .iter()
        .filter(|d| d.rule_id == "PLAN-005A" && d.severity == Severity::Error)
        .count();
    assert_eq!(
        p5a_errors, 3,
        "expected 3 PLAN-005A errors, got {:?}",
        rep.diagnostics
    );
    assert!(
        rep.diagnostics.iter().any(|d| {
            d.rule_id == "PLAN-005A"
                && d.severity == Severity::Warning
                && d.message.contains("独立手洗")
        }),
        "expected Washroom warning, got {:?}",
        rep.diagnostics
    );

    // 正常サイズ: 2x2P 浴室, 1x2P トイレ, 2x2P 階段 -> PLAN-005A 0 件
    let mut f_ok = make_floor(1, "1F");
    f_ok.rooms
        .push(make_room("浴室", RoomKind::Bathroom, rect(0, 0, 2, 2)));
    f_ok.rooms
        .push(make_room("トイレ", RoomKind::Toilet, rect(2, 0, 3, 2)));
    f_ok.stairs.push(Stair {
        id: StairId::new_v4(),
        kind: StairKind::UShaped,
        footprint: rect(3, 0, 5, 2),
        width: Mm(910),
        step_count: 14,
        riser_height: Mm(207),
        tread_depth: Mm(210),
        from_floor: f_ok.id,
        to_floor: FloorId::new_v4(),
        entry_side: None,
        exit_side: None,
        turn_direction: Default::default(),
        corner_style: Default::default(),
    });
    let doc_ok = base_single_floor_doc(f_ok);
    let rep_ok = validate_document(&doc_ok, &blueprint_cfg());
    assert!(
        !rep_ok.has_rule("PLAN-005A"),
        "expected no PLAN-005A, got {:?}",
        rep_ok.diagnostics
    );
}

#[test]
fn t_19v_06_plan005b_narrow_bedroom_vs_l_shape_ldk() {
    let mut f = make_floor(1, "1F");
    f.rooms
        .push(make_room("狭寝室", RoomKind::Bedroom, rect(0, 0, 1, 4)));
    // L字 LDK: 本体 4x4 + キッチン引き込み 1x2
    f.rooms.push(make_room(
        "LDK",
        RoomKind::Living,
        vec![
            Point2::new(2 * P, 0),
            Point2::new(6 * P, 0),
            Point2::new(6 * P, 4 * P),
            Point2::new(7 * P, 4 * P),
            Point2::new(7 * P, 6 * P),
            Point2::new(6 * P, 6 * P),
            Point2::new(2 * P, 4 * P),
        ],
    ));
    // Clean orthogonal L-shape LDK
    f.rooms[1].polygon = vec![
        Point2::new(2 * P, 0),
        Point2::new(6 * P, 0),
        Point2::new(6 * P, 4 * P),
        Point2::new(7 * P, 4 * P),
        Point2::new(7 * P, 6 * P),
        Point2::new(2 * P, 6 * P),
    ];
    let doc = base_single_floor_doc(f);
    let rep = validate_document(&doc, &blueprint_cfg());
    let p5b: Vec<_> = rep
        .diagnostics
        .iter()
        .filter(|d| d.rule_id == "PLAN-005B" && d.severity == Severity::Error)
        .collect();
    assert_eq!(p5b.len(), 1, "expected only 狭寝室 error, got {:?}", p5b);
    assert!(p5b[0].message.contains("狭寝室"));
}

#[test]
fn t_19v_07_plan005c_reward_hacking_warnings_and_score_deduction() {
    let mut f = make_floor(1, "1F");
    // 2x2 本体 (4) + 1x2 突起 (2) -> max rect 4/6 = 66.7% < 80%
    f.rooms.push(make_room(
        "突起寝室",
        RoomKind::Bedroom,
        vec![
            Point2::new(0, 0),
            Point2::new(2 * P, 0),
            Point2::new(2 * P, 2 * P),
            Point2::new(4 * P, 2 * P),
            Point2::new(4 * P, 3 * P),
            Point2::new(0, 3 * P),
        ],
    ));
    // 0.5畳 (1x1P) 収納 3 室乱立
    f.rooms
        .push(make_room("収納1", RoomKind::Storage, rect(4, 0, 5, 1)));
    f.rooms
        .push(make_room("収納2", RoomKind::Storage, rect(5, 0, 6, 1)));
    f.rooms
        .push(make_room("収納3", RoomKind::Storage, rect(6, 0, 7, 1)));
    let doc = base_single_floor_doc(f);
    let rep = validate_document(&doc, &blueprint_cfg());
    assert!(
        rep.diagnostics.iter().any(|d| d.rule_id == "PLAN-005C"
            && d.severity == Severity::Warning
            && d.message.contains("複雑または突起")),
        "expected protrusion warning, got {:?}",
        rep.diagnostics
    );
    assert!(
        rep.diagnostics.iter().any(|d| d.rule_id == "PLAN-005C"
            && d.severity == Severity::Warning
            && d.message.contains("極小収納")),
        "expected tiny storage warning, got {:?}",
        rep.diagnostics
    );
    assert!(
        !rep.diagnostics
            .iter()
            .any(|d| d.rule_id == "PLAN-005C" && d.severity == Severity::Error)
    );
    let score = score_floorplan_quality(&doc, &rep);
    assert!(score.total < 100);
    assert!(score.deductions.iter().any(|d| d.rule_id == "PLAN-005C"));
}

#[test]
fn t_19v_08_struct001_exterior_wall_support_ratio() {
    let mut f1 = make_floor(1, "1F");
    f1.rooms
        .push(make_room("LDK", RoomKind::Living, rect(0, 0, 6, 6)));
    f1.walls
        .push(make_wall(0, 0, 6, 0, WallRole::Exterior, true));
    f1.walls
        .push(make_wall(6, 0, 6, 6, WallRole::Exterior, true));
    f1.walls
        .push(make_wall(6, 6, 0, 6, WallRole::Exterior, true));
    f1.walls
        .push(make_wall(0, 6, 0, 0, WallRole::Exterior, true));

    // ケースA: 2F (4x4, 1F南西寄せ) -> 外壁 16P 中 8P (50%) が下階直上 -> Warningのみ、Errorなし
    let mut f2_ok = make_floor(2, "2F");
    f2_ok
        .rooms
        .push(make_room("主寝室", RoomKind::Bedroom, rect(0, 0, 4, 4)));
    f2_ok
        .walls
        .push(make_wall(0, 0, 4, 0, WallRole::Exterior, true));
    f2_ok
        .walls
        .push(make_wall(0, 4, 0, 0, WallRole::Exterior, true));
    f2_ok
        .walls
        .push(make_wall(4, 0, 4, 4, WallRole::Exterior, false));
    f2_ok
        .walls
        .push(make_wall(4, 4, 0, 4, WallRole::Exterior, false));

    let mut doc = base_single_floor_doc(f1.clone());
    doc.building.floors.push(f2_ok);
    let rep_ok = validate_document(&doc, &blueprint_cfg());
    assert!(
        !rep_ok
            .diagnostics
            .iter()
            .any(|d| d.rule_id == "STRUCT-001" && d.severity == Severity::Error),
        "50% support ratio must not error, got {:?}",
        rep_ok.diagnostics
    );
    assert!(
        rep_ok
            .diagnostics
            .iter()
            .any(|d| d.rule_id == "STRUCT-001" && d.severity == Severity::Warning)
    );

    // ケースB: 2F (2x2, 1F中央浮き) -> 外壁直下率 0% < 50% -> Error
    let mut f2_bad = make_floor(2, "2F");
    f2_bad
        .rooms
        .push(make_room("浮部屋", RoomKind::Bedroom, rect(2, 2, 4, 4)));
    f2_bad
        .walls
        .push(make_wall(2, 2, 4, 2, WallRole::Exterior, false));
    f2_bad
        .walls
        .push(make_wall(4, 2, 4, 4, WallRole::Exterior, false));
    f2_bad
        .walls
        .push(make_wall(4, 4, 2, 4, WallRole::Exterior, false));
    f2_bad
        .walls
        .push(make_wall(2, 4, 2, 2, WallRole::Exterior, false));
    doc.building.floors = vec![f1, f2_bad];
    let rep_bad = validate_document(&doc, &blueprint_cfg());
    assert!(
        rep_bad.diagnostics.iter().any(|d| d.rule_id == "STRUCT-001"
            && d.severity == Severity::Error
            && d.message.contains("外壁直下率")),
        "0% support ratio must error, got {:?}",
        rep_bad.diagnostics
    );
}

#[test]
fn t_19v_09_struct001_overhang_and_balcony_cantilever() {
    let mut f1 = make_floor(1, "1F");
    f1.rooms
        .push(make_room("LDK", RoomKind::Living, rect(0, 0, 4, 4)));
    f1.walls
        .push(make_wall(0, 0, 4, 0, WallRole::Exterior, true));
    f1.walls
        .push(make_wall(4, 0, 4, 4, WallRole::Exterior, true));
    f1.walls
        .push(make_wall(4, 4, 0, 4, WallRole::Exterior, true));
    f1.walls
        .push(make_wall(0, 4, 0, 0, WallRole::Exterior, true));

    // 1P 片持ちバルコニー -> Warning のみ
    let mut f2_bal_ok = make_floor(2, "2F");
    f2_bal_ok
        .rooms
        .push(make_room("寝室", RoomKind::Bedroom, rect(0, 0, 4, 4)));
    f2_bal_ok.rooms.push(make_room(
        "バルコニー",
        RoomKind::Balcony,
        rect(0, -1, 4, 0),
    ));
    let mut doc = base_single_floor_doc(f1.clone());
    doc.building.floors.push(f2_bal_ok);
    let rep = validate_document(&doc, &blueprint_cfg());
    assert!(rep.diagnostics.iter().any(|d| d.rule_id == "STRUCT-001"
        && d.severity == Severity::Warning
        && d.message.contains("バルコニー")));
    assert!(
        !rep.diagnostics
            .iter()
            .any(|d| d.rule_id == "STRUCT-001" && d.severity == Severity::Error)
    );

    // 2P 片持ちバルコニー -> Error
    let mut f2_bal_bad = make_floor(2, "2F");
    f2_bal_bad
        .rooms
        .push(make_room("寝室", RoomKind::Bedroom, rect(0, 0, 4, 4)));
    f2_bal_bad.rooms.push(make_room(
        "過大バルコニー",
        RoomKind::Balcony,
        rect(0, -2, 4, 0),
    ));
    doc.building.floors = vec![f1.clone(), f2_bal_bad];
    let rep2 = validate_document(&doc, &blueprint_cfg());
    assert!(rep2.diagnostics.iter().any(|d| d.rule_id == "STRUCT-001"
        && d.severity == Severity::Error
        && d.message.contains("過大バルコニー")));

    // 2F 居室はみ出し -> Error
    let mut f2_room_bad = make_floor(2, "2F");
    f2_room_bad
        .rooms
        .push(make_room("宙浮き寝室", RoomKind::Bedroom, rect(0, 0, 5, 4)));
    doc.building.floors = vec![f1, f2_room_bad];
    let rep3 = validate_document(&doc, &blueprint_cfg());
    assert!(rep3.diagnostics.iter().any(|d| d.rule_id == "STRUCT-001"
        && d.severity == Severity::Error
        && d.message.contains("宙浮き寝室")));
}

#[test]
fn t_19v_10_struct003_blocked_stair_entry_and_exit() {
    let mut f1 = make_floor(1, "1F");
    let mut f2 = make_floor(2, "2F");
    f1.rooms
        .push(make_room("ホール", RoomKind::Hallway, rect(0, 0, 2, 4)));
    f2.rooms
        .push(make_room("階段吹抜", RoomKind::Void, rect(2, 0, 3, 4)));
    f2.rooms
        .push(make_room("2Fホール", RoomKind::Hallway, rect(0, 0, 2, 4)));
    f1.stairs.push(Stair {
        id: StairId::new_v4(),
        kind: StairKind::Straight,
        footprint: rect(2, 0, 3, 4),
        width: Mm(910),
        step_count: 14,
        riser_height: Mm(207),
        tread_depth: Mm(210),
        from_floor: f1.id,
        to_floor: f2.id,
        entry_side: None,
        exit_side: None,
        turn_direction: Default::default(),
        corner_style: Default::default(),
    });
    // 1F と 2F の両方で階段とホールの境界を全周ソリッド壁で塞ぐ
    f1.walls
        .push(make_wall(2, 0, 2, 4, WallRole::InteriorPartition, true));
    f2.walls
        .push(make_wall(2, 0, 2, 4, WallRole::InteriorPartition, true));

    let mut doc = base_single_floor_doc(f1);
    doc.building.floors.push(f2);
    let rep = validate_document(&doc, &blueprint_cfg());
    let s3_errs: Vec<_> = rep
        .diagnostics
        .iter()
        .filter(|d| d.rule_id == "STRUCT-003" && d.severity == Severity::Error)
        .collect();
    assert!(
        s3_errs.len() >= 2,
        "expected entry & exit errors, got {:?}",
        s3_errs
    );
}

#[test]
fn t_19v_11_wall_001_002_003_rules() {
    // WALL-001: 外壁未閉合（1辺抜け）＋ T字分割正規化で正常閉合は通過
    let mut f = make_floor(1, "1F");
    f.rooms
        .push(make_room("LDK", RoomKind::Living, rect(0, 0, 4, 4)));
    f.walls
        .push(make_wall(0, 0, 4, 0, WallRole::Exterior, true));
    f.walls
        .push(make_wall(4, 0, 4, 4, WallRole::Exterior, true));
    f.walls
        .push(make_wall(4, 4, 0, 4, WallRole::Exterior, true));
    // 西壁抜け
    let doc = base_single_floor_doc(f);
    let rep = validate_document(&doc, &blueprint_cfg());
    assert!(rep.has_rule("WALL-001"), "got {:?}", rep.diagnostics);

    // WALL-002: 重複壁 (>= 100mm)
    let mut f2 = make_floor(1, "1F");
    f2.rooms
        .push(make_room("LDK", RoomKind::Living, rect(0, 0, 4, 4)));
    f2.walls
        .push(make_wall(0, 0, 4, 0, WallRole::Exterior, true));
    f2.walls
        .push(make_wall(1, 0, 3, 0, WallRole::Exterior, true)); // 重複
    let doc2 = base_single_floor_doc(f2);
    let rep2 = validate_document(&doc2, &blueprint_cfg());
    assert!(rep2.has_rule("WALL-002"), "got {:?}", rep2.diagnostics);

    // WALL-003: 部屋貫通壁
    let mut f3 = make_floor(1, "1F");
    f3.rooms
        .push(make_room("LDK", RoomKind::Living, rect(0, 0, 4, 4)));
    f3.walls
        .push(make_wall(2, 0, 2, 4, WallRole::InteriorPartition, false)); // 内部貫通
    let doc3 = base_single_floor_doc(f3);
    let rep3 = validate_document(&doc3, &blueprint_cfg());
    assert!(rep3.has_rule("WALL-003"), "got {:?}", rep3.diagnostics);
}

#[test]
fn t_19v_15_default_profile_is_core_geometry_only_and_preserves_sample() {
    let cfg = ValidationConfig::default();
    assert_eq!(cfg.profile, ValidationProfile::CoreGeometryOnly);
    let doc = sample_two_story_house();
    let rep = validate_document(&doc, &cfg);
    assert!(
        rep.diagnostics.is_empty(),
        "default CoreGeometryOnly must stay spotless, got {:?}",
        rep.diagnostics
    );
}

#[test]
fn t_19v_16_struct003_interior_stair_and_sample_two_story_house() {
    // 1. sample_two_story_house() は 1F 玄関・ホール内包階段と 2F 廊下隣接階段とも STRUCT-003 エラー 0 件であること
    let sample = sample_two_story_house();
    let sample_rep = validate_document(&sample, &blueprint_cfg());
    let sample_s3_errs: Vec<_> = sample_rep
        .diagnostics
        .iter()
        .filter(|d| d.rule_id == "STRUCT-003" && d.severity == Severity::Error)
        .collect();
    assert!(
        sample_s3_errs.is_empty(),
        "expected no STRUCT-003 errors for sample_two_story_house, got {:?}",
        sample_s3_errs
    );

    // 2. リビング内包階段（周囲開放）は通過し、全 4 辺を壁で囲うと Error になること
    let make_interior_stair_doc = |boxed_in: bool| {
        let mut f1 = make_floor(1, "1F");
        let mut f2 = make_floor(2, "2F");
        f1.rooms
            .push(make_room("LDK", RoomKind::Living, rect(0, 0, 6, 6)));
        f2.rooms
            .push(make_room("階段吹抜", RoomKind::Void, rect(2, 2, 4, 3)));
        f2.rooms
            .push(make_room("2Fホール", RoomKind::Hallway, rect(0, 0, 6, 2)));
        f1.stairs.push(Stair {
            id: StairId::new_v4(),
            kind: StairKind::Straight,
            footprint: rect(2, 2, 4, 3),
            width: Mm(910),
            step_count: 14,
            riser_height: Mm(207),
            tread_depth: Mm(210),
            from_floor: f1.id,
            to_floor: f2.id,
            entry_side: None,
            exit_side: None,
            turn_direction: Default::default(),
            corner_style: Default::default(),
        });
        if boxed_in {
            f1.walls
                .push(make_wall(2, 2, 4, 2, WallRole::InteriorPartition, false));
            f1.walls
                .push(make_wall(4, 2, 4, 3, WallRole::InteriorPartition, false));
            f1.walls
                .push(make_wall(4, 3, 2, 3, WallRole::InteriorPartition, false));
            f1.walls
                .push(make_wall(2, 3, 2, 2, WallRole::InteriorPartition, false));
        }
        let mut doc = base_single_floor_doc(f1);
        doc.building.floors.push(f2);
        doc
    };

    let open_rep = validate_document(&make_interior_stair_doc(false), &blueprint_cfg());
    assert!(
        !open_rep
            .diagnostics
            .iter()
            .any(|d| d.rule_id == "STRUCT-003" && d.severity == Severity::Error),
        "open interior stair should pass STRUCT-003, got {:?}",
        open_rep.diagnostics
    );

    let boxed_rep = validate_document(&make_interior_stair_doc(true), &blueprint_cfg());
    assert!(
        boxed_rep
            .diagnostics
            .iter()
            .any(|d| d.rule_id == "STRUCT-003" && d.severity == Severity::Error),
        "boxed-in interior stair should fail STRUCT-003, got {:?}",
        boxed_rep.diagnostics
    );
}

#[test]
fn t_19v_17_plan003_allows_bedroom_attached_closet_and_balcony_but_blocks_walkthrough() {
    // 1. ホール -> 子ども室1 -> 子ども室1CL(Storage) / バルコニー(Balcony) は PLAN-003 エラー 0 件
    let mut f2_ok = make_floor(2, "2F");
    f2_ok
        .rooms
        .push(make_room("ホール", RoomKind::Hallway, rect(0, 0, 2, 2)));
    f2_ok
        .rooms
        .push(make_room("子ども室1", RoomKind::Bedroom, rect(2, 0, 5, 3)));
    f2_ok.rooms.push(make_room(
        "子ども室1CL",
        RoomKind::Storage,
        rect(5, 0, 6, 2),
    ));
    f2_ok
        .rooms
        .push(make_room("バルコニー", RoomKind::Balcony, rect(2, 3, 5, 4)));
    let w_h_c = make_wall(2, 0, 2, 2, WallRole::InteriorPartition, false);
    let w_c_cl = make_wall(5, 0, 5, 2, WallRole::InteriorPartition, false);
    let w_c_bal = make_wall(2, 3, 5, 3, WallRole::Exterior, true);
    let w_h_c_id = w_h_c.id;
    let w_c_cl_id = w_c_cl.id;
    let w_c_bal_id = w_c_bal.id;
    f2_ok.walls.extend([w_h_c, w_c_cl, w_c_bal]);
    f2_ok.openings.push(make_door(w_h_c_id, 200, 780));
    f2_ok.openings.push(make_door(w_c_cl_id, 200, 780));
    f2_ok.openings.push(make_door(w_c_bal_id, 200, 780));

    let doc_ok = base_single_floor_doc(f2_ok.clone());
    let rep_ok = validate_document(&doc_ok, &blueprint_cfg());
    let p3_ok: Vec<_> = rep_ok
        .diagnostics
        .iter()
        .filter(|d| d.rule_id == "PLAN-003" && d.severity == Severity::Error)
        .collect();
    assert!(
        p3_ok.is_empty(),
        "bedroom-attached closet and balcony should pass PLAN-003, got {:?}",
        p3_ok
    );

    // 2. 子ども室1 -> 部屋2(Bedroom) の通り抜けは引き続き PLAN-003 エラーになること
    let mut f2_bad = f2_ok;
    f2_bad
        .rooms
        .push(make_room("部屋2", RoomKind::Bedroom, rect(5, 2, 7, 4)));
    let w_c_b2 = make_wall(5, 2, 5, 3, WallRole::InteriorPartition, false);
    let w_c_b2_id = w_c_b2.id;
    f2_bad.walls.push(w_c_b2);
    f2_bad.openings.push(make_door(w_c_b2_id, 50, 780));

    let doc_bad = base_single_floor_doc(f2_bad);
    let rep_bad = validate_document(&doc_bad, &blueprint_cfg());
    let p3_bad = rep_bad
        .diagnostics
        .iter()
        .find(|d| d.rule_id == "PLAN-003" && d.severity == Severity::Error)
        .expect("walkthrough bedroom must still trigger PLAN-003");
    assert!(
        p3_bad.message.contains("部屋2"),
        "expected 部屋2 in message, got {}",
        p3_bad.message
    );
    assert!(
        !p3_bad.message.contains("子ども室1CL") && !p3_bad.message.contains("バルコニー"),
        "closet and balcony must remain reachable, got {}",
        p3_bad.message
    );
}
