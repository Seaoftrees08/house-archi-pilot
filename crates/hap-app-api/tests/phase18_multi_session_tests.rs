use std::fs;
use std::future::Future;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use hap_ai::{
    AiProviderError, LlmProvider, LlmRequest, LlmResponse, ProposeLayoutPatchArgs, TokenUsage,
};
use hap_app_api::{
    AiChatMessageRecord, AiWorkflowError, AiWorkflowState, AppController, AppError, ModuleGrid,
    ThinkingEffort, UiCommand,
};
use hap_engine::PatchOp;
use hap_model::fixtures::sample_two_story_house;
use hap_model::{Mm, Point2, Wall, WallId, WallRole};
use hap_storage::save_project;
use uuid::Uuid;

struct TempDirGuard {
    path: PathBuf,
}

impl TempDirGuard {
    fn new(prefix: &str) -> Self {
        let path = std::env::temp_dir().join(format!("{prefix}-{}", Uuid::new_v4()));
        fs::create_dir_all(&path).unwrap();
        Self { path }
    }
}

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

struct DelayedMockProvider {
    id: String,
    delay: Duration,
    tool_json: String,
}

impl LlmProvider for DelayedMockProvider {
    fn provider_id(&self) -> &str {
        &self.id
    }

    fn generate<'life0, 'async_trait>(
        &'life0 self,
        _request: LlmRequest,
    ) -> Pin<Box<dyn Future<Output = Result<LlmResponse, AiProviderError>> + Send + 'async_trait>>
    where
        'life0: 'async_trait,
        Self: 'async_trait,
    {
        let delay = self.delay;
        let tool_json = self.tool_json.clone();
        Box::pin(async move {
            if !delay.is_zero() {
                tokio::time::sleep(delay).await;
            }
            Ok(LlmResponse {
                raw_tool_json: tool_json,
                token_usage: TokenUsage {
                    input_tokens: 10,
                    output_tokens: 10,
                },
                assistant_message: None,
                raw_questions_json: None,
                tool_calls: Vec::new(),
                thinking_summary: None,
                citations: Vec::new(),
            })
        })
    }
}

fn wall_patch_json(floor_id: hap_model::FloorId, y: i64, key: &str, rationale: &str) -> String {
    serde_json::to_string(&ProposeLayoutPatchArgs {
        patches: vec![PatchOp::AddWall {
            floor_id,
            wall: Wall {
                id: WallId::new_v4(),
                start: Point2::new(5_460, y),
                end: Point2::new(7_280, y),
                thickness: Mm(120),
                height: Mm(2_900),
                role: WallRole::InteriorPartition,
                is_load_bearing: false,
                material_ref_id: None,
            },
        }],
        idempotency_key: key.to_string(),
        rationale: rationale.to_string(),
    })
    .unwrap()
}

