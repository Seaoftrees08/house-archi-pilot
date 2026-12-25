use hap_engine::{ChangeSource, EngineError, PatchBatch, PatchEngine, PatchOp};
use hap_model::fixtures::sample_two_story_house;
use hap_model::{
    CardinalSide, Fixture, FixtureId, FixtureSpec, KitchenLayout, LockTarget, Mm, Point2,
    ToiletStyle,
};
use hap_validator::{
    ValidationConfig, ValidationProfile, geometry::compute_floor_furniture_guides,
    score_floorplan_quality, validate_document,
};

#[test]
fn t_st_06_fixture_crud_undo_redo_and_lock_protection() {
    let doc = sample_two_story_house();
    let f1_id = doc.building.floors[0].id;
    let mut engine = PatchEngine::new(doc);

    let fx_id = FixtureId::new_v4();
    let fixture = Fixture {
        id: fx_id,
        room_id: Some(engine.document().building.floors[0].rooms[0].id),
        name: "システムキッチン".to_string(),
        spec: FixtureSpec::Kitchen {
            layout: KitchenLayout::IStyle,
            secondary_length_mm: None,
            l_turn_side: None,
            aisle_width_mm: Some(Mm(950)),
            has_cupboard: false,
        },
        origin: Point2::new(2_600, 3_500),
        facing: CardinalSide::South,
        width: Mm(2_550),
        depth: Mm(650),
        height: Mm(850),
        elevation: Mm(0),
        preset_id: Some("kitchen_i_2550".to_string()),
    };

    // AddFixture + Undo + Redo
    engine
        .apply(&PatchBatch {
            idempotency_key: "fx-add".to_string(),
            source: ChangeSource::Human,
            description: "キッチン追加".to_string(),
            operations: vec![PatchOp::AddFixture {
                floor_id: f1_id,
                fixture: fixture.clone(),
            }],
        })
        .expect("AddFixture should succeed");
    assert_eq!(engine.document().building.floors[0].fixtures.len(), 1);

    engine.undo().expect("undo");
    assert!(engine.document().building.floors[0].fixtures.is_empty());

    engine.redo().expect("redo");
    assert_eq!(engine.document().building.floors[0].fixtures.len(), 1);

    // 設備ロック -> AI 変更・削除拒否
    engine
        .apply(&PatchBatch {
            idempotency_key: "fx-lock".to_string(),
            source: ChangeSource::Human,
            description: "キッチンロック".to_string(),
            operations: vec![PatchOp::SetLock {
                target: LockTarget::Fixture(fx_id),
                locked: true,
            }],
        })
        .expect("SetLock should succeed");

    let mut updated = fixture.clone();
    updated.name = "変更後キッチン".to_string();
    let err = engine
        .apply(&PatchBatch {
            idempotency_key: "fx-ai-update".to_string(),
            source: ChangeSource::AiProposal,
            description: "AI更新".to_string(),
            operations: vec![PatchOp::UpdateFixture {
                floor_id: f1_id,
                fixture: updated,
            }],
        })
        .expect_err("locked fixture must block AI update");
    assert!(matches!(err, EngineError::LockedElementViolation { .. }));

    // 階ロックも設備削除を拒否
    engine
        .apply(&PatchBatch {
            idempotency_key: "fx-unlock".to_string(),
            source: ChangeSource::Human,
            description: "キッチンロック解除".to_string(),
            operations: vec![PatchOp::SetLock {
                target: LockTarget::Fixture(fx_id),
                locked: false,
            }],
        })
        .expect("unlock");
    engine
        .apply(&PatchBatch {
            idempotency_key: "f1-lock".to_string(),
            source: ChangeSource::Human,
            description: "1Fロック".to_string(),
            operations: vec![PatchOp::SetLock {
                target: LockTarget::Floor(f1_id),
                locked: true,
            }],
        })
        .expect("floor lock");

    let err_floor = engine
        .apply(&PatchBatch {
            idempotency_key: "fx-ai-del".to_string(),
            source: ChangeSource::AiProposal,
            description: "AI削除".to_string(),
            operations: vec![PatchOp::RemoveFixture {
                floor_id: f1_id,
                fixture_id: fx_id,
            }],
        })
        .expect_err("floor lock must block AI fixture removal");
    assert!(matches!(
        err_floor,
        EngineError::LockedElementViolation { .. }
    ));

    // 人間操作で解除後、削除できること
    engine
        .apply(&PatchBatch {
            idempotency_key: "f1-unlock".to_string(),
            source: ChangeSource::Human,
            description: "1Fロック解除".to_string(),
            operations: vec![PatchOp::SetLock {
                target: LockTarget::Floor(f1_id),
                locked: false,
            }],
        })
        .expect("floor unlock");
    engine
        .apply(&PatchBatch {
            idempotency_key: "fx-del".to_string(),
            source: ChangeSource::Human,
            description: "キッチン削除".to_string(),
            operations: vec![PatchOp::RemoveFixture {
                floor_id: f1_id,
                fixture_id: fx_id,
            }],
        })
        .expect("remove fixture");
    assert!(engine.document().building.floors[0].fixtures.is_empty());
}

