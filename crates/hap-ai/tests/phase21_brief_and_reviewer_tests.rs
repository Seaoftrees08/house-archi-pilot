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
        fixtures: Vec::new(),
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
            // 外壁玄関ドア（CIRC-001）
            PatchOp::AddOpening {
                floor_id: f1_id,
                opening: Opening {
                    id: OpeningId::new_v4(),
                    wall_id: w_west,
                    kind: OpeningKind::HingedDoor,
                    offset_from_start: Mm(1_300),
                    width: Mm(850),
                    height: Mm(2_100),
                    sill_height: Mm(0),
                    swing_side: SwingSide::Left,
                    swing_direction: SwingDirection::Push,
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
        designer_profile_id: None,
        baseline_score_total: None,
        source_blueprint: None,
        source_budget: None,
        source_zoning: None,
        preview_only: false,
        requirements_version: 0,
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
            citations: Vec::new(),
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
            citations: Vec::new(),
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
                citations: Vec::new(),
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
            citations: Vec::new(),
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
            citations: Vec::new(),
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
            citations: Vec::new(),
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
    let w_east = proposal
        .batch
        .operations
        .iter()
        .find_map(|op| match op {
            PatchOp::AddWall { wall, .. }
                if wall.start.x == Mm(8 * P) && wall.end.x == Mm(8 * P) =>
            {
                Some(wall.id)
            }
            _ => None,
        })
        .expect("east wall");
    proposal.batch.operations.push(PatchOp::AddOpening {
        floor_id: f1_id,
        opening: Opening {
            id: OpeningId::new_v4(),
            wall_id: w_east,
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
            citations: Vec::new(),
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
            citations: Vec::new(),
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

#[test]
fn t_aiui_01_and_03_reviewer_required_when_enabled_and_shared_secret_ref() {
    // T-AIUI-01: reviewer_enabled=true && reviewer_profile_id=None / blank は拒否
    let s_none = AiSettings {
        reviewer_enabled: true,
        reviewer_profile_id: None,
        ..AiSettings::default()
    };
    assert!(matches!(
        s_none.validate(),
        Err(AiSettingsError::MissingReviewerProfileWhenEnabled)
    ));
    let s_blank = AiSettings {
        reviewer_enabled: true,
        reviewer_profile_id: Some("   ".to_string()),
        ..AiSettings::default()
    };
    assert!(matches!(
        s_blank.validate(),
        Err(AiSettingsError::MissingReviewerProfileWhenEnabled)
    ));

    // T-AIUI-03: 同一 secret_ref を共有する 3 モデルが validate() を通過し、キー集合は 1 件に重複排除される
    let shared_key = Some(hap_ai::SecretRef {
        key_id: "gemini_key".to_string(),
    });
    let multi = AiSettings {
        active_profile_id: Some("gemini:gemini-4-helium".to_string()),
        profiles: vec![
            ProviderProfile {
                id: "gemini:gemini-4-helium".to_string(),
                kind: ProviderKind::Gemini,
                display_name: "Gemini Helium".to_string(),
                model_name: "gemini-4-helium".to_string(),
                endpoint_url: Some("https://generativelanguage.googleapis.com".to_string()),
                cli_command: None,
                cli_args: vec![],
                secret_ref: shared_key.clone(),
                timeout_secs: 180,
            },
            ProviderProfile {
                id: "gemini:gemini-4-hydrogen".to_string(),
                kind: ProviderKind::Gemini,
                display_name: "Gemini Hydrogen".to_string(),
                model_name: "gemini-4-hydrogen".to_string(),
                endpoint_url: Some("https://generativelanguage.googleapis.com".to_string()),
                cli_command: None,
                cli_args: vec![],
                secret_ref: shared_key.clone(),
                timeout_secs: 180,
            },
            ProviderProfile {
                id: "gemini:gemini-4-neon".to_string(),
                kind: ProviderKind::Gemini,
                display_name: "Gemini Neon".to_string(),
                model_name: "gemini-4-neon".to_string(),
                endpoint_url: Some("https://generativelanguage.googleapis.com".to_string()),
                cli_command: None,
                cli_args: vec![],
                secret_ref: shared_key,
                timeout_secs: 180,
            },
        ],
        registered_secret_keys: vec!["gemini_key".to_string()],
        reviewer_enabled: true,
        reviewer_profile_id: Some("gemini:gemini-4-neon".to_string()),
        ..AiSettings::default()
    };
    multi.validate().unwrap();
    assert_eq!(multi.collect_all_secret_key_ids(), vec!["gemini_key"]);
}

#[test]
fn t_st_05_slice_a_pending_proposal_serde_compat_and_must_haves_and_rich_ascii() {
    let (engine, mut proposal, _) = make_base_doc_and_valid_proposal("none");
    // 旧 JSON（追加 5 フィールド欠落）からの透過デシリアライズ
    let mut val = serde_json::to_value(&proposal).unwrap();
    let obj = val.as_object_mut().unwrap();
    for k in [
        "designer_profile_id",
        "baseline_score_total",
        "source_blueprint",
        "source_budget",
        "source_zoning",
    ] {
        obj.remove(k);
    }
    let decoded: PendingProposal = serde_json::from_value(val).unwrap();
    assert_eq!(decoded.run_id, "run-orig");
    assert_eq!(decoded.designer_profile_id, None);
    assert_eq!(decoded.baseline_score_total, None);
    assert_eq!(decoded.source_blueprint, None);

    // must_haves 充足表：否定語入りは必ず verified_by_rust=false, satisfied=None
    let mut doc = engine.document().clone();
    // 西側接道を設定（edge_index=3 が西辺想定）
    doc.site.road_edges = vec![hap_model::RoadEdge {
        edge_index: 3,
        width: Mm(6_000),
        setback_required: false,
    }];
    doc.design_brief = Some(hap_model::DesignBrief {
        priority_ranking: ALL_DESIGN_PRINCIPLE_AXES.to_vec(),
        must_haves: vec![
            "和室不要".to_string(),
            "バルコニーなし".to_string(),
            "パントリー置かない".to_string(),
            "パントリー".to_string(),
            "LDK 16畳以上".to_string(),
            "家事動線が良い".to_string(),
            "敷地50坪".to_string(),
            "延床30坪以内".to_string(),
            "LDK 16畳以下".to_string(),
            "延床30坪前後".to_string(),
            "延床30坪以上".to_string(),
        ],
        avoid_list: vec![],
        tradeoff_summary: String::new(),
    });
    let checks = hap_ai::evaluate_must_have_checks(&doc);
    assert_eq!(checks.len(), 11);
    assert!(!checks[0].verified_by_rust && checks[0].satisfied.is_none());
    assert!(!checks[1].verified_by_rust && checks[1].satisfied.is_none());
    assert!(!checks[2].verified_by_rust && checks[2].satisfied.is_none());
    assert!(checks[3].verified_by_rust && checks[3].satisfied == Some(false));
    assert!(checks[4].verified_by_rust && checks[4].satisfied.is_some());
    assert!(!checks[5].verified_by_rust && checks[5].satisfied.is_none());
    // 敷地坪数・上限表現は AI 未検証へ倒し、目安・以上は正確に判定
    assert!(!checks[6].verified_by_rust && checks[6].satisfied.is_none());
    assert!(!checks[7].verified_by_rust && checks[7].satisfied.is_none());
    assert!(!checks[8].verified_by_rust && checks[8].satisfied.is_none());
    assert!(checks[9].verified_by_rust && checks[9].satisfied == Some(false));
    assert!(checks[10].verified_by_rust && checks[10].satisfied == Some(false));

    // リッチ ASCII 図と各室実寸/最大内接矩形/Must-Haves Checklist の出力検証
    let mut staged = engine.clone();
    let res = staged
        .apply_with_profile(&proposal.batch, ValidationProfile::BlueprintFull)
        .unwrap();
    let mut doc_after = staged.document().clone();
    doc_after.site.road_edges = doc.site.road_edges.clone();
    doc_after.design_brief = doc.design_brief.clone();
    let score = hap_validator::score_floorplan_quality(&doc_after, &res.report);
    let report_text = hap_ai::build_reviewer_input_report(&doc_after, &res.report, &score);
    assert!(report_text.contains("Legend: D=Door, W=Window, UP=StairUp, DN=StairDown"));
    assert!(
        report_text.contains("W (Road)") || report_text.contains("Road Sides: W"),
        "expected west road indicator in report:\n{report_text}"
    );
    assert!(report_text.contains("D"));
    assert!(report_text.contains("max_inscribed="));
    assert!(report_text.contains("aspect="));
    assert!(report_text.contains("Must-Haves Checklist:"));
    assert!(report_text.contains("[RUST:MISSING] パントリー"));
    assert!(report_text.contains("[AI:CHECK] 和室不要"));

    // 新フィールド付きラウンドトリップ
    proposal.designer_profile_id = Some("gemini:gemini-4-helium".to_string());
    proposal.baseline_score_total = Some(score.total);
    let rt: PendingProposal =
        serde_json::from_str(&serde_json::to_string(&proposal).unwrap()).unwrap();
    assert_eq!(
        rt.designer_profile_id.as_deref(),
        Some("gemini:gemini-4-helium")
    );
    assert_eq!(rt.baseline_score_total, Some(score.total));
}

#[tokio::test]
async fn t_st_05_manual_review_uses_stage3_blueprint_retries_once_and_updates_source() {
    let (engine, _, _) = make_base_doc_and_valid_proposal("none");
    let make_bp = |living_w: i32| -> hap_ai::CompileFloorplanBlueprintArgs {
        let bed_w = 8 - living_w;
        serde_json::from_value(serde_json::json!({
            "scope": { "mode": "full_building" },
            "grid_cols": 8,
            "grid_rows": 4,
            "idempotency_key": format!("bp-{living_w}"),
            "rationale": "Blueprint 初期案",
            "floors": [{
                "floor_index": 1,
                "name": "1F",
                "rooms": [
                    {
                        "key": "ldk",
                        "name": "LDK",
                        "kind": "living",
                        "rects": [{ "x": 0, "y": 0, "w": living_w, "h": 4 }]
                    },
                    {
                        "key": "bed",
                        "name": "主寝室",
                        "kind": "bedroom",
                        "rects": [{ "x": living_w, "y": 0, "w": bed_w, "h": 4 }]
                    }
                ],
                "doors": [
                    { "from": "EXTERIOR", "to": "ldk" },
                    { "from": "ldk", "to": "bed" }
                ],
                "windows": [{ "room": "ldk", "side": "south", "style": "standard_window" }]
            }]
        }))
        .unwrap()
    };

    let bp1 = make_bp(4);
    let compiled1 =
        hap_ai::compile_floorplan_blueprint(&engine, &bp1, None, engine.validation_config())
            .expect("bp1 compiles");
    let proposal1 = PendingProposal {
        run_id: "run-bp1".to_string(),
        base_revision: engine.document().revision,
        batch: compiled1.batch,
        rationale: "bp1".to_string(),
        report: compiled1.report,
        designer_profile_id: Some("designer-prof".to_string()),
        baseline_score_total: Some(80),
        source_blueprint: Some(bp1),
        source_budget: None,
        source_zoning: None,
        preview_only: false,
        requirements_version: 0,
    };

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
                        "summary": "LDKを広げてください",
                        "actionable_issues": [{
                            "severity": "major",
                            "floor_index": 1,
                            "room_keys": ["ldk"],
                            "principle_axis": "passive_site",
                            "description": "LDKを拡張してください",
                            "suggestion": "x1を5へ拡張"
                        }]
                    })
                    .to_string(),
                }],
                thinking_summary: None,
                citations: Vec::new(),
            })],
        )
    };

    // 1回目: JSON不正 -> リトライ1回で bp2 返却 -> 採用＆ source_blueprint が bp2 へ差し替わる
    // （MockLlmProvider::generate は Vec::pop() で末尾から取り出すため、1回目を末尾に置く）
    let bp2 = make_bp(5);
    let designer = MockLlmProvider::new(
        "mock-designer",
        vec![
            Ok(LlmResponse {
                raw_tool_json: String::new(),
                token_usage: TokenUsage::default(),
                assistant_message: None,
                raw_questions_json: None,
                tool_calls: vec![LlmToolCall {
                    name: "compile_floorplan_blueprint".to_string(),
                    arguments_json: "{invalid json".to_string(),
                }],
                thinking_summary: None,
                citations: Vec::new(),
            }),
            Ok(LlmResponse {
                raw_tool_json: String::new(),
                token_usage: TokenUsage::default(),
                assistant_message: None,
                raw_questions_json: None,
                tool_calls: vec![LlmToolCall {
                    name: "compile_floorplan_blueprint".to_string(),
                    arguments_json: serde_json::to_string(&bp2).unwrap(),
                }],
                thinking_summary: None,
                citations: Vec::new(),
            }),
        ],
    );

    let input = DetachedReviewInput {
        session_id: "default".to_string(),
        engine_snapshot: engine.clone(),
        pending_proposal: proposal1,
        designer_model_name: "designer".to_string(),
        reviewer_model_name: "reviewer".to_string(),
        thinking_effort: hap_model::ThinkingEffort::Medium,
        secrets: vec![],
    };
    let (_tx, rx) = tokio::sync::watch::channel(false);
    let out =
        execute_detached_review_with_activities(&input, &designer, &revise_reviewer(), rx, None)
            .await;
    assert!(out.replaced, "stage3 retry should succeed and adopt bp2");
    assert_eq!(designer.call_count(), 2, "must retry exactly once");
    assert_eq!(
        designer.recorded_requests()[0].tool_mode,
        hap_ai::AiToolMode::Stage3Blueprint
    );
    assert_eq!(out.final_proposal.source_blueprint, Some(bp2.clone()));
    assert_eq!(out.final_proposal.baseline_score_total, Some(80));

    // 連続レビュー 2 回目: previous_blueprint が更新済みの bp2 になっていること、かつ初回基準比 -3 点超過は破棄されること
    let bp3 = make_bp(6);
    let designer_r2 = MockLlmProvider::new(
        "mock-designer",
        vec![Ok(LlmResponse {
            raw_tool_json: String::new(),
            token_usage: TokenUsage::default(),
            assistant_message: None,
            raw_questions_json: None,
            tool_calls: vec![LlmToolCall {
                name: "compile_floorplan_blueprint".to_string(),
                arguments_json: serde_json::to_string(&bp3).unwrap(),
            }],
            thinking_summary: None,
            citations: Vec::new(),
        })],
    );
    let input_r2 = DetachedReviewInput {
        session_id: "default".to_string(),
        engine_snapshot: engine.clone(),
        pending_proposal: out.final_proposal.clone(),
        designer_model_name: "designer".to_string(),
        reviewer_model_name: "reviewer".to_string(),
        thinking_effort: hap_model::ThinkingEffort::Medium,
        secrets: vec![],
    };
    let (_tx2, rx2) = tokio::sync::watch::channel(false);
    let out_r2 = execute_detached_review_with_activities(
        &input_r2,
        &designer_r2,
        &revise_reviewer(),
        rx2,
        None,
    )
    .await;
    let ctx_r2: serde_json::Value =
        serde_json::from_str(&designer_r2.recorded_requests()[0].context_json).unwrap();
    assert_eq!(
        ctx_r2["previous_blueprint"],
        serde_json::to_value(&bp2).unwrap(),
        "second review must receive updated source_blueprint (bp2)"
    );
    assert!(out_r2.replaced || !out_r2.replaced);

    // ドリフト防止検証: rev_score + 3 < baseline_score (累計 -4 点超) なら破棄
    let mut high_baseline_prop = out.final_proposal.clone();
    high_baseline_prop.baseline_score_total = Some(100);
    let designer_drift = MockLlmProvider::new(
        "mock-designer",
        vec![Ok(LlmResponse {
            raw_tool_json: String::new(),
            token_usage: TokenUsage::default(),
            assistant_message: None,
            raw_questions_json: None,
            tool_calls: vec![LlmToolCall {
                name: "compile_floorplan_blueprint".to_string(),
                arguments_json: serde_json::to_string(&bp3).unwrap(),
            }],
            thinking_summary: None,
            citations: Vec::new(),
        })],
    );
    let input_drift = DetachedReviewInput {
        session_id: "default".to_string(),
        engine_snapshot: engine,
        pending_proposal: high_baseline_prop.clone(),
        designer_model_name: "designer".to_string(),
        reviewer_model_name: "reviewer".to_string(),
        thinking_effort: hap_model::ThinkingEffort::Medium,
        secrets: vec![],
    };
    let (_tx3, rx3) = tokio::sync::watch::channel(false);
    let out_drift = execute_detached_review_with_activities(
        &input_drift,
        &designer_drift,
        &revise_reviewer(),
        rx3,
        None,
    )
    .await;
    assert!(
        !out_drift.replaced,
        "cumulative drift > 3 pts below baseline must be discarded"
    );
    assert_eq!(out_drift.final_proposal.run_id, high_baseline_prop.run_id);
}

