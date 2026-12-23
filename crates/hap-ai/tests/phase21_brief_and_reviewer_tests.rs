use std::sync::Arc;

use hap_ai::{
    AiActivityKind, AiSettings, AiSettingsError, AiWorkflowState, DetachedReviewInput,
    InMemoryCredentialStore, LlmResponse, LlmToolCall, MockLlmProvider, PendingProposal,
    ProviderKind, ProviderProfile, TokenUsage, execute_detached_ai,
    execute_detached_review_with_activities,
};
use hap_engine::{ChangeSource, PatchBatch, PatchEngine, PatchOp};
use hap_model::fixtures::empty_project;
use hap_model::{
    ALL_DESIGN_PRINCIPLE_AXES, DesignPrincipleAxis, Floor, FloorId, Mm, ModuleGrid, Opening,
    OpeningId, OpeningKind, Point2, Room, RoomId, RoomKind, SwingDirection, SwingSide, Wall,
    WallId, WallRole,
};
use hap_validator::{ValidationConfig, ValidationProfile};

const P: i64 = 910;

fn rect(x0: i64, y0: i64, x1: i64, y1: i64) -> Vec<Point2> {
    vec![
        Point2::new(x0 * P, y0 * P),
        Point2::new(x1 * P, y0 * P),
        Point2::new(x1 * P, y1 * P),
        Point2::new(x0 * P, y1 * P),
    ]
}

