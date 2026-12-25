use std::sync::Arc;

use hap_ai::{
    AiOrchestrator, AiToolMode, AiWorkflowState, INVALID_TOOL_ENVELOPE_MARKER,
    InMemoryCredentialStore, LlmResponse, MockLlmProvider, TokenUsage, execute_detached_ai,
    parse_text_envelope_to_response_with_mode,
};
use hap_engine::PatchEngine;
use hap_model::fixtures::sample_two_story_house;

const SAMPLE_ASK_USER_ENVELOPE: &str = r#"{"tool":"ask_user_questions","args":{"message":"間取りの方向性を固めるためお選びください。","questions":[{"id":"size","question":"延床面積の目安は？","multi_select":false,"options":[{"label":"30〜33坪","description":"コンパクト"},{"label":"34〜38坪","description":"標準"}]}]}}"#;

#[test]
fn t_25_01_envelope_parser_recovers_trailing_prose_fences_commas_and_double_wrap() {
    // 1. 末尾補足文つき
    let with_trailing = format!("{SAMPLE_ASK_USER_ENVELOPE}\n上記からご希望をお選びください。");
    let r1 = parse_text_envelope_to_response_with_mode(
        &with_trailing,
        TokenUsage::default(),
        Some(AiToolMode::DesignRouter),
    );
    assert_eq!(r1.assistant_message, None);
    assert_eq!(r1.tool_calls.len(), 1);
    assert_eq!(r1.tool_calls[0].name, "ask_user_questions");
    assert!(r1.raw_questions_json.is_some());

    // 2. 前後テキスト + 大文字 ```JSON フェンス
    let with_upper_fence =
        format!("承知しました。\n```JSON\n{SAMPLE_ASK_USER_ENVELOPE}\n```\nよろしくお願いします。");
    let r2 = parse_text_envelope_to_response_with_mode(
        &with_upper_fence,
        TokenUsage::default(),
        Some(AiToolMode::DesignRouter),
    );
    assert_eq!(r2.assistant_message, None);
    assert_eq!(r2.tool_calls.len(), 1);
    assert_eq!(r2.tool_calls[0].name, "ask_user_questions");

    // 3. 末尾カンマを含む JSON
    let with_trailing_comma = r#"{"tool":"ask_user_questions","args":{"message":"選択してください","questions":[{"id":"q1","question":"階数は？","options":[{"label":"2階建て",},],},],},}"#;
    let r3 = parse_text_envelope_to_response_with_mode(
        with_trailing_comma,
        TokenUsage::default(),
        Some(AiToolMode::DesignRouter),
    );
    assert_eq!(r3.assistant_message, None);
    assert_eq!(r3.tool_calls.len(), 1);
    assert_eq!(r3.tool_calls[0].name, "ask_user_questions");

    // 4. {"tool":"message","text":"{\"tool\":\"ask_user_questions\",...}"} 二重ラップ
    let double_wrapped = serde_json::json!({
        "tool": "message",
        "text": SAMPLE_ASK_USER_ENVELOPE,
    })
    .to_string();
    let r4 = parse_text_envelope_to_response_with_mode(
        &double_wrapped,
        TokenUsage::default(),
        Some(AiToolMode::DesignRouter),
    );
    assert_eq!(r4.assistant_message, None);
    assert_eq!(r4.tool_calls.len(), 1);
    assert_eq!(r4.tool_calls[0].name, "ask_user_questions");

    // 5. 単一ツールモードでの裸 JSON 救済
    let bare_review = r#"{"verdict":"approve","summary":"良好です","actionable_issues":[]}"#;
    let r5 = parse_text_envelope_to_response_with_mode(
        bare_review,
        TokenUsage::default(),
        Some(AiToolMode::ReviewerReadOnly),
    );
    assert_eq!(r5.tool_calls.len(), 1);
    assert_eq!(r5.tool_calls[0].name, "review_floorplan");

    // 6. 複数フェンスブロック（先頭 text ブロック + 後続 json ブロック）
    let multi_fence =
        format!("```text\n前提の整理メモ\n```\n```json\n{SAMPLE_ASK_USER_ENVELOPE}\n```");
    let r6 = parse_text_envelope_to_response_with_mode(
        &multi_fence,
        TokenUsage::default(),
        Some(AiToolMode::DesignRouter),
    );
    assert_eq!(r6.assistant_message, None);
    assert_eq!(r6.tool_calls.len(), 1);
    assert_eq!(r6.tool_calls[0].name, "ask_user_questions");

    // 7. 前置きテキストに波括弧 {LDK} が含まれる場合でも後続の妥当な JSON エンベロープを救済
    let prose_with_braces =
        format!("ご要望の {{LDK}} について確認します。\n{SAMPLE_ASK_USER_ENVELOPE}");
    let r7 = parse_text_envelope_to_response_with_mode(
        &prose_with_braces,
        TokenUsage::default(),
        Some(AiToolMode::DesignRouter),
    );
    assert_eq!(r7.assistant_message, None);
    assert_eq!(r7.tool_calls.len(), 1);
    assert_eq!(r7.tool_calls[0].name, "ask_user_questions");

    // 8. 非 JSON 言語フェンス（```python ... ```）はツールエンベロープとして誤抽出しない
    let non_json_fence = "```python\nprint({\"a\": 1})\n```";
    let r8 = parse_text_envelope_to_response_with_mode(
        non_json_fence,
        TokenUsage::default(),
        Some(AiToolMode::DesignRouter),
    );
    assert_eq!(r8.assistant_message.as_deref(), Some(non_json_fence));
    assert!(r8.tool_calls.is_empty());
}

