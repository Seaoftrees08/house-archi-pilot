use serde::{Deserialize, Serialize};

/// 生成実行モード（新規・全体再設計と局所改修を別集計）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum GenerationMode {
    BlueprintGrid,
    IncrementalPatch,
}

/// 生成試行で停止した最初の段階。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum AttemptStage {
    InputRejected,
    CompileFailed,
    ValidationFailed,
    PassedHard,
}

/// 終了理由（通信失敗・キャンセル・ロック競合も除外せず記録）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum RunTerminationReason {
    Submitted,
    RescuedValidDraft,
    RescuedPreviewOnly,
    Escalated,
    PreflightStopped,
    NetworkError,
    Cancelled,
    LockConflict,
    UserAbandoned,
}

/// 住所・自由記述・APIキーを含まない構造化試行ログ。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GenerationRunTelemetry {
    pub run_id: String,
    pub requirements_version: u64,
    pub model_version: String,
    pub prompt_version: String,
    pub validator_rules_version: String,
    pub attempt_no: u32,
    pub mode: GenerationMode,
    pub stage: AttemptStage,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub rule_ids: Vec<String>,
    pub rescued: bool,
    pub termination_reason: RunTerminationReason,
    pub duration_ms: u64,
    #[serde(default)]
    pub token_usage: u64,
    /// 必須条件が存在する実行で全必須達成したかどうか。
    #[serde(default)]
    pub has_must_requirements: bool,
    #[serde(default)]
    pub all_must_satisfied: bool,
    /// 機械判定可能な必須のみ全達成したかどうか。
    #[serde(default)]
    pub all_machine_must_satisfied: bool,
    /// 修正による必須の退行が発生した回数。
    #[serde(default)]
    pub must_regressions: u32,
    /// 誤停止フラグ。
    #[serde(default)]
    pub false_stop: bool,
}

/// Phase 1.6 評価指標（02 §2.1）の集計結果。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EvaluationMetricsSummary {
    pub total_runs: usize,
    pub first_attempt_success_rate: f64,
    pub valid_draft_presented_rate: f64,
    pub rescued_draft_count: usize,
    pub must_satisfied_rate: f64,
    pub machine_must_satisfied_rate: f64,
    pub input_rejected_rate: f64,
    pub compile_failed_rate: f64,
    pub validation_failed_rate: f64,
    pub median_duration_ms: u64,
    pub p90_duration_ms: u64,
    pub total_tokens: u64,
    pub total_must_regressions: u32,
    pub total_false_stops: usize,
}

fn percentile(sorted: &[u64], pct: usize) -> u64 {
    if sorted.is_empty() {
        return 0;
    }
    let idx = ((sorted.len() - 1) * pct) / 100;
    sorted[idx]
}

/// `BlueprintGrid` 試行群から評価指標を決定論的に集計する（`IncrementalPatch` は別集計）。
pub fn aggregate_metrics(
    attempts: &[GenerationRunTelemetry],
    mode_filter: GenerationMode,
) -> EvaluationMetricsSummary {
    let filtered: Vec<&GenerationRunTelemetry> = attempts
        .iter()
        .filter(|a| a.mode == mode_filter)
        .collect();
    if filtered.is_empty() {
        return EvaluationMetricsSummary {
            total_runs: 0,
            first_attempt_success_rate: 0.0,
            valid_draft_presented_rate: 0.0,
            rescued_draft_count: 0,
            must_satisfied_rate: 0.0,
            machine_must_satisfied_rate: 0.0,
            input_rejected_rate: 0.0,
            compile_failed_rate: 0.0,
            validation_failed_rate: 0.0,
            median_duration_ms: 0,
            p90_duration_ms: 0,
            total_tokens: 0,
            total_must_regressions: 0,
            total_false_stops: 0,
        };
    }

    let mut run_ids = std::collections::BTreeSet::new();
    for a in &filtered {
        run_ids.insert(a.run_id.as_str());
    }
    let total_runs = run_ids.len();
    let total_attempts = filtered.len() as f64;

    let first_attempt_pass = run_ids
        .iter()
        .filter(|rid| {
            filtered
                .iter()
                .find(|a| a.run_id == **rid && a.attempt_no == 1)
                .is_some_and(|a| a.stage == AttemptStage::PassedHard)
        })
        .count();

    let valid_presented = run_ids
        .iter()
        .filter(|rid| {
            filtered
                .iter()
                .any(|a| a.run_id == **rid && a.stage == AttemptStage::PassedHard)
        })
        .count();

    let rescued_draft_count = filtered.iter().filter(|a| a.rescued).count();

    let runs_with_must = run_ids
        .iter()
        .filter(|rid| {
            filtered
                .iter()
                .any(|a| a.run_id == **rid && a.has_must_requirements)
        })
        .count();

    let must_satisfied = run_ids
        .iter()
        .filter(|rid| {
            filtered
                .iter()
                .any(|a| a.run_id == **rid && a.has_must_requirements && a.all_must_satisfied)
        })
        .count();

    let machine_must_satisfied = run_ids
        .iter()
        .filter(|rid| {
            filtered.iter().any(|a| {
                a.run_id == **rid && a.has_must_requirements && a.all_machine_must_satisfied
            })
        })
        .count();

    let input_rejected = filtered
        .iter()
        .filter(|a| a.stage == AttemptStage::InputRejected)
        .count();
    let compile_failed = filtered
        .iter()
        .filter(|a| a.stage == AttemptStage::CompileFailed)
        .count();
    let validation_failed = filtered
        .iter()
        .filter(|a| a.stage == AttemptStage::ValidationFailed)
        .count();

    let mut durations: Vec<u64> = filtered.iter().map(|a| a.duration_ms).collect();
    durations.sort_unstable();

    let denom_runs = total_runs.max(1) as f64;
    let denom_must = runs_with_must.max(1) as f64;

    EvaluationMetricsSummary {
        total_runs,
        first_attempt_success_rate: first_attempt_pass as f64 / denom_runs,
        valid_draft_presented_rate: valid_presented as f64 / denom_runs,
        rescued_draft_count,
        must_satisfied_rate: if runs_with_must == 0 {
            0.0
        } else {
            must_satisfied as f64 / denom_must
        },
        machine_must_satisfied_rate: if runs_with_must == 0 {
            0.0
        } else {
            machine_must_satisfied as f64 / denom_must
        },
        input_rejected_rate: input_rejected as f64 / total_attempts,
        compile_failed_rate: compile_failed as f64 / total_attempts,
        validation_failed_rate: validation_failed as f64 / total_attempts,
        median_duration_ms: percentile(&durations, 50),
        p90_duration_ms: percentile(&durations, 90),
        total_tokens: filtered.iter().map(|a| a.token_usage).sum(),
        total_must_regressions: filtered.iter().map(|a| a.must_regressions).sum(),
        total_false_stops: filtered.iter().filter(|a| a.false_stop).count(),
    }
}