fn make_base_doc_and_valid_proposal(secret_token: &str) -> (PatchEngine, PendingProposal, WallId) {
    let mut doc = empty_project("review-test", ModuleGrid::Shaku910 {});
    doc.site.boundary = vec![
        Point2::new(-5_000, -5_000),
        Point2::new(20_000, -5_000),
        Point2::new(20_000, 20_000),
        Point2::new(-5_000, 20_000),
    ];
    doc.building.building_footprint_offset = Point2::new(0, 0);
    let f1_id = FloorId::new_v4();
    doc.building.floors.push(Floor {
        id: f1_id,
        floor_index: 1,
        name: "1F".to_string(),
        fl_elevation: Mm(0),
        floor_height: Mm(2_900),
        default_ceiling_height: Mm(2_400),
        rooms: vec![],
        walls: vec![],
        columns: vec![],
        openings: vec![],
        stairs: vec![],
    });
    let engine = PatchEngine::with_config(
        doc,
        ValidationConfig {
            profile: ValidationProfile::BlueprintFull,
            ..ValidationConfig::default()
        },
        hap_engine::ValidationMode::Strict,
    );

    let ldk_id = RoomId::new_v4();
    let bed_id = RoomId::new_v4();
    let w_south = WallId::new_v4();
    let w_east = WallId::new_v4();
    let w_north = WallId::new_v4();
    let w_west = WallId::new_v4();
    let w_mid = WallId::new_v4();

    let batch = PatchBatch {
        idempotency_key: "orig-idem-key".to_string(),
        source: ChangeSource::AiProposal,
        description: "初期提案".to_string(),
        operations: vec![
            PatchOp::AddRoom {
                floor_id: f1_id,
                room: Room {
                    id: ldk_id,
                    name: "LDK".to_string(),
                    kind: RoomKind::Living,
                    polygon: rect(0, 0, 4, 4),
                    ceiling_height_override: None,
                    is_void: false,
                    finish_ref_id: None,
                    notes: String::new(),
                },
            },
            PatchOp::AddRoom {
                floor_id: f1_id,
                room: Room {
                    id: bed_id,
                    name: "主寝室".to_string(),
                    kind: RoomKind::Bedroom,
                    polygon: rect(4, 0, 8, 4),
                    ceiling_height_override: None,
                    is_void: false,
                    finish_ref_id: None,
                    notes: String::new(),
                },
            },
            PatchOp::AddWall {
                floor_id: f1_id,
                wall: Wall {
                    id: w_south,
                    start: Point2::new(0, 0),
                    end: Point2::new(8 * P, 0),
                    thickness: Mm(150),
                    height: Mm(2_900),
                    role: WallRole::Exterior,
                    is_load_bearing: true,
                    material_ref_id: None,
                },
            },
            PatchOp::AddWall {
                floor_id: f1_id,
                wall: Wall {
                    id: w_east,
                    start: Point2::new(8 * P, 0),
                    end: Point2::new(8 * P, 4 * P),
                    thickness: Mm(150),
                    height: Mm(2_900),
                    role: WallRole::Exterior,
                    is_load_bearing: true,
                    material_ref_id: None,
                },
            },
            PatchOp::AddWall {
                floor_id: f1_id,
                wall: Wall {
                    id: w_north,
                    start: Point2::new(8 * P, 4 * P),
                    end: Point2::new(0, 4 * P),
                    thickness: Mm(150),
                    height: Mm(2_900),
                    role: WallRole::Exterior,
                    is_load_bearing: true,
                    material_ref_id: None,
                },
            },
            PatchOp::AddWall {
                floor_id: f1_id,
                wall: Wall {
                    id: w_west,
                    start: Point2::new(0, 4 * P),
                    end: Point2::new(0, 0),
                    thickness: Mm(150),
                    height: Mm(2_900),
                    role: WallRole::Exterior,
                    is_load_bearing: true,
                    material_ref_id: None,
                },
            },
            PatchOp::AddWall {
                floor_id: f1_id,
                wall: Wall {
                    id: w_mid,
                    start: Point2::new(4 * P, 0),
                    end: Point2::new(4 * P, 4 * P),
                    thickness: Mm(120),
                    height: Mm(2_900),
                    role: WallRole::InteriorPartition,
                    is_load_bearing: false,
                    material_ref_id: None,
                },
            },
            // 接続ドア（LDK <-> 主寝室）
            PatchOp::AddOpening {
                floor_id: f1_id,
                opening: Opening {
                    id: OpeningId::new_v4(),
                    wall_id: w_mid,
                    kind: OpeningKind::SlidingDoor,
                    offset_from_start: Mm(1_000),
                    width: Mm(780),
                    height: Mm(2_000),
                    sill_height: Mm(0),
                    swing_side: SwingSide::Left,
                    swing_direction: SwingDirection::SlidePositive,
                },
            },
        ],
    };
    let report = engine
        .dry_run_with_profile(&batch, ValidationProfile::BlueprintFull)
        .expect("base proposal must pass BlueprintFull");
    let _ = secret_token;
    let proposal = PendingProposal {
        run_id: "run-orig".to_string(),
        base_revision: engine.document().revision,
        batch,
        rationale: "初期案".to_string(),
        report,
    };
    (engine, proposal, w_south)
}

#[test]
fn t21_05_ai_settings_legacy_fallback_and_reviewer_validation() {
    // 旧 ai-settings.json（reviewer_* 欠落）が既定値 false / None / 1 にフォールバックする
    let legacy_json = r#"{
        "active_profile_id": null,
        "profiles": [],
        "registered_secret_keys": [],
        "max_retries": 2
    }"#;
    let parsed: AiSettings = serde_json::from_str(legacy_json).unwrap();
    assert!(!parsed.reviewer_enabled);
    assert_eq!(parsed.reviewer_profile_id, None);
    assert_eq!(parsed.reviewer_max_rounds, 1);
    parsed.validate().unwrap();

    // reviewer_max_rounds 範囲外（0 / 3）
    let mut r0 = parsed.clone();
    r0.reviewer_max_rounds = 0;
    assert!(matches!(
        r0.validate(),
        Err(AiSettingsError::InvalidReviewerMaxRounds(0))
    ));
    let mut r3 = parsed.clone();
    r3.reviewer_max_rounds = 3;
    assert!(matches!(
        r3.validate(),
        Err(AiSettingsError::InvalidReviewerMaxRounds(3))
    ));

    // 未知の reviewer_profile_id
    let mut unknown = parsed.clone();
    unknown.reviewer_profile_id = Some("missing-profile".to_string());
    assert!(matches!(
        unknown.validate(),
        Err(AiSettingsError::UnknownReviewerProfile(_))
    ));

    // 有効なプロファイル ID なら通過
    let mut valid = AiSettings {
        profiles: vec![ProviderProfile {
            id: "rev-1".to_string(),
            kind: ProviderKind::OpenAi,
            display_name: "Reviewer".to_string(),
            model_name: "gpt-5".to_string(),
            endpoint_url: None,
            cli_command: None,
            cli_args: vec![],
            secret_ref: None,
            timeout_secs: 60,
        }],
        reviewer_enabled: true,
        reviewer_profile_id: Some("rev-1".to_string()),
        reviewer_max_rounds: 2,
        ..AiSettings::default()
    };
    valid.validate().unwrap();
    valid.reviewer_max_rounds = 1;
    valid.validate().unwrap();
}

