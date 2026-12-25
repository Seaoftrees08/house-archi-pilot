use hap_engine::{ChangeSource, EngineError, PatchBatch, PatchEngine, PatchOp};
use hap_model::fixtures::empty_project;
use hap_model::{
    Floor, FloorId, Mm, ModuleGrid, Opening, OpeningId, OpeningKind, Point2, Room, RoomId,
    RoomKind, Stair, StairId, StairKind, SwingDirection, SwingSide, Wall, WallId, WallRole,
};
use hap_validator::{Severity, ValidationProfile};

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

fn doc_with_existing_void() -> (hap_model::ProjectDocument, FloorId, WallId) {
    let mut doc = empty_project("incremental-test", ModuleGrid::Shaku910 {});
    doc.site.boundary = vec![
        Point2::new(-5_000, -5_000),
        Point2::new(20_000, -5_000),
        Point2::new(20_000, 20_000),
        Point2::new(-5_000, 20_000),
    ];
    doc.building.building_footprint_offset = Point2::new(0, 0);
    let f1_id = FloorId::new_v4();
    let w_south = make_wall(0, 0, 5, 0, WallRole::Exterior);
    let w_south_id = w_south.id;
    let floor = Floor {
        id: f1_id,
        floor_index: 1,
        name: "1F".to_string(),
        fl_elevation: Mm(0),
        floor_height: Mm(2_900),
        default_ceiling_height: Mm(2_400),
        rooms: vec![
            make_room("南LDK", RoomKind::Living, rect(0, 0, 5, 2)),
            make_room("北寝室", RoomKind::Bedroom, rect(0, 3, 5, 5)),
            make_room("西収納", RoomKind::Storage, rect(0, 2, 2, 3)),
            make_room("東収納", RoomKind::Storage, rect(3, 2, 5, 3)),
        ],
        walls: vec![
            w_south,
            make_wall(5, 0, 5, 5, WallRole::Exterior),
            make_wall(5, 5, 0, 5, WallRole::Exterior),
            make_wall(0, 5, 0, 0, WallRole::Exterior),
        ],
        columns: Vec::new(),
        openings: Vec::new(),
        stairs: Vec::new(),
        fixtures: Vec::new(),
    };
    doc.building.floors.push(floor);
    (doc, f1_id, w_south_id)
}

#[test]
fn t_19v_12_incremental_patch_allows_window_add_with_existing_plan001_warning() {
    let (doc, f1_id, w_south_id) = doc_with_existing_void();
    let engine = PatchEngine::new(doc);
    let batch = PatchBatch {
        idempotency_key: "inc-add-win".to_string(),
        source: ChangeSource::AiProposal,
        description: "LDK南側に窓を追加".to_string(),
        operations: vec![PatchOp::AddOpening {
            floor_id: f1_id,
            opening: Opening {
                id: OpeningId::new_v4(),
                wall_id: w_south_id,
                kind: OpeningKind::Window,
                offset_from_start: Mm(1_000),
                width: Mm(1_650),
                height: Mm(1_100),
                sill_height: Mm(900),
                swing_side: SwingSide::Left,
                swing_direction: SwingDirection::None,
            },
        }],
    };
    let report = engine
        .dry_run_with_profile(&batch, ValidationProfile::IncrementalPatch)
        .expect("window addition must pass with existing PLAN-001 downgraded to Warning");
    assert!(
        report
            .diagnostics
            .iter()
            .any(|d| d.rule_id == "PLAN-001" && d.severity == Severity::Warning),
        "expected downgraded PLAN-001 warning, got {:?}",
        report.diagnostics
    );
}