#[test]
fn t_25_02_truncated_tool_envelope_marks_invalid_without_leaking_to_assistant_message() {
    // スクリーンショット事象と同様の途中切れ ask_user_questions JSON
    let truncated = r#"{"tool":"ask_user_questions","args":{"message":"ご家族4人＋愛犬1匹の2階建ての前提を承知しました。","questions":[{"id":"target_size","question":"延床面積の目安は？","multi_select":false,"options":[{"label":"30〜33坪""#;
    let resp = parse_text_envelope_to_response_with_mode(
        truncated,
        TokenUsage::default(),
        Some(AiToolMode::DesignRouter),
    );
    assert_eq!(
        resp.assistant_message, None,
        "壊れたツール JSON が assistant_message に漏洩してはならない"
    );
    assert_eq!(resp.tool_calls.len(), 1);
    assert_eq!(resp.tool_calls[0].name, INVALID_TOOL_ENVELOPE_MARKER);
    assert!(resp.tool_calls[0].arguments_json.contains("excerpt"));

    // 未閉鎖フェンス（閉じ ``` 欠落）の途中切れ裸 questions JSON も漏洩させない
    let unclosed_questions = "```json\n{\"questions\":[{\"id\":\"q1\",\"question\":\"階数は？\"";
    let r_unclosed_q = parse_text_envelope_to_response_with_mode(
        unclosed_questions,
        TokenUsage::default(),
        Some(AiToolMode::DesignRouter),
    );
    assert_eq!(r_unclosed_q.assistant_message, None);
    assert_eq!(r_unclosed_q.tool_calls.len(), 1);
    assert_eq!(
        r_unclosed_q.tool_calls[0].name,
        INVALID_TOOL_ENVELOPE_MARKER
    );

    // 未閉鎖フェンスの Stage 3 途中切れ裸 Blueprint JSON も漏洩させない
    let unclosed_stage3 = "```json\n{\"floors\":[{\"floor_index\":1";
    let r_unclosed_s3 = parse_text_envelope_to_response_with_mode(
        unclosed_stage3,
        TokenUsage::default(),
        Some(AiToolMode::Stage3Blueprint),
    );
    assert_eq!(r_unclosed_s3.assistant_message, None);
    assert_eq!(r_unclosed_s3.tool_calls.len(), 1);
    assert_eq!(
        r_unclosed_s3.tool_calls[0].name,
        INVALID_TOOL_ENVELOPE_MARKER
    );

    // 通常の日本語テキスト（波括弧を含む）は誤検知しない
    let normal_prose = "こんにちは！1Fの{LDK}を広くする方向で進めましょうか？";
    let r_prose = parse_text_envelope_to_response_with_mode(
        normal_prose,
        TokenUsage::default(),
        Some(AiToolMode::DesignRouter),
    );
    assert_eq!(r_prose.assistant_message.as_deref(), Some(normal_prose));
    assert!(r_prose.tool_calls.is_empty());
}

