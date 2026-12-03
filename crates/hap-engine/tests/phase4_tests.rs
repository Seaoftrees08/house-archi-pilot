use hap_engine::{ChangeSource, EngineError, PatchBatch, PatchEngine, PatchOp};
use hap_model::fixtures::sample_two_story_house;
use hap_model::{
    Column, ColumnId, ColumnKind, LockTarget, Mm, Opening, OpeningId, OpeningKind, Point2,
    SwingDirection, SwingSide, Wall, WallId, WallRole,
};

#[test]
fn t_e01_composite_patch_undo_redo_restores_exact_state() {
    let doc = sample_two_story_house();
    let original = doc.clone();
    let mut engine = PatchEngine::new(doc);

    let f1_id = original.building.floors[0].id;
    let new_wall_id = WallId::new_v4();
    let new_opening_id = OpeningId::new_v4();

    // 1F LDK 内に間仕切壁 + 窓を追加（相互依存変更を1バッチ内で実施）
    let batch = PatchBatch {
        idempotency_key: "key-001".to_string(),
        source: ChangeSource::AiProposal,
        description: "LDK に間仕切壁と室内窓を追加".to_string(),
        operations: vec![
            PatchOp::AddWall {
                floor_id: f1_id,
                wall: Wall {
                    id: new_wall_id,
                    start: Point2::new(5_460, 3_640),
                    end: Point2::new(7_280, 3_640),
                    thickness: Mm(120),
                    height: Mm(2_900),
                    role: WallRole::InteriorPartition,
                    is_load_bearing: false,
                    material_ref_id: None,
                },
            },
            PatchOp::AddOpening {
                floor_id: f1_id,
                opening: Opening {
                    id: new_opening_id,
                    wall_id: new_wall_id,
                    kind: OpeningKind::FixedWindow,
                    offset_from_start: Mm(400),
                    width: Mm(800),
                    height: Mm(1_000),
                    sill_height: Mm(1_000),
                    swing_side: SwingSide::Left,
                    swing_direction: SwingDirection::None,
                },
            },
        ],
    };

    let res = engine.apply(&batch).expect("composite batch must succeed");
    assert!(!res.already_applied);
    assert_eq!(res.revision, original.revision + 1);
    assert!(
        engine.document().building.floors[0]
            .walls
            .iter()
            .any(|w| w.id == new_wall_id)
    );
    assert!(
        engine.document().building.floors[0]
            .openings
            .iter()
            .any(|o| o.id == new_opening_id)
    );

    let after_apply = engine.document().clone();

    // Undo で完全復元
    let undone = engine.undo().expect("undo must succeed");
    assert_eq!(undone, &original);

    // Redo で再適用
    let redone = engine.redo().expect("redo must succeed");
    assert_eq!(redone, &after_apply);
}

#[test]
fn t_e02_ai_proposal_cannot_modify_locked_room_boundary_wall() {
    let mut doc = sample_two_story_house();
    let f1_id = doc.building.floors[0].id;
    let entrance_id = doc.building.floors[0].rooms[0].id;
    let mut south_wall = doc.building.floors[0].walls[0].clone();
    doc.locks.set_locked(&LockTarget::Room(entrance_id), true);

    let snapshot = doc.clone();
    let mut engine = PatchEngine::new(doc);

    south_wall.end.x = Mm(9_500);
    let batch = PatchBatch {
        idempotency_key: "key-lock-1".to_string(),
        source: ChangeSource::AiProposal,
        description: "ロック中部屋の境界壁を移動".to_string(),
        operations: vec![PatchOp::UpdateWall {
            floor_id: f1_id,
            wall: south_wall,
        }],
    };

    let err = engine
        .apply(&batch)
        .expect_err("locked boundary wall must be rejected");
    assert!(matches!(err, EngineError::LockedElementViolation { .. }));
    assert_eq!(engine.document(), &snapshot);
}

