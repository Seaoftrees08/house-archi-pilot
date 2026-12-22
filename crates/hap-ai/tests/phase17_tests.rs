use std::sync::Arc;

use hap_ai::{
    AiOrchestrator, AiWorkflowState, ChatTurn, InMemoryCredentialStore, LlmResponse,
    MockLlmProvider, PROMPT_VERSION, TokenUsage, execute_detached_ai, get_floorplan_summary,
    get_site_constraints, strip_markdown_json_fence,
};
use hap_engine::PatchEngine;
use hap_model::fixtures::sample_two_story_house;

#[test]
fn t_r03_prompt_version_and_strip_markdown_fence() {
    assert_eq!(PROMPT_VERSION, "core-v2");
    let fenced = "```json\n{\"patches\":[],\"idempotency_key\":\"k\",\"rationale\":\"r\"}\n```";
    assert_eq!(
        strip_markdown_json_fence(fenced),
        "{\"patches\":[],\"idempotency_key\":\"k\",\"rationale\":\"r\"}"
    );
}

#[tokio::test]
async fn t_r03_json_parse_failure_retries_up_to_max_retries_and_succeeds() {
    let doc = sample_two_story_house();
    let roof_json = serde_json::to_string(&doc.building.roof).unwrap();
    let engine = PatchEngine::new(doc);
    let store = Arc::new(InMemoryCredentialStore::default());

    let bad = LlmResponse {
        raw_tool_json: "{invalid json".to_string(),
        token_usage: TokenUsage::default(),
        ..Default::default()
    };
    let good = LlmResponse {
        raw_tool_json: format!(
            "```json\n{{\"patches\":[{{\"op\":\"update_roof\",\"roof\":{roof_json}}}],\"idempotency_key\":\"retry-ok\",\"rationale\":\"ok\"}}\n```"
        ),
        token_usage: TokenUsage {
            input_tokens: 10,
            output_tokens: 5,
        },
        ..Default::default()
    };
    let mock = MockLlmProvider::new("openai", vec![Ok(bad), Ok(good)]);
    let mut orch = AiOrchestrator::new(store);
    orch.submit_prompt(&engine, &mock, "gpt-test", None, "test retry")
        .await;

    assert!(matches!(
        orch.state(),
        AiWorkflowState::WaitingForApproval(_)
    ));
    let trace = orch.last_trace().expect("trace");
    assert_eq!(trace.retry_count, 1);
    assert_eq!(trace.prompt_version, "core-v2");
}

#[test]
fn t_r04_enriched_floorplan_and_site_constraints_summary() {
    let doc = sample_two_story_house();
    let site = get_site_constraints(&doc);
    assert_eq!(site.construction_method, doc.building.construction_method);
    assert_eq!(site.module_grid, doc.building.module_grid);
    assert_eq!(site.roof, doc.building.roof);

    let f1 = get_floorplan_summary(&doc, 1).expect("1F summary");
    assert_eq!(f1.default_ceiling_height_mm, 2_400);
    assert!(!f1.walls.is_empty());
    assert!(!f1.openings.is_empty());
    assert!(!f1.stairs.is_empty());
}

#[tokio::test]
async fn t_r05_conversation_history_and_hearing_reply_without_mutating_model() {
    let doc = sample_two_story_house();
    let initial_rev = doc.revision;
    let engine = PatchEngine::new(doc);
    let store = Arc::new(InMemoryCredentialStore::default());

    let reply = LlmResponse {
        raw_tool_json: String::new(),
        token_usage: TokenUsage {
            input_tokens: 20,
            output_tokens: 15,
        },
        assistant_message: Some(
            "ご家族の人数とご希望の間取り（例：3LDK）を教えてください。".to_string(),
        ),
        raw_questions_json: None,
        raw_plan_json: None,
        tool_calls: Vec::new(),
        thinking_summary: None,
    };
    let mock = MockLlmProvider::new("openai", vec![Ok(reply)]);
    let mut orch = AiOrchestrator::new(store);
    let input = orch.prepare_detached_run_with_history(
        &engine,
        "gpt-test",
        "間取りを相談したい",
        vec![ChatTurn {
            role: "user".to_string(),
            content: "こんにちは".to_string(),
        }],
    );

    let (_tx, rx) = tokio::sync::watch::channel(false);
    let outcome = execute_detached_ai(&input, &mock, rx).await;
    assert_eq!(
        outcome.assistant_message.as_deref(),
        Some("ご家族の人数とご希望の間取り（例：3LDK）を教えてください。")
    );
    assert!(matches!(outcome.next_state, AiWorkflowState::Idle));

    let reqs = mock.recorded_requests();
    assert_eq!(reqs.len(), 1);
    assert_eq!(reqs[0].conversation_history.len(), 1);
    assert_eq!(reqs[0].conversation_history[0].content, "こんにちは");

    orch.finish_detached_run(initial_rev, outcome);
    assert!(matches!(orch.state(), AiWorkflowState::Idle));
    assert_eq!(engine.document().revision, initial_rev);
}

