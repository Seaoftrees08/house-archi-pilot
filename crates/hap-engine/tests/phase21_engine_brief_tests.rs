use hap_engine::{ChangeSource, PatchBatch, PatchEngine, PatchOp};
use hap_model::fixtures::sample_two_story_house;
use hap_model::{ALL_DESIGN_PRINCIPLE_AXES, DesignBrief, DesignPrincipleAxis};

#[test]
fn update_design_brief_supports_undo_redo_and_ignores_member_locks() {
    let mut doc = sample_two_story_house();
    // 全部材をロックした状態でも DesignBrief 更新は LockSet 対象外で許可される
    doc.locks.site_locked = true;
    doc.locks.roof_locked = true;
    let mut engine = PatchEngine::new(doc);

    let brief = DesignBrief {
        priority_ranking: vec![
            DesignPrincipleAxis::StructureCost,
            DesignPrincipleAxis::StorageFirst,
            DesignPrincipleAxis::DailyCirculation,
            DesignPrincipleAxis::ZoningAcoustics,
            DesignPrincipleAxis::PassiveSite,
            DesignPrincipleAxis::SpatialComfort,
            DesignPrincipleAxis::FutureFlexibility,
        ],
        must_haves: vec!["1Fファミリークローゼット".to_string()],
        avoid_list: vec!["無駄な廊下".to_string()],
        tradeoff_summary: "箱形総二階でコストと耐震を優先".to_string(),
    };

    let res = engine
        .apply(&PatchBatch {
            idempotency_key: "brief-1".to_string(),
            source: ChangeSource::AiProposal,
            description: "Update brief".to_string(),
            operations: vec![PatchOp::UpdateDesignBrief {
                brief: Some(brief.clone()),
            }],
        })
        .unwrap();
    assert_eq!(res.revision, 2);
    assert_eq!(engine.document().design_brief.as_ref(), Some(&brief));

    // Undo / Redo
    engine.undo().unwrap();
    assert_eq!(engine.document().design_brief, None);
    engine.redo().unwrap();
    assert_eq!(engine.document().design_brief.as_ref(), Some(&brief));

    // 不変条件違反の brief は拒否される
    let mut bad = brief;
    bad.priority_ranking = ALL_DESIGN_PRINCIPLE_AXES[..5].to_vec();
    let err = engine.apply(&PatchBatch {
        idempotency_key: "brief-bad".to_string(),
        source: ChangeSource::Human,
        description: "Invalid brief".to_string(),
        operations: vec![PatchOp::UpdateDesignBrief { brief: Some(bad) }],
    });
    assert!(err.is_err());
}

