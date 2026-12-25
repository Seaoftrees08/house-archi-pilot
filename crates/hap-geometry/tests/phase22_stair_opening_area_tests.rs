use hap_geometry::{
    classify_opening_semantic_role, compute_floor_outer_dimensions, compute_stair_geometry,
    recommended_stair_dimensions,
};
use hap_model::{
    CardinalSide, Floor, FloorId, Mm, Opening, OpeningId, OpeningKind, OpeningSemanticRole, Point2,
    Room, RoomId, RoomKind, Stair, StairCornerStyle, StairId, StairKind, StairTurnDirection,
    SwingDirection, SwingSide, Wall, WallId, WallRole,
};

fn rect(x0: i64, y0: i64, x1: i64, y1: i64) -> Vec<Point2> {
    vec![
        Point2::new(x0, y0),
        Point2::new(x1, y0),
        Point2::new(x1, y1),
        Point2::new(x0, y1),
    ]
}

fn make_stair(
    kind: StairKind,
    corner_style: StairCornerStyle,
    footprint: Vec<Point2>,
    width: i64,
    step_count: u16,
    entry: Option<CardinalSide>,
    exit: Option<CardinalSide>,
) -> Stair {
    Stair {
        id: StairId::new_v4(),
        kind,
        footprint,
        width: Mm(width),
        step_count,
        riser_height: Mm(207),
        tread_depth: Mm(220),
        from_floor: FloorId::new_v4(),
        to_floor: FloorId::new_v4(),
        entry_side: entry,
        exit_side: exit,
        turn_direction: StairTurnDirection::Clockwise,
        corner_style,
    }
}