#[test]
fn t_st_06_furniture_guides_do_not_affect_validation_or_score() {
    let doc = sample_two_story_house();
    let cfg = ValidationConfig {
        profile: ValidationProfile::BlueprintFull,
        ..Default::default()
    };
    let rep_before = validate_document(&doc, &cfg);
    let score_before = score_floorplan_quality(&doc, &rep_before);

    // 家具ガイド算出（Read-Only）を呼んでも診断・スコアに一切変化がないこと
    let guides = compute_floor_furniture_guides(&doc.building.floors[0]);
    assert!(!guides.is_empty());

    let mut doc_with_toilet = doc.clone();
    doc_with_toilet.building.floors[0].fixtures.push(Fixture {
        id: FixtureId::new_v4(),
        room_id: None,
        name: "テスト設備".to_string(),
        spec: FixtureSpec::Toilet {
            style: ToiletStyle::Tanked,
            has_handwash_counter: false,
        },
        origin: Point2::new(500, 500),
        facing: CardinalSide::North,
        width: Mm(400),
        depth: Mm(760),
        height: Mm(900),
        elevation: Mm(0),
        preset_id: Some("toilet_tanked".to_string()),
    });
    let rep_after = validate_document(&doc_with_toilet, &cfg);
    let score_after = score_floorplan_quality(&doc_with_toilet, &rep_after);
    assert_eq!(rep_before.diagnostics.len(), rep_after.diagnostics.len());
    assert_eq!(score_before.total, score_after.total);
}