#[test]
fn t_e03_ai_proposal_cannot_change_locks() {
    let mut doc = sample_two_story_house();
    let entrance_id = doc.building.floors[0].rooms[0].id;
    doc.locks.set_locked(&LockTarget::Room(entrance_id), true);
    let mut engine = PatchEngine::new(doc);

    for locked in [false, true] {
        let batch = PatchBatch {
            idempotency_key: format!("key-setlock-{locked}"),
            source: ChangeSource::AiProposal,
            description: "AI によるロック変更".to_string(),
            operations: vec![PatchOp::SetLock {
                target: LockTarget::Room(entrance_id),
                locked,
            }],
        };
        let err = engine.apply(&batch).expect_err("SetLock by AI must fail");
        assert!(matches!(err, EngineError::LockedElementViolation { .. }));
    }
}

#[test]
fn t_e04_atomic_rollback_on_mid_batch_failure() {
    let doc = sample_two_story_house();
    let snapshot = doc.clone();
    let mut engine = PatchEngine::new(doc);

    let f1_id = snapshot.building.floors[0].id;
    let added_wall_id = WallId::new_v4();
    let missing_wall_id = WallId::new_v4();

    let batch = PatchBatch {
        idempotency_key: "key-atomic-fail".to_string(),
        source: ChangeSource::Human,
        description: "途中失敗時の原子ロールバック確認".to_string(),
        operations: vec![
            PatchOp::AddWall {
                floor_id: f1_id,
                wall: Wall {
                    id: added_wall_id,
                    start: Point2::new(5_000, 2_000),
                    end: Point2::new(6_000, 2_000),
                    thickness: Mm(120),
                    height: Mm(2_900),
                    role: WallRole::InteriorPartition,
                    is_load_bearing: false,
                    material_ref_id: None,
                },
            },
            PatchOp::RemoveWall {
                floor_id: f1_id,
                wall_id: missing_wall_id,
            },
            PatchOp::UpdateFloor {
                floor_id: f1_id,
                name: Some("1F改".to_string()),
                fl_elevation: None,
                floor_height: None,
                default_ceiling_height: None,
            },
        ],
    };

    let err = engine.apply(&batch).expect_err("batch must fail");
    assert!(matches!(err, EngineError::EntityNotFound(_)));
    assert_eq!(engine.document(), &snapshot);
}

#[test]
fn t_e05_idempotency_key_prevents_double_apply_and_empty_batch_rejected() {
    let doc = sample_two_story_house();
    let mut engine = PatchEngine::new(doc);

    // 空バッチ拒否
    let empty = PatchBatch {
        idempotency_key: "empty".to_string(),
        source: ChangeSource::Human,
        description: "empty".to_string(),
        operations: vec![],
    };
    assert!(matches!(
        engine.apply(&empty),
        Err(EngineError::EmptyPatchBatch)
    ));

    let f1_id = engine.document().building.floors[0].id;
    let mut room = engine.document().building.floors[0].rooms[2].clone();
    room.name = "広いLDK".to_string();

    let batch = PatchBatch {
        idempotency_key: "rename-ldk-1".to_string(),
        source: ChangeSource::Human,
        description: "LDK リネーム".to_string(),
        operations: vec![PatchOp::UpdateRoom {
            floor_id: f1_id,
            room,
        }],
    };

    let r1 = engine.apply(&batch).expect("first apply must succeed");
    assert!(!r1.already_applied);
    let rev_after_first = r1.revision;

    let r2 = engine
        .apply(&batch)
        .expect("second apply must be idempotent");
    assert!(r2.already_applied);
    assert_eq!(r2.revision, rev_after_first);
    assert_eq!(engine.document().revision, rev_after_first);
}

#[test]
fn patch_batch_rejects_unknown_fields() {
    let raw = r#"{
        "idempotency_key": "k1",
        "source": "ai_proposal",
        "description": "test",
        "operations": [],
        "extra": true
    }"#;
    assert!(serde_json::from_str::<PatchBatch>(raw).is_err());
}