#[test]
fn t_st_02_stair_five_corner_styles_and_winder_300mm_measurement() {
    // 1. 直階段（標準）: 14段蹴上 -> 踏面13
    let st_flat = make_stair(
        StairKind::Straight,
        StairCornerStyle::FlatLanding,
        rect(0, 0, 910, 3_640),
        910,
        14,
        Some(CardinalSide::South),
        Some(CardinalSide::North),
    );
    let g_flat = compute_stair_geometry(&st_flat);
    assert_eq!(g_flat.straight_tread_count, 13);
    assert_eq!(g_flat.straight_run_mm, 3_640);
    assert!(g_flat.min_winder_tread_at_300mm.is_none());
    assert!(g_flat.landing_polygons.is_empty());

    // 2. 直階段（中踊り場付）: 1P消費 -> 直線踏面12
    let st_mid = make_stair(
        StairKind::Straight,
        StairCornerStyle::MidLanding,
        rect(0, 0, 910, 4_550),
        910,
        14,
        Some(CardinalSide::South),
        Some(CardinalSide::North),
    );
    let g_mid = compute_stair_geometry(&st_mid);
    assert_eq!(g_mid.straight_tread_count, 12);
    assert_eq!(g_mid.straight_run_mm, 3_640);
    assert_eq!(g_mid.landing_polygons.len(), 1);

    // 3. U字 1枚踊り場 / 2分割踊り場 / 4段回り / 6段回り
    let u_flat = compute_stair_geometry(&make_stair(
        StairKind::UShaped,
        StairCornerStyle::FlatLanding,
        rect(0, 0, 1_820, 2_730),
        910,
        14,
        Some(CardinalSide::South),
        Some(CardinalSide::South),
    ));
    assert_eq!(u_flat.straight_tread_count, 12);
    assert_eq!(u_flat.straight_run_mm, 3_640);

    let u_split = compute_stair_geometry(&make_stair(
        StairKind::UShaped,
        StairCornerStyle::SplitLanding2,
        rect(0, 0, 1_820, 2_730),
        910,
        14,
        Some(CardinalSide::South),
        Some(CardinalSide::South),
    ));
    assert_eq!(u_split.straight_tread_count, 11);
    assert_eq!(u_split.landing_polygons.len(), 2);

    let u_w2 = compute_stair_geometry(&make_stair(
        StairKind::UShaped,
        StairCornerStyle::Winder2Per90,
        rect(0, 0, 1_820, 1_820),
        910,
        14,
        Some(CardinalSide::South),
        Some(CardinalSide::South),
    ));
    assert_eq!(u_w2.straight_tread_count, 9);
    let w2 = u_w2.min_winder_tread_at_300mm.expect("winder metric");
    assert!(
        w2 >= 200,
        "45-deg winder at 300mm should be >= 200, got {w2}"
    );

    // 1坪 U字 6段回り: オフセット放射中心により >= 150mm 安定通過かつ < 170mm 安全注意域
    let u_w3 = compute_stair_geometry(&make_stair(
        StairKind::UShaped,
        StairCornerStyle::Winder3Per90,
        rect(0, 0, 1_820, 1_820),
        910,
        14,
        Some(CardinalSide::South),
        Some(CardinalSide::South),
    ));
    assert_eq!(u_w3.straight_tread_count, 7);
    let w3 = u_w3.min_winder_tread_at_300mm.expect("winder metric");
    assert!(
        (150..170).contains(&w3),
        "1-tsubo 6-winder should be in 150..170mm (legal pass + safety warning), got {w3}"
    );

    // 狭小変形（幅600mm）では 150mm 未満を検知できること
    let u_w3_narrow = compute_stair_geometry(&make_stair(
        StairKind::UShaped,
        StairCornerStyle::Winder3Per90,
        rect(0, 0, 1_200, 1_200),
        600,
        14,
        Some(CardinalSide::South),
        Some(CardinalSide::South),
    ));
    assert!(u_w3_narrow.min_winder_tread_at_300mm.unwrap() < 150);

    // L字 3段回り
    let l_w3 = compute_stair_geometry(&make_stair(
        StairKind::LShaped,
        StairCornerStyle::Winder3Per90,
        rect(0, 0, 1_820, 1_820),
        910,
        14,
        Some(CardinalSide::South),
        Some(CardinalSide::East),
    ));
    assert_eq!(l_w3.straight_tread_count, 10);
    assert!(l_w3.min_winder_tread_at_300mm.unwrap() >= 150);

    // recommended_stair_dimensions が階高 ±30mm に収まること
    let (steps, riser, tread) = recommended_stair_dimensions(
        Mm(2_900),
        StairKind::Straight,
        &rect(0, 0, 910, 3_640),
        StairCornerStyle::FlatLanding,
    );
    assert!(((steps as i64) * riser.0 - 2_900).abs() <= 30);
    assert!(tread.0 >= 200);
}