#[tokio::test]
async fn t21_04_propose_design_brief_routes_to_waiting_for_approval() {
    let doc = empty_project("brief-ai", ModuleGrid::Shaku910 {});
    let engine = PatchEngine::new(doc);
    let store = Arc::new(InMemoryCredentialStore::default());
    let mut orch = hap_ai::AiOrchestrator::new(store);
    let input =
        orch.prepare_detached_run(&engine, "gpt-mock", "収納と動線を重視して方針を提案して");

    let args = serde_json::json!({
        "priority_ranking": ALL_DESIGN_PRINCIPLE_AXES,
        "must_haves": ["パントリー"],
        "avoid_list": ["北向きLDK"],
        "tradeoff_summary": "家事動線を優先する",
        "rationale": "ヒアリング結果に基づく方針案"
    });
    let provider = MockLlmProvider::new(
        "mock-designer",
        vec![Ok(LlmResponse {
            raw_tool_json: String::new(),
            token_usage: TokenUsage::default(),
            assistant_message: None,
            raw_questions_json: None,
            tool_calls: vec![LlmToolCall {
                name: "propose_design_brief".to_string(),
                arguments_json: args.to_string(),
            }],
            thinking_summary: None,
        })],
    );

    let (_tx, rx) = tokio::sync::watch::channel(false);
    let outcome = execute_detached_ai(&input, &provider, rx).await;
    match outcome.next_state {
        AiWorkflowState::WaitingForApproval(p) => {
            assert_eq!(p.batch.operations.len(), 1);
            assert!(matches!(
                &p.batch.operations[0],
                PatchOp::UpdateDesignBrief { brief: Some(b) }
                if b.priority_ranking.len() == 7 && b.must_haves == vec!["パントリー"]
            ));
        }
        other => panic!("expected WaitingForApproval, got {other:?}"),
    }
    // 元の engine は直接書き換わらない
    assert_eq!(engine.document().design_brief, None);
    let _ = DesignPrincipleAxis::StructureCost;
}

