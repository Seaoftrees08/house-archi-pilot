use std::sync::Arc;

use hap_ai::{LlmResponse, LlmToolCall, MockLlmProvider, TokenUsage};
use hap_app_api::{
    AppController, AppError, ProviderKind, ProviderProfile, UiCommand, ValidationProfile,
};
use hap_engine::{ChangeSource, PatchBatch, PatchOp};
use hap_model::fixtures::empty_project;
use hap_model::{
    ALL_DESIGN_PRINCIPLE_AXES, DesignBrief, DesignPrincipleAxis, Floor, FloorId, Mm, ModuleGrid,
    Opening, OpeningId, OpeningKind, Point2, RoomId, SwingDirection, SwingSide, ThinkingEffort,
    Wall, WallId, WallRole,
};

const P: i64 = 910;

fn rect(x0: i64, y0: i64, x1: i64, y1: i64) -> Vec<Point2> {
    vec![
        Point2::new(x0 * P, y0 * P),
        Point2::new(x1 * P, y0 * P),
        Point2::new(x1 * P, y1 * P),
        Point2::new(x0 * P, y1 * P),
    ]
}

fn reviewer_profile() -> ProviderProfile {
    ProviderProfile {
        id: "rev-profile".to_string(),
        kind: ProviderKind::LocalLlm,
        display_name: "Reviewer".to_string(),
        model_name: "rev-model".to_string(),
        endpoint_url: Some("http://localhost:11434/v1".to_string()),
        cli_command: None,
        cli_args: vec![],
        secret_ref: None,
        timeout_secs: 60,
    }
}

fn setup_controller_with_1f() -> (AppController, FloorId) {
    let mut doc = empty_project("app-api-21", ModuleGrid::Shaku910 {});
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
    let ctrl = AppController::with_default_store(doc, None)
        .with_validation_profile(ValidationProfile::BlueprintFull);
    (ctrl, f1_id)
}

#[tokio::test]
async fn t21_03_propose_design_brief_requires_approval_and_supports_undo() {
    let (mut ctrl, _f1_id) = setup_controller_with_1f();
    assert_eq!(ctrl.view_model().design_brief, None);
    assert_eq!(ctrl.view_model().quality_score, None);

    let brief_args = serde_json::json!({
        "priority_ranking": ALL_DESIGN_PRINCIPLE_AXES,
        "must_haves": ["パントリー", "シューズクローク"],
        "avoid_list": ["北向きLDK"],
        "tradeoff_summary": "動線と収納を優先",
        "rationale": "ヒアリング結果に基づく設計方針"
    });
    let provider = Arc::new(MockLlmProvider::new(
        "mock-designer",
        vec![Ok(LlmResponse {
            raw_tool_json: String::new(),
            token_usage: TokenUsage::default(),
            assistant_message: None,
            raw_questions_json: None,
            tool_calls: vec![LlmToolCall {
                name: "propose_design_brief".to_string(),
                arguments_json: brief_args.to_string(),
            }],
            thinking_summary: None,
            citations: Vec::new(),
        })],
    ));

    let (prepared, _cancel) = ctrl
        .begin_ai_prompt_with_provider(
            "設計方針を整理して".to_string(),
            provider,
            "gpt-mock".to_string(),
        )
        .unwrap();
    let outcome = AppController::execute_ai_prompt_detached(prepared).await;
    ctrl.finish_ai_prompt(outcome).unwrap();

    // 承認前は document / view_model とも未反映
    assert_eq!(ctrl.document().design_brief, None);
    assert_eq!(ctrl.view_model().design_brief, None);
    let pending = ctrl
        .view_model()
        .pending_ai_diff
        .expect("expected pending brief proposal");
    assert_eq!(pending.operations.len(), 1);
    assert!(matches!(
        pending.operations[0],
        PatchOp::UpdateDesignBrief { .. }
    ));

    // レビュー AI 設定後でも UpdateDesignBrief 単独提案はレビュー対象外で拒否
    let mut settings = ctrl.ai_settings().clone();
    settings.profiles.push(reviewer_profile());
    settings.reviewer_profile_id = Some("rev-profile".to_string());
    ctrl.update_ai_settings(settings).unwrap();
    let sid = ctrl.active_session_id().to_string();
    let rev_err = ctrl.begin_ai_review_with_providers(
        &sid,
        Arc::new(MockLlmProvider::new("d", vec![])),
        "d".to_string(),
        Arc::new(MockLlmProvider::new("r", vec![])),
        "r".to_string(),
    );
    assert!(matches!(rev_err, Err(AppError::ReviewPrecondition(_))));

    // 承認後のみ反映され、Undo で元に戻る
    ctrl.dispatch_sync(UiCommand::ApproveAiProposal {
        run_id: pending.run_id,
        idempotency_key: pending.idempotency_key,
        expected_base_revision: pending.base_revision,
    })
    .unwrap();
    assert_eq!(
        ctrl.view_model().design_brief.as_ref().unwrap().must_haves,
        vec!["パントリー", "シューズクローク"]
    );

    ctrl.dispatch_sync(UiCommand::Undo).unwrap();
    assert_eq!(ctrl.view_model().design_brief, None);
}