#[test]
fn t_19v_13_incremental_patch_rejects_new_plan003_isolation_regression() {
    let mut doc = empty_project("regression-test", ModuleGrid::Shaku910 {});
    doc.site.boundary = vec![
        Point2::new(-5_000, -5_000),
        Point2::new(20_000, -5_000),
        Point2::new(20_000, 20_000),
        Point2::new(-5_000, 20_000),
    ];
    doc.building.building_footprint_offset = Point2::new(0, 0);
    let f1_id = FloorId::new_v4();
    let w_div = make_wall(2, 0, 2, 2, WallRole::InteriorPartition);
    let door_id = OpeningId::new_v4();
    let w_div_id = w_div.id;
    let w_s = make_wall(0, 0, 4, 0, WallRole::Exterior);
    let w_s_id = w_s.id;
    let floor = Floor {
        id: f1_id,
        floor_index: 1,
        name: "1F".to_string(),
        fl_elevation: Mm(0),
        floor_height: Mm(2_900),
        default_ceiling_height: Mm(2_400),
        rooms: vec![
            make_room("玄関", RoomKind::Entrance, rect(0, 0, 2, 2)),
            make_room("寝室", RoomKind::Bedroom, rect(2, 0, 4, 2)),
        ],
        walls: vec![
            w_s,
            make_wall(4, 0, 4, 2, WallRole::Exterior),
            make_wall(4, 2, 0, 2, WallRole::Exterior),
            make_wall(0, 2, 0, 0, WallRole::Exterior),
            w_div,
        ],
        columns: Vec::new(),
        openings: vec![
            Opening {
                id: OpeningId::new_v4(),
                wall_id: w_s_id,
                kind: OpeningKind::HingedDoor,
                offset_from_start: Mm(300),
                width: Mm(850),
                height: Mm(2_100),
                sill_height: Mm(0),
                swing_side: SwingSide::Left,
                swing_direction: SwingDirection::Pull,
            },
            Opening {
                id: door_id,
                wall_id: w_div_id,
                kind: OpeningKind::HingedDoor,
                offset_from_start: Mm(250),
                width: Mm(780),
                height: Mm(2_000),
                sill_height: Mm(0),
                swing_side: SwingSide::Right,
                swing_direction: SwingDirection::Pull,
            },
        ],
        stairs: Vec::new(),
        fixtures: Vec::new(),
    };
    doc.building.floors.push(floor);

    let engine = PatchEngine::new(doc);
    let batch = PatchBatch {
        idempotency_key: "inc-del-door".to_string(),
        source: ChangeSource::AiProposal,
        description: "ドアを削除して寝室を孤立化".to_string(),
        operations: vec![PatchOp::RemoveOpening {
            floor_id: f1_id,
            opening_id: door_id,
        }],
    };
    let err = engine
        .dry_run_with_profile(&batch, ValidationProfile::IncrementalPatch)
        .expect_err("removing connecting door must be rejected as PLAN-003 regression");
    match err {
        EngineError::ValidationFailed(rep) => {
            assert!(
                rep.diagnostics
                    .iter()
                    .any(|d| d.rule_id == "PLAN-003" && d.severity == Severity::Error),
                "expected PLAN-003 error, got {:?}",
                rep.diagnostics
            );
        }
        other => panic!("expected ValidationFailed, got {other:?}"),
    }
}

#[test]
fn t_19v_14_blueprint_full_fails_closed_on_plan001() {
    let (doc, f1_id, w_south_id) = doc_with_existing_void();
    let engine = PatchEngine::new(doc);
    let batch = PatchBatch {
        idempotency_key: "bp-add-win".to_string(),
        source: ChangeSource::AiProposal,
        description: "BlueprintFull で PLAN-001 残存は拒否".to_string(),
        operations: vec![PatchOp::AddOpening {
            floor_id: f1_id,
            opening: Opening {
                id: OpeningId::new_v4(),
                wall_id: w_south_id,
                kind: OpeningKind::Window,
                offset_from_start: Mm(1_000),
                width: Mm(1_650),
                height: Mm(1_100),
                sill_height: Mm(900),
                swing_side: SwingSide::Left,
                swing_direction: SwingDirection::None,
            },
        }],
    };
    let err = engine
        .dry_run_with_profile(&batch, ValidationProfile::BlueprintFull)
        .expect_err("BlueprintFull must fail closed on PLAN-001");
    assert!(matches!(err, EngineError::ValidationFailed(rep) if rep.has_rule("PLAN-001")));
}

