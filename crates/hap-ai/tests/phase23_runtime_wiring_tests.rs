use std::sync::Arc;

use hap_ai::providers::mcp_session::{read_ephemeral_outcome, read_new_activity_events};
use hap_ai::{
    AgyCliProvider, AiActivityEvent, AiOrchestrator, AiWorkflowState, CliSubprocessProvider,
    DraftTerminalOutcome, InMemoryCredentialStore, LlmProvider, LlmResponse, LlmToolCall,
    MockLlmProvider, SavedDraftCandidate, TokenUsage, execute_detached_ai_with_activities,
};
use hap_engine::{PatchBatch, PatchEngine};
use hap_model::fixtures::empty_project;
use hap_model::{
    EvaluationCategory, ModuleGrid, ProjectIntake, RequirementItem, RequirementPolarity,
    RequirementPredicate, RequirementPriority, RequirementTimeScope, RoomKind,
};
use hap_validator::{PlanQualityScore, ValidationReport};

fn make_tool_resp(
    name: &str,
    args: serde_json::Value,
) -> Result<LlmResponse, hap_ai::AiProviderError> {
    let args_str = args.to_string();
    Ok(LlmResponse {
        raw_tool_json: args_str.clone(),
        token_usage: TokenUsage {
            input_tokens: 10,
            output_tokens: 5,
        },
        assistant_message: None,
        raw_questions_json: None,
        tool_calls: vec![LlmToolCall {
            name: name.to_string(),
            arguments_json: args_str,
        }],
        thinking_summary: None,
        citations: Vec::new(),
    })
}

#[tokio::test]
async fn preflight_needs_adjustment_stops_without_calling_provider() {
    let mut doc = empty_project("Conflict Test", ModuleGrid::Shaku910 {});
    doc.intake = Some(ProjectIntake {
        requirements_version: 2,
        requirements: vec![
            RequirementItem {
                id: "REQ-AFFIRM".to_string(),
                source_answer_ids: vec!["a1".to_string()],
                category: EvaluationCategory::PlanRationalityA,
                purpose: "寝室を1階に設ける".to_string(),
                means: None,
                target_room_ids: vec!["r1".to_string()],
                phase_scope: RequirementTimeScope::Current,
                priority: RequirementPriority::Must,
                polarity: RequirementPolarity::Affirm,
                predicate: RequirementPredicate::RoomCount {
                    room_kind: RoomKind::Bedroom,
                    floor_index: Some(1),
                    min_count: 1,
                    max_count: None,
                },
                confirmed_by: None,
                rationale: String::new(),
                not_applicable: false,
            },
            RequirementItem {
                id: "REQ-AVOID".to_string(),
                source_answer_ids: vec!["a2".to_string()],
                category: EvaluationCategory::PlanRationalityA,
                purpose: "寝室を1階に設けない".to_string(),
                means: None,
                target_room_ids: vec!["r1".to_string()],
                phase_scope: RequirementTimeScope::Current,
                priority: RequirementPriority::Must,
                polarity: RequirementPolarity::Avoid,
                predicate: RequirementPredicate::RoomCount {
                    room_kind: RoomKind::Bedroom,
                    floor_index: Some(1),
                    min_count: 1,
                    max_count: None,
                },
                confirmed_by: None,
                rationale: String::new(),
                not_applicable: false,
            },
        ],
        ..ProjectIntake::default()
    });

    let engine = PatchEngine::new(doc);
    let store = Arc::new(InMemoryCredentialStore::default());
    let mut orch = AiOrchestrator::new(store);
    let input = orch.prepare_detached_run(&engine, "mock-model", "プラン生成");
    let provider = MockLlmProvider::new("mock", vec![]);
    let (_tx, rx) = tokio::sync::watch::channel(false);
    let (act_tx, _act_rx) = tokio::sync::mpsc::unbounded_channel::<AiActivityEvent>();

    let outcome = execute_detached_ai_with_activities(&input, &provider, rx, act_tx).await;
    assert_eq!(provider.call_count(), 0);
    assert_eq!(outcome.trace.stop_reason, "preflight_needs_adjustment");
    assert!(matches!(
        outcome.next_state,
        AiWorkflowState::Escalated { .. }
    ));
}