#[test]
fn t_st_02_opening_semantic_role_classification_all_seven_roles() {
    let w_ext = Wall {
        id: WallId::new_v4(),
        start: Point2::new(0, 0),
        end: Point2::new(7_280, 0),
        thickness: Mm(150),
        height: Mm(2_900),
        role: WallRole::Exterior,
        is_load_bearing: true,
        material_ref_id: None,
    };
    let w_int = Wall {
        id: WallId::new_v4(),
        start: Point2::new(1_820, 0),
        end: Point2::new(1_820, 3_640),
        thickness: Mm(120),
        height: Mm(2_900),
        role: WallRole::InteriorPartition,
        is_load_bearing: false,
        material_ref_id: None,
    };
    let floor = Floor {
        id: FloorId::new_v4(),
        floor_index: 1,
        name: "1F".to_string(),
        fl_elevation: Mm(450),
        floor_height: Mm(2_900),
        default_ceiling_height: Mm(2_400),
        rooms: vec![Room {
            id: RoomId::new_v4(),
            name: "玄関".to_string(),
            kind: RoomKind::Entrance,
            polygon: rect(0, 0, 1_820, 1_820),
            ceiling_height_override: None,
            is_void: false,
            finish_ref_id: None,
            notes: String::new(),
        }],
        walls: vec![w_ext.clone(), w_int.clone()],
        columns: vec![],
        openings: vec![],
        stairs: vec![],
        fixtures: Vec::new(),
    };

    let op = |wall_id, kind, off, w, h, sill| Opening {
        id: OpeningId::new_v4(),
        wall_id,
        kind,
        offset_from_start: Mm(off),
        width: Mm(w),
        height: Mm(h),
        sill_height: Mm(sill),
        swing_side: SwingSide::Left,
        swing_direction: SwingDirection::Pull,
    };

    assert_eq!(
        classify_opening_semantic_role(
            &floor,
            &w_ext,
            &op(w_ext.id, OpeningKind::HingedDoor, 200, 900, 2_100, 0)
        ),
        OpeningSemanticRole::EntranceDoor
    );
    assert_eq!(
        classify_opening_semantic_role(
            &floor,
            &w_ext,
            &op(w_ext.id, OpeningKind::HingedDoor, 3_000, 800, 2_000, 0)
        ),
        OpeningSemanticRole::ServiceDoor
    );
    assert_eq!(
        classify_opening_semantic_role(
            &floor,
            &w_int,
            &op(w_int.id, OpeningKind::SlidingDoor, 500, 800, 2_000, 0)
        ),
        OpeningSemanticRole::InteriorDoor
    );
    assert_eq!(
        classify_opening_semantic_role(
            &floor,
            &w_ext,
            &op(w_ext.id, OpeningKind::FixedWindow, 4_000, 600, 1_000, 900)
        ),
        OpeningSemanticRole::FixedWindow
    );
    assert_eq!(
        classify_opening_semantic_role(
            &floor,
            &w_ext,
            &op(w_ext.id, OpeningKind::Window, 4_000, 1_650, 2_000, 0)
        ),
        OpeningSemanticRole::SweepWindow
    );
    assert_eq!(
        classify_opening_semantic_role(
            &floor,
            &w_ext,
            &op(w_ext.id, OpeningKind::Window, 4_000, 1_200, 500, 1_800)
        ),
        OpeningSemanticRole::HighSideWindow
    );
    assert_eq!(
        classify_opening_semantic_role(
            &floor,
            &w_ext,
            &op(w_ext.id, OpeningKind::Window, 4_000, 1_200, 1_100, 900)
        ),
        OpeningSemanticRole::WaistWindow
    );

    let dims = compute_floor_outer_dimensions(&floor);
    assert_eq!(dims.len(), 4);
}

#[test]
fn pr17_review_multi_room_balcony_is_open_not_inner() {
    // 同幅2室（x: 0..2730, 2730..5460）にまたがるバルコニー（中点が間仕切り境界上）
    let bal = Room {
        id: RoomId::new_v4(),
        name: "バルコニー".to_string(),
        kind: RoomKind::Balcony,
        polygon: rect(0, 0, 5_460, 1_500),
        ceiling_height_override: None,
        is_void: false,
        finish_ref_id: None,
        notes: String::new(),
    };
    let floor = Floor {
        id: FloorId::new_v4(),
        floor_index: 2,
        name: "2F".to_string(),
        fl_elevation: Mm(2_900),
        floor_height: Mm(2_700),
        default_ceiling_height: Mm(2_400),
        rooms: vec![
            Room {
                id: RoomId::new_v4(),
                name: "子ども室A".to_string(),
                kind: RoomKind::Bedroom,
                polygon: rect(0, 1_500, 2_730, 5_140),
                ceiling_height_override: None,
                is_void: false,
                finish_ref_id: None,
                notes: String::new(),
            },
            Room {
                id: RoomId::new_v4(),
                name: "子ども室B".to_string(),
                kind: RoomKind::Bedroom,
                polygon: rect(2_730, 1_500, 5_460, 5_140),
                ceiling_height_override: None,
                is_void: false,
                finish_ref_id: None,
                notes: String::new(),
            },
            bal.clone(),
        ],
        walls: vec![],
        columns: vec![],
        openings: vec![],
        stairs: vec![],
        fixtures: vec![],
    };
    let info = hap_geometry::analyze_balcony_legal(&floor, &bal);
    assert!(!info.is_inner_balcony);
    assert_eq!(info.open_edge_count, 3);
    assert_eq!(info.projection_mm, 1_500);
}