#[test]
fn pr17_review_room_lock_blocks_fixture_void_lock_blocks_stair_and_remove_floor_cleans_locks() {
    let doc = sample_two_story_house();
    let f1_id = doc.building.floors[0].id;
    let f2_id = doc.building.floors[1].id;
    let room_id = doc.building.floors[0].rooms[0].id;
    let stair = doc.building.floors[0].stairs[0].clone();
    let mut engine = PatchEngine::new(doc);

    // 1. 部屋ロックは設備の Add / Update / Remove をブロックすること
    let fx_id = FixtureId::new_v4();
    let fixture = Fixture {
        id: fx_id,
        room_id: Some(room_id),
        name: "ロック対象キッチン".to_string(),
        spec: FixtureSpec::Kitchen {
            layout: KitchenLayout::IStyle,
            secondary_length_mm: None,
            l_turn_side: None,
            aisle_width_mm: Some(Mm(950)),
            has_cupboard: false,
        },
        origin: Point2::new(2_600, 3_500),
        facing: CardinalSide::South,
        width: Mm(2_550),
        depth: Mm(650),
        height: Mm(850),
        elevation: Mm(0),
        preset_id: None,
    };
    engine
        .apply(&PatchBatch {
            idempotency_key: "r-lock".to_string(),
            source: ChangeSource::Human,
            description: "部屋ロック".to_string(),
            operations: vec![PatchOp::SetLock {
                target: LockTarget::Room(room_id),
                locked: true,
            }],
        })
        .unwrap();
    let err_add = engine
        .apply(&PatchBatch {
            idempotency_key: "fx-add-locked-room".to_string(),
            source: ChangeSource::AiProposal,
            description: "ロック済み部屋へ設備追加".to_string(),
            operations: vec![PatchOp::AddFixture {
                floor_id: f1_id,
                fixture: fixture.clone(),
            }],
        })
        .expect_err("locked room must block AddFixture");
    assert!(matches!(
        err_add,
        EngineError::LockedElementViolation { .. }
    ));

    // 解除して追加 -> 再度部屋ロック -> 継承ロックで Update / Remove も拒否
    engine
        .apply(&PatchBatch {
            idempotency_key: "r-unlock".to_string(),
            source: ChangeSource::Human,
            description: "部屋ロック解除".to_string(),
            operations: vec![PatchOp::SetLock {
                target: LockTarget::Room(room_id),
                locked: false,
            }],
        })
        .unwrap();
    engine
        .apply(&PatchBatch {
            idempotency_key: "fx-add-ok".to_string(),
            source: ChangeSource::Human,
            description: "設備追加".to_string(),
            operations: vec![PatchOp::AddFixture {
                floor_id: f1_id,
                fixture: fixture.clone(),
            }],
        })
        .unwrap();
    engine
        .apply(&PatchBatch {
            idempotency_key: "fx-lock-for-rm".to_string(),
            source: ChangeSource::Human,
            description: "設備ロック".to_string(),
            operations: vec![PatchOp::SetLock {
                target: LockTarget::Fixture(fx_id),
                locked: true,
            }],
        })
        .unwrap();
    engine
        .apply(&PatchBatch {
            idempotency_key: "r-lock2".to_string(),
            source: ChangeSource::Human,
            description: "部屋再ロック".to_string(),
            operations: vec![PatchOp::SetLock {
                target: LockTarget::Room(room_id),
                locked: true,
            }],
        })
        .unwrap();
    assert!(
        engine
            .document()
            .locks
            .is_effectively_locked(engine.document(), &LockTarget::Fixture(fx_id))
    );
    let err_rm = engine
        .apply(&PatchBatch {
            idempotency_key: "fx-rm-locked-room".to_string(),
            source: ChangeSource::AiProposal,
            description: "ロック済み部屋の設備削除".to_string(),
            operations: vec![PatchOp::RemoveFixture {
                floor_id: f1_id,
                fixture_id: fx_id,
            }],
        })
        .expect_err("locked room must block RemoveFixture");
    assert!(matches!(err_rm, EngineError::LockedElementViolation { .. }));

    // 2. 到達階 2F の階段吹抜 Void ロックは UpdateStair / RemoveStair を拒否すること
    let void_id = engine.document().building.floors[1]
        .rooms
        .iter()
        .find(|r| r.is_void)
        .expect("2F void")
        .id;
    engine
        .apply(&PatchBatch {
            idempotency_key: "void-lock".to_string(),
            source: ChangeSource::Human,
            description: "吹抜ロック".to_string(),
            operations: vec![PatchOp::SetLock {
                target: LockTarget::Room(void_id),
                locked: true,
            }],
        })
        .unwrap();
    let err_st = engine
        .apply(&PatchBatch {
            idempotency_key: "st-upd-locked-void".to_string(),
            source: ChangeSource::AiProposal,
            description: "階段移動".to_string(),
            operations: vec![PatchOp::UpdateStair {
                floor_id: f1_id,
                stair: stair.clone(),
            }],
        })
        .expect_err("locked 2F void must block UpdateStair");
    assert!(matches!(err_st, EngineError::LockedElementViolation { .. }));

    // 3. RemoveFloor が locked_fixtures を掃除すること
    engine
        .apply(&PatchBatch {
            idempotency_key: "unlock-all".to_string(),
            source: ChangeSource::Human,
            description: "解除".to_string(),
            operations: vec![
                PatchOp::SetLock {
                    target: LockTarget::Room(room_id),
                    locked: false,
                },
                PatchOp::SetLock {
                    target: LockTarget::Room(void_id),
                    locked: false,
                },
                PatchOp::SetLock {
                    target: LockTarget::Fixture(fx_id),
                    locked: false,
                },
            ],
        })
        .unwrap();
    engine
        .apply(&PatchBatch {
            idempotency_key: "fx-lock2".to_string(),
            source: ChangeSource::Human,
            description: "設備ロック".to_string(),
            operations: vec![PatchOp::SetLock {
                target: LockTarget::Fixture(fx_id),
                locked: true,
            }],
        })
        .unwrap();
    engine
        .apply(&PatchBatch {
            idempotency_key: "rm-f2".to_string(),
            source: ChangeSource::Human,
            description: "階段と2F削除".to_string(),
            operations: vec![
                PatchOp::RemoveStair {
                    floor_id: f1_id,
                    stair_id: stair.id,
                },
                PatchOp::RemoveFloor { floor_id: f2_id },
            ],
        })
        .unwrap();
    engine
        .apply(&PatchBatch {
            idempotency_key: "rm-f1".to_string(),
            source: ChangeSource::Human,
            description: "1F削除".to_string(),
            operations: vec![PatchOp::RemoveFloor { floor_id: f1_id }],
        })
        .unwrap();
    assert!(engine.document().locks.locked_fixtures.is_empty());
}