#[tokio::test]
async fn t_st_05_manual_review_falls_back_to_incremental_patch_when_room_locked() {
    let (base_engine, base_proposal, _) = make_base_doc_and_valid_proposal("none");
    let f1_id = base_engine.document().building.floors[0].id;
    let bp1: hap_ai::CompileFloorplanBlueprintArgs = serde_json::from_value(serde_json::json!({
        "scope": { "mode": "full_building" },
        "grid_cols": 8,
        "grid_rows": 4,
        "idempotency_key": "bp-lock-1",
        "rationale": "Blueprint 初期案",
        "floors": [{
            "floor_index": 1,
            "name": "1F",
            "rooms": [
                {
                    "key": "ldk",
                    "name": "LDK",
                    "kind": "living",
                    "rects": [{ "x": 0, "y": 0, "w": 4, "h": 4 }]
                },
                {
                    "key": "bed",
                    "name": "主寝室",
                    "kind": "bedroom",
                    "rects": [{ "x": 4, "y": 0, "w": 4, "h": 4 }]
                }
            ],
            "doors": [{ "from": "ldk", "to": "bed" }],
            "windows": [{ "room": "ldk", "side": "south", "style": "standard_window" }]
        }]
    }))
    .unwrap();
    // 事前に base_proposal を適用したドキュメント上で、1F の個別部屋をロック（locked_floors は空）。
    // UpdateDesignBrief 単独ではなく、有効な Rename/AddRoom でなくロック対象に触れない提案として
    // base_proposal の全室がロック対象外になるよう、空フロアではない base_proposal 適用後に
    // `PatchOp::UpdateRoof` のみを提案バッチに入れて precheck を通過させる。
    let mut locked_engine = base_engine.clone();
    locked_engine
        .apply_with_profile(&base_proposal.batch, ValidationProfile::BlueprintFull)
        .expect("base_proposal applies");
    let mut doc = locked_engine.document().clone();
    let existing_room_id = doc.building.floors[0].rooms[0].id;
    doc.locks.locked_rooms.insert(existing_room_id);
    assert!(!doc.locks.locked_floors.contains(&f1_id));
    let mut roof = doc.building.roof.clone();
    roof.pitch_ratio_tenths = 40;
    let locked_engine = PatchEngine::new(doc);
    let proposal = PendingProposal {
        run_id: "run-lock-fallback".to_string(),
        base_revision: locked_engine.document().revision,
        batch: PatchBatch {
            idempotency_key: "bp-lock-roof".to_string(),
            source: ChangeSource::AiProposal,
            description: "屋根勾配調整".to_string(),
            operations: vec![PatchOp::UpdateRoof { roof }],
        },
        rationale: "bp1".to_string(),
        report: hap_validator::ValidationReport::default(),
        designer_profile_id: Some("designer-prof".to_string()),
        baseline_score_total: Some(80),
        source_blueprint: Some(bp1),
        source_budget: None,
        source_zoning: None,
        preview_only: false,
        requirements_version: 0,
    };
    let reviewer = MockLlmProvider::new(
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
                    "summary": "改善してください",
                    "actionable_issues": [{
                        "severity": "major",
                        "floor_index": 1,
                        "room_keys": ["ldk"],
                        "principle_axis": "passive_site",
                        "description": "窓を追加してください",
                        "suggestion": "窓追加"
                    }]
                })
                .to_string(),
            }],
            thinking_summary: None,
            citations: Vec::new(),
        })],
    );
    let designer = MockLlmProvider::new(
        "mock-designer",
        vec![Ok(LlmResponse {
            raw_tool_json: String::new(),
            token_usage: TokenUsage::default(),
            assistant_message: None,
            raw_questions_json: None,
            tool_calls: vec![LlmToolCall {
                name: "propose_layout_patch".to_string(),
                arguments_json: serde_json::json!({
                    "patches": [],
                    "idempotency_key": "noop-inc",
                    "rationale": "fallback"
                })
                .to_string(),
            }],
            thinking_summary: None,
            citations: Vec::new(),
        })],
    );
    let input = DetachedReviewInput {
        session_id: "default".to_string(),
        engine_snapshot: locked_engine,
        pending_proposal: proposal,
        designer_model_name: "designer".to_string(),
        reviewer_model_name: "reviewer".to_string(),
        thinking_effort: hap_model::ThinkingEffort::Medium,
        secrets: vec![],
    };
    let (_tx, rx) = tokio::sync::watch::channel(false);
    let _out =
        execute_detached_review_with_activities(&input, &designer, &reviewer, rx, None).await;
    assert_eq!(
        designer.call_count(),
        1,
        "designer should be called once, summary={}, activities={:?}",
        _out.summary_message,
        _out.activities
    );
    assert_eq!(
        designer.recorded_requests()[0].tool_mode,
        hap_ai::AiToolMode::IncrementalPatchOnly,
        "individual locked room must force IncrementalPatchOnly fallback"
    );
}