#[tokio::test]
async fn draft_tool_engine_multi_turn_loop_emits_activities_and_propagates_req_version() {
    let mut doc = empty_project("Draft Loop Test", ModuleGrid::Shaku910 {});
    doc.intake = Some(ProjectIntake {
        requirements_version: 5,
        requirements: vec![RequirementItem {
            id: "REQ-LDK".to_string(),
            source_answer_ids: Vec::new(),
            category: EvaluationCategory::PlanRationalityA,
            purpose: "家族団らん".to_string(),
            means: Some("LDKを配置".to_string()),
            target_room_ids: Vec::new(),
            phase_scope: RequirementTimeScope::Current,
            priority: RequirementPriority::Must,
            polarity: RequirementPolarity::Affirm,
            predicate: RequirementPredicate::RoomCount {
                room_kind: RoomKind::Living,
                floor_index: Some(1),
                min_count: 1,
                max_count: None,
            },
            confirmed_by: None,
            rationale: "生活の中心".to_string(),
            not_applicable: false,
        }],
        ..ProjectIntake::default()
    });

    let engine = PatchEngine::new(doc);
    let store = Arc::new(InMemoryCredentialStore::default());
    let mut orch = AiOrchestrator::new(store);
    let mut input = orch.prepare_detached_run(&engine, "mock-model", "1Fの間取りを作成");
    input.max_tool_steps = 8;

    let bp_args = serde_json::json!({
        "scope": { "mode": "full_building" },
        "subdivision": 1,
        "grid_cols": 8,
        "grid_rows": 6,
        "floors": [{
            "floor_index": 1,
            "name": "1F",
            "rooms": [
                {
                    "key": "ent",
                    "name": "玄関",
                    "kind": "entrance",
                    "rects": [{ "x": 0, "y": 0, "w": 3, "h": 6 }]
                },
                {
                    "key": "ldk",
                    "name": "LDK",
                    "kind": "living",
                    "rects": [{ "x": 3, "y": 0, "w": 5, "h": 6 }]
                }
            ],
            "doors": [{ "from": "ent", "to": "ldk", "prefer": "hinged" }],
            "windows": [{ "room": "ldk", "side": "south", "style": "standard_window" }]
        }],
        "stairs": [],
        "idempotency_key": "draft-loop-k1",
        "rationale": "初回ドラフト"
    });

    let provider = MockLlmProvider::new(
        "mock",
        vec![
            make_tool_resp("apply_draft_blueprint", bp_args),
            make_tool_resp("inspect_draft", serde_json::json!({ "floor_index": 1 })),
            make_tool_resp(
                "submit_draft_for_approval",
                serde_json::json!({
                    "rationale": "検証済みの間取り案を提出",
                    "use_best_valid_draft": false
                }),
            ),
        ],
    );

    let (_tx, rx) = tokio::sync::watch::channel(false);
    let (act_tx, mut act_rx) = tokio::sync::mpsc::unbounded_channel::<AiActivityEvent>();
    let outcome = execute_detached_ai_with_activities(&input, &provider, rx, act_tx).await;

    assert!(provider.call_count() == 3);
    assert_eq!(outcome.trace.stop_reason, "waiting_for_approval");
    assert!(
        outcome
            .trace
            .tool_calls
            .contains(&"apply_draft_blueprint".to_string())
    );
    assert!(
        outcome
            .trace
            .tool_calls
            .contains(&"inspect_draft".to_string())
    );
    assert!(
        outcome
            .trace
            .tool_calls
            .contains(&"submit_draft_for_approval".to_string())
    );

    match outcome.next_state {
        AiWorkflowState::WaitingForApproval(pending) => {
            assert_eq!(pending.requirements_version, 5);
            assert!(!pending.preview_only);
        }
        other => panic!("expected WaitingForApproval, got {other:?}"),
    }

    let mut received_events = Vec::new();
    while let Ok(ev) = act_rx.try_recv() {
        received_events.push(ev);
    }
    assert!(!received_events.is_empty());
    assert!(
        received_events
            .iter()
            .any(|e| e.item.summary.contains("apply_draft_blueprint"))
    );
}