#[tokio::test]
async fn t21_review_preconditions_cancel_and_replace() {
    let (mut ctrl, f1_id) = setup_controller_with_1f();
    let sid = ctrl.active_session_id().to_string();

    // Guard 1: 承認待ちでない場合は拒否
    let mut s = ctrl.ai_settings().clone();
    s.profiles.push(reviewer_profile());
    s.reviewer_profile_id = Some("rev-profile".to_string());
    ctrl.update_ai_settings(s).unwrap();
    assert!(matches!(
        ctrl.begin_ai_review_with_providers(
            &sid,
            Arc::new(MockLlmProvider::new("d", vec![])),
            "d".to_string(),
            Arc::new(MockLlmProvider::new("r", vec![])),
            "r".to_string(),
        ),
        Err(AppError::ReviewPrecondition(_))
    ));

    // 有効な間取り提案を WaitingForApproval にする
    let w_south = WallId::new_v4();
    let w_west = WallId::new_v4();
    let w_mid = WallId::new_v4();
    let patch_args = serde_json::json!({
        "patches": [
            {
                "op": "add_room",
                "floor_id": f1_id,
                "room": {
                    "id": RoomId::new_v4(),
                    "name": "LDK",
                    "kind": "living",
                    "polygon": rect(0, 0, 4, 4),
                    "ceiling_height_override": null,
                    "is_void": false,
                    "finish_ref_id": null,
                    "notes": ""
                }
            },
            {
                "op": "add_room",
                "floor_id": f1_id,
                "room": {
                    "id": RoomId::new_v4(),
                    "name": "主寝室",
                    "kind": "bedroom",
                    "polygon": rect(4, 0, 8, 4),
                    "ceiling_height_override": null,
                    "is_void": false,
                    "finish_ref_id": null,
                    "notes": ""
                }
            },
            {
                "op": "add_wall",
                "floor_id": f1_id,
                "wall": {
                    "id": w_south,
                    "start": {"x": 0, "y": 0},
                    "end": {"x": 8 * P, "y": 0},
                    "thickness": 150,
                    "height": 2900,
                    "role": "exterior",
                    "is_load_bearing": true,
                    "material_ref_id": null
                }
            },
            {
                "op": "add_wall",
                "floor_id": f1_id,
                "wall": {
                    "id": WallId::new_v4(),
                    "start": {"x": 8 * P, "y": 0},
                    "end": {"x": 8 * P, "y": 4 * P},
                    "thickness": 150,
                    "height": 2900,
                    "role": "exterior",
                    "is_load_bearing": true,
                    "material_ref_id": null
                }
            },
            {
                "op": "add_wall",
                "floor_id": f1_id,
                "wall": {
                    "id": WallId::new_v4(),
                    "start": {"x": 8 * P, "y": 4 * P},
                    "end": {"x": 0, "y": 4 * P},
                    "thickness": 150,
                    "height": 2900,
                    "role": "exterior",
                    "is_load_bearing": true,
                    "material_ref_id": null
                }
            },
            {
                "op": "add_wall",
                "floor_id": f1_id,
                "wall": {
                    "id": w_west,
                    "start": {"x": 0, "y": 4 * P},
                    "end": {"x": 0, "y": 0},
                    "thickness": 150,
                    "height": 2900,
                    "role": "exterior",
                    "is_load_bearing": true,
                    "material_ref_id": null
                }
            },
            {
                "op": "add_wall",
                "floor_id": f1_id,
                "wall": {
                    "id": w_mid,
                    "start": {"x": 4 * P, "y": 0},
                    "end": {"x": 4 * P, "y": 4 * P},
                    "thickness": 120,
                    "height": 2900,
                    "role": "interior_partition",
                    "is_load_bearing": false,
                    "material_ref_id": null
                }
            },
            {
                "op": "add_opening",
                "floor_id": f1_id,
                "opening": {
                    "id": OpeningId::new_v4(),
                    "wall_id": w_west,
                    "kind": "hinged_door",
                    "offset_from_start": 1300,
                    "width": 850,
                    "height": 2100,
                    "sill_height": 0,
                    "swing_side": "left",
                    "swing_direction": "push"
                }
            },
            {
                "op": "add_opening",
                "floor_id": f1_id,
                "opening": {
                    "id": OpeningId::new_v4(),
                    "wall_id": w_mid,
                    "kind": "sliding_door",
                    "offset_from_start": 1000,
                    "width": 780,
                    "height": 2000,
                    "sill_height": 0,
                    "swing_side": "left",
                    "swing_direction": "slide_positive"
                }
            }
        ],
        "idempotency_key": "floor-prop-1",
        "rationale": "初期2室構成"
    });
    let designer_init = Arc::new(MockLlmProvider::new(
        "d-init",
        vec![Ok(LlmResponse {
            raw_tool_json: String::new(),
            token_usage: TokenUsage::default(),
            assistant_message: None,
            raw_questions_json: None,
            tool_calls: vec![LlmToolCall {
                name: "propose_layout_patch".to_string(),
                arguments_json: patch_args.to_string(),
            }],
            thinking_summary: None,
            citations: Vec::new(),
        })],
    ));
    let (prep, _) = ctrl
        .begin_ai_prompt_for_session_with_provider(
            &sid,
            "間取りを作って".to_string(),
            designer_init,
            "d-model".to_string(),
            ThinkingEffort::Medium,
        )
        .unwrap();
    let out = AppController::execute_ai_prompt_detached(prep).await;
    ctrl.finish_ai_prompt(out).unwrap();
    let orig_pending = ctrl.view_model().pending_ai_diff.unwrap();

    // Guard 2: reviewer_profile_id 未設定なら拒否
    let mut no_rev = ctrl.ai_settings().clone();
    no_rev.reviewer_profile_id = None;
    ctrl.update_ai_settings(no_rev).unwrap();
    assert!(matches!(
        ctrl.begin_ai_review_with_providers(
            &sid,
            Arc::new(MockLlmProvider::new("d", vec![])),
            "d".to_string(),
            Arc::new(MockLlmProvider::new("r", vec![])),
            "r".to_string(),
        ),
        Err(AppError::ReviewPrecondition(_))
    ));

    // 再設定して正常実行（二重実行防止＋キャンセル復帰も確認）
    let mut with_rev = ctrl.ai_settings().clone();
    with_rev.reviewer_profile_id = Some("rev-profile".to_string());
    ctrl.update_ai_settings(with_rev).unwrap();
    let (rev_prep, rev_cancel) = ctrl
        .begin_ai_review_with_providers(
            &sid,
            Arc::new(MockLlmProvider::new("d", vec![])),
            "d".to_string(),
            Arc::new(MockLlmProvider::new("r", vec![])),
            "r".to_string(),
        )
        .unwrap();
    assert!(matches!(
        ctrl.begin_ai_review_with_providers(
            &sid,
            Arc::new(MockLlmProvider::new("d", vec![])),
            "d".to_string(),
            Arc::new(MockLlmProvider::new("r", vec![])),
            "r".to_string(),
        ),
        Err(AppError::AiBusy)
    ));
    // review_in_flight 中は delete_ai_session / Approve / Reject もすべて AiBusy で拒否
    assert!(matches!(
        ctrl.delete_ai_session(&sid),
        Err(AppError::AiBusy)
    ));
    assert!(matches!(
        ctrl.dispatch_sync(UiCommand::ApproveAiProposal {
            run_id: orig_pending.run_id.clone(),
            idempotency_key: orig_pending.idempotency_key.clone(),
            expected_base_revision: orig_pending.base_revision,
        }),
        Err(AppError::AiBusy)
    ));
    assert!(matches!(
        ctrl.dispatch_sync(UiCommand::RejectAiProposal {
            run_id: orig_pending.run_id.clone(),
            reason: None,
        }),
        Err(AppError::AiBusy)
    ));
    let _ = rev_cancel;
    let _ = rev_prep;
    ctrl.abort_ai_review_in_session(&sid);
    // 元の pending 提案が保持されている
    assert_eq!(
        ctrl.view_model().pending_ai_diff.as_ref().unwrap().run_id,
        orig_pending.run_id
    );

    // 正常レビュー改善採用（南側窓追加）
    let reviewer = Arc::new(MockLlmProvider::new(
        "r-rev",
        vec![Ok(LlmResponse {
            raw_tool_json: String::new(),
            token_usage: TokenUsage::default(),
            assistant_message: None,
            raw_questions_json: None,
            tool_calls: vec![LlmToolCall {
                name: "review_floorplan".to_string(),
                arguments_json: serde_json::json!({
                    "verdict": "revise",
                    "summary": "南側窓追加を推奨",
                    "actionable_issues": [{
                        "severity": "major",
                        "floor_index": 1,
                        "room_keys": ["LDK"],
                        "principle_axis": "passive_site",
                        "description": "LDK無窓",
                        "suggestion": "南側窓追加"
                    }]
                })
                .to_string(),
            }],
            thinking_summary: None,
            citations: Vec::new(),
        })],
    ));
    let designer_fix = Arc::new(MockLlmProvider::new(
        "d-fix",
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
                            "id": OpeningId::new_v4(),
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
                    "idempotency_key": "fix-win",
                    "rationale": "LDK南側窓を追加"
                })
                .to_string(),
            }],
            thinking_summary: None,
            citations: Vec::new(),
        })],
    ));
    let (rev_prep2, _) = ctrl
        .begin_ai_review_with_providers(
            &sid,
            designer_fix,
            "d".to_string(),
            reviewer,
            "r".to_string(),
        )
        .unwrap();
    let (atx, _arx) = tokio::sync::mpsc::unbounded_channel();
    let rev_out = AppController::execute_ai_review_detached_with_activities(rev_prep2, atx).await;
    assert!(rev_out.replaced);
    ctrl.finish_ai_review_for_session(&sid, rev_out).unwrap();

    let updated = ctrl.view_model().pending_ai_diff.unwrap();
    assert_eq!(updated.run_id, format!("{}-rev1", orig_pending.run_id));
    assert_ne!(updated.idempotency_key, orig_pending.idempotency_key);

    // 承認後に quality_score が算出される
    ctrl.dispatch_sync(UiCommand::ApproveAiProposal {
        run_id: updated.run_id,
        idempotency_key: updated.idempotency_key,
        expected_base_revision: updated.base_revision,
    })
    .unwrap();
    let vm = ctrl.view_model();
    assert!(vm.quality_score.is_some());
    assert_eq!(vm.quality_score.unwrap().axis_scores.len(), 7);

    // Guard 3: base_revision 不一致拒否（提案作成後に人間が rev を進める）
    let (p2, _) = ctrl
        .begin_ai_prompt_for_session_with_provider(
            &sid,
            "方針提案".to_string(),
            Arc::new(MockLlmProvider::new(
                "d2",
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
                                    "id": OpeningId::new_v4(),
                                    "wall_id": w_south,
                                    "kind": "window",
                                    "offset_from_start": 4550,
                                    "width": 1650,
                                    "height": 1100,
                                    "sill_height": 900,
                                    "swing_side": "left",
                                    "swing_direction": "none"
                                }
                            }],
                            "idempotency_key": "stale-check",
                            "rationale": "寝室南側窓"
                        })
                        .to_string(),
                    }],
                    thinking_summary: None,
                    citations: Vec::new(),
                })],
            )),
            "d".to_string(),
            ThinkingEffort::Medium,
        )
        .unwrap();
    let o2 = AppController::execute_ai_prompt_detached(p2).await;
    ctrl.finish_ai_prompt(o2).unwrap();
    // 人間が DesignBrief を更新して revision を進める
    let brief = DesignBrief {
        priority_ranking: ALL_DESIGN_PRINCIPLE_AXES.to_vec(),
        must_haves: vec![],
        avoid_list: vec![],
        tradeoff_summary: String::new(),
    };
    ctrl.dispatch_sync(UiCommand::ApplyHumanPatch {
        batch: PatchBatch {
            idempotency_key: "human-bump-rev".to_string(),
            source: ChangeSource::Human,
            description: "bump rev".to_string(),
            operations: vec![PatchOp::UpdateDesignBrief { brief: Some(brief) }],
        },
    })
    .unwrap();
    let stale_err = ctrl.begin_ai_review_with_providers(
        &sid,
        Arc::new(MockLlmProvider::new("d", vec![])),
        "d".to_string(),
        Arc::new(MockLlmProvider::new("r", vec![])),
        "r".to_string(),
    );
    assert!(matches!(stale_err, Err(AppError::ReviewPrecondition(_))));

    // finish_ai_review_for_session でも base_revision != current_rev なら差し替えせず review_kept になる
    let stale_outcome = hap_ai::DetachedReviewOutcome {
        session_id: sid.clone(),
        original_run_id: "orig-stale".to_string(),
        final_proposal: hap_ai::PendingProposal {
            run_id: "orig-stale-rev1".to_string(),
            base_revision: ctrl.document().revision.saturating_sub(1),
            batch: PatchBatch {
                idempotency_key: "stale-idem".to_string(),
                source: ChangeSource::AiProposal,
                description: "stale".to_string(),
                operations: vec![],
            },
            rationale: "stale".to_string(),
            report: hap_app_api::ValidationReport::default(),
            designer_profile_id: None,
            baseline_score_total: None,
            source_blueprint: None,
            source_budget: None,
            source_zoning: None,
            preview_only: false,
            requirements_version: 0,
        },
        replaced: true,
        cancelled: false,
        review_report: None,
        token_usage: TokenUsage::default(),
        activities: vec![],
        summary_message: "採用".to_string(),
    };
    ctrl.finish_ai_review_for_session(&sid, stale_outcome)
        .unwrap();
    let last_msg = ctrl.view_model().ai_chat_history.last().cloned().unwrap();
    assert_eq!(last_msg.outcome.as_deref(), Some("review_kept"));

    let _ = (
        DesignPrincipleAxis::PassiveSite,
        Opening {
            id: OpeningId::new_v4(),
            wall_id: w_south,
            kind: OpeningKind::Window,
            offset_from_start: Mm(0),
            width: Mm(100),
            height: Mm(100),
            sill_height: Mm(0),
            swing_side: SwingSide::Left,
            swing_direction: SwingDirection::None,
        },
        Wall {
            id: w_south,
            start: Point2::new(0, 0),
            end: Point2::new(100, 0),
            thickness: Mm(150),
            height: Mm(2_900),
            role: WallRole::Exterior,
            is_load_bearing: false,
            material_ref_id: None,
        },
    );
}

