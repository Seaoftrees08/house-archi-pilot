use hap_geometry::{
    compute_default_room_fixtures, compute_fixture_polygons, compute_floor_furniture_guides,
    fixture_local_to_world, standard_fixture_presets,
};
use hap_model::{
    CardinalSide, Fixture, FixtureId, FixtureSpec, Floor, FloorId, FurnitureGuideKind,
    KitchenLayout, Mm, Point2, Room, RoomId, RoomKind, SwingSide, ToiletStyle, VanityStyle,
};

fn rect(x0: i64, y0: i64, x1: i64, y1: i64) -> Vec<Point2> {
    vec![
        Point2::new(x0, y0),
        Point2::new(x1, y0),
        Point2::new(x1, y1),
        Point2::new(x0, y1),
    ]
}

fn empty_floor(rooms: Vec<Room>) -> Floor {
    Floor {
        id: FloorId::new_v4(),
        floor_index: 1,
        name: "1F".to_string(),
        fl_elevation: Mm(450),
        floor_height: Mm(2_900),
        default_ceiling_height: Mm(2_400),
        rooms,
        walls: Vec::new(),
        columns: Vec::new(),
        openings: Vec::new(),
        stairs: Vec::new(),
        fixtures: Vec::new(),
    }
}

#[test]
fn t_st_06_fixture_local_to_world_and_five_kitchen_layouts() {
    // facing = North (+V=(0,1), +U=(1,0)): origin=(1000,2000) は背面左端
    assert_eq!(
        fixture_local_to_world(Point2::new(1000, 2000), CardinalSide::North, 500.0, 300.0),
        Point2::new(1500, 2300)
    );
    // facing = South (+V=(0,-1), +U=(-1,0))
    assert_eq!(
        fixture_local_to_world(Point2::new(1000, 2000), CardinalSide::South, 500.0, 300.0),
        Point2::new(500, 1700)
    );

    // L型 左右勝手の違いで 6 頂点ポリゴンが異なること
    let l_right = Fixture {
        id: FixtureId::new_v4(),
        room_id: None,
        name: "L右".to_string(),
        spec: FixtureSpec::Kitchen {
            layout: KitchenLayout::LStyle,
            secondary_length_mm: Some(Mm(1_800)),
            l_turn_side: Some(SwingSide::Right),
            aisle_width_mm: Some(Mm(950)),
            has_cupboard: true,
        },
        origin: Point2::new(0, 0),
        facing: CardinalSide::North,
        width: Mm(2_550),
        depth: Mm(650),
        height: Mm(850),
        elevation: Mm(0),
        preset_id: Some("kitchen_l_2550".to_string()),
    };
    let mut l_left = l_right.clone();
    l_left.id = FixtureId::new_v4();
    if let FixtureSpec::Kitchen { l_turn_side, .. } = &mut l_left.spec {
        *l_turn_side = Some(SwingSide::Left);
    }

    let g_right = compute_fixture_polygons(&l_right);
    let g_left = compute_fixture_polygons(&l_left);
    assert_eq!(g_right.polygon.len(), 6);
    assert_eq!(g_left.polygon.len(), 6);
    assert_ne!(g_right.polygon, g_left.polygon);
    // 背面カップボードが aisle=950mm 離隔して生成されること (v: -1400..-950)
    assert_eq!(g_right.secondary_polygons.len(), 1);
    let cup_max_y = g_right.secondary_polygons[0]
        .iter()
        .map(|p| p.y.0)
        .max()
        .unwrap();
    let cup_min_y = g_right.secondary_polygons[0]
        .iter()
        .map(|p| p.y.0)
        .min()
        .unwrap();
    assert_eq!(cup_max_y, -950);
    assert_eq!(cup_min_y, -1400);

    // II型キッチンは副列が aisle_width_mm 離隔して生成されること
    let ii = Fixture {
        id: FixtureId::new_v4(),
        room_id: None,
        name: "II型".to_string(),
        spec: FixtureSpec::Kitchen {
            layout: KitchenLayout::ParallelTwoRow,
            secondary_length_mm: None,
            l_turn_side: None,
            aisle_width_mm: Some(Mm(1_050)),
            has_cupboard: false,
        },
        origin: Point2::new(0, 0),
        facing: CardinalSide::North,
        width: Mm(1_800),
        depth: Mm(650),
        height: Mm(850),
        elevation: Mm(0),
        preset_id: None,
    };
    let g_ii = compute_fixture_polygons(&ii);
    assert_eq!(g_ii.secondary_polygons.len(), 1);
    let sec_max_y = g_ii.secondary_polygons[0]
        .iter()
        .map(|p| p.y.0)
        .max()
        .unwrap();
    assert_eq!(sec_max_y, -1_050);

    // トイレ手洗いカウンター
    let toilet = Fixture {
        id: FixtureId::new_v4(),
        room_id: None,
        name: "トイレ".to_string(),
        spec: FixtureSpec::Toilet {
            style: ToiletStyle::Tankless,
            has_handwash_counter: true,
        },
        origin: Point2::new(0, 0),
        facing: CardinalSide::North,
        width: Mm(380),
        depth: Mm(670),
        height: Mm(550),
        elevation: Mm(0),
        preset_id: None,
    };
    assert_eq!(
        compute_fixture_polygons(&toilet).secondary_polygons.len(),
        1
    );

    // プリセットカタログ検証
    let presets = standard_fixture_presets();
    assert!(presets.iter().any(|p| p.id == "kitchen_i_2550"));
    assert!(presets.iter().any(|p| p.id == "kitchen_l_2550"));
    assert!(presets.iter().any(|p| p.id == "kitchen_parallel_1800"));
    assert!(presets.iter().any(|p| p.id == "toilet_tanked"));
    assert!(presets.iter().any(|p| p.id == "toilet_tankless"));
    assert!(presets.iter().any(|p| p.id == "bath_1616"));
    assert!(presets.iter().any(|p| p.id == "bath_1620"));
}

