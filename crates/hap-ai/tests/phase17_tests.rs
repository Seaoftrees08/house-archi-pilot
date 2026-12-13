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
        assistant_message: None,
    };
    let good = LlmResponse {
        raw_tool_json: format!(
            "```json\n{{\"patches\":[{{\"op\":\"update_roof\",\"roof\":{roof_json}}}],\"idempotency_key\":\"retry-ok\",\"rationale\":\"ok\"}}\n```"
        ),
        token_usage: TokenUsage {
            input_tokens: 10,
            output_tokens: 5,
        },
        assistant_message: None,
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