#[tokio::test]
async fn t_aiui_02_review_override_without_default_reviewer_and_diff_summary_and_reject_reason() {
    let (mut ctrl, f1_id) = setup_controller_with_1f();
    let sid = ctrl.active_session_id().to_string();

    let designer_prof = ProviderProfile {
        id: "designer-1".to_string(),
        kind: ProviderKind::LocalLlm,
        display_name: "Designer".to_string(),
        model_name: "d-model".to_string(),
        endpoint_url: Some("http://localhost:11434/v1".to_string()),
        cli_command: None,
        cli_args: vec![],
        secret_ref: None,
        timeout_secs: 60,
    };
    let mut rev_prof = reviewer_profile();
    rev_prof.id = "rev-override".to_string();
    let settings = hap_app_api::AiSettings {
        active_profile_id: Some("designer-1".to_string()),
        profiles: vec![designer_prof, rev_prof],
        registered_secret_keys: vec![],
        max_retries: 2,
        reviewer_enabled: false,
        reviewer_profile_id: None,
        reviewer_max_rounds: 1,
        web_search: Default::default(),
        max_tool_steps: 10,
        external_mcp_enabled: false,
    };
    ctrl.update_ai_settings(settings).unwrap();

    // 既存 LDK（外壁・内壁付き）を作成して選択
    let room_id = RoomId::new_v4();
    let batch = PatchBatch {
        idempotency_key: "init-ldk".to_string(),
        source: ChangeSource::Human,
        description: "add LDK".to_string(),
        operations: vec![PatchOp::AddRoom {
            floor_id: f1_id,
            room: hap_app_api::Room {
                id: room_id,
                name: "LDK".to_string(),
                kind: hap_app_api::RoomKind::Living,
                polygon: rect(0, 0, 4, 4),
                ceiling_height_override: None,
                is_void: false,
                finish_ref_id: None,
                notes: String::new(),
            },
        }],
    };
    ctrl.dispatch_sync(UiCommand::ApplyHumanPatch { batch })
        .unwrap();
    ctrl.dispatch_sync(UiCommand::SelectElement {
        target: hap_app_api::SelectionTarget::Room { id: room_id },
    })
    .unwrap();

    // 存在しない override_id は ReviewPrecondition で拒否
    assert!(matches!(
        ctrl.prepare_detached_ai_review(&sid, Some("non-existent")),
        Err(AppError::ReviewPrecondition(_))
    ));

    // finish_ai_review_for_session 相当で承認待ちにする前に、Mock で propose_layout_patch 実行（CoreGeometryOnly）
    let mut ctrl_geom = ctrl;
    ctrl_geom.set_validation_profile(hap_app_api::ValidationProfile::CoreGeometryOnly);
    let designer_mock = Arc::new(MockLlmProvider::new(
        "d",
        vec![Ok(hap_ai::LlmResponse {
            raw_tool_json: String::new(),
            token_usage: TokenUsage::default(),
            assistant_message: None,
            raw_questions_json: None,
            tool_calls: vec![hap_ai::LlmToolCall {
                name: "propose_layout_patch".to_string(),
                arguments_json: serde_json::json!({
                    "patches": [{
                        "op": "add_room",
                        "floor_id": f1_id,
                        "room": {
                            "id": uuid::Uuid::new_v4(),
                            "name": "主寝室",
                            "kind": "bedroom",
                            "polygon": rect(4, 0, 8, 4),
                            "ceiling_height_override": null,
                            "is_void": false,
                            "finish_ref_id": null,
                            "notes": ""
                        }
                    }],
                    "idempotency_key": "ai-add-bed",
                    "rationale": "寝室追加"
                })
                .to_string(),
            }],
            thinking_summary: None,
            citations: Vec::new(),
        })],
    ));
    let (prepared, _) = ctrl_geom
        .begin_ai_prompt_for_session_with_options(&sid, "寝室追加".to_string(), None, None, true)
        .unwrap();
    let _ = prepared;
    ctrl_geom.abort_ai_prompt_in_session(&sid, prepared.run_id());

    let (prepared, _) = ctrl_geom
        .begin_ai_prompt_for_session_with_provider(
            &sid,
            "寝室追加".to_string(),
            designer_mock.clone(),
            "d-model".to_string(),
            ThinkingEffort::Medium,
        )
        .unwrap();
    let outcome = AppController::execute_ai_prompt_detached(prepared).await;
    let next_state_dbg = format!("{:?}", outcome.next_state);
    ctrl_geom
        .finish_ai_prompt_for_session(&sid, outcome)
        .unwrap();
    let mut ctrl = ctrl_geom;

    // DiffSummaryDto と designer_profile_id が ViewModel に含まれること
    let pending = ctrl
        .view_model()
        .pending_ai_diff
        .unwrap_or_else(|| panic!("pending_ai_diff must exist, got state={next_state_dbg}"));
    assert_eq!(pending.designer_profile_id.as_deref(), Some("designer-1"));
    let summary = pending.summary.expect("summary must be computed");
    assert!(summary.total_tsubo_after > summary.total_tsubo_before);
    assert!(
        summary
            .room_area_changes
            .iter()
            .any(|c| c.room_name == "主寝室" && c.before_tatami.is_none())
    );

    // T-AIUI-02: ai_settings.reviewer_profile_id == None でも Some("rev-override") で成功する
    let (_rev_exec, _cancel) = ctrl
        .prepare_detached_ai_review(&sid, Some("rev-override"))
        .expect("override reviewer profile should succeed without default reviewer_profile_id");
    ctrl.abort_ai_review_in_session(&sid);

    // RejectAiProposal(reason) が次ターンへ引き継がれ、1 回で消費される
    ctrl.dispatch_sync(UiCommand::RejectAiProposal {
        run_id: pending.run_id,
        reason: Some("動線が悪い".to_string()),
    })
    .unwrap();
    let last_msg = ctrl.view_model().ai_chat_history.last().cloned().unwrap();
    assert!(last_msg.text.contains("動線が悪い"));

    let (p_next, _) = ctrl
        .begin_ai_prompt_for_session_with_options(&sid, "再提案".to_string(), None, None, true)
        .unwrap();
    assert_eq!(p_next.last_rejection_feedback(), Some("動線が悪い"));
    assert!(
        p_next
            .selected_element_context()
            .is_some_and(|v| v["name"] == "LDK")
    );
    ctrl.abort_ai_prompt_in_session(&sid, p_next.run_id());

    // 次のターンでは last_rejection_feedback が消費済み (None) になること
    let (p_next2, _) = ctrl
        .begin_ai_prompt_for_session_with_options(&sid, "さらに相談".to_string(), None, None, false)
        .unwrap();
    assert_eq!(p_next2.last_rejection_feedback(), None);
    assert!(p_next2.selected_element_context().is_none());
    ctrl.abort_ai_prompt_in_session(&sid, p_next2.run_id());
}