#[test]
fn t_st_06_default_fixtures_and_furniture_guides() {
    let ldk = Room {
        id: RoomId::new_v4(),
        name: "LDK".to_string(),
        kind: RoomKind::Living,
        polygon: rect(0, 0, 5_460, 4_550),
        ceiling_height_override: None,
        is_void: false,
        finish_ref_id: None,
        notes: String::new(),
    };
    let master = Room {
        id: RoomId::new_v4(),
        name: "主寝室".to_string(),
        kind: RoomKind::Bedroom,
        polygon: rect(5_460, 0, 9_100, 3_640),
        ceiling_height_override: None,
        is_void: false,
        finish_ref_id: None,
        notes: String::new(),
    };
    let child = Room {
        id: RoomId::new_v4(),
        name: "子ども部屋".to_string(),
        kind: RoomKind::Bedroom,
        polygon: rect(5_460, 3_640, 8_190, 6_370),
        ceiling_height_override: None,
        is_void: false,
        finish_ref_id: None,
        notes: String::new(),
    };
    let wash = Room {
        id: RoomId::new_v4(),
        name: "洗面脱衣".to_string(),
        kind: RoomKind::Washroom,
        polygon: rect(0, 4_550, 2_730, 6_370),
        ceiling_height_override: None,
        is_void: false,
        finish_ref_id: None,
        notes: String::new(),
    };
    let floor = empty_floor(vec![ldk.clone(), master, child, wash.clone()]);

    // 自動配置 ID が決定論的・安定であること
    let ldk_fx_a = compute_default_room_fixtures(&floor, &ldk);
    let ldk_fx_b = compute_default_room_fixtures(&floor, &ldk);
    assert_eq!(ldk_fx_a, ldk_fx_b);
    assert_eq!(ldk_fx_a.len(), 1);
    let wash_fx = compute_default_room_fixtures(&floor, &wash);
    assert_eq!(wash_fx.len(), 2);
    assert!(matches!(
        wash_fx[0].spec,
        FixtureSpec::Vanity {
            style: VanityStyle::SingleBowl
        }
    ));

    // 家具ガイド算出
    let guides = compute_floor_furniture_guides(&floor);
    assert!(
        guides
            .iter()
            .any(|g| g.kind == FurnitureGuideKind::DiningSet)
    );
    assert!(guides.iter().any(|g| g.kind == FurnitureGuideKind::Sofa));
    assert!(
        guides
            .iter()
            .any(|g| g.kind == FurnitureGuideKind::DoubleBed)
    );
    assert!(
        guides
            .iter()
            .any(|g| g.kind == FurnitureGuideKind::SingleBed)
    );
    assert!(
        guides
            .iter()
            .any(|g| g.kind == FurnitureGuideKind::StudyDesk)
    );
}

#[test]
fn pr17_review_narrow_washroom_washer_and_separate_kitchen_no_duplicate() {
    // 1. 幅 1550mm の洗面室では洗濯機が東側にはみ出さないこと（洗濯機は省略）
    let narrow_wash = Room {
        id: RoomId::new_v4(),
        name: "洗面".to_string(),
        kind: RoomKind::Washroom,
        polygon: rect(0, 0, 1_550, 1_800),
        ceiling_height_override: None,
        is_void: false,
        finish_ref_id: None,
        notes: String::new(),
    };
    let floor1 = empty_floor(vec![narrow_wash.clone()]);
    let fx_wash = compute_default_room_fixtures(&floor1, &narrow_wash);
    assert_eq!(fx_wash.len(), 1);
    assert!(matches!(fx_wash[0].spec, FixtureSpec::Vanity { .. }));

    // 2. 独立した Kitchen と Living が同一階にある場合、Living にキッチンを重複配置しないこと
    let living = Room {
        id: RoomId::new_v4(),
        name: "リビング".to_string(),
        kind: RoomKind::Living,
        polygon: rect(0, 0, 4_000, 4_000),
        ceiling_height_override: None,
        is_void: false,
        finish_ref_id: None,
        notes: String::new(),
    };
    let kitchen = Room {
        id: RoomId::new_v4(),
        name: "キッチン".to_string(),
        kind: RoomKind::Kitchen,
        polygon: rect(4_000, 0, 7_000, 3_000),
        ceiling_height_override: None,
        is_void: false,
        finish_ref_id: None,
        notes: String::new(),
    };
    let floor2 = empty_floor(vec![living.clone(), kitchen.clone()]);
    assert!(compute_default_room_fixtures(&floor2, &living).is_empty());
    assert_eq!(compute_default_room_fixtures(&floor2, &kitchen).len(), 1);
}