fn assert_no_empty_object_schema(val: &serde_json::Value, path: &str) {
    match val {
        serde_json::Value::Object(map) => {
            if map.get("type").and_then(|v| v.as_str()) == Some("object") {
                let props = map
                    .get("properties")
                    .and_then(|v| v.as_object())
                    .unwrap_or_else(|| panic!("object schema at {path} missing properties"));
                assert!(
                    !props.is_empty(),
                    "object schema at {path} has empty properties"
                );
            }
            for (k, v) in map {
                assert_no_empty_object_schema(v, &format!("{path}.{k}"));
            }
        }
        serde_json::Value::Array(arr) => {
            for (i, v) in arr.iter().enumerate() {
                assert_no_empty_object_schema(v, &format!("{path}[{i}]"));
            }
        }
        _ => {}
    }
}

#[test]
fn review_fix_schema_has_no_empty_object_and_history_alternates() {
    let schema = hap_ai::providers::propose_layout_patch_parameters_schema();
    assert_no_empty_object_schema(&schema, "root");

    let history = vec![
        ChatTurn {
            role: "assistant".to_string(),
            content: "leading assistant".to_string(),
        },
        ChatTurn {
            role: "user".to_string(),
            content: "u1".to_string(),
        },
        ChatTurn {
            role: "user".to_string(),
            content: "u2_retry".to_string(),
        },
        ChatTurn {
            role: "assistant".to_string(),
            content: "a1".to_string(),
        },
        ChatTurn {
            role: "user".to_string(),
            content: "u3_failed".to_string(),
        },
    ];
    let normalized =
        hap_ai::providers::normalize_turns_with_user(&history, "u4_current".to_string());
    assert_eq!(normalized.len(), 3);
    assert_eq!(normalized[0].role, "user");
    assert_eq!(normalized[0].content, "u1\n\nu2_retry");
    assert_eq!(normalized[1].role, "assistant");
    assert_eq!(normalized[1].content, "a1");
    assert_eq!(normalized[2].role, "user");
    assert_eq!(normalized[2].content, "u3_failed\n\nu4_current");
}

#[test]
fn review_fix_optional_fields_not_required_and_deserialize_when_omitted() {
    let schema = hap_ai::providers::propose_layout_patch_parameters_schema();
    let op_props = schema
        .pointer("/properties/patches/items/properties")
        .unwrap();

    for (path, forbidden) in [
        (
            "/room/required",
            &["ceiling_height_override", "finish_ref_id"][..],
        ),
        ("/wall/required", &["material_ref_id"][..]),
        ("/roof/required", &["material_ref_id"][..]),
        (
            "/site/properties/regulations/required",
            &["max_height", "north_slant"][..],
        ),
    ] {
        let req = op_props
            .pointer(path)
            .and_then(|v| v.as_array())
            .expect("required array");
        for field in forbidden {
            assert!(
                !req.iter().any(|r| r.as_str() == Some(*field)),
                "optional field {field} must not be in {path}"
            );
        }
    }

    let raw = r#"{
        "patches": [
            {
                "op": "add_room",
                "floor_id": "00000000-0000-4000-8000-000000000001",
                "room": {
                    "id": "00000000-0000-4000-8000-000000000010",
                    "name": "LDK",
                    "kind": "living",
                    "polygon": [{"x":0,"y":0},{"x":3640,"y":0},{"x":3640,"y":3640},{"x":0,"y":3640}],
                    "is_void": false,
                    "notes": ""
                }
            },
            {
                "op": "add_wall",
                "floor_id": "00000000-0000-4000-8000-000000000001",
                "wall": {
                    "id": "00000000-0000-4000-8000-000000000020",
                    "start": {"x":0,"y":0},
                    "end": {"x":3640,"y":0},
                    "thickness": 120,
                    "height": 2900,
                    "role": "exterior",
                    "is_load_bearing": true
                }
            },
            {
                "op": "update_roof",
                "roof": {
                    "kind": "gable",
                    "pitch_ratio_tenths": 35,
                    "eaves_overhang": 600,
                    "ridge_elevation": 7500
                }
            }
        ],
        "idempotency_key": "omit-opt-test",
        "rationale": "optional fields omitted"
    }"#;
    let parsed: hap_ai::ProposeLayoutPatchArgs =
        serde_json::from_str(raw).expect("deserialize with omitted Option<T> fields");
    assert_eq!(parsed.patches.len(), 3);
}