#[tokio::test]
async fn t21_04_manual_review_approve_fail_keep_and_adopt_and_secret_mask() {
    let secret = "sk-super-secret-review-token-999";
    let (engine, proposal, w_south) = make_base_doc_and_valid_proposal(secret);
    let f1_id = engine.document().building.floors[0].id;
    let (_tx, rx) = tokio::sync::watch::channel(false);

    let input = DetachedReviewInput {
        session_id: "default".to_string(),
        engine_snapshot: engine.clone(),
        pending_proposal: proposal.clone(),
        designer_model_name: "designer".to_string(),
        reviewer_model_name: "reviewer".to_string(),
        thinking_effort: hap_model::ThinkingEffort::Medium,
        secrets: vec![secret.to_string()],
    };

    // 1. Approve -> 元の run_id / idempotency_key を維持
    let approve_reviewer = MockLlmProvider::new(
        "mock-reviewer",
        vec![Ok(LlmResponse {
            raw_tool_json: String::new(),
            token_usage: TokenUsage::default(),
            assistant_message: None,
            raw_questions_json: None,
            tool_calls: vec![LlmToolCall {
                name: "review_floorplan".to_string(),
                arguments_json: serde_json::json!({
                    "verdict": "approve",
                    "summary": format!("良好です (leak={secret})"),
                    "actionable_issues": []
                })
                .to_string(),
            }],
            thinking_summary: None,
        })],
    );
    let idle_designer = MockLlmProvider::new("mock-designer", vec![]);
    let out_ok = execute_detached_review_with_activities(
        &input,
        &idle_designer,
        &approve_reviewer,
        rx.clone(),
        None,
    )
    .await;
    assert!(!out_ok.replaced);
    assert_eq!(out_ok.final_proposal.run_id, "run-orig");
    assert_eq!(out_ok.final_proposal.batch.idempotency_key, "orig-idem-key");
    assert!(
        !out_ok.summary_message.contains(secret),
        "secret leaked in summary_message: {}",
        out_ok.summary_message
    );
    assert_eq!(idle_designer.call_count(), 0);
    // secret が Review アクティビティ詳細からマスクされている
    for a in &out_ok.activities {
        if a.kind == AiActivityKind::Review
            && let Some(d) = &a.detail
        {
            assert!(!d.contains(secret), "secret leaked in detail: {d}");
        }
    }

    // 2. Revise だが設計 AI が BlueprintFull 失敗パッチを返す -> best_proposal 維持
    let revise_reviewer = || {
        MockLlmProvider::new(
            "mock-reviewer",
            vec![Ok(LlmResponse {
                raw_tool_json: String::new(),
                token_usage: TokenUsage::default(),
                assistant_message: None,
                raw_questions_json: None,
                tool_calls: vec![LlmToolCall {
                    name: "review_floorplan".to_string(),
                    arguments_json: serde_json::json!({
                        "verdict": "revise",
                        "summary": "南側採光窓を追加してください",
                        "actionable_issues": [{
                            "severity": "major",
                            "floor_index": 1,
                            "room_keys": ["LDK"],
                            "principle_axis": "passive_site",
                            "description": "LDKに窓がありません",
                            "suggestion": "南側外壁に窓を追加"
                        }]
                    })
                    .to_string(),
                }],
                thinking_summary: None,
            })],
        )
    };
    let bad_designer = MockLlmProvider::new(
        "mock-designer",
        vec![Ok(LlmResponse {
            raw_tool_json: String::new(),
            token_usage: TokenUsage::default(),
            assistant_message: None,
            raw_questions_json: None,
            tool_calls: vec![LlmToolCall {
                name: "propose_layout_patch".to_string(),
                arguments_json: serde_json::json!({
                    "patches": [{
                        "op": "add_opening",
                        "floor_id": f1_id,
                        "opening": {
                            "id": uuid::Uuid::new_v4(),
                            "wall_id": w_south,
                            "kind": "window",
                            "offset_from_start": 99999,
                            "width": 1650,
                            "height": 1100,
                            "sill_height": 900,
                            "swing_side": "left",
                            "swing_direction": "none"
                        }
                    }],
                    "idempotency_key": "bad-rev",
                    "rationale": "out of bounds window"
                })
                .to_string(),
            }],
            thinking_summary: None,
        })],
    );
    let out_keep = execute_detached_review_with_activities(
        &input,
        &bad_designer,
        &revise_reviewer(),
        rx.clone(),
        None,
    )
    .await;
    assert!(!out_keep.replaced);
    assert_eq!(out_keep.final_proposal.run_id, "run-orig");
    assert_eq!(
        out_keep.final_proposal.batch.idempotency_key,
        "orig-idem-key"
    );
    assert!(
        out_keep
            .activities
            .iter()
            .any(|a| a.summary.contains("最良案を維持"))
    );

    // 3. Revise で設計 AI が有効な窓追加パッチを返す（非退行・スコア改善）-> 新 run_id / 新 idempotency_key
    let good_designer = MockLlmProvider::new(
        "mock-designer",
        vec![Ok(LlmResponse {
            raw_tool_json: String::new(),
            token_usage: TokenUsage::default(),
            assistant_message: None,
            raw_questions_json: None,
            tool_calls: vec![LlmToolCall {
                name: "propose_layout_patch".to_string(),
                arguments_json: serde_json::json!({
                    "patches": [{
                        "op": "add_opening",
                        "floor_id": f1_id,
                        "opening": {
                            "id": uuid::Uuid::new_v4(),
                            "wall_id": w_south,
                            "kind": "window",
                            "offset_from_start": 910,
                            "width": 1650,
                            "height": 1100,
                            "sill_height": 900,
                            "swing_side": "left",
                            "swing_direction": "none"
                        }
                    }],
                    "idempotency_key": "good-rev",
                    "rationale": "LDK南側窓を追加"
                })
                .to_string(),
            }],
            thinking_summary: None,
        })],
    );
    let out_adopt = execute_detached_review_with_activities(
        &input,
        &good_designer,
        &revise_reviewer(),
        rx,
        None,
    )
    .await;
    assert!(out_adopt.replaced);
    assert_eq!(out_adopt.final_proposal.run_id, "run-orig-rev1");
    assert_ne!(
        out_adopt.final_proposal.batch.idempotency_key,
        "orig-idem-key"
    );
    assert_eq!(
        out_adopt.final_proposal.base_revision,
        proposal.base_revision
    );
    // 手動レビュー修正フェーズの context_json に UUID/座標/locked_elements が含まれる
    let designer_reqs = good_designer.recorded_requests();
    assert_eq!(designer_reqs.len(), 1);
    let ctx_val: serde_json::Value = serde_json::from_str(&designer_reqs[0].context_json).unwrap();
    assert!(ctx_val.get("floors").is_some());
    assert!(ctx_val.get("locked_elements").is_some());
    assert!(
        !out_adopt.final_proposal.batch.description.contains(secret),
        "secret leaked in batch.description"
    );

    // 4. 手動レビュー修正パッチに set_lock が混入していた場合は拒否され最良案維持
    let lock_designer = MockLlmProvider::new(
        "mock-designer",
        vec![Ok(LlmResponse {
            raw_tool_json: String::new(),
            token_usage: TokenUsage::default(),
            assistant_message: None,
            raw_questions_json: None,
            tool_calls: vec![LlmToolCall {
                name: "propose_layout_patch".to_string(),
                arguments_json: serde_json::json!({
                    "patches": [{
                        "op": "set_lock",
                        "target": { "kind": "site" },
                        "locked": false
                    }],
                    "idempotency_key": "evil-lock",
                    "rationale": "unlock site"
                })
                .to_string(),
            }],
            thinking_summary: None,
        })],
    );
    let (_tx2, rx2) = tokio::sync::watch::channel(false);
    let out_lock = execute_detached_review_with_activities(
        &input,
        &lock_designer,
        &revise_reviewer(),
        rx2,
        None,
    )
    .await;
    assert!(!out_lock.replaced);
    assert_eq!(out_lock.final_proposal.run_id, "run-orig");
}

