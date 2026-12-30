use std::collections::BTreeSet;

use hap_engine::{ChangeSource, PatchBatch, PatchEngine, PatchOp};
use hap_model::{
    CirculationPreferences, DesignBrief, ProjectDocument, QuestionCard, RequirementPriority,
    RoomKind,
};
use hap_validator::{
    PlanQualityScore, Severity, ValidationConfig, ValidationProfile, ValidationReport,
    score_floorplan_quality, validate_document,
};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::blueprint::{
    BlueprintDoor, BlueprintStair, BlueprintWindow, CompileFloorplanBlueprintArgs, GridRect,
};
use crate::blueprint_compiler::{compile_floorplan_blueprint, render_floor_ascii_grid};
use crate::budget::{AreaBudgetReport, CalculateAreaBudgetArgs, calculate_area_budget};
use crate::intake_context::{build_sanitized_intake_context, format_sanitized_intake_prompt_block};
use crate::settings::{DEFAULT_MAX_TOOL_STEPS, MAX_MAX_TOOL_STEPS, MIN_MAX_TOOL_STEPS};
use crate::zoning::{ZoningPlan, validate_zoning_plan};

/// 下書きセッションの表現モード（グリッド系と mm パッチ系を排他管理）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DraftMode {
    #[default]
    Uninitialized,
    BlueprintGrid,
    IncrementalPatch,
}

/// 停止分類（009 01 §5.1：入力拒否 → Hard → 必須違反の優先順）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FailureCategory {
    InputRejected,
    HardValidation,
    MustRequirement,
}

/// 保持された有効ドラフト候補。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SavedDraftCandidate {
    pub step_no: u8,
    pub mode: DraftMode,
    pub blueprint: Option<CompileFloorplanBlueprintArgs>,
    pub patch_batch: PatchBatch,
    pub report: ValidationReport,
    pub score: PlanQualityScore,
    pub warning_count: usize,
    pub unsatisfied_must_ids: Vec<String>,
    pub requirements_version: u64,
}

/// 終端ツール実行後の凍結状態。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum DraftTerminalOutcome {
    Submitted {
        candidate: Box<SavedDraftCandidate>,
        rationale: String,
        rescued: bool,
        preview_only: bool,
    },
    AskQuestions {
        questions: Vec<QuestionCard>,
        message: String,
    },
    ProposeDesignBrief {
        brief: DesignBrief,
        rationale: String,
    },
    ProposeCirculationPreferences {
        preferences: CirculationPreferences,
        rationale: String,
    },
    Escalated {
        reason: String,
        diagnostics: Vec<String>,
    },
}

/// 隔離された下書き作業台（確定 `ProjectDocument` は不変保持）。
#[derive(Debug, Clone)]
pub struct DraftWorkspace {
    pub base_doc: ProjectDocument,
    pub validation_config: ValidationConfig,
    pub mode: DraftMode,
    pub area_budget: Option<AreaBudgetReport>,
    pub zoning_plan: Option<ZoningPlan>,
    pub current_blueprint: Option<CompileFloorplanBlueprintArgs>,
    pub current_patch_batch: Option<PatchBatch>,
    pub last_validation: Option<ValidationReport>,
    pub last_score: Option<PlanQualityScore>,
    /// Hard 0 の最良案（必須未達を含む可能性あり）。
    pub best_valid_draft: Option<SavedDraftCandidate>,
    /// Hard 0 かつ機械判定可能な必須違反 0 の最良案（009 01 §5）。
    pub best_must_satisfied_draft: Option<SavedDraftCandidate>,
    pub steps_used: u8,
    pub max_tool_steps: u8,
    pub total_tool_calls: u16,
    pub consecutive_failure: Option<(FailureCategory, Vec<String>, u8)>,
    pub frozen_outcome: Option<DraftTerminalOutcome>,
    pub last_must_unsatisfied_ids: Vec<String>,
}

