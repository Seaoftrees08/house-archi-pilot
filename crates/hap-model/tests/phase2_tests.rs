use hap_model::fixtures::sample_two_story_house;
use hap_model::{
    LockTarget, Mm, PluginId, Point2, ProjectDocument, RoofKind, Wall, WallId, WallRole,
};

#[test]
fn t_m04_two_story_fixture_roundtrip_and_invariants() {
    let doc = sample_two_story_house();
    doc.validate_invariants().expect("fixture must be valid");

    let json = serde_json::to_string_pretty(&doc).expect("serialize ProjectDocument");
    let decoded: ProjectDocument =
        serde_json::from_str(&json).expect("deserialize ProjectDocument");
    assert_eq!(doc, decoded);
}

#[test]
fn t_m05_invariants_reject_invalid_dimensions_and_unknown_fields() {
    let mut doc = sample_two_story_house();
    doc.building.floors[0].floor_height = Mm(0);
    assert!(doc.validate_invariants().is_err());

    let mut doc2 = sample_two_story_house();
    doc2.building.floors[0].openings[0].width = Mm(-100);
    assert!(doc2.validate_invariants().is_err());

    // 陸屋根（pitch 0）と天井高オーバーライド境界
    let mut doc3 = sample_two_story_house();
    doc3.building.roof.kind = RoofKind::Flat;
    doc3.building.roof.pitch_ratio_tenths = 0;
    doc3.building.floors[0].rooms[2].ceiling_height_override = None;
    assert!(doc3.validate_invariants().is_ok());

    doc3.building.roof.pitch_ratio_tenths = 10;
    assert!(doc3.validate_invariants().is_err());

    // 未知フィールド混入拒否
    let json = serde_json::to_string(&sample_two_story_house()).unwrap();
    let injected = json.replacen('{', r#"{"unexpected_field":123,"#, 1);
    assert!(serde_json::from_str::<ProjectDocument>(&injected).is_err());
}

#[test]
fn t_m06_floor_lock_inherits_to_all_children() {
    let mut doc = sample_two_story_house();
    let f1 = &doc.building.floors[0];
    let f1_id = f1.id;
    let room_id = f1.rooms[0].id;
    let wall_id = f1.walls[0].id;
    let opening_id = f1.openings[0].id;
    let col_id = f1.columns[0].id;
    let stair_id = f1.stairs[0].id;

    let f2_room_id = doc.building.floors[1].rooms[2].id;

    doc.locks.set_locked(&LockTarget::Floor(f1_id), true);

    assert!(
        doc.locks
            .is_effectively_locked(&doc, &LockTarget::Floor(f1_id))
    );
    assert!(
        doc.locks
            .is_effectively_locked(&doc, &LockTarget::Room(room_id))
    );
    assert!(
        doc.locks
            .is_effectively_locked(&doc, &LockTarget::Wall(wall_id))
    );
    assert!(
        doc.locks
            .is_effectively_locked(&doc, &LockTarget::Opening(opening_id))
    );
    assert!(
        doc.locks
            .is_effectively_locked(&doc, &LockTarget::Column(col_id))
    );
    assert!(
        doc.locks
            .is_effectively_locked(&doc, &LockTarget::Stair(stair_id))
    );
    assert!(
        !doc.locks
            .is_effectively_locked(&doc, &LockTarget::Room(f2_room_id))
    );
}

#[test]
fn t_m07_room_lock_inherits_boundary_walls_and_openings_only() {
    let mut doc = sample_two_story_house();
    let f1 = &doc.building.floors[0];
    // 玄関・ホール (0,0)-(3640,3640) をロック
    let entrance_id = f1.rooms[0].id;
    // 南壁 (0,0)-(9100,0) は玄関境界上に一致・接続するためロック対象
    let south_wall_id = f1.walls[0].id;
    let entrance_door_id = f1.openings[0].id;
    // 北壁 (9100,7280)-(0,7280) は玄関・ホールと無関係なので非ロック
    let north_wall_id = f1.walls[2].id;
    // 東壁 (9100,0)-(9100,7280) も玄関・ホールと無関係なので非ロック
    let east_wall_id = f1.walls[1].id;

    doc.locks.set_locked(&LockTarget::Room(entrance_id), true);

    assert!(
        doc.locks
            .is_effectively_locked(&doc, &LockTarget::Room(entrance_id))
    );
    assert!(
        doc.locks
            .is_effectively_locked(&doc, &LockTarget::Wall(south_wall_id))
    );
    assert!(
        doc.locks
            .is_effectively_locked(&doc, &LockTarget::Opening(entrance_door_id))
    );
    assert!(
        !doc.locks
            .is_effectively_locked(&doc, &LockTarget::Wall(north_wall_id))
    );
    assert!(
        !doc.locks
            .is_effectively_locked(&doc, &LockTarget::Wall(east_wall_id))
    );
}

#[test]
fn t_m08_plugin_extensions_roundtrip() {
    let mut doc = sample_two_story_house();
    let p_a = PluginId::new("plugin-a").unwrap();
    let p_b = PluginId::new("plugin_b").unwrap();

    doc.plugin_extensions
        .insert(p_a.clone(), serde_json::json!({"finish": "oak"}));
    doc.plugin_extensions
        .insert(p_b.clone(), serde_json::json!({"cost_factor": 1.05}));

    let raw = serde_json::to_string(&doc).unwrap();
    let decoded: ProjectDocument = serde_json::from_str(&raw).unwrap();
    assert_eq!(
        decoded.plugin_extensions.get(&p_a),
        doc.plugin_extensions.get(&p_a)
    );
    assert_eq!(
        decoded.plugin_extensions.get(&p_b),
        doc.plugin_extensions.get(&p_b)
    );
}

#[test]
fn invariants_and_locks_additional_boundary_cases() {
    let mut doc = sample_two_story_house();
    doc.building.floors[0].walls[0].thickness = Mm(-10);
    assert!(doc.validate_invariants().is_err());

    let mut doc2 = sample_two_story_house();
    doc2.building.floors[0].rooms[0].ceiling_height_override = Some(Mm(3_000));
    assert!(doc2.validate_invariants().is_err());

    let mut doc3 = sample_two_story_house();
    doc3.building.floors.swap(0, 1);
    assert!(doc3.validate_invariants().is_err());

    let mut doc4 = sample_two_story_house();
    doc4.building.floors[1].walls[0].id = doc4.building.floors[0].walls[0].id;
    assert!(doc4.validate_invariants().is_err());

    let mut doc5 = sample_two_story_house();
    let inner_wall_id = WallId::new_v4();
    doc5.building.floors[0].walls.push(Wall {
        id: inner_wall_id,
        start: Point2::new(5_000, 1_000),
        end: Point2::new(7_000, 1_000),
        thickness: Mm(120),
        height: Mm(2_900),
        role: WallRole::InteriorPartition,
        is_load_bearing: false,
        material_ref_id: None,
    });
    let entrance_id = doc5.building.floors[0].rooms[0].id;
    doc5.locks.set_locked(&LockTarget::Room(entrance_id), true);
    assert!(
        !doc5
            .locks
            .is_effectively_locked(&doc5, &LockTarget::Wall(inner_wall_id))
    );

    let south_wall_id = doc5.building.floors[0].walls[0].id;
    let door_id = doc5.building.floors[0].openings[0].id;
    doc5.locks = Default::default();
    doc5.locks
        .set_locked(&LockTarget::Wall(south_wall_id), true);
    assert!(
        doc5.locks
            .is_effectively_locked(&doc5, &LockTarget::Opening(door_id))
    );

    let mut doc6 = sample_two_story_house();
    let extreme_wall_id = WallId::new_v4();
    doc6.building.floors[0].walls.push(Wall {
        id: extreme_wall_id,
        start: Point2::new(i64::MIN, i64::MIN),
        end: Point2::new(i64::MAX, i64::MAX),
        thickness: Mm(120),
        height: Mm(2_900),
        role: WallRole::InteriorPartition,
        is_load_bearing: false,
        material_ref_id: None,
    });
    let r_id = doc6.building.floors[0].rooms[0].id;
    doc6.locks.set_locked(&LockTarget::Room(r_id), true);
    assert!(
        doc6.locks
            .is_effectively_locked(&doc6, &LockTarget::Wall(extreme_wall_id))
    );
}