#[tokio::test]
async fn t_25_03_run_ai_agent_retries_broken_tool_envelope_and_recovers_question_cards() {
    let doc = sample_two_story_house();
    let engine = PatchEngine::new(doc);
    let store = Arc::new(InMemoryCredentialStore::default());

    let truncated_resp = parse_text_envelope_to_response_with_mode(
        r#"{"tool":"ask_user_questions","args":{"message":"質問です","questions":[{"id":"q1""#,
        TokenUsage {
            input_tokens: 100,
            output_tokens: 50,
        },
        Some(AiToolMode::DesignRouter),
    );
    let valid_resp = parse_text_envelope_to_response_with_mode(
        SAMPLE_ASK_USER_ENVELOPE,
        TokenUsage {
            input_tokens: 120,
            output_tokens: 80,
        },
        Some(AiToolMode::DesignRouter),
    );

    let mock = MockLlmProvider::new("antigravity", vec![Ok(truncated_resp), Ok(valid_resp)]);
    let mut orch = AiOrchestrator::new(store);
    let input =
        orch.prepare_detached_run(&engine, "gemini-helium-medium", "ヒアリングしてください");
    let (_tx, rx) = tokio::sync::watch::channel(false);
    let outcome = execute_detached_ai(&input, &mock, rx).await;

    assert_eq!(outcome.trace.stop_reason, "ask_user_questions");
    assert_eq!(outcome.trace.retry_count, 1);
    assert_eq!(outcome.questions.len(), 1);
    assert_eq!(outcome.questions[0].id, "size");
    assert_eq!(
        outcome.assistant_message.as_deref(),
        Some("間取りの方向性を固めるためお選びください。")
    );
}

#[tokio::test]
async fn t_25_04_run_ai_agent_escalates_instead_of_leaking_raw_tool_json_when_retries_exhausted() {
    let doc = sample_two_story_house();
    let engine = PatchEngine::new(doc);
    let store = Arc::new(InMemoryCredentialStore::default());

    // プロバイダが生ツール JSON をそのまま assistant_message に詰めて返した場合の防御層も検証
    let raw_leaked = || {
        Ok(LlmResponse {
            assistant_message: Some(
                r#"{"tool":"ask_user_questions","args":{"message":"途中切れ"#.to_string(),
            ),
            token_usage: TokenUsage {
                input_tokens: 50,
                output_tokens: 20,
            },
            ..Default::default()
        })
    };

    let mock = MockLlmProvider::new(
        "antigravity",
        vec![raw_leaked(), raw_leaked(), raw_leaked()],
    );
    let mut orch = AiOrchestrator::new(store);
    let input =
        orch.prepare_detached_run(&engine, "gemini-helium-medium", "ヒアリングしてください");
    let (_tx, rx) = tokio::sync::watch::channel(false);
    let outcome = execute_detached_ai(&input, &mock, rx).await;

    assert_eq!(outcome.trace.stop_reason, "invalid_tool_envelope");
    assert_eq!(
        outcome.assistant_message, None,
        "リトライ上限到達時に生 JSON が assistant_message へ出てはならない"
    );
    assert!(matches!(
        outcome.next_state,
        AiWorkflowState::Escalated { .. }
    ));
}
