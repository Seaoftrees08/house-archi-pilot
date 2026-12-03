use hap_model::fixtures::sample_two_story_house;
use hap_model::{
    Mm, Opening, OpeningId, OpeningKind, Point2, SwingDirection, SwingSide, Wall, WallId, WallRole,
};
use hap_validator::{ValidationConfig, validate_document};

#[test]
fn complete_two_story_fixture_has_zero_errors_and_warnings() {
    let doc = sample_two_story_house();
    let report = validate_document(&doc, &ValidationConfig::default());
    assert!(
        report.diagnostics.is_empty(),
        "expected no diagnostics, got: {:?}",
        report.diagnostics
    );
}

#[test]
fn t_v01_room_closure_and_1mm_overlap() {
    let mut doc = sample_two_story_house();
    // 隣接部屋は辺共有のみでパス済み。1mm 重複させると ROOM-003 Error
    doc.building.floors[0].rooms[2].polygon = vec![
        Point2::new(3_639, 0),
        Point2::new(9_100, 0),
        Point2::new(9_100, 7_280),
        Point2::new(3_639, 7_280),
    ];
    let report = validate_document(&doc, &ValidationConfig::default());
    assert!(report.has_rule("ROOM-003"));

    // 未閉合（頂点2点）で ROOM-001 Error
    let mut doc2 = sample_two_story_house();
    doc2.building.floors[0].rooms[0].polygon = vec![Point2::new(0, 0), Point2::new(1000, 0)];
    let report2 = validate_document(&doc2, &ValidationConfig::default());
    assert!(report2.has_rule("ROOM-001"));
}

#[test]
fn t_v02_dimension_checks_ceiling_and_opening_height() {
    let mut doc = sample_two_story_house();
    // sill_height(2000) + height(1000) > wall.height(2900) -> DIM-003
    doc.building.floors[0].openings[0].sill_height = Mm(2_000);
    doc.building.floors[0].openings[0].height = Mm(1_000);
    let report = validate_document(&doc, &ValidationConfig::default());
    assert!(report.has_rule("DIM-003"));

    // default_ceiling_height > floor_height -> DIM-002
    let mut doc2 = sample_two_story_house();
    doc2.building.floors[0].default_ceiling_height = Mm(3_000);
    let report2 = validate_document(&doc2, &ValidationConfig::default());
    assert!(report2.has_rule("DIM-002"));
}

#[test]
fn t_v03_opening_wall_bounds_and_same_wall_overlap() {
    let mut doc = sample_two_story_house();
    // 試験用に長さ 1820mm の壁を追加
    let test_wall_id = WallId::new_v4();
    doc.building.floors[0].walls.push(Wall {
        id: test_wall_id,
        start: Point2::new(4_000, 3_640),
        end: Point2::new(5_820, 3_640),
        thickness: Mm(120),
        height: Mm(2_700),
        role: WallRole::InteriorPartition,
        is_load_bearing: false,
        material_ref_id: None,
    });
    doc.building.floors[0].openings.push(Opening {
        id: OpeningId::new_v4(),
        wall_id: test_wall_id,
        kind: OpeningKind::Window,
        offset_from_start: Mm(1_000),
        width: Mm(820),
        height: Mm(1_000),
        sill_height: Mm(900),
        swing_side: SwingSide::Left,
        swing_direction: SwingDirection::None,
    });
    let ok = validate_document(&doc, &ValidationConfig::default());
    assert!(!ok.has_rule("OPEN-002"));

    // 821mm にすると 1mm はみ出して OPEN-002 Error
    doc.building.floors[0].openings.last_mut().unwrap().width = Mm(821);
    let err = validate_document(&doc, &ValidationConfig::default());
    assert!(err.has_rule("OPEN-002"));

    // 同じ壁に重複建具を置くと OPEN-003
    doc.building.floors[0].openings.last_mut().unwrap().width = Mm(800);
    doc.building.floors[0].openings.push(Opening {
        id: OpeningId::new_v4(),
        wall_id: test_wall_id,
        kind: OpeningKind::Window,
        offset_from_start: Mm(1_500),
        width: Mm(300),
        height: Mm(1_000),
        sill_height: Mm(900),
        swing_side: SwingSide::Left,
        swing_direction: SwingDirection::None,
    });
    let overlap = validate_document(&doc, &ValidationConfig::default());
    assert!(overlap.has_rule("OPEN-003"));
}