#[tokio::test]
async fn question_card_ask_user_questions_schema_and_outcome() {
    let q_schema = hap_ai::providers::ask_user_questions_parameters_schema();
    assert_no_empty_object_schema(&q_schema, "ask_user_questions");

    let doc = sample_two_story_house();
    let initial_rev = doc.revision;
    let engine = PatchEngine::new(doc);
    let store = Arc::new(InMemoryCredentialStore::default());

    let resp = LlmResponse {
        raw_questions_json: Some(
            r#"{
                "message": "間取りを具体化するため、以下の点を選択してください。",
                "questions": [
                    {
                        "id": "stories",
                        "question": "建物の階数は？",
                        "options": [
                            {"label": "2階建て（推奨）"},
                            {"label": "平屋"}
                        ],
                        "multi_select": false
                    }
                ]
            }"#
            .to_string(),
        ),
        ..Default::default()
    };
    let mock = MockLlmProvider::new("openai", vec![Ok(resp)]);
    let mut orch = AiOrchestrator::new(store);
    let input = orch.prepare_detached_run(&engine, "gpt-test", "4人家族の間取り");
    let (_tx, rx) = tokio::sync::watch::channel(false);
    let outcome = execute_detached_ai(&input, &mock, rx).await;

    assert!(matches!(outcome.next_state, AiWorkflowState::Idle));
    assert_eq!(
        outcome.assistant_message.as_deref(),
        Some("間取りを具体化するため、以下の点を選択してください。")
    );
    assert_eq!(outcome.questions.len(), 1);
    assert_eq!(outcome.questions[0].options.len(), 2);
    assert_eq!(engine.document().revision, initial_rev);
}

#[test]
fn prefill_missing_patch_defaults_fills_omitted_building_meta_and_roof_fields() {
    let doc = sample_two_story_house();
    let raw = r#"{
        "patches": [
            {
                "op": "update_building_meta",
                "construction_method": "wood_two_by_four"
            },
            {
                "op": "update_roof",
                "roof": {
                    "kind": "hip",
                    "pitch_ratio_tenths": 40
                }
            }
        ],
        "idempotency_key": "prefill-1",
        "rationale": "建物仕様と屋根を更新"
    }"#;

    let filled = hap_ai::prefill_missing_patch_defaults(raw, &doc);
    let parsed: hap_ai::ProposeLayoutPatchArgs =
        serde_json::from_str(&filled).expect("prefilled JSON must deserialize cleanly");
    assert_eq!(parsed.patches.len(), 2);
}

#[tokio::test]
async fn plan_layout_steps_orchestrates_steps_sequentially_and_aggregates_pending_proposal() {
    let doc = sample_two_story_house();
    let initial_rev = doc.revision;
    let engine = PatchEngine::new(doc.clone());
    let store = Arc::new(InMemoryCredentialStore::default());

    let plan_resp = LlmResponse {
        raw_plan_json: Some(
            r#"{
                "summary": "屋根形状と軒の出を段階的に更新",
                "steps": [
                    {"title": "屋根形状を更新", "instruction": "屋根を寄棟に変更する"},
                    {"title": "軒の出を更新", "instruction": "軒の出を600mmに調整する"}
                ]
            }"#
            .to_string(),
        ),
        ..Default::default()
    };

    let step1_resp = LlmResponse {
        raw_tool_json: r#"{
            "patches": [
                {
                    "op": "update_roof",
                    "roof": {
                        "kind": "hip",
                        "pitch_ratio_tenths": 40
                    }
                }
            ],
            "idempotency_key": "step-1",
            "rationale": "寄棟に変更"
        }"#
        .to_string(),
        ..Default::default()
    };

    let step2_resp = LlmResponse {
        raw_tool_json: r#"{
            "patches": [
                {
                    "op": "update_roof",
                    "roof": {
                        "kind": "hip",
                        "pitch_ratio_tenths": 40,
                        "eaves_overhang": 600
                    }
                }
            ],
            "idempotency_key": "step-2",
            "rationale": "軒の出600mm"
        }"#
        .to_string(),
        ..Default::default()
    };

    let mock = MockLlmProvider::new(
        "openai",
        vec![Ok(plan_resp), Ok(step1_resp), Ok(step2_resp)],
    );
    let mut orch = AiOrchestrator::new(store);
    let input = orch.prepare_detached_run(&engine, "gpt-test", "屋根を寄棟・軒出600mmにして");
    let (_tx, rx) = tokio::sync::watch::channel(false);
    let (prog_tx, mut prog_rx) = tokio::sync::mpsc::unbounded_channel();
    let outcome = hap_ai::execute_detached_ai_with_progress(&input, &mock, rx, prog_tx).await;

    assert!(
        matches!(outcome.next_state, AiWorkflowState::WaitingForApproval(ref p) if p.batch.operations.len() == 2),
        "expected WaitingForApproval with 2 aggregated ops, got {:?}",
        outcome.next_state
    );
    assert_eq!(outcome.trace.stop_reason, "waiting_for_approval");
    assert!(
        outcome
            .trace
            .tool_calls
            .contains(&"plan_layout_steps".to_string())
    );
    assert_eq!(engine.document().revision, initial_rev);

    let mut stages = Vec::new();
    while let Ok(ev) = prog_rx.try_recv() {
        stages.push(ev.stage);
    }
    assert!(stages.iter().any(|s| s == "planning_step"));
}