#[test]
fn review_fix_brief_only_allows_draft_errors_and_incremental_respects_brief_hallway_limit() {
    use hap_engine::ValidationMode;
    use hap_model::{Floor, FloorId, Mm, Point2, Room, RoomId, RoomKind, Wall, WallId, WallRole};
    use hap_validator::{ValidationConfig, ValidationProfile};

    const P: i64 = 910;
    let rect = |x0: i64, y0: i64, x1: i64, y1: i64| {
        vec![
            Point2::new(x0 * P, y0 * P),
            Point2::new(x1 * P, y0 * P),
            Point2::new(x1 * P, y1 * P),
            Point2::new(x0 * P, y1 * P),
        ]
    };

    // 1. 幾何エラーのある図面でも AiProposal の UpdateDesignBrief 単独バッチは dry_run/apply 通過
    let mut err_doc = sample_two_story_house();
    err_doc.building.floors[0].rooms.push(Room {
        id: RoomId::new_v4(),
        name: "極小不正室".to_string(),
        kind: RoomKind::Other,
        polygon: vec![
            Point2::new(0, 0),
            Point2::new(100, 0),
            Point2::new(100, 100),
        ],
        ceiling_height_override: None,
        is_void: false,
        finish_ref_id: None,
        notes: String::new(),
    });
    let mut err_engine = PatchEngine::with_config(
        err_doc,
        ValidationConfig {
            profile: ValidationProfile::BlueprintFull,
            ..ValidationConfig::default()
        },
        ValidationMode::Strict,
    );
    let brief = DesignBrief {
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
    };
    let brief_batch = PatchBatch {
        idempotency_key: "brief-on-dirty-doc".to_string(),
        source: ChangeSource::AiProposal,
        description: "Update brief".to_string(),
        operations: vec![PatchOp::UpdateDesignBrief {
            brief: Some(brief.clone()),
        }],
    };
    assert!(err_engine.dry_run(&brief_batch).is_ok());
    assert!(err_engine.apply(&brief_batch).is_ok());

    // 2. StructureCost 1位: IncrementalPatch で廊下率 14% -> 18% 悪化は PLAN-002 Error で拒否
    let mut base =
        hap_model::fixtures::empty_project("hall-inc", hap_model::ModuleGrid::Shaku910 {});
    base.site.boundary = vec![
        Point2::new(-5_000, -5_000),
        Point2::new(20_000, -5_000),
        Point2::new(20_000, 20_000),
        Point2::new(-5_000, 20_000),
    ];
    base.building.building_footprint_offset = Point2::new(0, 0);
    base.design_brief = Some(brief);
    let f1_id = FloorId::new_v4();
    let hall_id = RoomId::new_v4();
    let ldk_id = RoomId::new_v4();
    base.building.floors.push(Floor {
        id: f1_id,
        floor_index: 1,
        name: "1F".to_string(),
        fl_elevation: Mm(0),
        floor_height: Mm(2_900),
        default_ceiling_height: Mm(2_400),
        rooms: vec![
            Room {
                id: ldk_id,
                name: "LDK".to_string(),
                kind: RoomKind::Living,
                polygon: rect(0, 0, 8, 5), // 40 (80%) -> later 36
                ceiling_height_override: None,
                is_void: false,
                finish_ref_id: None,
                notes: String::new(),
            },
            Room {
                id: RoomId::new_v4(),
                name: "収納".to_string(),
                kind: RoomKind::Storage,
                polygon: rect(8, 0, 10, 2), // 4
                ceiling_height_override: None,
                is_void: false,
                finish_ref_id: None,
                notes: String::new(),
            },
            Room {
                id: hall_id,
                name: "廊下".to_string(),
                kind: RoomKind::Hallway,
                polygon: rect(8, 2, 10, 5), // 6/50 = 12%
                ceiling_height_override: None,
                is_void: false,
                finish_ref_id: None,
                notes: String::new(),
            },
        ],
        walls: vec![
            Wall {
                id: WallId::new_v4(),
                start: Point2::new(0, 0),
                end: Point2::new(10 * P, 0),
                thickness: Mm(150),
                height: Mm(2_900),
                role: WallRole::Exterior,
                is_load_bearing: true,
                material_ref_id: None,
            },
            Wall {
                id: WallId::new_v4(),
                start: Point2::new(10 * P, 0),
                end: Point2::new(10 * P, 5 * P),
                thickness: Mm(150),
                height: Mm(2_900),
                role: WallRole::Exterior,
                is_load_bearing: true,
                material_ref_id: None,
            },
            Wall {
                id: WallId::new_v4(),
                start: Point2::new(10 * P, 5 * P),
                end: Point2::new(0, 5 * P),
                thickness: Mm(150),
                height: Mm(2_900),
                role: WallRole::Exterior,
                is_load_bearing: true,
                material_ref_id: None,
            },
            Wall {
                id: WallId::new_v4(),
                start: Point2::new(0, 5 * P),
                end: Point2::new(0, 0),
                thickness: Mm(150),
                height: Mm(2_900),
                role: WallRole::Exterior,
                is_load_bearing: true,
                material_ref_id: None,
            },
        ],
        columns: vec![],
        openings: vec![],
        stairs: vec![],
        fixtures: Vec::new(),
    });
    let inc_engine = PatchEngine::new(base);
    let worsen_batch = PatchBatch {
        idempotency_key: "worsen-hall-18".to_string(),
        source: ChangeSource::AiProposal,
        description: "worsen hallway to 18%".to_string(),
        operations: vec![
            PatchOp::UpdateRoom {
                floor_id: f1_id,
                room: Room {
                    id: ldk_id,
                    name: "LDK".to_string(),
                    kind: RoomKind::Living,
                    polygon: rect(0, 0, 7, 5), // 35 (later 37 via storage) -> 7x5=35 + 6 storage + 9 hall = 50 (hall=18%)
                    ceiling_height_override: None,
                    is_void: false,
                    finish_ref_id: None,
                    notes: String::new(),
                },
            },
            PatchOp::UpdateRoom {
                floor_id: f1_id,
                room: Room {
                    id: hall_id,
                    name: "廊下".to_string(),
                    kind: RoomKind::Hallway,
                    polygon: vec![
                        Point2::new(7 * P, 0),
                        Point2::new(8 * P, 0),
                        Point2::new(8 * P, 5 * P),
                        Point2::new(7 * P, 5 * P),
                    ], // 5
                    ceiling_height_override: None,
                    is_void: false,
                    finish_ref_id: None,
                    notes: String::new(),
                },
            },
        ],
    };
    let mut widen_ops = worsen_batch.operations;
    widen_ops[1] = PatchOp::UpdateRoom {
        floor_id: f1_id,
        room: Room {
            id: hall_id,
            name: "廊下".to_string(),
            kind: RoomKind::Hallway,
            polygon: vec![
                Point2::new(7 * P, 2 * P),
                Point2::new(10 * P, 2 * P),
                Point2::new(10 * P, 5 * P),
                Point2::new(7 * P, 5 * P),
            ], // 9/50 = 18%
            ceiling_height_override: None,
            is_void: false,
            finish_ref_id: None,
            notes: String::new(),
        },
    };
    widen_ops.push(PatchOp::AddRoom {
        floor_id: f1_id,
        room: Room {
            id: RoomId::new_v4(),
            name: "玄関収納".to_string(),
            kind: RoomKind::Storage,
            polygon: rect(7, 0, 8, 2), // 2
            ceiling_height_override: None,
            is_void: false,
            finish_ref_id: None,
            notes: String::new(),
        },
    });
    let res = inc_engine.dry_run_with_profile(
        &PatchBatch {
            idempotency_key: "worsen-hall-18".to_string(),
            source: ChangeSource::AiProposal,
            description: "worsen hallway to 18%".to_string(),
            operations: widen_ops,
        },
        ValidationProfile::IncrementalPatch,
    );
    // 008 §5.2: StructureCost 上位時は警告上限 15% へ強化しつつ、硬上限 32% は下げない
    assert!(
        matches!(
            &res,
            Ok(rep)
                if rep.diagnostics.iter().any(|d| d.rule_id == "PLAN-002"
                    && d.severity == hap_validator::Severity::Warning
                    && d.expected.as_deref() == Some("<= 15% (硬上限 32%)"))
        ),
        "expected PLAN-002 warning (<= 15% warn / 32% hard) under StructureCost brief, got {res:?}"
    );
}