#[tokio::test]
async fn ephemeral_mcp_helpers_reconstruct_outcome_and_unsupported_cli_falls_back_to_none() {
    let dir = std::env::temp_dir().join(format!("hap-mcp-test-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    let out_path = dir.join("session-outcome.json");
    let ev_path = dir.join("activity-events.jsonl");

    let candidate = SavedDraftCandidate {
        step_no: 2,
        mode: hap_ai::DraftMode::BlueprintGrid,
        blueprint: None,
        patch_batch: PatchBatch {
            idempotency_key: "mcp-rescue-k1".to_string(),
            source: hap_engine::ChangeSource::AiProposal,
            description: "rescue".to_string(),
            operations: Vec::new(),
        },
        report: ValidationReport::default(),
        score: PlanQualityScore {
            total: 80,
            axis_scores: Default::default(),
            deductions: Vec::new(),
        },
        warning_count: 0,
        unsatisfied_must_ids: vec!["REQ-MUST-1".to_string()],
        requirements_version: 3,
    };
    let saved_outcome = DraftTerminalOutcome::Submitted {
        candidate: Box::new(candidate),
        rationale: "救済提出".to_string(),
        rescued: true,
        preview_only: true,
    };
    std::fs::write(&out_path, serde_json::to_vec(&saved_outcome).unwrap()).unwrap();
    std::fs::write(
        &ev_path,
        format!(
            "{}\n",
            serde_json::json!({
                "id": "ev-1",
                "status": "completed",
                "summary": "[MCP] apply_draft_blueprint: ok secret-123"
            })
        ),
    )
    .unwrap();

    let loaded = read_ephemeral_outcome(&out_path).unwrap().unwrap();
    match loaded {
        DraftTerminalOutcome::Submitted {
            rescued,
            preview_only,
            candidate,
            ..
        } => {
            assert!(rescued);
            assert!(preview_only);
            assert_eq!(candidate.requirements_version, 3);
        }
        other => panic!("expected Submitted, got {other:?}"),
    }

    let mut offset = 0usize;
    let evs = read_new_activity_events(
        &ev_path,
        &mut offset,
        "run-mcp-1",
        &["secret-123".to_string()],
    );
    assert_eq!(evs.len(), 1);
    assert!(evs[0].item.summary.contains("[REDACTED]"));
    assert!(!evs[0].item.summary.contains("secret-123"));

    // 非対応 CLI / hap-mcp 不在時は None を返して 007 フォールバックする
    let doc = empty_project("Fallback Test", ModuleGrid::Shaku910 {});
    let engine = PatchEngine::new(doc);
    let store = Arc::new(InMemoryCredentialStore::default());
    let mut orch = AiOrchestrator::new(store.clone());
    let input = orch.prepare_detached_run(&engine, "mock", "hello");
    let agy = AgyCliProvider::new("agy-test", "agy".to_string(), vec![], 5, store.clone()).unwrap();
    assert!(
        agy.execute_with_ephemeral_mcp(&input, None, None)
            .await
            .is_none()
    );

    let cli =
        CliSubprocessProvider::new("cli-test", "ollama".to_string(), vec![], 5, store).unwrap();
    assert!(
        cli.execute_with_ephemeral_mcp(&input, None, None)
            .await
            .is_none()
    );

    let _ = std::fs::remove_dir_all(&dir);
}