#[tokio::test]
async fn t_diff_summary_pairs_blueprint_recompiled_room_by_name_and_kind() {
    let (mut ctrl, f1_id) = setup_controller_with_1f();
    let sid = ctrl.active_session_id().to_string();
    ctrl.set_validation_profile(hap_app_api::ValidationProfile::CoreGeometryOnly);

    let old_ldk_id = RoomId::new_v4();
    ctrl.dispatch_sync(UiCommand::ApplyHumanPatch {
        batch: PatchBatch {
            idempotency_key: "init-ldk-15".to_string(),
            source: ChangeSource::Human,
            description: "add LDK".to_string(),
            operations: vec![PatchOp::AddRoom {
                floor_id: f1_id,
                room: hap_app_api::Room {
                    id: old_ldk_id,
                    name: "LDK".to_string(),
                    kind: hap_app_api::RoomKind::Living,
                    polygon: rect(0, 0, 4, 4),
                    ceiling_height_override: None,
                    is_void: false,
                    finish_ref_id: None,
                    notes: String::new(),
                },
            }],
        },
    })
    .unwrap();

    // Blueprint 再コンパイル相当: RemoveRoom(old_ldk_id) + AddRoom(new UUID, 同名 LDK 拡張)
    let new_ldk_id = RoomId::new_v4();
    let designer_mock = Arc::new(MockLlmProvider::new(
        "d",
        vec![Ok(hap_ai::LlmResponse {
            raw_tool_json: String::new(),
            token_usage: TokenUsage::default(),
            assistant_message: None,
            raw_questions_json: None,
            tool_calls: vec![hap_ai::LlmToolCall {
                name: "propose_layout_patch".to_string(),
                arguments_json: serde_json::json!({
                    "patches": [
                        {
                            "op": "remove_room",
                            "floor_id": f1_id,
                            "room_id": old_ldk_id
                        },
                        {
                            "op": "add_room",
                            "floor_id": f1_id,
                            "room": {
                                "id": new_ldk_id,
                                "name": "LDK",
                                "kind": "living",
                                "polygon": rect(0, 0, 6, 4),
                                "ceiling_height_override": null,
                                "is_void": false,
                                "finish_ref_id": null,
                                "notes": ""
                            }
                        }
                    ],
                    "idempotency_key": "bp-recompile-ldk",
                    "rationale": "LDK拡張（Blueprint再コンパイル相当）"
                })
                .to_string(),
            }],
            thinking_summary: None,
            citations: Vec::new(),
        })],
    ));
    let (prepared, _) = ctrl
        .begin_ai_prompt_for_session_with_provider(
            &sid,
            "LDKを拡張".to_string(),
            designer_mock,
            "d-model".to_string(),
            ThinkingEffort::Medium,
        )
        .unwrap();
    let outcome = AppController::execute_ai_prompt_detached(prepared).await;
    ctrl.finish_ai_prompt_for_session(&sid, outcome).unwrap();

    let summary = ctrl
        .view_model()
        .pending_ai_diff
        .expect("pending_ai_diff")
        .summary
        .expect("summary");
    assert_eq!(
        summary.room_area_changes.len(),
        1,
        "must pair removed+added room with same floor/name/kind instead of splitting: {:?}",
        summary.room_area_changes
    );
    let ch = &summary.room_area_changes[0];
    assert_eq!(ch.room_name, "LDK");
    assert!(ch.before_tatami.is_some());
    assert!(ch.after_tatami.is_some());
    assert!(ch.delta_tatami > 0.0);
}