#[test]
fn thinking_effort_defaults_to_medium_and_roundtrips() {
    let effort = hap_ai::ThinkingEffort::default();
    assert_eq!(effort, hap_ai::ThinkingEffort::Medium);
    let json = serde_json::to_string(&hap_ai::ThinkingEffort::ExtraHigh).unwrap();
    assert_eq!(json, "\"extra_high\"");
    let decoded: hap_ai::ThinkingEffort = serde_json::from_str(&json).unwrap();
    assert_eq!(decoded, hap_ai::ThinkingEffort::ExtraHigh);
}

#[tokio::test]
async fn incremental_step_validation_commits_valid_ops_and_fixes_only_failed_subset() {
    let doc = sample_two_story_house();
    let f2_id = doc.building.floors[1].id;
    let engine = PatchEngine::new(doc);
    let store = Arc::new(InMemoryCredentialStore::default());

    let plan_resp = LlmResponse {
        raw_plan_json: Some(
            r#"{
                "summary": "2F間仕切り壁を追加",
                "steps": [
                    {"title": "2F壁追加", "instruction": "2Fに間仕切り壁を追加する"}
                ]
            }"#
            .to_string(),
        ),
        ..Default::default()
    };

    let w_ok_id = uuid::Uuid::new_v4();
    let w_bad_id = uuid::Uuid::new_v4();
    let turn1_resp = LlmResponse {
        raw_tool_json: format!(
            r#"{{
                "patches": [
                    {{
                        "op": "add_wall",
                        "floor_id": "{f2_id}",
                        "wall": {{
                            "id": "{w_ok_id}",
                            "start": {{"x": 1820, "y": 910}},
                            "end": {{"x": 3640, "y": 910}},
                            "thickness": 120,
                            "height": 2700,
                            "role": "interior_partition",
                            "is_load_bearing": false,
                            "material_ref_id": null
                        }}
                    }},
                    {{
                        "op": "add_wall",
                        "floor_id": "{f2_id}",
                        "wall": {{
                            "id": "{w_bad_id}",
                            "start": {{"x": 2730, "y": 0}},
                            "end": {{"x": 2730, "y": 3640}},
                            "thickness": 150,
                            "height": 2700,
                            "role": "interior_partition",
                            "is_load_bearing": true,
                            "material_ref_id": null
                        }}
                    }}
                ],
                "idempotency_key": "inc-step-1",
                "rationale": "2F壁を2本追加"
            }}"#
        ),
        ..Default::default()
    };

    // Turn 2 returns ONLY the fixed wall (not repeating w_ok_id)
    let turn2_resp = LlmResponse {
        raw_tool_json: format!(
            r#"{{
                "patches": [
                    {{
                        "op": "add_wall",
                        "floor_id": "{f2_id}",
                        "wall": {{
                            "id": "{w_bad_id}",
                            "start": {{"x": 2730, "y": 0}},
                            "end": {{"x": 2730, "y": 3640}},
                            "thickness": 120,
                            "height": 2700,
                            "role": "interior_partition",
                            "is_load_bearing": false,
                            "material_ref_id": null
                        }}
                    }}
                ],
                "idempotency_key": "inc-step-1-fix",
                "rationale": "残りの2F間仕切り壁を非耐力壁に修正"
            }}"#
        ),
        ..Default::default()
    };

    let mock = MockLlmProvider::new(
        "openai",
        vec![Ok(plan_resp), Ok(turn1_resp), Ok(turn2_resp)],
    );
    let mut orch = AiOrchestrator::new(store);
    let input = orch.prepare_detached_run(&engine, "gpt-test", "2Fに間仕切りを追加して");
    let (_tx, rx) = tokio::sync::watch::channel(false);
    let outcome = execute_detached_ai(&input, &mock, rx).await;

    assert!(
        matches!(outcome.next_state, AiWorkflowState::WaitingForApproval(ref p) if p.batch.operations.len() == 2),
        "expected WaitingForApproval with both valid+fixed walls, got {:?}",
        outcome.next_state
    );
    let recorded = mock.recorded_requests();
    assert_eq!(recorded.len(), 3);
    let retry_feedback = recorded[2].feedback_diagnostics.as_deref().unwrap_or("");
    assert!(retry_feedback.contains("PARTIAL PROGRESS: 1 valid operations were already accepted"));
    assert!(retry_feedback.contains("1F existing wall segments for alignment"));
}

