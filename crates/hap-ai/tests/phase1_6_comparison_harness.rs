use hap_ai::{
    AttemptStage, GenerationMode, GenerationRunTelemetry, PreflightGateStatus,
    RunTerminationReason, aggregate_metrics, default_eval_fixtures, evaluate_preflight_gate,
};
use hap_model::ModuleGrid;
use hap_model::fixtures::empty_project;

/// 02 §2.3 固定試験スイート（APIキー不要・決定論検証）。
#[test]
fn phase1_6_deterministic_fixtures_gate_correctly() {
    let fixtures = default_eval_fixtures();
    assert_eq!(fixtures.len(), 14);

    let conflict_case = fixtures
        .iter()
        .find(|f| f.case_id == "infeasible-conflict-01")
        .unwrap();
    let doc = empty_project("Conflict Fixture", ModuleGrid::Shaku910 {});
    let gate = evaluate_preflight_gate(&doc, &conflict_case.intake, None);
    assert_eq!(gate.status, PreflightGateStatus::NeedsAdjustment);
    assert!(!gate.conflicts.is_empty());

    // テレメトリ集計（BlueprintGrid と IncrementalPatch を分離）
    let logs = vec![
        GenerationRunTelemetry {
            run_id: "r1".to_string(),
            requirements_version: 1,
            model_version: "fixed-v1".to_string(),
            prompt_version: "p1".to_string(),
            validator_rules_version: "v1".to_string(),
            attempt_no: 1,
            mode: GenerationMode::BlueprintGrid,
            stage: AttemptStage::PassedHard,
            rule_ids: vec![],
            rescued: false,
            termination_reason: RunTerminationReason::Submitted,
            duration_ms: 1000,
            token_usage: 500,
            has_must_requirements: true,
            all_must_satisfied: true,
            all_machine_must_satisfied: true,
            must_regressions: 0,
            false_stop: false,
        },
        GenerationRunTelemetry {
            run_id: "r2".to_string(),
            requirements_version: 1,
            model_version: "fixed-v1".to_string(),
            prompt_version: "p1".to_string(),
            validator_rules_version: "v1".to_string(),
            attempt_no: 1,
            mode: GenerationMode::IncrementalPatch,
            stage: AttemptStage::ValidationFailed,
            rule_ids: vec!["PLAN-002".to_string()],
            rescued: false,
            termination_reason: RunTerminationReason::Escalated,
            duration_ms: 2000,
            token_usage: 300,
            has_must_requirements: true,
            all_must_satisfied: false,
            all_machine_must_satisfied: false,
            must_regressions: 0,
            false_stop: false,
        },
    ];
    let bp_summary = aggregate_metrics(&logs, GenerationMode::BlueprintGrid);
    assert_eq!(bp_summary.total_runs, 1);
    assert!((bp_summary.first_attempt_success_rate - 1.0).abs() < 1e-6);
    assert!((bp_summary.must_satisfied_rate - 1.0).abs() < 1e-6);
}

/// 02 §2.3 実モデル比較試験（手動実行用: ①現行 ②008のみ ③＋事前票 ④＋事前検査・要件照合）。
#[test]
#[ignore = "requires live API keys / manual model comparison run"]
fn manual_live_model_comparison_matrix() {
    let fixtures = default_eval_fixtures();
    assert!(!fixtures.is_empty());
}