#[tokio::test]
async fn t_18_04_parallel_sessions_optimistic_lock_and_legacy_migration() {
    let doc = sample_two_story_house();
    let f1_id = doc.building.floors[0].id;
    let initial_rev = doc.revision;
    let mut ctrl = AppController::with_default_store(doc, None);
    let session_a = ctrl.active_session_id().to_string();

    // Session A: 少し遅延して完了するプロバイダで実行開始
    let provider_a = Arc::new(DelayedMockProvider {
        id: "provider-a".to_string(),
        delay: Duration::from_millis(80),
        tool_json: wall_patch_json(f1_id, 3_640, "key-a", "セッションAの壁"),
    });
    let (prep_a, _cancel_a) = ctrl
        .begin_ai_prompt_for_session_with_provider(
            &session_a,
            "セッションAで壁を追加".to_string(),
            provider_a,
            "model-a".to_string(),
            ThinkingEffort::High,
        )
        .expect("session A begin must succeed");

    // Session A が実行中でも、Session B を新規作成して別モデル・即時実行を同時起動できる（AiBusyにならない）
    let (session_b, _) = ctrl
        .create_ai_session(Some("比較案B".to_string()), None)
        .expect("create session B");
    assert_ne!(session_a, session_b);

    let provider_b = Arc::new(DelayedMockProvider {
        id: "provider-b".to_string(),
        delay: Duration::from_millis(5),
        tool_json: wall_patch_json(f1_id, 4_550, "key-b", "セッションBの壁"),
    });
    let (prep_b, _cancel_b) = ctrl
        .begin_ai_prompt_for_session_with_provider(
            &session_b,
            "セッションBで別案".to_string(),
            provider_b,
            "model-b".to_string(),
            ThinkingEffort::Low,
        )
        .expect("session B begin must succeed concurrently");

    let task_a = tokio::spawn(AppController::execute_ai_prompt_detached(prep_a));
    let task_b = tokio::spawn(AppController::execute_ai_prompt_detached(prep_b));

    let outcome_b = task_b.await.unwrap();
    ctrl.finish_ai_prompt_for_session(&session_b, outcome_b)
        .expect("finish session B");

    // Session B 完了時点でも Session A は running 扱い（まだ finish していない）
    let vm_mid = ctrl.view_model();
    let dto_a_mid = vm_mid
        .ai_sessions
        .iter()
        .find(|s| s.session_id == session_a)
        .unwrap();
    let dto_b_mid = vm_mid
        .ai_sessions
        .iter()
        .find(|s| s.session_id == session_b)
        .unwrap();
    assert!(dto_a_mid.is_running);
    assert!(dto_b_mid.has_pending_diff);

    // Session A も完了させる
    let outcome_a = task_a.await.unwrap();
    ctrl.finish_ai_prompt_for_session(&session_a, outcome_a)
        .expect("finish session A");

    let vm_both = ctrl.view_model();
    let dto_a = vm_both
        .ai_sessions
        .iter()
        .find(|s| s.session_id == session_a)
        .unwrap();
    let dto_b = vm_both
        .ai_sessions
        .iter()
        .find(|s| s.session_id == session_b)
        .unwrap();
    let run_a = dto_a.pending_ai_diff.as_ref().unwrap().run_id.clone();
    let run_b = dto_b.pending_ai_diff.as_ref().unwrap().run_id.clone();

    // 先に Session B を承認 → revision が +1 される
    ctrl.dispatch_sync(UiCommand::ApproveAiProposal {
        run_id: run_b,
        idempotency_key: "key-b".to_string(),
        expected_base_revision: initial_rev,
    })
    .expect("first approval must succeed");
    assert_eq!(ctrl.document().revision, initial_rev + 1);

    // 続けて Session A を承認しようとすると楽観ロック (RevisionConflict) で安全に拒否される
    let conflict = ctrl
        .dispatch_sync(UiCommand::ApproveAiProposal {
            run_id: run_a,
            idempotency_key: "key-a".to_string(),
            expected_base_revision: initial_rev,
        })
        .expect_err("stale approval must fail with RevisionConflict");
    assert!(matches!(
        conflict,
        AppError::Ai(AiWorkflowError::RevisionConflict { .. })
    ));

    // セッション削除ガード: 実行中セッションは削除拒否
    let provider_c = Arc::new(DelayedMockProvider {
        id: "provider-c".to_string(),
        delay: Duration::from_millis(5),
        tool_json: wall_patch_json(f1_id, 5_460, "key-c", "C"),
    });
    let (_prep_c, _cancel_c) = ctrl
        .begin_ai_prompt_for_session_with_provider(
            &session_b,
            "実行中削除テスト".to_string(),
            provider_c,
            "model-c".to_string(),
            ThinkingEffort::Medium,
        )
        .unwrap();
    assert!(matches!(
        ctrl.delete_ai_session(&session_b),
        Err(AppError::AiBusy)
    ));

    // 旧フォーマット .hap-savefile（ai_chat_history のみ）からのマイグレーションとマルチセッション保存往復
    let dir = TempDirGuard::new("hap-t18-04");
    let legacy_path = dir.path.join("legacy.hap-savefile");
    let mut legacy_doc = sample_two_story_house();
    legacy_doc.ai_chat_history.push(AiChatMessageRecord {
        id: "m1".to_string(),
        role: "user".to_string(),
        text: "旧履歴の質問".to_string(),
        run_id: None,
        outcome: None,
        diagnostics: vec![],
        questions: vec![],
        activities: vec![],
        citations: vec![],
        timestamp: "12:00".to_string(),
    });
    save_project(&legacy_path, &legacy_doc, &[]).unwrap();

    let mut ctrl2 = AppController::new_empty("テスト", ModuleGrid::Shaku910 {}, None);
    ctrl2
        .dispatch_sync(UiCommand::OpenProject {
            path: legacy_path.clone(),
        })
        .unwrap();
    let vm_legacy = ctrl2.view_model();
    assert_eq!(vm_legacy.ai_sessions.len(), 1);
    assert_eq!(vm_legacy.ai_sessions[0].session_id, "default");
    assert_eq!(vm_legacy.ai_sessions[0].messages.len(), 1);
    assert_eq!(vm_legacy.ai_sessions[0].messages[0].text, "旧履歴の質問");
    assert!(matches!(vm_legacy.ai_state, AiWorkflowState::Idle));

    // セッションを追加して保存→再オープンすると複数セッションが復元される
    let (s2_id, _) = ctrl2
        .create_ai_session(Some("2F比較".to_string()), None)
        .unwrap();
    let multi_path = dir.path.join("multi.hap-savefile");
    ctrl2
        .dispatch_sync(UiCommand::SaveProject {
            path: multi_path.clone(),
        })
        .unwrap();

    let mut ctrl3 = AppController::new_empty("テスト", ModuleGrid::Shaku910 {}, None);
    ctrl3
        .dispatch_sync(UiCommand::OpenProject { path: multi_path })
        .unwrap();
    let vm_multi = ctrl3.view_model();
    assert_eq!(vm_multi.ai_sessions.len(), 2);
    assert!(
        vm_multi
            .ai_sessions
            .iter()
            .any(|s| s.session_id == s2_id && s.title == "2F比較")
    );
}