#[test]
fn t_19v_18_incremental_patch_rejects_invalid_stair_size_regression() {
    let mut doc = empty_project("stair-inc-test", ModuleGrid::Shaku910 {});
    let f1_id = FloorId::new_v4();
    let f2_id = FloorId::new_v4();
    let existing_stair_id = StairId::new_v4();
    let existing_stair = Stair {
        id: existing_stair_id,
        kind: StairKind::Straight,
        footprint: rect(2, 0, 3, 4),
        width: Mm(910),
        step_count: 14,
        riser_height: Mm(207),
        tread_depth: Mm(210),
        from_floor: f1_id,
        to_floor: f2_id,
        entry_side: None,
        exit_side: None,
        turn_direction: Default::default(),
        corner_style: Default::default(),
    };
    doc.building.floors.push(Floor {
        id: f1_id,
        floor_index: 1,
        name: "1F".to_string(),
        fl_elevation: Mm(0),
        floor_height: Mm(2_900),
        default_ceiling_height: Mm(2_400),
        rooms: vec![make_room("ホール", RoomKind::Hallway, rect(0, 0, 2, 4))],
        walls: Vec::new(),
        columns: Vec::new(),
        openings: Vec::new(),
        stairs: vec![existing_stair.clone()],
        fixtures: Vec::new(),
    });
    doc.building.floors.push(Floor {
        id: f2_id,
        floor_index: 2,
        name: "2F".to_string(),
        fl_elevation: Mm(2_900),
        floor_height: Mm(2_700),
        default_ceiling_height: Mm(2_400),
        rooms: vec![
            make_room("階段吹抜", RoomKind::Void, rect(2, 0, 3, 4)),
            make_room("2Fホール", RoomKind::Hallway, rect(0, 0, 2, 4)),
            make_room("吹抜2", RoomKind::Void, rect(3, 0, 4, 2)),
        ],
        walls: Vec::new(),
        columns: Vec::new(),
        openings: Vec::new(),
        stairs: Vec::new(),
        fixtures: Vec::new(),
    });
    let engine = PatchEngine::new(doc);

    // 1. 不正サイズ階段 (1Px2P) の新規追加は IncrementalPatch で PLAN-005A Error 拒否される
    let bad_new_stair = Stair {
        id: StairId::new_v4(),
        kind: StairKind::Straight,
        footprint: rect(3, 0, 4, 2),
        width: Mm(910),
        step_count: 14,
        riser_height: Mm(207),
        tread_depth: Mm(210),
        from_floor: f1_id,
        to_floor: f2_id,
        entry_side: None,
        exit_side: None,
        turn_direction: Default::default(),
        corner_style: Default::default(),
    };
    let add_batch = PatchBatch {
        idempotency_key: "inc-add-small-stair".to_string(),
        source: ChangeSource::AiProposal,
        description: "不正サイズ階段を追加".to_string(),
        operations: vec![PatchOp::AddStair {
            floor_id: f1_id,
            stair: bad_new_stair,
        }],
    };
    let err_add = engine
        .dry_run_with_profile(&add_batch, ValidationProfile::IncrementalPatch)
        .expect_err("adding 1Px2P stair must fail PLAN-005A under IncrementalPatch");
    assert!(matches!(
        err_add,
        EngineError::ValidationFailed(rep)
            if rep.diagnostics.iter().any(|d| d.rule_id == "PLAN-005A" && d.severity == Severity::Error)
    ));

    // 2. 適法サイズ (1Px4P) の既存階段を 1Px2P へ縮小する UpdateStair も拒否される
    let mut shrunk = existing_stair;
    shrunk.footprint = rect(2, 0, 3, 2);
    let upd_batch = PatchBatch {
        idempotency_key: "inc-shrink-stair".to_string(),
        source: ChangeSource::AiProposal,
        description: "階段を1Px2Pへ縮小".to_string(),
        operations: vec![PatchOp::UpdateStair {
            floor_id: f1_id,
            stair: shrunk,
        }],
    };
    let err_upd = engine
        .dry_run_with_profile(&upd_batch, ValidationProfile::IncrementalPatch)
        .expect_err("shrinking stair to 1Px2P must fail PLAN-005A under IncrementalPatch");
    assert!(matches!(
        err_upd,
        EngineError::ValidationFailed(rep)
            if rep.diagnostics.iter().any(|d| d.rule_id == "PLAN-005A" && d.severity == Severity::Error)
    ));
}
