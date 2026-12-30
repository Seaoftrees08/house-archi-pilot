use std::sync::Arc;

use hap_ai::{
    AiRunTrace, AiSettings, AiWorkflowState, DetachedAiOutcome, DetachedReviewOutcome,
    InMemoryCredentialStore, PendingProposal, ProviderKind, ProviderProfile, SecretRef, TokenUsage,
};
use hap_app_api::{AppController, DIAGNOSTIC_REPORT_SCHEMA_VERSION, DiagnosticReportBundle};
use hap_engine::{ChangeSource, PatchBatch};
use hap_model::fixtures::sample_two_story_house;
use hap_model::{AiActivityItem, AiActivityKind, AiActivityStatus};
use hap_validator::ValidationReport;
use uuid::Uuid;

#[test]
fn t_25_05_diagnostic_report_exports_traces_and_redacts_secrets() {
    let secret_value = "sk-live-super-secret-diagnostic-token-987654321";
    let escaped_secret_value = "sk-secret\"with\\backslash-12345";
    let store = Arc::new(InMemoryCredentialStore::default());
    let _ = store.insert("openai_key", secret_value);
    let _ = store.insert("escaped_key", escaped_secret_value);

    let mut ctrl =
        AppController::with_managed_store(sample_two_story_house(), None, store.clone(), None);
    let settings = AiSettings {
        active_profile_id: Some("openai:gpt-5".to_string()),
        profiles: vec![ProviderProfile {
            id: "openai:gpt-5".to_string(),
            kind: ProviderKind::OpenAi,
            display_name: "OpenAI GPT-5".to_string(),
            model_name: "gpt-5".to_string(),
            endpoint_url: Some("https://api.openai.com/v1".to_string()),
            cli_command: None,
            cli_args: Vec::new(),
            secret_ref: Some(SecretRef {
                key_id: "openai_key".to_string(),
            }),
            timeout_secs: 180,
        }],
        registered_secret_keys: vec!["openai_key".to_string()],
        ..AiSettings::default()
    };
    ctrl.update_ai_settings(settings).expect("update settings");

    let (prepared, _cancel) = ctrl
        .begin_ai_prompt_for_session_with_options(
            "default",
            format!("テスト送信（万一キーが混入: {secret_value} / {escaped_secret_value}）"),
            None,
            Some(hap_ai::ThinkingEffort::Medium),
            false,
        )
        .expect("begin prompt");
    let run_id = prepared.run_id().to_string();

    let outcome = DetachedAiOutcome {
        run_id: run_id.clone(),
        base_revision: ctrl.document().revision,
        next_state: AiWorkflowState::Escalated {
            run_id: run_id.clone(),
            reason: format!("invalid tool JSON envelope (leaked={secret_value})"),
            diagnostics: vec![format!("excerpt: {secret_value}")],
        },
        trace: AiRunTrace {
            run_id,
            provider_id: "openai:gpt-5".to_string(),
            model_name: "gpt-5".to_string(),
            prompt_version: "core-v2".to_string(),
            tool_calls: vec!["ask_user_questions".to_string()],
            retry_count: 2,
            validation_reports: Vec::new(),
            token_usage: TokenUsage {
                input_tokens: 1000,
                output_tokens: 300,
            },
            stop_reason: "invalid_tool_envelope".to_string(),
            latency_ms: 16200,
        },
        cancelled: false,
        assistant_message: None,
        questions: Vec::new(),
        activities: vec![AiActivityItem {
            id: "act-1".to_string(),
            kind: AiActivityKind::Retry,
            status: AiActivityStatus::Failed,
            summary: "ツール応答JSONの解析失敗のため再試行 (2/3)".to_string(),
            detail: Some(format!("detail {secret_value}")),
            duration_ms: Some(1200),
            badge: Some("JSON解析失敗".to_string()),
        }],
        citations: Vec::new(),
    };
    ctrl.finish_ai_prompt_for_session("default", outcome)
        .expect("finish prompt");

    // 手動レビュー完了経路も recent_ai_runs へ記録されることを検証
    let review_outcome = DetachedReviewOutcome {
        session_id: "default".to_string(),
        original_run_id: "review-run-1".to_string(),
        final_proposal: PendingProposal {
            run_id: "review-run-1".to_string(),
            base_revision: ctrl.document().revision,
            batch: PatchBatch {
                idempotency_key: "review-key-1".to_string(),
                source: ChangeSource::AiProposal,
                description: "review".to_string(),
                operations: Vec::new(),
            },
            rationale: "review rationale".to_string(),
            report: ValidationReport::default(),
            designer_profile_id: None,
            baseline_score_total: None,
            source_blueprint: None,
            source_budget: None,
            source_zoning: None,
            preview_only: false,
            requirements_version: 0,
        },
        replaced: false,
        cancelled: false,
        review_report: None,
        token_usage: TokenUsage {
            input_tokens: 200,
            output_tokens: 90,
        },
        activities: vec![AiActivityItem {
            id: "rev-act-1".to_string(),
            kind: AiActivityKind::ToolCall,
            status: AiActivityStatus::Completed,
            summary: "別AIレビュー完了".to_string(),
            detail: Some(format!("escaped secret test {escaped_secret_value}")),
            duration_ms: Some(850),
            badge: Some("レビュー".to_string()),
        }],
        summary_message: "レビュー結果: 問題ありません".to_string(),
    };
    ctrl.finish_ai_review_for_session("default", review_outcome)
        .expect("finish review");

    let out_dir = std::env::temp_dir().join(format!("hap-diag-test-{}", Uuid::new_v4()));
    let out_path = out_dir.join("bug-report");
    let saved_path = ctrl
        .export_diagnostic_report(&out_path)
        .expect("export diagnostic report");

    assert!(saved_path.to_string_lossy().ends_with(".json"));
    let text = std::fs::read_to_string(&saved_path).expect("read exported json");
    assert!(
        !text.contains(secret_value),
        "診断レポートに秘密情報が含まれてはならない"
    );
    assert!(
        !text.contains("sk-secret"),
        "JSONエスケープされた秘密情報も完全に除外されなければならない"
    );
    assert!(text.contains("[REDACTED]"));

    let parsed: DiagnosticReportBundle =
        serde_json::from_str(&text).expect("valid DiagnosticReportBundle JSON");
    assert_eq!(
        parsed.report_schema_version,
        DIAGNOSTIC_REPORT_SCHEMA_VERSION
    );
    assert_eq!(parsed.recent_ai_runs.len(), 2);
    assert_eq!(
        parsed.recent_ai_runs[0].trace.stop_reason,
        "invalid_tool_envelope"
    );
    assert_eq!(parsed.recent_ai_runs[0].trace.retry_count, 2);
    assert_eq!(parsed.recent_ai_runs[1].outcome_state, "review_kept");
    assert_eq!(parsed.recent_ai_runs[1].trace.latency_ms, 850);
    assert_eq!(parsed.ai_profiles_summary.len(), 1);
    assert!(parsed.ai_profiles_summary[0].has_secret_ref);

    let _ = std::fs::remove_dir_all(&out_dir);
}