#[test]
fn t_20_persists_activities_and_applies_final_defense_clamp() {
    use hap_ai::{AiRunTrace, DetachedAiOutcome};
    use hap_model::{
        AiActivityItem, AiActivityKind, AiActivityStatus, MAX_AI_ACTIVITIES_PER_MESSAGE,
        MAX_AI_ACTIVITY_DETAIL_CHARS,
    };

    let mut ctrl = AppController::new_empty("ActivityTest", ModuleGrid::Shaku910 {}, None);
    let base_rev = ctrl.view_model().properties.revision;
    let provider = Arc::new(DelayedMockProvider {
        id: "openai".to_string(),
        delay: Duration::from_millis(0),
        tool_json: String::new(),
    });
    let (prepared, _cancel) = ctrl
        .begin_ai_prompt_with_provider("テスト".to_string(), provider, "gpt-test".to_string())
        .unwrap();
    let run_id = prepared.run_id().to_string();

    let activities: Vec<AiActivityItem> = (0..40)
        .map(|i| AiActivityItem {
            id: format!("a-{i}"),
            kind: AiActivityKind::ToolCall,
            status: AiActivityStatus::Completed,
            summary: format!("step {i}"),
            detail: (i == 0).then(|| "長文".repeat(1500)),
            duration_ms: Some(100),
            badge: None,
        })
        .collect();

    let outcome = DetachedAiOutcome {
        run_id: run_id.clone(),
        base_revision: base_rev,
        next_state: AiWorkflowState::Idle,
        trace: AiRunTrace {
            run_id,
            provider_id: "openai".to_string(),
            model_name: "gpt-test".to_string(),
            prompt_version: "core-v2".to_string(),
            tool_calls: vec![],
            retry_count: 0,
            validation_reports: vec![],
            token_usage: Default::default(),
            stop_reason: "assistant_reply".to_string(),
            latency_ms: 100,
        },
        cancelled: false,
        assistant_message: Some("完了しました。".to_string()),
        questions: vec![],
        activities,
        citations: vec![],
    };
    ctrl.finish_ai_prompt(outcome).unwrap();

    let vm = ctrl.view_model();
    let assistant_msg = vm
        .ai_chat_history
        .iter()
        .rev()
        .find(|m| m.role == "assistant")
        .expect("assistant message must exist");
    assert_eq!(
        assistant_msg.activities.len(),
        MAX_AI_ACTIVITIES_PER_MESSAGE
    );
    assert_eq!(assistant_msg.activities[0].id, "a-0");
    assert!(
        assistant_msg.activities[0]
            .detail
            .as_deref()
            .unwrap()
            .chars()
            .count()
            <= MAX_AI_ACTIVITY_DETAIL_CHARS
    );
    assert_eq!(assistant_msg.activities[4].id, "omitted");
    assert_eq!(assistant_msg.activities[4].summary, "... 9件を省略");
    assert_eq!(assistant_msg.activities[31].id, "a-39");
}