#[test]
fn t_v04_door_sweep_interference_with_wall_and_door() {
    let mut doc = sample_two_story_house();
    // 玄関ドア (南壁 x=1000..1900, 半径 900 北側へ開く) の近くに直交壁を追加して干渉させる
    doc.building.floors[0].walls.push(Wall {
        id: WallId::new_v4(),
        start: Point2::new(1_500, 0),
        end: Point2::new(1_500, 1_500),
        thickness: Mm(120),
        height: Mm(2_900),
        role: WallRole::InteriorPartition,
        is_load_bearing: false,
        material_ref_id: None,
    });
    let report = validate_document(&doc, &ValidationConfig::default());
    assert!(report.has_rule("OPEN-004"));

    // ドア同士の開閉軌跡干渉
    let mut doc2 = sample_two_story_house();
    let mid_wall_id = doc2.building.floors[0].walls[4].id; // (3640,0)->(3640,7280)
    // 開口1: offset 5000, width 900, Right(東/+X)へ Pull
    doc2.building.floors[0].openings.push(Opening {
        id: OpeningId::new_v4(),
        wall_id: mid_wall_id,
        kind: OpeningKind::HingedDoor,
        offset_from_start: Mm(5_600),
        width: Mm(900),
        height: Mm(2_000),
        sill_height: Mm(0),
        swing_side: SwingSide::Right,
        swing_direction: SwingDirection::Pull,
    });
    let north_wall_id = doc2.building.floors[0].walls[2].id; // 北壁 (9100,7280)->(0,7280)
    doc2.building.floors[0].openings.push(Opening {
        id: OpeningId::new_v4(),
        wall_id: north_wall_id,
        kind: OpeningKind::HingedDoor,
        offset_from_start: Mm(5_000), // x=4100->3200, Left(南/-Y)へ Pull
        width: Mm(900),
        height: Mm(2_000),
        sill_height: Mm(0),
        swing_side: SwingSide::Left,
        swing_direction: SwingDirection::Pull,
    });
    let report2 = validate_document(&doc2, &ValidationConfig::default());
    assert!(report2.has_rule("OPEN-004"));

    // 境界値: 玄関ドア (radius 900, hinge (1000,0), 北へ900なので y=900 まで) に対し
    // y=901 の壁（1mm 離隔）はパス、y=899 の壁（1mm 重複）は OPEN-004
    let mut doc3 = sample_two_story_house();
    doc3.building.floors[0].walls.push(Wall {
        id: WallId::new_v4(),
        start: Point2::new(1_000, 901),
        end: Point2::new(2_000, 901),
        thickness: Mm(120),
        height: Mm(2_900),
        role: WallRole::InteriorPartition,
        is_load_bearing: false,
        material_ref_id: None,
    });
    assert!(
        !validate_document(&doc3, &ValidationConfig::default()).has_rule("OPEN-004"),
        "1mm clearance must pass"
    );

    doc3.building.floors[0].walls.last_mut().unwrap().start.y = Mm(899);
    doc3.building.floors[0].walls.last_mut().unwrap().end.y = Mm(899);
    assert!(
        validate_document(&doc3, &ValidationConfig::default()).has_rule("OPEN-004"),
        "overlapping door sweep must trigger OPEN-004"
    );
}

#[test]
fn t_v05_upper_wall_alignment_through_column_and_stair_void() {
    // 2F 耐力壁を 455mm ズラす -> STRUCT-001 Error
    let mut doc = sample_two_story_house();
    doc.building.floors[1].walls[4].start.x = Mm(3_640 + 455);
    doc.building.floors[1].walls[4].end.x = Mm(3_640 + 455);
    let report = validate_document(&doc, &ValidationConfig::default());
    assert!(report.has_rule("STRUCT-001"));

    // 通し柱を2Fから削除 -> STRUCT-002 Error
    let mut doc2 = sample_two_story_house();
    doc2.building.floors[1].columns.pop();
    let report2 = validate_document(&doc2, &ValidationConfig::default());
    assert!(report2.has_rule("STRUCT-002"));

    // 2F 階段吹抜を削除して通常居室のみにする -> STRUCT-003 Error
    let mut doc3 = sample_two_story_house();
    doc3.building.floors[1].rooms[0].is_void = false;
    doc3.building.floors[1].rooms[0].kind = hap_model::RoomKind::Hallway;
    let report3 = validate_document(&doc3, &ValidationConfig::default());
    assert!(report3.has_rule("STRUCT-003"));

    // 2F 吹抜が階段の一部しか覆っていない場合も STRUCT-003 Error
    let mut doc4 = sample_two_story_house();
    doc4.building.floors[1].rooms[0].polygon = vec![
        Point2::new(1_820, 1_820),
        Point2::new(2_730, 1_820),
        Point2::new(2_730, 2_730),
        Point2::new(1_820, 2_730),
    ];
    let report4 = validate_document(&doc4, &ValidationConfig::default());
    assert!(report4.has_rule("STRUCT-003"));

    // 1F 壁を 2 本に分割しても上階壁直下を連続被覆していれば STRUCT-001 パス
    let mut doc5 = sample_two_story_house();
    let mid_wall = doc5.building.floors[0].walls.remove(4);
    doc5.building.floors[0]
        .openings
        .retain(|o| o.wall_id != mid_wall.id);
    doc5.building.floors[0].walls.push(Wall {
        id: WallId::new_v4(),
        start: Point2::new(3_640, 0),
        end: Point2::new(3_640, 3_640),
        thickness: Mm(120),
        height: Mm(2_900),
        role: WallRole::InteriorPartition,
        is_load_bearing: true,
        material_ref_id: None,
    });
    doc5.building.floors[0].walls.push(Wall {
        id: WallId::new_v4(),
        start: Point2::new(3_640, 3_640),
        end: Point2::new(3_640, 7_280),
        thickness: Mm(120),
        height: Mm(2_900),
        role: WallRole::InteriorPartition,
        is_load_bearing: true,
        material_ref_id: None,
    });
    assert!(
        !validate_document(&doc5, &ValidationConfig::default()).has_rule("STRUCT-001"),
        "split lower walls covering upper wall must pass"
    );

    // 2F 通し柱を管柱 (Post) へ変えると STRUCT-002 Error
    let mut doc6 = sample_two_story_house();
    doc6.building.floors[1].columns[0].kind = hap_model::ColumnKind::Post;
    assert!(validate_document(&doc6, &ValidationConfig::default()).has_rule("STRUCT-002"));
}