#[tokio::test]
async fn quality_polish_detects_missing_door_and_dead_space_on_multi_room_plan() {
    let mut doc = hap_model::fixtures::starter_project("test", hap_model::ModuleGrid::Shaku910 {});
    doc.site.boundary = vec![
        hap_model::Point2::new(0, 0),
        hap_model::Point2::new(12000, 0),
        hap_model::Point2::new(12000, 12000),
        hap_model::Point2::new(0, 12000),
    ];
    let f1_id = doc.building.floors[0].id;
    let engine = PatchEngine::new(doc);
    let store = Arc::new(InMemoryCredentialStore::default());

    let plan_resp = LlmResponse {
        raw_plan_json: Some(
            r#"{
                "summary": "1F間取り構築",
                "steps": [
                    {"title": "1F構築", "instruction": "1Fの部屋と壁を作成する"}
                ]
            }"#
            .to_string(),
        ),
        ..Default::default()
    };

    // 4室と外周・仕切り壁（ドアなし）を追加 → 品質チェックがドア欠落＋空白を検知し仕上げターンが呼ばれる
    let r1 = uuid::Uuid::new_v4();
    let r2 = uuid::Uuid::new_v4();
    let r3 = uuid::Uuid::new_v4();
    let r4 = uuid::Uuid::new_v4();
    let w1 = uuid::Uuid::new_v4();
    let w2 = uuid::Uuid::new_v4();
    let w3 = uuid::Uuid::new_v4();
    let w4 = uuid::Uuid::new_v4();
    let w_div = uuid::Uuid::new_v4();

    let step1_resp = LlmResponse {
        raw_tool_json: format!(
            r#"{{
                "patches": [
                    {{"op":"add_room","floor_id":"{f1_id}","room":{{"id":"{r1}","name":"LDK","kind":"living","polygon":[{{"x":0,"y":0}},{{"x":3640,"y":0}},{{"x":3640,"y":3640}},{{"x":0,"y":3640}}],"is_void":false,"notes":""}}}},
                    {{"op":"add_room","floor_id":"{f1_id}","room":{{"id":"{r2}","name":"玄関","kind":"entrance","polygon":[{{"x":3640,"y":0}},{{"x":5460,"y":0}},{{"x":5460,"y":1820}},{{"x":3640,"y":1820}}],"is_void":false,"notes":""}}}},
                    {{"op":"add_room","floor_id":"{f1_id}","room":{{"id":"{r3}","name":"和室","kind":"bedroom","polygon":[{{"x":0,"y":3640}},{{"x":3640,"y":3640}},{{"x":3640,"y":5460}},{{"x":0,"y":5460}}],"is_void":false,"notes":""}}}},
                    {{"op":"add_room","floor_id":"{f1_id}","room":{{"id":"{r4}","name":"廊下","kind":"hallway","polygon":[{{"x":3640,"y":1820}},{{"x":5460,"y":1820}},{{"x":5460,"y":3640}},{{"x":3640,"y":3640}}],"is_void":false,"notes":""}}}},
                    {{"op":"add_wall","floor_id":"{f1_id}","wall":{{"id":"{w1}","start":{{"x":0,"y":0}},"end":{{"x":5460,"y":0}},"thickness":150,"height":2900,"role":"exterior","is_load_bearing":true}}}},
                    {{"op":"add_wall","floor_id":"{f1_id}","wall":{{"id":"{w2}","start":{{"x":5460,"y":0}},"end":{{"x":5460,"y":5460}},"thickness":150,"height":2900,"role":"exterior","is_load_bearing":true}}}},
                    {{"op":"add_wall","floor_id":"{f1_id}","wall":{{"id":"{w3}","start":{{"x":5460,"y":5460}},"end":{{"x":0,"y":5460}},"thickness":150,"height":2900,"role":"exterior","is_load_bearing":true}}}},
                    {{"op":"add_wall","floor_id":"{f1_id}","wall":{{"id":"{w4}","start":{{"x":0,"y":5460}},"end":{{"x":0,"y":0}},"thickness":150,"height":2900,"role":"exterior","is_load_bearing":true}}}},
                    {{"op":"add_wall","floor_id":"{f1_id}","wall":{{"id":"{w_div}","start":{{"x":3640,"y":0}},"end":{{"x":3640,"y":5460}},"thickness":120,"height":2900,"role":"interior_partition","is_load_bearing":false}}}}
                ],
                "idempotency_key": "q-step1",
                "rationale": "1F4室追加"
            }}"#
        ),
        ..Default::default()
    };

    let d1 = uuid::Uuid::new_v4();
    let polish_resp = LlmResponse {
        raw_tool_json: format!(
            r#"{{
                "patches": [
                    {{"op":"add_opening","floor_id":"{f1_id}","opening":{{"id":"{d1}","wall_id":"{w_div}","kind":"hinged_door","offset_from_start":2000,"width":800,"height":2000,"sill_height":0,"swing_side":"left","swing_direction":"push"}}}}
                ],
                "idempotency_key": "q-polish",
                "rationale": "LDKと廊下の間にドアを追加"
            }}"#
        ),
        ..Default::default()
    };

    let mock = MockLlmProvider::new(
        "openai",
        vec![Ok(plan_resp), Ok(step1_resp), Ok(polish_resp)],
    );
    let mut orch = AiOrchestrator::new(store);
    let input = orch.prepare_detached_run(&engine, "gpt-test", "1Fの間取りを作成して");
    let (_tx, rx) = tokio::sync::watch::channel(false);
    let outcome = execute_detached_ai(&input, &mock, rx).await;

    assert!(
        matches!(outcome.next_state, AiWorkflowState::WaitingForApproval(ref p) if p.batch.operations.len() == 9),
        "expected WaitingForApproval with 9 ops (legacy polish_turn removed), got {:?}",
        outcome.next_state
    );
    let proposal = match outcome.next_state {
        AiWorkflowState::WaitingForApproval(p) => p,
        _ => unreachable!(),
    };
    let mut check_engine = engine.clone();
    check_engine.apply(&proposal.batch).unwrap();
    let val_cfg = hap_validator::ValidationConfig {
        profile: hap_validator::ValidationProfile::BlueprintFull,
        ..hap_validator::ValidationConfig::default()
    };
    let rep = hap_validator::validate_document(check_engine.document(), &val_cfg);
    assert!(
        rep.has_rule("PLAN-003"),
        "expected PLAN-003 from hap-validator, got {:?}",
        rep.diagnostics
    );
    assert!(
        rep.diagnostics
            .iter()
            .any(|d| d.rule_id == "PLAN-005C" && d.message.contains("収納")),
        "expected storage warning from hap-validator, got {:?}",
        rep.diagnostics
    );
}

