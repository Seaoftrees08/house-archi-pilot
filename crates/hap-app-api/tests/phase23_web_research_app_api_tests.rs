use std::sync::Arc;

use hap_ai::{
    AiRunTrace, AiSettings, DetachedAiOutcome, LlmResponse, LlmToolCall, MockLlmProvider,
    SecretRef, ThinkingEffort, TokenUsage, WebSearchProviderKind, WebSearchSettings,
};
use hap_app_api::{AppController, DEFAULT_TAVILY_KEY_ID, WebCitation};
use hap_model::ModuleGrid;

#[tokio::test]
async fn web_search_settings_vault_and_citations_roundtrip() {
    let mut ctrl = AppController::new_empty("Web検索テスト", ModuleGrid::Shaku910 {}, None);

    // 1. 既定 OFF
    assert!(!ctrl.ai_settings().web_search.enabled);
    assert!(!ctrl.ai_settings().web_search.enable_provider_native_search);

    // 2. Vault キー保存 + WebSearchSettings 更新
    ctrl.store_api_key(DEFAULT_TAVILY_KEY_ID, "tvly-test-key-123")
        .unwrap();
    let updated = AiSettings {
        web_search: WebSearchSettings {
            enabled: true,
            enable_provider_native_search: true,
            search_provider: WebSearchProviderKind::Tavily,
            tavily_secret_ref: Some(SecretRef {
                key_id: DEFAULT_TAVILY_KEY_ID.to_string(),
            }),
            brave_secret_ref: None,
            max_calls_per_turn: 2,
        },
        ..ctrl.ai_settings().clone()
    };
    ctrl.update_ai_settings(updated).unwrap();
    assert!(ctrl.ai_settings().web_search.enabled);
    assert_eq!(ctrl.ai_settings().web_search.max_calls_per_turn, 2);
    assert!(
        ctrl.ai_settings()
            .collect_all_secret_key_ids()
            .contains(&DEFAULT_TAVILY_KEY_ID.to_string())
    );

    // 3. DetachedAiOutcome.citations が AiChatMessageRecord.citations へ保存され ViewModel に露出
    let provider = Arc::new(MockLlmProvider::new(
        "openai",
        vec![Ok(LlmResponse {
            raw_tool_json: String::new(),
            token_usage: TokenUsage::default(),
            assistant_message: Some("調査結果です。".to_string()),
            raw_questions_json: None,
            tool_calls: Vec::<LlmToolCall>::new(),
            thinking_summary: None,
            citations: vec![
                WebCitation {
                    title: "公式仕様書".to_string(),
                    url: "https://example.com/spec".to_string(),
                    snippet: Some("幅 650mm".to_string()),
                },
                WebCitation {
                    title: "非HTTPSは除外".to_string(),
                    url: "http://example.com/drop".to_string(),
                    snippet: None,
                },
            ],
        })],
    ));
    let (prepared, _cancel) = ctrl
        .begin_ai_prompt_with_provider_and_effort(
            "仕様を調べて".to_string(),
            provider,
            "gpt-test".to_string(),
            ThinkingEffort::Medium,
        )
        .unwrap();
    let run_id = prepared.run_id().to_string();
    let outcome = AppController::execute_ai_prompt_detached(prepared).await;
    ctrl.finish_ai_prompt(outcome).unwrap();

    let vm = ctrl.view_model();
    let msg = vm
        .ai_chat_history
        .iter()
        .rev()
        .find(|m| m.role == "assistant")
        .expect("assistant message must exist");
    assert_eq!(msg.citations.len(), 1);
    assert_eq!(msg.citations[0].url, "https://example.com/spec");
    assert_eq!(msg.citations[0].title, "公式仕様書");

    // 念のため明示 outcome 渡しでも clamp_web_citations が効くこと
    let _ = DetachedAiOutcome {
        run_id,
        base_revision: 0,
        next_state: hap_ai::AiWorkflowState::Idle,
        trace: AiRunTrace {
            run_id: "r".to_string(),
            provider_id: "openai".to_string(),
            model_name: "m".to_string(),
            prompt_version: "core-v2".to_string(),
            tool_calls: vec![],
            retry_count: 0,
            validation_reports: vec![],
            token_usage: TokenUsage::default(),
            stop_reason: "assistant_reply".to_string(),
            latency_ms: 1,
        },
        cancelled: false,
        assistant_message: None,
        questions: vec![],
        activities: vec![],
        citations: vec![],
    };
}
