use hap_estimator::estimate_project;
use hap_model::fixtures::{empty_project, sample_two_story_house};
use hap_model::{
    Floor, FloorId, Mm, ModuleGrid, Point2, Room, RoomId, RoomKind, Stair, StairCornerStyle,
    StairId, StairKind, StairTurnDirection,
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
fn t_st_03_stair_no_double_count_and_standalone_stair_included() {
    // 1. sample_two_story_house() の 1F 階段は玄関・ホール内に内包されるため二重計上されない
    let doc = sample_two_story_house();
    let est = estimate_project(&doc).unwrap();
    let f1 = &est.floor_breakdown[0];
    assert!(
        f1.stair_area_m2.abs() < 1e-6,
        "room-contained stair must not be double-counted, got {}",
        f1.stair_area_m2
    );

    // 2. 部屋外に独立配置した階段（2m x 4m = 8m²）は純面積として延床へ算入される
    let mut standalone = empty_project("独立階段テスト", ModuleGrid::Meter1000 {});
    let f1_id = FloorId::new_v4();
    let f2_id = FloorId::new_v4();
    standalone.building.floors.push(Floor {
        id: f1_id,
        floor_index: 1,
        name: "1F".to_string(),
        fl_elevation: Mm(450),
        floor_height: Mm(2_900),
        default_ceiling_height: Mm(2_400),
        rooms: vec![Room {
            id: RoomId::new_v4(),
            name: "LDK".to_string(),
            kind: RoomKind::Living,
            polygon: rect(0, 0, 5_000, 4_000),
            ceiling_height_override: None,
            is_void: false,
            finish_ref_id: None,
            notes: String::new(),
        }],
        walls: vec![],
        columns: vec![],
        openings: vec![],
        stairs: vec![Stair {
            id: StairId::new_v4(),
            kind: StairKind::Straight,
            footprint: rect(5_000, 0, 7_000, 4_000),
            width: Mm(1_000),
            step_count: 14,
            riser_height: Mm(207),
            tread_depth: Mm(285),
            from_floor: f1_id,
            to_floor: f2_id,
            entry_side: None,
            exit_side: None,
            turn_direction: StairTurnDirection::Clockwise,
            corner_style: StairCornerStyle::FlatLanding,
        }],
        fixtures: Vec::new(),
    });
    let est_s = estimate_project(&standalone).unwrap();
    assert!((est_s.floor_breakdown[0].stair_area_m2 - 8.0).abs() < 1e-6);
    assert!((est_s.floor_breakdown[0].floor_area_m2 - 28.0).abs() < 1e-6);
}

#[test]
fn t_st_03_balcony_1m_2m_and_inner_balcony_rules() {
    let mut doc = empty_project("バルコニー算入テスト", ModuleGrid::Meter1000 {});
    doc.metadata.estimate_profile.void_area_factor = 0.5;
    let f1_id = FloorId::new_v4();

    // 開放バルコニー出幅 2.5m x 幅 4.0m = 10.0m²
    // 建築面積: (2.5 - 1.0) / 2.5 * 10 = 6.0m²
    // 延床面積: (2.5 - 2.0) / 2.5 * 10 = 2.0m²
    // 不算入分: 8.0m² -> 施工面積へは 8.0 * 0.5 = 4.0m² 加算（二重計上なし）
    doc.building.floors.push(Floor {
        id: f1_id,
        floor_index: 1,
        name: "1F".to_string(),
        fl_elevation: Mm(450),
        floor_height: Mm(2_900),
        default_ceiling_height: Mm(2_400),
        rooms: vec![
            Room {
                id: RoomId::new_v4(),
                name: "主寝室".to_string(),
                kind: RoomKind::Bedroom,
                polygon: rect(0, 2_500, 4_000, 6_500),
                ceiling_height_override: None,
                is_void: false,
                finish_ref_id: None,
                notes: String::new(),
            },
            Room {
                id: RoomId::new_v4(),
                name: "バルコニー".to_string(),
                kind: RoomKind::Balcony,
                polygon: rect(0, 0, 4_000, 2_500),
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
        fixtures: Vec::new(),
    });

    let est = estimate_project(&doc).unwrap();
    let f1 = &est.floor_breakdown[0];
    assert!((f1.balcony_building_taxable_m2 - 6.0).abs() < 1e-6);
    assert!((f1.balcony_floor_taxable_m2 - 2.0).abs() < 1e-6);
    assert!((f1.floor_area_m2 - 18.0).abs() < 1e-6);
    assert!((f1.construction_area_m2 - 22.0).abs() < 1e-6);

    // 三方壁囲い（インナーバルコニー）は 100% 算入
    let mut inner_doc = empty_project("インナーバルコニー", ModuleGrid::Meter1000 {});
    inner_doc.building.floors.push(Floor {
        id: FloorId::new_v4(),
        floor_index: 1,
        name: "1F".to_string(),
        fl_elevation: Mm(450),
        floor_height: Mm(2_900),
        default_ceiling_height: Mm(2_400),
        rooms: vec![
            Room {
                id: RoomId::new_v4(),
                name: "北室".to_string(),
                kind: RoomKind::Living,
                polygon: rect(0, 2_000, 4_000, 6_000),
                ceiling_height_override: None,
                is_void: false,
                finish_ref_id: None,
                notes: String::new(),
            },
            Room {
                id: RoomId::new_v4(),
                name: "西室".to_string(),
                kind: RoomKind::Bedroom,
                polygon: rect(-2_000, 0, 0, 2_000),
                ceiling_height_override: None,
                is_void: false,
                finish_ref_id: None,
                notes: String::new(),
            },
            Room {
                id: RoomId::new_v4(),
                name: "東室".to_string(),
                kind: RoomKind::Bedroom,
                polygon: rect(4_000, 0, 6_000, 2_000),
                ceiling_height_override: None,
                is_void: false,
                finish_ref_id: None,
                notes: String::new(),
            },
            Room {
                id: RoomId::new_v4(),
                name: "インナーバルコニー".to_string(),
                kind: RoomKind::Balcony,
                polygon: rect(0, 0, 4_000, 2_000),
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
        fixtures: Vec::new(),
    });
    let est_in = estimate_project(&inner_doc).unwrap();
    let fi = &est_in.floor_breakdown[0];
    assert!((fi.balcony_floor_taxable_m2 - 8.0).abs() < 1e-6);
    assert!((fi.balcony_building_taxable_m2 - 8.0).abs() < 1e-6);
}