#[tokio::test]
async fn quality_polish_detects_2f_dead_space_walkthrough_bedroom_and_bath_noise() {
    let mut doc = hap_model::fixtures::starter_project("test", hap_model::ModuleGrid::Shaku910 {});
    doc.site.boundary = vec![
        hap_model::Point2::new(0, 0),
        hap_model::Point2::new(12000, 0),
        hap_model::Point2::new(12000, 12000),
        hap_model::Point2::new(0, 12000),
    ];
    let f1_id = doc.building.floors[0].id;
    let f2_id = uuid::Uuid::new_v4();
    let engine = PatchEngine::new(doc);
    let store = Arc::new(InMemoryCredentialStore::default());

    let plan_resp = LlmResponse {
        raw_plan_json: Some(
            r#"{
                "summary": "2階建て間取り",
                "steps": [
                    {"title": "1Fと2F一括テスト", "instruction": "品質監査対象データ"}
                ]
            }"#
            .to_string(),
        ),
        ..Default::default()
    };

    // 1F: 主寝室と浴室が壁を共有 + 2F: 中央に未割当空白あり + 子ども室1が子ども室2経由でしか行けない
    let w1_e = uuid::Uuid::new_v4();
    let w1_n = uuid::Uuid::new_v4();
    let w1_w = uuid::Uuid::new_v4();
    let w1_s = uuid::Uuid::new_v4();
    let w1_div = uuid::Uuid::new_v4();
    let w2_s = uuid::Uuid::new_v4();
    let w2_e = uuid::Uuid::new_v4();
    let w2_n = uuid::Uuid::new_v4();
    let w2_w = uuid::Uuid::new_v4();
    let w2_p1 = uuid::Uuid::new_v4();
    let w2_p2 = uuid::Uuid::new_v4();
    let r_bed = uuid::Uuid::new_v4();
    let r_bath = uuid::Uuid::new_v4();
    let r_ldk = uuid::Uuid::new_v4();
    let r_ent = uuid::Uuid::new_v4();
    let r2_hall = uuid::Uuid::new_v4();
    let r2_c1 = uuid::Uuid::new_v4();
    let r2_c2 = uuid::Uuid::new_v4();
    let d_hall_c2 = uuid::Uuid::new_v4();
    let d_c2_c1 = uuid::Uuid::new_v4();

    let step1_resp = LlmResponse {
        raw_tool_json: format!(
            r#"{{
                "patches": [
                    {{"op":"add_room","floor_id":"{f1_id}","room":{{"id":"{r_bed}","name":"主寝室","kind":"bedroom","polygon":[{{"x":0,"y":2730}},{{"x":2730,"y":2730}},{{"x":2730,"y":5460}},{{"x":0,"y":5460}}],"is_void":false,"notes":""}}}},
                    {{"op":"add_room","floor_id":"{f1_id}","room":{{"id":"{r_bath}","name":"浴室","kind":"bathroom","polygon":[{{"x":2730,"y":2730}},{{"x":5460,"y":2730}},{{"x":5460,"y":5460}},{{"x":2730,"y":5460}}],"is_void":false,"notes":""}}}},
                    {{"op":"add_room","floor_id":"{f1_id}","room":{{"id":"{r_ldk}","name":"LDK","kind":"living","polygon":[{{"x":0,"y":0}},{{"x":3640,"y":0}},{{"x":3640,"y":2730}},{{"x":0,"y":2730}}],"is_void":false,"notes":""}}}},
                    {{"op":"add_room","floor_id":"{f1_id}","room":{{"id":"{r_ent}","name":"玄関","kind":"entrance","polygon":[{{"x":3640,"y":0}},{{"x":5460,"y":0}},{{"x":5460,"y":2730}},{{"x":3640,"y":2730}}],"is_void":false,"notes":""}}}},
                    {{"op":"add_wall","floor_id":"{f1_id}","wall":{{"id":"{w1_s}","start":{{"x":0,"y":0}},"end":{{"x":5460,"y":0}},"thickness":150,"height":2900,"role":"exterior","is_load_bearing":true}}}},
                    {{"op":"add_wall","floor_id":"{f1_id}","wall":{{"id":"{w1_e}","start":{{"x":5460,"y":0}},"end":{{"x":5460,"y":5460}},"thickness":150,"height":2900,"role":"exterior","is_load_bearing":true}}}},
                    {{"op":"add_wall","floor_id":"{f1_id}","wall":{{"id":"{w1_n}","start":{{"x":5460,"y":5460}},"end":{{"x":0,"y":5460}},"thickness":150,"height":2900,"role":"exterior","is_load_bearing":true}}}},
                    {{"op":"add_wall","floor_id":"{f1_id}","wall":{{"id":"{w1_w}","start":{{"x":0,"y":5460}},"end":{{"x":0,"y":0}},"thickness":150,"height":2900,"role":"exterior","is_load_bearing":true}}}},
                    {{"op":"add_wall","floor_id":"{f1_id}","wall":{{"id":"{w1_div}","start":{{"x":2730,"y":2730}},"end":{{"x":2730,"y":5460}},"thickness":120,"height":2900,"role":"interior_partition","is_load_bearing":false}}}},
                    {{"op":"add_floor","floor":{{"id":"{f2_id}","floor_index":2,"name":"2F","fl_elevation":3000,"floor_height":2900,"default_ceiling_height":2400}}}},
                    {{"op":"add_room","floor_id":"{f2_id}","room":{{"id":"{r2_hall}","name":"2階ホール","kind":"hallway","polygon":[{{"x":3640,"y":2730}},{{"x":5460,"y":2730}},{{"x":5460,"y":5460}},{{"x":3640,"y":5460}}],"is_void":false,"notes":""}}}},
                    {{"op":"add_room","floor_id":"{f2_id}","room":{{"id":"{r2_c2}","name":"子ども室2","kind":"bedroom","polygon":[{{"x":3640,"y":0}},{{"x":5460,"y":0}},{{"x":5460,"y":2730}},{{"x":3640,"y":2730}}],"is_void":false,"notes":""}}}},
                    {{"op":"add_room","floor_id":"{f2_id}","room":{{"id":"{r2_c1}","name":"子ども室1","kind":"bedroom","polygon":[{{"x":0,"y":0}},{{"x":3640,"y":0}},{{"x":3640,"y":2730}},{{"x":0,"y":2730}}],"is_void":false,"notes":""}}}},
                    {{"op":"add_wall","floor_id":"{f2_id}","wall":{{"id":"{w2_s}","start":{{"x":0,"y":0}},"end":{{"x":5460,"y":0}},"thickness":150,"height":2700,"role":"exterior","is_load_bearing":true}}}},
                    {{"op":"add_wall","floor_id":"{f2_id}","wall":{{"id":"{w2_e}","start":{{"x":5460,"y":0}},"end":{{"x":5460,"y":5460}},"thickness":150,"height":2700,"role":"exterior","is_load_bearing":true}}}},
                    {{"op":"add_wall","floor_id":"{f2_id}","wall":{{"id":"{w2_n}","start":{{"x":5460,"y":5460}},"end":{{"x":0,"y":5460}},"thickness":150,"height":2700,"role":"exterior","is_load_bearing":true}}}},
                    {{"op":"add_wall","floor_id":"{f2_id}","wall":{{"id":"{w2_w}","start":{{"x":0,"y":5460}},"end":{{"x":0,"y":0}},"thickness":150,"height":2700,"role":"exterior","is_load_bearing":true}}}},
                    {{"op":"add_wall","floor_id":"{f2_id}","wall":{{"id":"{w2_p1}","start":{{"x":3640,"y":2730}},"end":{{"x":5460,"y":2730}},"thickness":120,"height":2700,"role":"interior_partition","is_load_bearing":false}}}},
                    {{"op":"add_wall","floor_id":"{f2_id}","wall":{{"id":"{w2_p2}","start":{{"x":3640,"y":0}},"end":{{"x":3640,"y":2730}},"thickness":120,"height":2700,"role":"interior_partition","is_load_bearing":false}}}},
                    {{"op":"add_opening","floor_id":"{f2_id}","opening":{{"id":"{d_hall_c2}","wall_id":"{w2_p1}","kind":"hinged_door","offset_from_start":500,"width":800,"height":2000,"sill_height":0,"swing_side":"right","swing_direction":"pull"}}}},
                    {{"op":"add_opening","floor_id":"{f2_id}","opening":{{"id":"{d_c2_c1}","wall_id":"{w2_p2}","kind":"hinged_door","offset_from_start":200,"width":800,"height":2000,"sill_height":0,"swing_side":"left","swing_direction":"pull"}}}}
                ],
                "idempotency_key": "q2-step1",
                "rationale": "品質監査テスト用2階建て"
            }}"#
        ),
        ..Default::default()
    };

    let mock = MockLlmProvider::new("openai", vec![Ok(plan_resp), Ok(step1_resp)]);
    let mut orch = AiOrchestrator::new(store);
    let input = orch.prepare_detached_run(&engine, "gpt-test", "2階建てを作成して");
    let (_tx, rx) = tokio::sync::watch::channel(false);
    let outcome = execute_detached_ai(&input, &mock, rx).await;
    let proposal = match outcome.next_state {
        AiWorkflowState::WaitingForApproval(p) => p,
        other => panic!("expected WaitingForApproval, got {other:?}"),
    };
    let mut check_engine = engine.clone();
    check_engine.apply(&proposal.batch).unwrap();
    let val_cfg = hap_validator::ValidationConfig {
        profile: hap_validator::ValidationProfile::BlueprintFull,
        ..hap_validator::ValidationConfig::default()
    };
    let rep = hap_validator::validate_document(check_engine.document(), &val_cfg);
    assert!(
        rep.has_rule("PLAN-001"),
        "expected PLAN-001, got {:?}",
        rep.diagnostics
    );
    assert!(
        rep.has_rule("PLAN-003"),
        "expected PLAN-003, got {:?}",
        rep.diagnostics
    );
    assert!(
        rep.diagnostics
            .iter()
            .any(|d| d.rule_id == "PLAN-005C" && d.message.contains("騒音懸念")),
        "expected acoustic warning, got {:?}",
        rep.diagnostics
    );
    assert!(
        rep.diagnostics
            .iter()
            .any(|d| d.rule_id == "PLAN-005C" && d.message.contains("収納")),
        "expected storage warning, got {:?}",
        rep.diagnostics
    );

    // 新規ツールスキーマにも空オブジェクトがないことを保証
    assert_no_empty_object_schema(
        &hap_ai::providers::calculate_area_budget_parameters_schema(),
        "calculate_area_budget",
    );
    assert_no_empty_object_schema(
        &hap_ai::providers::plan_architectural_zoning_parameters_schema(),
        "plan_architectural_zoning",
    );
    assert_no_empty_object_schema(
        &hap_ai::providers::compile_floorplan_blueprint_parameters_schema(),
        "compile_floorplan_blueprint",
    );
    assert_no_empty_object_schema(
        &hap_ai::providers::review_floorplan_parameters_schema(),
        "review_floorplan",
    );
}