/// ツール実行結果（LLM / MCP 共通 JSON 応答）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DraftToolResult {
    pub ok: bool,
    pub tool_name: String,
    pub message: String,
    pub data: serde_json::Value,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub diagnostics: Vec<String>,
    pub steps_used: u8,
    pub max_tool_steps: u8,
    pub terminal: bool,
    pub should_stop_loop: bool,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct ReassignDraftCellsArgs {
    floor_index: i32,
    from_room_key: String,
    to_room_key: String,
    rect: GridRect,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct ResizeDraftRoomArgs {
    floor_index: i32,
    room_key: String,
    rects: Vec<GridRect>,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    kind: Option<RoomKind>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct AdjustDraftOpeningArgs {
    floor_index: i32,
    kind: String,
    action: String,
    #[serde(default)]
    door: Option<BlueprintDoor>,
    #[serde(default)]
    window: Option<BlueprintWindow>,
    #[serde(default)]
    window_index: Option<usize>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct AdjustDraftStairArgs {
    stair: BlueprintStair,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct SubmitDraftArgs {
    rationale: String,
    #[serde(default)]
    use_best_valid_draft: bool,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct InspectDraftArgs {
    #[serde(default)]
    floor_index: Option<i32>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct ApplyDraftPatchArgs {
    description: String,
    operations: Vec<PatchOp>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct AskQuestionsArgs {
    message: String,
    questions: Vec<QuestionCard>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct ProposeBriefArgs {
    brief: DesignBrief,
    rationale: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct ProposeCircArgs {
    preferences: CirculationPreferences,
    rationale: String,
}

/// 15 ツールの静的定義一覧（`tools/list` および Function Calling 共通）。
pub fn draft_tool_names() -> &'static [&'static str] {
    &[
        "get_project_context",
        "calculate_area_budget",
        "plan_architectural_zoning",
        "apply_draft_blueprint",
        "inspect_draft",
        "reassign_draft_cells",
        "resize_draft_room",
        "adjust_draft_opening",
        "adjust_draft_stair",
        "apply_draft_patch",
        "reset_draft",
        "ask_user_questions",
        "propose_design_brief",
        "propose_circulation_preferences",
        "submit_draft_for_approval",
    ]
}

fn is_better_candidate(new_c: &SavedDraftCandidate, old_c: &SavedDraftCandidate) -> bool {
    if new_c.score.total != old_c.score.total {
        return new_c.score.total > old_c.score.total;
    }
    new_c.warning_count < old_c.warning_count
}

fn cell_in_rect(x: u16, y: u16, r: &GridRect) -> bool {
    x >= r.x && x < r.x.saturating_add(r.w) && y >= r.y && y < r.y.saturating_add(r.h)
}

fn room_contains_cell(rects: &[GridRect], x: u16, y: u16) -> bool {
    rects.iter().any(|r| cell_in_rect(x, y, r))
}

fn rect_list_from_cells(mut cells: Vec<(u16, u16)>) -> Vec<GridRect> {
    cells.sort_unstable();
    cells.dedup();
    cells
        .into_iter()
        .map(|(x, y)| GridRect { x, y, w: 1, h: 1 })
        .collect()
}

fn render_bp_floor_ascii(bp: &CompileFloorplanBlueprintArgs, floor_idx: usize) -> String {
    let f = &bp.floors[floor_idx];
    let cols = bp.grid_cols as usize;
    let rows = bp.grid_rows as usize;
    let mut cells: Vec<Option<&str>> = vec![None; cols.saturating_mul(rows)];
    for r in &f.rooms {
        for rect in &r.rects {
            for dx in 0..rect.w {
                for dy in 0..rect.h {
                    let x = (rect.x + dx) as usize;
                    let y = (rect.y + dy) as usize;
                    if x < cols && y < rows {
                        cells[y * cols + x] = Some(r.key.as_str());
                    }
                }
            }
        }
    }
    let cell_mm = (self_cell_mm(bp.subdivision)).max(455);
    let empty = BTreeSet::new();
    render_floor_ascii_grid(&f.name, cell_mm, cols, rows, &cells, &empty, &empty)
}

fn self_cell_mm(subdivision: u8) -> i64 {
    if subdivision == 2 { 455 } else { 910 }
}

fn blueprint_compile_error_code(err: &crate::blueprint::BlueprintCompileError) -> &'static str {
    match err {
        crate::blueprint::BlueprintCompileError::DocumentContainsLockedElement
        | crate::blueprint::BlueprintCompileError::FloorContainsLockedElement { .. } => "LOCK-001",
        crate::blueprint::BlueprintCompileError::InvalidInput(_) => "BP-INPUT",
        crate::blueprint::BlueprintCompileError::ValidationFailed { .. } => "BP-VALIDATION",
    }
}

/// 承認済み `intake.requirements` のうち機械判定可能な必須条件が候補ドキュメントで満たされているか検査する。
///
/// 判定ロジックは `hap_validator::evaluate_floorplan_against_intake`（`BuildingCirculationGraph` /
/// `OpenPassage` / 扉 / 階段 共用）と完全同一の単一正本を使用する。
pub fn check_machine_must_requirements(
    doc: &ProjectDocument,
    base_doc: &ProjectDocument,
) -> Vec<String> {
    let Some(base_intake) = base_doc.intake.as_ref() else {
        return Vec::new();
    };
    let mut eval_doc = doc.clone();
    // 室削除・改名によって必須条件を消去できないよう、常に base_doc の承認済み条件を正本にする
    eval_doc.intake = Some(base_intake.clone());
    let report = hap_validator::evaluate_floorplan_against_intake(&eval_doc);
    let mut unsatisfied = Vec::new();
    if let Some(concept) = report.categories.first() {
        for item in &concept.items {
            if item.priority != RequirementPriority::Must {
                continue;
            }
            if item.status == hap_validator::RequirementEvaluationStatus::Unsatisfied {
                unsatisfied.push(item.requirement_id.clone());
            }
        }
    }
    unsatisfied.sort();
    unsatisfied.dedup();
    unsatisfied
}

/// Rust Core 共通の下書きツールエンジン。
pub struct DraftToolEngine {
    pub workspace: DraftWorkspace,
}

impl DraftToolEngine {
    pub fn new(
        base_doc: ProjectDocument,
        validation_config: ValidationConfig,
        max_tool_steps: u8,
    ) -> Self {
        let clamped_steps = max_tool_steps.clamp(MIN_MAX_TOOL_STEPS, MAX_MAX_TOOL_STEPS);
        Self {
            workspace: DraftWorkspace {
                base_doc,
                validation_config,
                mode: DraftMode::Uninitialized,
                area_budget: None,
                zoning_plan: None,
                current_blueprint: None,
                current_patch_batch: None,
                last_validation: None,
                last_score: None,
                best_valid_draft: None,
                best_must_satisfied_draft: None,
                steps_used: 0,
                max_tool_steps: clamped_steps,
                total_tool_calls: 0,
                consecutive_failure: None,
                frozen_outcome: None,
                last_must_unsatisfied_ids: Vec::new(),
            },
        }
    }

    pub fn with_default_steps(
        base_doc: ProjectDocument,
        validation_config: ValidationConfig,
    ) -> Self {
        Self::new(base_doc, validation_config, DEFAULT_MAX_TOOL_STEPS)
    }

    pub fn max_total_calls(&self) -> u16 {
        (self.workspace.max_tool_steps as u16)
            .saturating_mul(3)
            .min(60)
    }

    pub fn requirements_version(&self) -> u64 {
        self.workspace
            .base_doc
            .intake
            .as_ref()
            .map_or(0, |i| i.requirements_version)
    }

    /// 確定ドキュメントを最新へ再同期して下書きを初期化する（Mode 2 常駐用）。
    pub fn reset_and_resync(&mut self, latest_doc: ProjectDocument) {
        self.workspace.base_doc = latest_doc;
        self.reset_draft_only();
    }

    pub fn reset_draft_only(&mut self) {
        self.workspace.mode = DraftMode::Uninitialized;
        self.workspace.area_budget = None;
        self.workspace.zoning_plan = None;
        self.workspace.current_blueprint = None;
        self.workspace.current_patch_batch = None;
        self.workspace.last_validation = None;
        self.workspace.last_score = None;
        self.workspace.best_valid_draft = None;
        self.workspace.best_must_satisfied_draft = None;
        self.workspace.steps_used = 0;
        self.workspace.total_tool_calls = 0;
        self.workspace.consecutive_failure = None;
        self.workspace.frozen_outcome = None;
        self.workspace.last_must_unsatisfied_ids.clear();
    }

    fn record_failure_and_check_stop(
        &mut self,
        category: FailureCategory,
        mut ids: Vec<String>,
    ) -> bool {
        ids.sort();
        ids.dedup();
        if ids.is_empty() {
            self.workspace.consecutive_failure = None;
            return false;
        }
        match &self.workspace.consecutive_failure {
            Some((prev_cat, prev_ids, count)) if *prev_cat == category && *prev_ids == ids => {
                let next_count = count.saturating_add(1);
                self.workspace.consecutive_failure = Some((category, ids, next_count));
                next_count >= 2
            }
            _ => {
                self.workspace.consecutive_failure = Some((category, ids, 1));
                false
            }
        }
    }

    fn build_rescue_outcome(&self, reason: String) -> DraftTerminalOutcome {
        if let Some(best_must) = &self.workspace.best_must_satisfied_draft {
            return DraftTerminalOutcome::Submitted {
                candidate: Box::new(best_must.clone()),
                rationale: format!(
                    "（自動救済: ステップ {} の必須達成・最良有効案を提出）{}",
                    best_must.step_no, reason
                ),
                rescued: true,
                preview_only: false,
            };
        }
        if let Some(best_valid) = &self.workspace.best_valid_draft {
            return DraftTerminalOutcome::Submitted {
                candidate: Box::new(best_valid.clone()),
                rationale: format!(
                    "（閲覧専用救済: ステップ {} の Hard 0 案・必須未達あり・適用不可）{}",
                    best_valid.step_no, reason
                ),
                rescued: true,
                preview_only: true,
            };
        }
        let diagnostics = self
            .workspace
            .last_validation
            .as_ref()
            .map(|r| {
                r.diagnostics
                    .iter()
                    .map(|d| format!("[{}] {}", d.rule_id, d.message))
                    .collect()
            })
            .unwrap_or_default();
        DraftTerminalOutcome::Escalated {
            reason,
            diagnostics,
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn make_result(
        &self,
        tool_name: &str,
        ok: bool,
        message: String,
        data: serde_json::Value,
        diagnostics: Vec<String>,
        terminal: bool,
        should_stop_loop: bool,
    ) -> DraftToolResult {
        DraftToolResult {
            ok,
            tool_name: tool_name.to_string(),
            message,
            data,
            diagnostics,
            steps_used: self.workspace.steps_used,
            max_tool_steps: self.workspace.max_tool_steps,
            terminal,
            should_stop_loop,
        }
    }

    pub fn execute_tool(&mut self, tool_name: &str, args: serde_json::Value) -> DraftToolResult {
        if self.workspace.frozen_outcome.is_some() {
            return self.make_result(
                tool_name,
                false,
                "already_submitted: stop and return concise summary".to_string(),
                serde_json::json!({}),
                vec![],
                true,
                true,
            );
        }

        if self.workspace.total_tool_calls >= self.max_total_calls() {
            let outcome = self.build_rescue_outcome("内部総ツール呼出し上限に到達".to_string());
            self.workspace.frozen_outcome = Some(outcome);
            return self.make_result(
                tool_name,
                false,
                "total_tool_calls limit reached; session frozen".to_string(),
                serde_json::json!({}),
                vec![],
                true,
                true,
            );
        }
        self.workspace.total_tool_calls = self.workspace.total_tool_calls.saturating_add(1);

        match tool_name {
            "get_project_context" => self.tool_get_project_context(),
            "calculate_area_budget" => self.tool_calculate_area_budget(args),
            "plan_architectural_zoning" => self.tool_plan_architectural_zoning(args),
            "apply_draft_blueprint" => self.tool_apply_draft_blueprint(args),
            "inspect_draft" => self.tool_inspect_draft(args),
            "reassign_draft_cells" => self.tool_reassign_draft_cells(args),
            "resize_draft_room" => self.tool_resize_draft_room(args),
            "adjust_draft_opening" => self.tool_adjust_draft_opening(args),
            "adjust_draft_stair" => self.tool_adjust_stair(args),
            "apply_draft_patch" => self.tool_apply_draft_patch(args),
            "reset_draft" => {
                self.reset_draft_only();
                self.make_result(
                    "reset_draft",
                    true,
                    "下書きを初期化しました".to_string(),
                    serde_json::json!({ "mode": "uninitialized" }),
                    vec![],
                    false,
                    false,
                )
            }
            "ask_user_questions" => self.tool_ask_user_questions(args),
            "propose_design_brief" => self.tool_propose_design_brief(args),
            "propose_circulation_preferences" => self.tool_propose_circulation_preferences(args),
            "submit_draft_for_approval" => self.tool_submit_draft_for_approval(args),
            _ => self.make_result(
                tool_name,
                false,
                format!("unknown tool: {tool_name}"),
                serde_json::json!({}),
                vec![],
                false,
                false,
            ),
        }
    }

    fn consume_edit_step(&mut self, tool_name: &str) -> Option<DraftToolResult> {
        if self.workspace.steps_used >= self.workspace.max_tool_steps {
            let outcome = self.build_rescue_outcome("max_tool_steps に到達".to_string());
            self.workspace.frozen_outcome = Some(outcome);
            return Some(self.make_result(
                tool_name,
                false,
                "max_tool_steps reached; session frozen".to_string(),
                serde_json::json!({}),
                vec![],
                true,
                true,
            ));
        }
        self.workspace.steps_used = self.workspace.steps_used.saturating_add(1);
        None
    }

    fn tool_get_project_context(&self) -> DraftToolResult {
        let doc = &self.workspace.base_doc;
        let sanitized = build_sanitized_intake_context(doc, false);
        let floor_summary: Vec<serde_json::Value> = doc
            .building
            .floors
            .iter()
            .map(|f| {
                serde_json::json!({
                    "floor_id": f.id.to_string(),
                    "floor_index": f.floor_index,
                    "name": f.name,
                    "room_count": f.rooms.len(),
                    "wall_count": f.walls.len(),
                    "stair_count": f.stairs.len(),
                })
            })
            .collect();
        self.make_result(
            "get_project_context",
            true,
            "プロジェクトコンテキストを取得しました".to_string(),
            serde_json::json!({
                "project_id": doc.id.to_string(),
                "revision": doc.revision,
                "requirements_version": self.requirements_version(),
                "site": doc.site,
                "design_brief": doc.design_brief,
                "circulation_preferences": doc.circulation_preferences,
                "locks": doc.locks,
                "floors": floor_summary,
                "sanitized_intake": sanitized,
                "sanitized_intake_prompt": format_sanitized_intake_prompt_block(&sanitized),
            }),
            vec![],
            false,
            false,
        )
    }

    fn tool_calculate_area_budget(&mut self, args: serde_json::Value) -> DraftToolResult {
        let parsed: CalculateAreaBudgetArgs = match serde_json::from_value(args) {
            Ok(v) => v,
            Err(e) => {
                return self.make_result(
                    "calculate_area_budget",
                    false,
                    format!("invalid args: {e}"),
                    serde_json::json!({}),
                    vec![],
                    false,
                    false,
                );
            }
        };
        let report = match calculate_area_budget(
            &self.workspace.base_doc,
            &parsed,
            &self.workspace.validation_config,
        ) {
            Ok(r) => r,
            Err(e) => {
                return self.make_result(
                    "calculate_area_budget",
                    false,
                    format!("area budget failed: {e}"),
                    serde_json::json!({}),
                    vec![e],
                    false,
                    false,
                );
            }
        };
        let data = serde_json::to_value(&report).unwrap_or_default();
        self.workspace.area_budget = Some(report);
        self.make_result(
            "calculate_area_budget",
            true,
            "面積バジェットを算出しました".to_string(),
            data,
            vec![],
            false,
            false,
        )
    }

    fn tool_plan_architectural_zoning(&mut self, args: serde_json::Value) -> DraftToolResult {
        let parsed: ZoningPlan = match serde_json::from_value(args) {
            Ok(v) => v,
            Err(e) => {
                return self.make_result(
                    "plan_architectural_zoning",
                    false,
                    format!("invalid args: {e}"),
                    serde_json::json!({}),
                    vec![],
                    false,
                    false,
                );
            }
        };
        let fallback_budget = match self.workspace.area_budget.clone() {
            Some(b) => b,
            None => match calculate_area_budget(
                &self.workspace.base_doc,
                &CalculateAreaBudgetArgs {
                    target_floors: parsed.floor_volumes.len().max(1) as u8,
                    target_total_tsubo: None,
                    subdivision: 1,
                    desired_rooms: vec![],
                },
                &self.workspace.validation_config,
            ) {
                Ok(b) => b,
                Err(e) => {
                    return self.make_result(
                        "plan_architectural_zoning",
                        false,
                        format!("fallback area budget failed: {e}"),
                        serde_json::json!({}),
                        vec![e],
                        false,
                        false,
                    );
                }
            },
        };
        let report = validate_zoning_plan(&parsed, &fallback_budget);
        let ok = report.is_ok();
        let diags: Vec<String> = report.errors.clone();
        if ok {
            self.workspace.zoning_plan = Some(parsed);
        }
        self.make_result(
            "plan_architectural_zoning",
            ok,
            if ok {
                "ゾーニング検証を通過しました".to_string()
            } else {
                "ゾーニング検証で問題が検出されました".to_string()
            },
            serde_json::json!({
                "ok": ok,
                "errors": report.errors,
                "warnings": report.warnings,
                "rule_ids": report.rule_ids,
            }),
            diags,
            false,
            false,
        )
    }

    fn evaluate_and_record_blueprint(
        &mut self,
        tool_name: &str,
        bp: CompileFloorplanBlueprintArgs,
    ) -> DraftToolResult {
        let prev_must_unsat = self.workspace.last_must_unsatisfied_ids.clone();
        let prev_warn = self
            .workspace
            .last_validation
            .as_ref()
            .map_or(0, |r| r.warning_count());
        let prev_score = self.workspace.last_score.as_ref().map(|s| s.total);

        let mut engine = PatchEngine::new(self.workspace.base_doc.clone());
        let mut cfg = self.workspace.validation_config.clone();
        cfg.profile = ValidationProfile::BlueprintFull;
        engine.set_validation_config(cfg.clone());

        let compiled = match compile_floorplan_blueprint(
            &engine,
            &bp,
            self.workspace.zoning_plan.as_ref(),
            &cfg,
        ) {
            Ok(out) => out,
            Err(err) => {
                let (cat, rule_ids, diags) = match &err {
                    crate::blueprint::BlueprintCompileError::ValidationFailed {
                        rule_ids,
                        diagnostics,
                        ..
                    } => {
                        let ids = if rule_ids.is_empty() {
                            vec!["BP-VALIDATION".to_string()]
                        } else {
                            rule_ids.clone()
                        };
                        (FailureCategory::HardValidation, ids, diagnostics.clone())
                    }
                    _ => {
                        let code = blueprint_compile_error_code(&err).to_string();
                        (
                            FailureCategory::InputRejected,
                            vec![code.clone()],
                            vec![format!("[{code}] {err}")],
                        )
                    }
                };
                // 009 01 §5: 事前拒否でも現在下書きとして保持できるようにする
                self.workspace.mode = DraftMode::BlueprintGrid;
                self.workspace.current_blueprint = Some(bp);
                let stop = self.record_failure_and_check_stop(cat, rule_ids.clone());
                if stop {
                    let outcome = self.build_rescue_outcome(
                        "同一エラー集合が2回連続で発生したため停止".to_string(),
                    );
                    self.workspace.frozen_outcome = Some(outcome);
                }
                return self.make_result(
                    tool_name,
                    false,
                    format!("blueprint precheck/compile failed: {err}"),
                    serde_json::json!({ "rule_ids": rule_ids }),
                    diags,
                    stop,
                    stop,
                );
            }
        };

        let batch = compiled.batch.clone();
        let (staged_doc, report) = match engine
            .apply_with_profile(&batch, ValidationProfile::BlueprintFull)
        {
            Ok(res) => (engine.document().clone(), res.report),
            Err(hap_engine::EngineError::ValidationFailed(rep)) => (engine.document().clone(), rep),
            Err(err) => {
                let code = match err {
                    hap_engine::EngineError::LockedElementViolation { .. } => "LOCK-001",
                    _ => "ENGINE-ERR",
                };
                let stop = self.record_failure_and_check_stop(
                    FailureCategory::HardValidation,
                    vec![code.to_string()],
                );
                if stop {
                    let outcome = self.build_rescue_outcome(
                        "同一エンジン/ロック違反が2回連続で発生したため停止".to_string(),
                    );
                    self.workspace.frozen_outcome = Some(outcome);
                }
                return self.make_result(
                    tool_name,
                    false,
                    format!("dry_run failed: {err}"),
                    serde_json::json!({}),
                    vec![format!("[{code}] {err}")],
                    stop,
                    stop,
                );
            }
        };

        let hard_ids: Vec<String> = report
            .diagnostics
            .iter()
            .filter(|d| d.severity == Severity::Error)
            .map(|d| d.rule_id.clone())
            .collect();
        let warn_count = report.warning_count();
        let score = score_floorplan_quality(&staged_doc, &report);
        let must_unsat = if hard_ids.is_empty() {
            check_machine_must_requirements(&staged_doc, &self.workspace.base_doc)
        } else {
            Vec::new()
        };

        self.workspace.mode = DraftMode::BlueprintGrid;
        self.workspace.current_blueprint = Some(bp.clone());
        self.workspace.current_patch_batch = Some(batch.clone());
        self.workspace.last_validation = Some(report.clone());
        self.workspace.last_score = Some(score.clone());
        self.workspace.last_must_unsatisfied_ids = must_unsat.clone();

        let ascii_grids: Vec<serde_json::Value> = (0..bp.floors.len())
            .map(|i| {
                serde_json::json!({
                    "floor_index": bp.floors[i].floor_index,
                    "ascii": render_bp_floor_ascii(&bp, i),
                })
            })
            .collect();

        if hard_ids.is_empty() {
            let cand = SavedDraftCandidate {
                step_no: self.workspace.steps_used,
                mode: DraftMode::BlueprintGrid,
                blueprint: Some(bp),
                patch_batch: batch,
                report: report.clone(),
                score: score.clone(),
                warning_count: warn_count,
                unsatisfied_must_ids: must_unsat.clone(),
                requirements_version: self.requirements_version(),
            };
            if self
                .workspace
                .best_valid_draft
                .as_ref()
                .is_none_or(|old| is_better_candidate(&cand, old))
            {
                self.workspace.best_valid_draft = Some(cand.clone());
            }
            if must_unsat.is_empty()
                && self
                    .workspace
                    .best_must_satisfied_draft
                    .as_ref()
                    .is_none_or(|old| is_better_candidate(&cand, old))
            {
                self.workspace.best_must_satisfied_draft = Some(cand);
            }
        }

        let stop = if !hard_ids.is_empty() {
            self.record_failure_and_check_stop(FailureCategory::HardValidation, hard_ids.clone())
        } else if !must_unsat.is_empty() {
            self.record_failure_and_check_stop(FailureCategory::MustRequirement, must_unsat.clone())
        } else {
            self.workspace.consecutive_failure = None;
            false
        };

        if stop {
            let outcome =
                self.build_rescue_outcome("同一違反ID集合が2回連続で発生したため停止".to_string());
            self.workspace.frozen_outcome = Some(outcome);
        }

        let diags: Vec<String> = report
            .diagnostics
            .iter()
            .map(|d| format!("[{:?}:{}] {}", d.severity, d.rule_id, d.message))
            .collect();

        let msg = if hard_ids.is_empty() && must_unsat.is_empty() {
            if warn_count > 0 {
                format!(
                    "ハードエラー0件・必須達成。Warningが{warn_count}件あります。1〜2手の局所修正で改善するか、妥当なら submit_draft_for_approval で提出してください。"
                )
            } else {
                "ハードエラー0件・Warning0件・必須達成。submit_draft_for_approval で提出できます。"
                    .to_string()
            }
        } else if !hard_ids.is_empty() {
            format!(
                "ハードエラー{}件を検出しました。局所修正ツールで原因だけ修正してください。",
                hard_ids.len()
            )
        } else {
            format!(
                "ハードエラー0件ですが必須条件が未達です: {:?}。編集可能な下書きとして保持しました。",
                must_unsat
            )
        };

        self.make_result(
            tool_name,
            hard_ids.is_empty(),
            msg,
            serde_json::json!({
                "hard_error_count": hard_ids.len(),
                "warning_count": warn_count,
                "score": score.total,
                "unsatisfied_must_ids": must_unsat,
                "delta": {
                    "warning_delta": warn_count as i64 - prev_warn as i64,
                    "score_delta": prev_score.map(|p| score.total as i64 - p as i64),
                    "resolved_must_count": prev_must_unsat.iter().filter(|id| !must_unsat.contains(id)).count(),
                },
                "ascii_grids": ascii_grids,
            }),
            diags,
            stop,
            stop,
        )
    }

    fn tool_apply_draft_blueprint(&mut self, args: serde_json::Value) -> DraftToolResult {
        if self.workspace.mode == DraftMode::IncrementalPatch {
            return self.make_result(
                "apply_draft_blueprint",
                false,
                "mode_mismatch: IncrementalPatch モード中です。reset_draft を呼んで切り替えてください。"
                    .to_string(),
                serde_json::json!({}),
                vec![],
                false,
                false,
            );
        }
        if let Some(stopped) = self.consume_edit_step("apply_draft_blueprint") {
            return stopped;
        }
        let parsed: CompileFloorplanBlueprintArgs = match serde_json::from_value(args) {
            Ok(v) => v,
            Err(e) => {
                let stop = self.record_failure_and_check_stop(
                    FailureCategory::InputRejected,
                    vec!["INPUT-SCHEMA".to_string()],
                );
                if stop {
                    let outcome = self.build_rescue_outcome(
                        "入力スキーマ不正が2回連続で発生したため停止".to_string(),
                    );
                    self.workspace.frozen_outcome = Some(outcome);
                }
                return self.make_result(
                    "apply_draft_blueprint",
                    false,
                    format!("invalid blueprint schema: {e}"),
                    serde_json::json!({ "rule_id": "INPUT-SCHEMA" }),
                    vec![format!("[INPUT-SCHEMA] {e}")],
                    stop,
                    stop,
                );
            }
        };
        self.evaluate_and_record_blueprint("apply_draft_blueprint", parsed)
    }

    fn tool_inspect_draft(&self, args: serde_json::Value) -> DraftToolResult {
        let parsed: InspectDraftArgs =
            serde_json::from_value(args).unwrap_or(InspectDraftArgs { floor_index: None });
        let grids: Vec<serde_json::Value> = self
            .workspace
            .current_blueprint
            .as_ref()
            .map(|bp| {
                (0..bp.floors.len())
                    .filter(|&i| {
                        parsed
                            .floor_index
                            .is_none_or(|fi| fi == bp.floors[i].floor_index)
                    })
                    .map(|i| {
                        serde_json::json!({
                            "floor_index": bp.floors[i].floor_index,
                            "ascii": render_bp_floor_ascii(bp, i),
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();
        self.make_result(
            "inspect_draft",
            true,
            "現在の下書き状態を取得しました".to_string(),
            serde_json::json!({
                "mode": self.workspace.mode,
                "steps_used": self.workspace.steps_used,
                "max_tool_steps": self.workspace.max_tool_steps,
                "has_best_valid": self.workspace.best_valid_draft.is_some(),
                "has_best_must_satisfied": self.workspace.best_must_satisfied_draft.is_some(),
                "score": self.workspace.last_score.as_ref().map(|s| s.total),
                "unsatisfied_must_ids": self.workspace.last_must_unsatisfied_ids,
                "ascii_grids": grids,
            }),
            vec![],
            false,
            false,
        )
    }

    fn ensure_blueprint_grid_mode(&self, tool_name: &str) -> Option<DraftToolResult> {
        if self.workspace.mode != DraftMode::BlueprintGrid
            || self.workspace.current_blueprint.is_none()
        {
            return Some(self.make_result(
                tool_name,
                false,
                "mode_mismatch: BlueprintGrid の有効な下書きがありません。先に apply_draft_blueprint を実行してください。".to_string(),
                serde_json::json!({}),
                vec![],
                false,
                false,
            ));
        }
        None
    }

    fn tool_reassign_draft_cells(&mut self, args: serde_json::Value) -> DraftToolResult {
        if let Some(err) = self.ensure_blueprint_grid_mode("reassign_draft_cells") {
            return err;
        }
        if let Some(stopped) = self.consume_edit_step("reassign_draft_cells") {
            return stopped;
        }
        let parsed: ReassignDraftCellsArgs = match serde_json::from_value(args) {
            Ok(v) => v,
            Err(e) => {
                return self.make_result(
                    "reassign_draft_cells",
                    false,
                    format!("invalid args: {e}"),
                    serde_json::json!({}),
                    vec![],
                    false,
                    false,
                );
            }
        };
        let mut bp = self.workspace.current_blueprint.clone().unwrap();
        let bp_cols = bp.grid_cols;
        let bp_rows = bp.grid_rows;
        let Some(floor) = bp
            .floors
            .iter_mut()
            .find(|f| f.floor_index == parsed.floor_index)
        else {
            return self.make_result(
                "reassign_draft_cells",
                false,
                format!("floor {} not found", parsed.floor_index),
                serde_json::json!({}),
                vec![],
                false,
                false,
            );
        };
        let Some(from_idx) = floor
            .rooms
            .iter()
            .position(|r| r.key == parsed.from_room_key)
        else {
            return self.make_result(
                "reassign_draft_cells",
                false,
                format!("from_room_key '{}' not found", parsed.from_room_key),
                serde_json::json!({}),
                vec![],
                false,
                false,
            );
        };
        let Some(to_idx) = floor.rooms.iter().position(|r| r.key == parsed.to_room_key) else {
            return self.make_result(
                "reassign_draft_cells",
                false,
                format!("to_room_key '{}' not found", parsed.to_room_key),
                serde_json::json!({}),
                vec![],
                false,
                false,
            );
        };
        if from_idx == to_idx || parsed.rect.w == 0 || parsed.rect.h == 0 {
            return self.make_result(
                "reassign_draft_cells",
                false,
                "invalid reassign rect or identical rooms".to_string(),
                serde_json::json!({}),
                vec![],
                false,
                false,
            );
        }

        // Fail-Closed: 指定 rect の全セルが from_room_key に属しているか厳格確認
        let mut move_cells = Vec::new();
        for dx in 0..parsed.rect.w {
            for dy in 0..parsed.rect.h {
                let x = parsed.rect.x + dx;
                let y = parsed.rect.y + dy;
                if x >= bp_cols || y >= bp_rows {
                    return self.make_result(
                        "reassign_draft_cells",
                        false,
                        format!("cell ({x},{y}) out of grid bounds"),
                        serde_json::json!({}),
                        vec![],
                        false,
                        false,
                    );
                }
                if !room_contains_cell(&floor.rooms[from_idx].rects, x, y) {
                    return self.make_result(
                        "reassign_draft_cells",
                        false,
                        format!(
                            "Fail-Closed: cell ({x},{y}) does not belong to '{}'",
                            parsed.from_room_key
                        ),
                        serde_json::json!({}),
                        vec![],
                        false,
                        false,
                    );
                }
                move_cells.push((x, y));
            }
        }

        let move_set: BTreeSet<(u16, u16)> = move_cells.iter().copied().collect();
        let mut from_cells = Vec::new();
        for r in &floor.rooms[from_idx].rects {
            for dx in 0..r.w {
                for dy in 0..r.h {
                    let pt = (r.x + dx, r.y + dy);
                    if !move_set.contains(&pt) {
                        from_cells.push(pt);
                    }
                }
            }
        }
        if from_cells.is_empty() {
            return self.make_result(
                "reassign_draft_cells",
                false,
                format!(
                    "Fail-Closed: reassigning rect would leave '{}' with 0 cells",
                    parsed.from_room_key
                ),
                serde_json::json!({}),
                vec![],
                false,
                false,
            );
        }

        let mut to_cells = Vec::new();
        for r in &floor.rooms[to_idx].rects {
            for dx in 0..r.w {
                for dy in 0..r.h {
                    to_cells.push((r.x + dx, r.y + dy));
                }
            }
        }
        to_cells.extend(move_cells);

        floor.rooms[from_idx].rects = rect_list_from_cells(from_cells);
        floor.rooms[to_idx].rects = rect_list_from_cells(to_cells);

        self.evaluate_and_record_blueprint("reassign_draft_cells", bp)
    }

    fn tool_resize_draft_room(&mut self, args: serde_json::Value) -> DraftToolResult {
        if let Some(err) = self.ensure_blueprint_grid_mode("resize_draft_room") {
            return err;
        }
        if let Some(stopped) = self.consume_edit_step("resize_draft_room") {
            return stopped;
        }
        let parsed: ResizeDraftRoomArgs = match serde_json::from_value(args) {
            Ok(v) => v,
            Err(e) => {
                return self.make_result(
                    "resize_draft_room",
                    false,
                    format!("invalid args: {e}"),
                    serde_json::json!({}),
                    vec![],
                    false,
                    false,
                );
            }
        };
        let mut bp = self.workspace.current_blueprint.clone().unwrap();
        let Some(floor) = bp
            .floors
            .iter_mut()
            .find(|f| f.floor_index == parsed.floor_index)
        else {
            return self.make_result(
                "resize_draft_room",
                false,
                format!("floor {} not found", parsed.floor_index),
                serde_json::json!({}),
                vec![],
                false,
                false,
            );
        };
        let Some(room) = floor.rooms.iter_mut().find(|r| r.key == parsed.room_key) else {
            return self.make_result(
                "resize_draft_room",
                false,
                format!("room '{}' not found", parsed.room_key),
                serde_json::json!({}),
                vec![],
                false,
                false,
            );
        };
        room.rects = parsed.rects;
        if let Some(name) = parsed.name {
            room.name = name;
        }
        if let Some(kind) = parsed.kind {
            room.kind = kind;
        }
        self.evaluate_and_record_blueprint("resize_draft_room", bp)
    }

    fn tool_adjust_draft_opening(&mut self, args: serde_json::Value) -> DraftToolResult {
        if let Some(err) = self.ensure_blueprint_grid_mode("adjust_draft_opening") {
            return err;
        }
        if let Some(stopped) = self.consume_edit_step("adjust_draft_opening") {
            return stopped;
        }
        let parsed: AdjustDraftOpeningArgs = match serde_json::from_value(args) {
            Ok(v) => v,
            Err(e) => {
                return self.make_result(
                    "adjust_draft_opening",
                    false,
                    format!("invalid args: {e}"),
                    serde_json::json!({}),
                    vec![],
                    false,
                    false,
                );
            }
        };
        let mut bp = self.workspace.current_blueprint.clone().unwrap();
        let Some(floor) = bp
            .floors
            .iter_mut()
            .find(|f| f.floor_index == parsed.floor_index)
        else {
            return self.make_result(
                "adjust_draft_opening",
                false,
                format!("floor {} not found", parsed.floor_index),
                serde_json::json!({}),
                vec![],
                false,
                false,
            );
        };
        match (parsed.kind.as_str(), parsed.action.as_str()) {
            ("door", "add") => {
                let Some(d) = parsed.door else {
                    return self.make_result(
                        "adjust_draft_opening",
                        false,
                        "door payload required".to_string(),
                        serde_json::json!({}),
                        vec![],
                        false,
                        false,
                    );
                };
                floor.doors.push(d);
            }
            ("door", "remove") => {
                let Some(d) = parsed.door else {
                    return self.make_result(
                        "adjust_draft_opening",
                        false,
                        "door payload required".to_string(),
                        serde_json::json!({}),
                        vec![],
                        false,
                        false,
                    );
                };
                let before = floor.doors.len();
                floor.doors.retain(|x| !(x.from == d.from && x.to == d.to));
                if floor.doors.len() == before {
                    return self.make_result(
                        "adjust_draft_opening",
                        false,
                        "target door not found".to_string(),
                        serde_json::json!({}),
                        vec![],
                        false,
                        false,
                    );
                }
            }
            ("door", "update") => {
                let Some(d) = parsed.door else {
                    return self.make_result(
                        "adjust_draft_opening",
                        false,
                        "door payload required".to_string(),
                        serde_json::json!({}),
                        vec![],
                        false,
                        false,
                    );
                };
                let Some(target) = floor
                    .doors
                    .iter_mut()
                    .find(|x| x.from == d.from && x.to == d.to)
                else {
                    return self.make_result(
                        "adjust_draft_opening",
                        false,
                        "target door not found".to_string(),
                        serde_json::json!({}),
                        vec![],
                        false,
                        false,
                    );
                };
                *target = d;
            }
            ("window", "add") => {
                let Some(w) = parsed.window else {
                    return self.make_result(
                        "adjust_draft_opening",
                        false,
                        "window payload required".to_string(),
                        serde_json::json!({}),
                        vec![],
                        false,
                        false,
                    );
                };
                floor.windows.push(w);
            }
            ("window", "remove") => {
                let Some(w) = parsed.window else {
                    return self.make_result(
                        "adjust_draft_opening",
                        false,
                        "window payload required".to_string(),
                        serde_json::json!({}),
                        vec![],
                        false,
                        false,
                    );
                };
                let matches: Vec<usize> = floor
                    .windows
                    .iter()
                    .enumerate()
                    .filter(|(_, x)| x.room == w.room && x.side == w.side)
                    .map(|(i, _)| i)
                    .collect();
                let remove_idx = match (parsed.window_index, matches.len()) {
                    (Some(idx), _) if matches.contains(&idx) => idx,
                    (None, 1) => matches[0],
                    _ => {
                        return self.make_result(
                            "adjust_draft_opening",
                            false,
                            "target window missing or ambiguous".to_string(),
                            serde_json::json!({}),
                            vec![],
                            false,
                            false,
                        );
                    }
                };
                floor.windows.remove(remove_idx);
            }
            _ => {
                return self.make_result(
                    "adjust_draft_opening",
                    false,
                    "unsupported opening kind/action".to_string(),
                    serde_json::json!({}),
                    vec![],
                    false,
                    false,
                );
            }
        }
        self.evaluate_and_record_blueprint("adjust_draft_opening", bp)
    }

    fn tool_adjust_stair(&mut self, args: serde_json::Value) -> DraftToolResult {
        if let Some(err) = self.ensure_blueprint_grid_mode("adjust_draft_stair") {
            return err;
        }
        if let Some(stopped) = self.consume_edit_step("adjust_draft_stair") {
            return stopped;
        }
        let parsed: AdjustDraftStairArgs = match serde_json::from_value(args) {
            Ok(v) => v,
            Err(e) => {
                return self.make_result(
                    "adjust_draft_stair",
                    false,
                    format!("invalid args: {e}"),
                    serde_json::json!({}),
                    vec![],
                    false,
                    false,
                );
            }
        };
        let mut bp = self.workspace.current_blueprint.clone().unwrap();
        bp.stairs = vec![parsed.stair];
        self.evaluate_and_record_blueprint("adjust_draft_stair", bp)
    }

    fn tool_apply_draft_patch(&mut self, args: serde_json::Value) -> DraftToolResult {
        if self.workspace.mode == DraftMode::BlueprintGrid {
            return self.make_result(
                "apply_draft_patch",
                false,
                "mode_mismatch: BlueprintGrid モード中です。reset_draft を呼んで切り替えてください。"
                    .to_string(),
                serde_json::json!({}),
                vec![],
                false,
                false,
            );
        }
        if let Some(stopped) = self.consume_edit_step("apply_draft_patch") {
            return stopped;
        }
        let parsed: ApplyDraftPatchArgs = match serde_json::from_value(args) {
            Ok(v) => v,
            Err(e) => {
                return self.make_result(
                    "apply_draft_patch",
                    false,
                    format!("invalid args: {e}"),
                    serde_json::json!({}),
                    vec![],
                    false,
                    false,
                );
            }
        };
        let mut engine = PatchEngine::new(self.workspace.base_doc.clone());
        let mut cfg = self.workspace.validation_config.clone();
        cfg.profile = ValidationProfile::IncrementalPatch;
        engine.set_validation_config(cfg);

        let batch = PatchBatch {
            idempotency_key: format!("draft-patch-{}", Uuid::new_v4()),
            source: ChangeSource::AiProposal,
            description: parsed.description,
            operations: parsed.operations,
        };
        let report = match engine.apply_with_profile(&batch, ValidationProfile::IncrementalPatch) {
            Ok(r) => r.report,
            Err(hap_engine::EngineError::ValidationFailed(rep)) => rep,
            Err(err) => {
                return self.make_result(
                    "apply_draft_patch",
                    false,
                    format!("patch rejected: {err}"),
                    serde_json::json!({}),
                    vec![err.to_string()],
                    false,
                    false,
                );
            }
        };
        let staged_doc = engine.document().clone();
        let score = score_floorplan_quality(&staged_doc, &report);
        let warn_count = report.warning_count();
        let hard_count = report.error_count();
        let must_unsat = if hard_count == 0 {
            check_machine_must_requirements(&staged_doc, &self.workspace.base_doc)
        } else {
            Vec::new()
        };

        self.workspace.mode = DraftMode::IncrementalPatch;
        self.workspace.current_patch_batch = Some(batch.clone());
        self.workspace.last_validation = Some(report.clone());
        self.workspace.last_score = Some(score.clone());
        self.workspace.last_must_unsatisfied_ids = must_unsat.clone();

        if hard_count == 0 {
            let cand = SavedDraftCandidate {
                step_no: self.workspace.steps_used,
                mode: DraftMode::IncrementalPatch,
                blueprint: None,
                patch_batch: batch,
                report: report.clone(),
                score: score.clone(),
                warning_count: warn_count,
                unsatisfied_must_ids: must_unsat.clone(),
                requirements_version: self.requirements_version(),
            };
            if self
                .workspace
                .best_valid_draft
                .as_ref()
                .is_none_or(|old| is_better_candidate(&cand, old))
            {
                self.workspace.best_valid_draft = Some(cand.clone());
            }
            if must_unsat.is_empty()
                && self
                    .workspace
                    .best_must_satisfied_draft
                    .as_ref()
                    .is_none_or(|old| is_better_candidate(&cand, old))
            {
                self.workspace.best_must_satisfied_draft = Some(cand);
            }
        }
        let _ = validate_document;
        self.make_result(
            "apply_draft_patch",
            hard_count == 0,
            if hard_count == 0 {
                "局所パッチを検証しました".to_string()
            } else {
                format!("局所パッチにハードエラーが{hard_count}件あります")
            },
            serde_json::json!({
                "hard_error_count": hard_count,
                "warning_count": warn_count,
                "score": score.total,
                "unsatisfied_must_ids": must_unsat,
            }),
            report
                .diagnostics
                .iter()
                .map(|d| format!("[{}] {}", d.rule_id, d.message))
                .collect(),
            false,
            false,
        )
    }

    fn tool_ask_user_questions(&mut self, args: serde_json::Value) -> DraftToolResult {
        let parsed: AskQuestionsArgs = match serde_json::from_value(args) {
            Ok(v) => v,
            Err(e) => {
                return self.make_result(
                    "ask_user_questions",
                    false,
                    format!("invalid args: {e}"),
                    serde_json::json!({}),
                    vec![],
                    false,
                    false,
                );
            }
        };
        self.workspace.frozen_outcome = Some(DraftTerminalOutcome::AskQuestions {
            questions: parsed.questions,
            message: parsed.message,
        });
        self.make_result(
            "ask_user_questions",
            true,
            "質問カードを確定しました".to_string(),
            serde_json::json!({}),
            vec![],
            true,
            true,
        )
    }

    fn tool_propose_design_brief(&mut self, args: serde_json::Value) -> DraftToolResult {
        let parsed: ProposeBriefArgs = match serde_json::from_value(args) {
            Ok(v) => v,
            Err(e) => {
                return self.make_result(
                    "propose_design_brief",
                    false,
                    format!("invalid args: {e}"),
                    serde_json::json!({}),
                    vec![],
                    false,
                    false,
                );
            }
        };
        self.workspace.frozen_outcome = Some(DraftTerminalOutcome::ProposeDesignBrief {
            brief: parsed.brief,
            rationale: parsed.rationale,
        });
        self.make_result(
            "propose_design_brief",
            true,
            "設計方針提案を提出しました".to_string(),
            serde_json::json!({}),
            vec![],
            true,
            true,
        )
    }

    fn tool_propose_circulation_preferences(&mut self, args: serde_json::Value) -> DraftToolResult {
        let parsed: ProposeCircArgs = match serde_json::from_value(args) {
            Ok(v) => v,
            Err(e) => {
                return self.make_result(
                    "propose_circulation_preferences",
                    false,
                    format!("invalid args: {e}"),
                    serde_json::json!({}),
                    vec![],
                    false,
                    false,
                );
            }
        };
        self.workspace.frozen_outcome = Some(DraftTerminalOutcome::ProposeCirculationPreferences {
            preferences: parsed.preferences,
            rationale: parsed.rationale,
        });
        self.make_result(
            "propose_circulation_preferences",
            true,
            "動線方針提案を提出しました".to_string(),
            serde_json::json!({}),
            vec![],
            true,
            true,
        )
    }

    fn tool_submit_draft_for_approval(&mut self, args: serde_json::Value) -> DraftToolResult {
        let parsed: SubmitDraftArgs = match serde_json::from_value(args) {
            Ok(v) => v,
            Err(e) => {
                return self.make_result(
                    "submit_draft_for_approval",
                    false,
                    format!("invalid args: {e}"),
                    serde_json::json!({}),
                    vec![],
                    false,
                    false,
                );
            }
        };

        // 009 01 §5.1: use_best_valid_draft = true の場合のみ過去最良（必須違反0）を採用
        let candidate = if parsed.use_best_valid_draft {
            match self.workspace.best_must_satisfied_draft.clone() {
                Some(c) => c,
                None => {
                    return self.make_result(
                        "submit_draft_for_approval",
                        false,
                        "提出可能な必須達成・Hard 0 の保存案がありません".to_string(),
                        serde_json::json!({}),
                        vec![],
                        false,
                        false,
                    );
                }
            }
        } else {
            // 既定は現在案のみ検査（暗黙のすり替え禁止）
            let (Some(batch), Some(rep), Some(score)) = (
                self.workspace.current_patch_batch.clone(),
                self.workspace.last_validation.clone(),
                self.workspace.last_score.clone(),
            ) else {
                return self.make_result(
                    "submit_draft_for_approval",
                    false,
                    "現在の下書きが存在しません".to_string(),
                    serde_json::json!({}),
                    vec![],
                    false,
                    false,
                );
            };
            if rep.has_errors() {
                let ids: Vec<String> = rep
                    .diagnostics
                    .iter()
                    .filter(|d| d.severity == Severity::Error)
                    .map(|d| d.rule_id.clone())
                    .collect();
                return self.make_result(
                    "submit_draft_for_approval",
                    false,
                    format!("現在案にハードエラーがあるため提出できません: {ids:?}"),
                    serde_json::json!({ "hard_error_ids": ids }),
                    ids,
                    false,
                    false,
                );
            }
            if !self.workspace.last_must_unsatisfied_ids.is_empty() {
                let ids = self.workspace.last_must_unsatisfied_ids.clone();
                return self.make_result(
                    "submit_draft_for_approval",
                    false,
                    format!("現在案に必須条件未達があるため通常提出できません: {ids:?}"),
                    serde_json::json!({ "unsatisfied_must_ids": ids }),
                    ids,
                    false,
                    false,
                );
            }
            SavedDraftCandidate {
                step_no: self.workspace.steps_used,
                mode: self.workspace.mode,
                blueprint: self.workspace.current_blueprint.clone(),
                patch_batch: batch,
                warning_count: rep.warning_count(),
                report: rep,
                score,
                unsatisfied_must_ids: Vec::new(),
                requirements_version: self.requirements_version(),
            }
        };

        self.workspace.frozen_outcome = Some(DraftTerminalOutcome::Submitted {
            candidate: Box::new(candidate),
            rationale: parsed.rationale,
            rescued: false,
            preview_only: false,
        });
        self.make_result(
            "submit_draft_for_approval",
            true,
            "承認待ちとして提出しました".to_string(),
            serde_json::json!({ "status": "waiting_for_approval" }),
            vec![],
            true,
            true,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use hap_model::{
        EvaluationCategory, ModuleGrid, RequirementItem, RequirementPolarity, RequirementTimeScope,
        fixtures::empty_project,
    };

    #[test]
    fn draft_tool_engine_exposes_all_15_tools_and_enforces_mode_exclusion() {
        assert_eq!(draft_tool_names().len(), 15);
        let doc = empty_project("Test", ModuleGrid::Shaku910 {});
        let mut engine = DraftToolEngine::new(doc, ValidationConfig::default(), 3);
        let ctx = engine.execute_tool("get_project_context", serde_json::json!({}));
        assert!(ctx.ok);
        assert_eq!(engine.workspace.steps_used, 0); // Read はステップ消費外

        // 存在しない BlueprintGrid 下書きへの局所編集は Fail-Closed 拒否
        let res = engine.execute_tool(
            "reassign_draft_cells",
            serde_json::json!({
                "floor_index": 1,
                "from_room_key": "a",
                "to_room_key": "b",
                "rect": { "x": 0, "y": 0, "w": 1, "h": 1 }
            }),
        );
        assert!(!res.ok);
        assert!(res.message.contains("mode_mismatch"));

        // 暗黙すり替え禁止: 下書きなしでの submit は拒否
        let sub = engine.execute_tool(
            "submit_draft_for_approval",
            serde_json::json!({ "rationale": "test", "use_best_valid_draft": false }),
        );
        assert!(!sub.ok);
    }

    #[test]
    fn draft_tool_engine_stops_after_two_consecutive_identical_failures() {
        let doc = empty_project("Test", ModuleGrid::Shaku910 {});
        let mut engine = DraftToolEngine::new(doc, ValidationConfig::default(), 10);

        let r1 = engine.execute_tool("apply_draft_blueprint", serde_json::json!({ "bad": true }));
        assert!(!r1.ok);
        assert!(!r1.should_stop_loop);

        let r2 = engine.execute_tool("apply_draft_blueprint", serde_json::json!({ "bad": true }));
        assert!(!r2.ok);
        assert!(r2.should_stop_loop);
        assert!(engine.workspace.frozen_outcome.is_some());

        // 凍結後の追加呼び出しは拒否
        let r3 = engine.execute_tool("get_project_context", serde_json::json!({}));
        assert!(!r3.ok);
        assert!(r3.message.contains("already_submitted"));
    }

    #[test]
    fn check_machine_must_requirements_catches_missing_required_room() {
        let mut base = empty_project("Test", ModuleGrid::Shaku910 {});
        base.intake = Some(hap_model::ProjectIntake {
            requirements_version: 1,
            requirements: vec![RequirementItem {
                id: "REQ-MUST-BED".to_string(),
                source_answer_ids: vec![],
                category: EvaluationCategory::PlanRationalityA,
                purpose: "寝室1室以上".to_string(),
                means: None,
                target_room_ids: vec![],
                phase_scope: RequirementTimeScope::Current,
                priority: RequirementPriority::Must,
                polarity: RequirementPolarity::Affirm,
                predicate: hap_model::RequirementPredicate::RoomCount {
                    room_kind: RoomKind::Bedroom,
                    floor_index: None,
                    min_count: 1,
                    max_count: None,
                },
                confirmed_by: None,
                rationale: String::new(),
                not_applicable: false,
            }],
            ..Default::default()
        });
        let unsat = check_machine_must_requirements(&base, &base);
        assert_eq!(unsat, vec!["REQ-MUST-BED"]);
    }

    #[test]
    fn rescue_prioritizes_must_satisfied_draft_over_higher_scoring_regression() {
        let base = empty_project("Test", ModuleGrid::Shaku910 {});
        let mut engine = DraftToolEngine::new(base.clone(), ValidationConfig::default(), 5);
        let dummy_batch = PatchBatch {
            idempotency_key: "k".to_string(),
            source: ChangeSource::AiProposal,
            description: "d".to_string(),
            operations: vec![],
        };
        // 低スコアだが必須達成
        engine.workspace.best_must_satisfied_draft = Some(SavedDraftCandidate {
            step_no: 1,
            mode: DraftMode::BlueprintGrid,
            blueprint: None,
            patch_batch: dummy_batch.clone(),
            report: ValidationReport::default(),
            score: PlanQualityScore {
                total: 75,
                axis_scores: Default::default(),
                deductions: vec![],
            },
            warning_count: 2,
            unsatisfied_must_ids: vec![],
            requirements_version: 1,
        });
        // 高スコアだが必須室を消した退行案
        engine.workspace.best_valid_draft = Some(SavedDraftCandidate {
            step_no: 2,
            mode: DraftMode::BlueprintGrid,
            blueprint: None,
            patch_batch: dummy_batch,
            report: ValidationReport::default(),
            score: PlanQualityScore {
                total: 98,
                axis_scores: Default::default(),
                deductions: vec![],
            },
            warning_count: 0,
            unsatisfied_must_ids: vec!["REQ-MUST-BED".to_string()],
            requirements_version: 1,
        });

        let rescued = engine.build_rescue_outcome("打ち切り".to_string());
        match rescued {
            DraftTerminalOutcome::Submitted {
                candidate,
                preview_only,
                rescued,
                ..
            } => {
                assert!(rescued);
                assert!(!preview_only);
                assert_eq!(candidate.score.total, 75);
                assert!(candidate.unsatisfied_must_ids.is_empty());
            }
            other => panic!("expected must-satisfied rescued submission, got {other:?}"),
        }

        // 必須達成案が存在しない場合は閲覧専用救済（preview_only = true）
        engine.workspace.best_must_satisfied_draft = None;
        let preview = engine.build_rescue_outcome("打ち切り".to_string());
        match preview {
            DraftTerminalOutcome::Submitted { preview_only, .. } => {
                assert!(preview_only);
            }
            other => panic!("expected preview_only rescued submission, got {other:?}"),
        }
    }
}