#[tokio::test]
async fn t21_04_manual_review_discards_valid_but_regressed_revision() {
    let (engine, mut proposal, w_south) = make_base_doc_and_valid_proposal("none");
    let f1_id = engine.document().building.floors[0].id;
    let ldk_id = match &proposal.batch.operations[0] {
        PatchOp::AddRoom { room, .. } => room.id,
        _ => panic!("expected room"),
    };
    let bed_id = match &proposal.batch.operations[1] {
        PatchOp::AddRoom { room, .. } => room.id,
        _ => panic!("expected room"),
    };
    // 初期案に LDK 南側窓を追加してスコアを高めに保った状態にする
    proposal.batch.operations.push(PatchOp::AddOpening {
        floor_id: f1_id,
        opening: Opening {
            id: OpeningId::new_v4(),
            wall_id: w_south,
            kind: OpeningKind::Window,
            offset_from_start: Mm(910),
            width: Mm(1_650),
            height: Mm(1_100),
            sill_height: Mm(900),
            swing_side: SwingSide::Left,
            swing_direction: SwingDirection::None,
        },
    });
    proposal.report = engine
        .dry_run_with_profile(&proposal.batch, ValidationProfile::BlueprintFull)
        .unwrap();

    // 設計 AI が BlueprintFull 合格するが、主寝室を浴室に変えて LDK との騒音隣接等あるいは
    // 無窓化＋LDKに不要な居室追加ではなく、主寝室を 2x2 の浴室+収納に変える -> 騒音隣接 Warning でスコア退行
    // （ここでは LDK と主寝室の既存部屋を UpdateRoom で主寝室→浴室、収納不足のまま騒音隣接 Warning を増やす）
    let regressed_designer = MockLlmProvider::new(
        "mock-designer",
        vec![Ok(LlmResponse {
            raw_tool_json: String::new(),
            token_usage: TokenUsage::default(),
            assistant_message: None,
            raw_questions_json: None,
            tool_calls: vec![LlmToolCall {
                name: "propose_layout_patch".to_string(),
                arguments_json: serde_json::json!({
                    "patches": [
                        {
                            "op": "update_room",
                            "floor_id": f1_id,
                            "room": {
                                "id": bed_id,
                                "name": "浴室",
                                "kind": "bathroom",
                                "polygon": rect(4, 0, 8, 4),
                                "ceiling_height_override": null,
                                "is_void": false,
                                "finish_ref_id": null,
                                "notes": ""
                            }
                        },
                        {
                            "op": "update_room",
                            "floor_id": f1_id,
                            "room": {
                                "id": ldk_id,
                                "name": "寝室",
                                "kind": "bedroom",
                                "polygon": rect(0, 0, 4, 4),
                                "ceiling_height_override": null,
                                "is_void": false,
                                "finish_ref_id": null,
                                "notes": ""
                            }
                        }
                    ],
                    "idempotency_key": "regressed-rev",
                    "rationale": "意図的な品質退行案（寝室と浴室を直接隣接）"
                })
                .to_string(),
            }],
            thinking_summary: None,
        })],
    );
    let revise_reviewer = MockLlmProvider::new(
        "mock-reviewer",
        vec![Ok(LlmResponse {
            raw_tool_json: String::new(),
            token_usage: TokenUsage::default(),
            assistant_message: None,
            raw_questions_json: None,
            tool_calls: vec![LlmToolCall {
                name: "review_floorplan".to_string(),
                arguments_json: serde_json::json!({
                    "verdict": "revise",
                    "summary": "配置を見直してください",
                    "actionable_issues": [{
                        "severity": "major",
                        "floor_index": 1,
                        "room_keys": ["LDK"],
                        "principle_axis": "zoning_acoustics",
                        "description": "音分離を改善してください",
                        "suggestion": "ゾーニング変更"
                    }]
                })
                .to_string(),
            }],
            thinking_summary: None,
        })],
    );

    let input = DetachedReviewInput {
        session_id: "default".to_string(),
        engine_snapshot: engine,
        pending_proposal: proposal,
        designer_model_name: "designer".to_string(),
        reviewer_model_name: "reviewer".to_string(),
        thinking_effort: hap_model::ThinkingEffort::Medium,
        secrets: vec![],
    };
    let (_tx, rx) = tokio::sync::watch::channel(false);
    let out = execute_detached_review_with_activities(
        &input,
        &regressed_designer,
        &revise_reviewer,
        rx,
        None,
    )
    .await;
    assert!(!out.replaced, "regressed revision must be discarded");
    assert_eq!(out.final_proposal.run_id, "run-orig");
    assert_eq!(out.final_proposal.batch.idempotency_key, "orig-idem-key");
    assert!(
        out.activities
            .iter()
            .any(|a| a.summary.contains("最良案を維持")),
        "expected keep-best activity, got {:?}",
        out.activities
    );
}