#[test]
fn ai_lock_checks_cover_floor_descendants_target_destinations_and_monotone_revision() {
    // 1. 階自体が未ロックでも配下部屋がロックされていれば RemoveFloor / UpdateFloor は拒否
    let mut doc = sample_two_story_house();
    let f1_id = doc.building.floors[0].id;
    let f2_id = doc.building.floors[1].id;
    let entrance_id = doc.building.floors[0].rooms[0].id;
    doc.locks.set_locked(&LockTarget::Room(entrance_id), true);
    let mut engine = PatchEngine::new(doc.clone());

    let remove_floor = PatchBatch {
        idempotency_key: "rm-f1".to_string(),
        source: ChangeSource::AiProposal,
        description: "1F削除".to_string(),
        operations: vec![PatchOp::RemoveFloor { floor_id: f1_id }],
    };
    assert!(matches!(
        engine.apply(&remove_floor),
        Err(EngineError::LockedElementViolation { .. })
    ));

    // 他階(1F)のロック済み階段が参照している到達階(2F)の削除も拒否
    let mut doc_stair = sample_two_story_house();
    let stair_id = doc_stair.building.floors[0].stairs[0].id;
    doc_stair
        .locks
        .set_locked(&LockTarget::Stair(stair_id), true);
    let mut eng_stair = PatchEngine::new(doc_stair);
    let rm_f2 = PatchBatch {
        idempotency_key: "rm-f2".to_string(),
        source: ChangeSource::AiProposal,
        description: "2F削除".to_string(),
        operations: vec![PatchOp::RemoveFloor { floor_id: f2_id }],
    };
    assert!(matches!(
        eng_stair.apply(&rm_f2),
        Err(EngineError::LockedElementViolation { .. })
    ));

    // 2. 非ロック壁を移動してロック中部屋境界に接触させる UpdateWall / AddColumn も拒否
    let mut doc2 = sample_two_story_house();
    let mut inner_wall = Wall {
        id: WallId::new_v4(),
        start: Point2::new(5_000, 1_000),
        end: Point2::new(7_000, 1_000),
        thickness: Mm(120),
        height: Mm(2_900),
        role: WallRole::InteriorPartition,
        is_load_bearing: false,
        material_ref_id: None,
    };
    doc2.building.floors[0].walls.push(inner_wall.clone());
    doc2.locks.set_locked(&LockTarget::Room(entrance_id), true);
    let mut eng2 = PatchEngine::new(doc2);

    inner_wall.start = Point2::new(0, 1_000); // 玄関境界 x=0 に接触
    let move_wall = PatchBatch {
        idempotency_key: "move-wall-to-locked".to_string(),
        source: ChangeSource::AiProposal,
        description: "壁をロック部屋境界へ移動".to_string(),
        operations: vec![PatchOp::UpdateWall {
            floor_id: f1_id,
            wall: inner_wall,
        }],
    };
    assert!(matches!(
        eng2.apply(&move_wall),
        Err(EngineError::LockedElementViolation { .. })
    ));

    let add_col_on_locked = PatchBatch {
        idempotency_key: "add-col-on-locked".to_string(),
        source: ChangeSource::AiProposal,
        description: "ロック部屋境界上に柱追加".to_string(),
        operations: vec![PatchOp::AddColumn {
            floor_id: f1_id,
            column: Column {
                id: ColumnId::new_v4(),
                position: Point2::new(1_820, 0),
                width: Mm(120),
                depth: Mm(120),
                kind: ColumnKind::Post,
            },
        }],
    };
    assert!(matches!(
        eng2.apply(&add_col_on_locked),
        Err(EngineError::LockedElementViolation { .. })
    ));

    // 3. Undo 後に別パッチを適用しても revision が再利用されないこと（単調増加）
    let mut eng3 = PatchEngine::new(sample_two_story_house());
    let base_rev = eng3.document().revision;
    let mut room1 = eng3.document().building.floors[0].rooms[2].clone();
    room1.name = "変更1".to_string();
    let r1 = eng3
        .apply(&PatchBatch {
            idempotency_key: "mono-1".to_string(),
            source: ChangeSource::Human,
            description: "1".to_string(),
            operations: vec![PatchOp::UpdateRoom {
                floor_id: f1_id,
                room: room1.clone(),
            }],
        })
        .unwrap();
    assert_eq!(r1.revision, base_rev + 1);
    eng3.undo().unwrap();
    assert_eq!(eng3.document().revision, base_rev);

    room1.name = "変更2".to_string();
    let r2 = eng3
        .apply(&PatchBatch {
            idempotency_key: "mono-2".to_string(),
            source: ChangeSource::Human,
            description: "2".to_string(),
            operations: vec![PatchOp::UpdateRoom {
                floor_id: f1_id,
                room: room1,
            }],
        })
        .unwrap();
    assert_eq!(r2.revision, base_rev + 2);
}
