use std::collections::BTreeSet;
use std::sync::Arc;

use hap_engine::{ChangeSource, PatchBatch, PatchEngine, PatchOp};
use hap_model::{
    AiActivityItem, AiActivityKind, AiActivityStatus, DesignBrief, DesignPrincipleAxis,
    ProjectDocument, RoomKind,
};
use hap_validator::geometry::{abs_double_area, is_valid_simple_polygon};
use hap_validator::{
    PlanQualityScore, Severity, ValidationConfig, ValidationProfile, ValidationReport,
    compute_circulation_hops, compute_exterior_wall_support_ratio_percent, score_floorplan_quality,
};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::blueprint::CompileFloorplanBlueprintArgs;
use crate::blueprint_compiler::{compile_floorplan_blueprint, render_floor_ascii_grid};
use crate::budget::AreaBudgetReport;
use crate::zoning::ZoningPlan;
use crate::{
    AiToolMode, LlmProvider, LlmRequest, PendingProposal, ProposeLayoutPatchArgs, ThinkingEffort,
    TokenUsage, sanitize_secrets, strip_markdown_json_fence,
};

/// 別 AI レビューの判定結果。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum ReviewVerdict {
    Approve,
    Revise,
}

/// レビュー指摘の重要度。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum ReviewIssueSeverity {
    Critical,
    Major,
    Minor,
}

/// レビュー AI の個別改善指摘。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReviewIssue {
    pub severity: ReviewIssueSeverity,
    #[serde(default)]
    pub floor_index: Option<i32>,
    #[serde(default)]
    pub room_keys: Vec<String>,
    #[serde(default)]
    pub principle_axis: Option<DesignPrincipleAxis>,
    pub description: String,
    pub suggestion: String,
}

/// レビュー AI の Read-Only 構造化レポート。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FloorplanReviewReport {
    pub verdict: ReviewVerdict,
    pub summary: String,
    /// 最大 3 件の具体的な改善指摘。
    #[serde(default)]
    pub actionable_issues: Vec<ReviewIssue>,
}

/// `propose_design_brief` ツール引数スキーマ（フラット構造）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProposeDesignBriefArgs {
    pub priority_ranking: Vec<DesignPrincipleAxis>,
    #[serde(default)]
    pub must_haves: Vec<String>,
    #[serde(default)]
    pub avoid_list: Vec<String>,
    #[serde(default)]
    pub tradeoff_summary: String,
    pub rationale: String,
}

impl ProposeDesignBriefArgs {
    pub fn into_brief(self) -> (DesignBrief, String) {
        (
            DesignBrief {
                priority_ranking: self.priority_ranking,
                must_haves: self.must_haves,
                avoid_list: self.avoid_list,
                tradeoff_summary: self.tradeoff_summary,
            },
            self.rationale,
        )
    }
}

/// 自動壁打ちレビュー設定（`DetachedAiInput` に同梱）。
#[derive(Clone)]
pub struct ReviewerConfig {
    pub provider: Arc<dyn LlmProvider>,
    pub model_name: String,
    pub max_rounds: u8,
    pub secrets: Vec<String>,
}

/// 手動レビュー実行への入力スナップショット。
#[derive(Clone)]
pub struct DetachedReviewInput {
    pub session_id: String,
    pub engine_snapshot: PatchEngine,
    pub pending_proposal: PendingProposal,
    pub designer_model_name: String,
    pub reviewer_model_name: String,
    pub thinking_effort: ThinkingEffort,
    pub secrets: Vec<String>,
}

/// 手動レビュー実行結果。
#[derive(Debug, Clone)]
pub struct DetachedReviewOutcome {
    pub session_id: String,
    pub original_run_id: String,
    pub final_proposal: PendingProposal,
    pub replaced: bool,
    pub cancelled: bool,
    pub review_report: Option<FloorplanReviewReport>,
    pub token_usage: TokenUsage,
    pub activities: Vec<AiActivityItem>,
    pub summary_message: String,
}

/// レビュー AI 向け Read-Only システム指示。
pub fn reviewer_system_instruction() -> &'static str {
    concat!(
        "You are an independent architectural floorplan reviewer (READ-ONLY).\n",
        "- Call the `review_floorplan` tool EXACTLY once.\n",
        "- You MUST NOT propose patches or blueprints directly.\n",
        "- Base ALL findings strictly on the Rust-measured ASCII grids, room areas (tatami), hallway/storage ratios, circulation hops, quality score, and DesignBrief provided.\n",
        "- Return at most 3 actionable_issues ordered by severity (critical/major/minor). If the plan is already solid against the DesignBrief, set verdict to \"approve\".\n",
        "- Respond in Japanese for summary/description/suggestion fields."
    )
}

fn point_in_poly_even_odd(px: i64, py: i64, poly: &[hap_model::Point2]) -> bool {
    let mut inside = false;
    let n = poly.len();
    for i in 0..n {
        let a = poly[i];
        let b = poly[(i + 1) % n];
        if (a.y.0 > py) != (b.y.0 > py) {
            let lhs = (px as i128 - a.x.0 as i128) * (b.y.0 as i128 - a.y.0 as i128);
            let rhs = (b.x.0 as i128 - a.x.0 as i128) * (py as i128 - a.y.0 as i128);
            let dy = b.y.0 - a.y.0;
            if (dy > 0 && lhs < rhs) || (dy < 0 && lhs > rhs) {
                inside = !inside;
            }
        }
    }
    inside
}

fn short_room_label(name: &str, kind: RoomKind) -> String {
    let ascii: String = name
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .take(2)
        .collect();
    if !ascii.is_empty() {
        return ascii.to_uppercase();
    }
    match kind {
        RoomKind::Living => "LD",
        RoomKind::Kitchen => "KT",
        RoomKind::Bedroom => "BR",
        RoomKind::Bathroom => "BT",
        RoomKind::Toilet => "WC",
        RoomKind::Washroom => "WS",
        RoomKind::Entrance => "EN",
        RoomKind::Hallway => "HL",
        RoomKind::Storage => "CL",
        RoomKind::Balcony => "BL",
        RoomKind::Void => "VD",
        RoomKind::Other => "OT",
    }
    .to_string()
}

fn render_doc_floor_ascii(doc: &ProjectDocument, floor: &hap_model::Floor) -> String {
    let pitch = doc.building.module_grid.pitch_mm().0.max(1);
    let mut min_x = i64::MAX;
    let mut min_y = i64::MAX;
    let mut max_x = i64::MIN;
    let mut max_y = i64::MIN;
    for r in &floor.rooms {
        for p in &r.polygon {
            min_x = min_x.min(p.x.0);
            min_y = min_y.min(p.y.0);
            max_x = max_x.max(p.x.0);
            max_y = max_y.max(p.y.0);
        }
    }
    for s in &floor.stairs {
        for p in &s.footprint {
            min_x = min_x.min(p.x.0);
            min_y = min_y.min(p.y.0);
            max_x = max_x.max(p.x.0);
            max_y = max_y.max(p.y.0);
        }
    }
    if min_x >= max_x || min_y >= max_y {
        return format!("[{} (empty)]\n", floor.name);
    }
    let cols = (((max_x - min_x) + pitch - 1) / pitch).clamp(1, 32) as usize;
    let rows = (((max_y - min_y) + pitch - 1) / pitch).clamp(1, 32) as usize;
    let labels: Vec<String> = floor
        .rooms
        .iter()
        .map(|r| short_room_label(&r.name, r.kind))
        .collect();
    let mut cells: Vec<Option<&str>> = vec![None; cols * rows];
    for y in 0..rows {
        let cy = min_y + y as i64 * pitch + pitch / 2;
        for x in 0..cols {
            let cx = min_x + x as i64 * pitch + pitch / 2;
            if let Some((idx, _)) = floor
                .rooms
                .iter()
                .enumerate()
                .find(|(_, r)| point_in_poly_even_odd(cx, cy, &r.polygon))
            {
                cells[y * cols + x] = Some(labels[idx].as_str());
            } else if floor
                .stairs
                .iter()
                .any(|s| point_in_poly_even_odd(cx, cy, &s.footprint))
            {
                cells[y * cols + x] = Some("ST");
            }
        }
    }
    render_floor_ascii_grid(
        &floor.name,
        pitch,
        cols,
        rows,
        &cells,
        &BTreeSet::new(),
        &BTreeSet::new(),
    )
}

/// レビュー AI へ渡す Rust 計測済み Read-Only レポートを生成する。
pub fn build_reviewer_input_report(
    doc: &ProjectDocument,
    validation_report: &ValidationReport,
    quality_score: &PlanQualityScore,
) -> String {
    let mut out = String::new();
    out.push_str("=== Rust-Measured Floorplan Review Report (READ-ONLY) ===\n");
    out.push_str(&format!(
        "Quality Score: {}/100 (errors={}, warnings={})\n",
        quality_score.total,
        validation_report.error_count(),
        validation_report
            .diagnostics
            .iter()
            .filter(|d| d.severity == Severity::Warning)
            .count()
    ));
    if !quality_score.axis_scores.is_empty() {
        out.push_str("Axis Scores:\n");
        for (axis, sc) in &quality_score.axis_scores {
            out.push_str(&format!("  - {axis:?}: {sc}/100\n"));
        }
    }
    if let Some(brief) = &doc.design_brief {
        out.push_str("DesignBrief:\n");
        out.push_str(&format!(
            "  - priority_ranking: {:?}\n",
            brief.priority_ranking
        ));
        if !brief.must_haves.is_empty() {
            out.push_str(&format!("  - must_haves: {:?}\n", brief.must_haves));
        }
        if !brief.avoid_list.is_empty() {
            out.push_str(&format!("  - avoid_list: {:?}\n", brief.avoid_list));
        }
        if !brief.tradeoff_summary.is_empty() {
            out.push_str(&format!(
                "  - tradeoff_summary: {}\n",
                brief.tradeoff_summary
            ));
        }
    } else {
        out.push_str("DesignBrief: (none)\n");
    }

    let hops = compute_circulation_hops(doc);
    out.push_str(&format!(
        "Circulation Hops: entrance->washroom={:?}, washroom->living={:?}, kitchen->washroom={:?}\n",
        hops.entrance_to_washroom, hops.washroom_to_living, hops.kitchen_to_washroom
    ));
    if let Some(sup) = compute_exterior_wall_support_ratio_percent(doc) {
        out.push_str(&format!("Exterior Wall Support Ratio: {sup:.1}%\n"));
    }

    let mut total_interior_m2 = 0.0_f64;
    let mut total_storage_m2 = 0.0_f64;
    for floor in &doc.building.floors {
        out.push('\n');
        out.push_str(&render_doc_floor_ascii(doc, floor));
        let mut floor_total_m2 = 0.0_f64;
        let mut floor_hall_m2 = 0.0_f64;
        out.push_str(&format!("Rooms on {}:\n", floor.name));
        for r in &floor.rooms {
            if !is_valid_simple_polygon(&r.polygon) {
                continue;
            }
            let m2 = abs_double_area(&r.polygon) as f64 / 2_000_000.0;
            let tatami = m2 / 1.6562;
            out.push_str(&format!(
                "  - {} ({:?}): {:.1}畳 ({:.2}m²)\n",
                r.name, r.kind, tatami, m2
            ));
            if !r.is_void && r.kind != RoomKind::Void && r.kind != RoomKind::Balcony {
                floor_total_m2 += m2;
                total_interior_m2 += m2;
                if r.kind == RoomKind::Hallway {
                    floor_hall_m2 += m2;
                }
                if r.kind == RoomKind::Storage {
                    total_storage_m2 += m2;
                }
            }
        }
        if floor_total_m2 > 0.0 {
            out.push_str(&format!(
                "Hallway ratio ({}): {:.1}%\n",
                floor.name,
                floor_hall_m2 * 100.0 / floor_total_m2
            ));
        }
    }
    if total_interior_m2 > 0.0 {
        out.push_str(&format!(
            "Total storage ratio: {:.1}%\n",
            total_storage_m2 * 100.0 / total_interior_m2
        ));
    }

    if !quality_score.deductions.is_empty() {
        out.push_str("\nDeductions:\n");
        for d in &quality_score.deductions {
            out.push_str(&format!(
                "  - [{}] -{}pts: {}\n",
                d.rule_id, d.points, d.reason
            ));
        }
    }
    out
}

fn parse_review_report(raw: &str) -> Result<FloorplanReviewReport, String> {
    let clean = strip_markdown_json_fence(raw);
    let mut parsed: FloorplanReviewReport =
        serde_json::from_str(clean).map_err(|e| e.to_string())?;
    parsed.actionable_issues.truncate(3);
    Ok(parsed)
}

fn has_critical_or_major(report: &FloorplanReviewReport) -> bool {
    report.actionable_issues.iter().any(|i| {
        matches!(
            i.severity,
            ReviewIssueSeverity::Critical | ReviewIssueSeverity::Major
        )
    })
}

fn format_review_detail(report: &FloorplanReviewReport) -> String {
    let mut out = format!("判定: {:?}\n{}\n", report.verdict, report.summary);
    for (idx, issue) in report.actionable_issues.iter().enumerate() {
        out.push_str(&format!(
            "{}. [{:?}] {} -> {}\n",
            idx + 1,
            issue.severity,
            issue.description,
            issue.suggestion
        ));
    }
    out
}

fn make_revised_run_id(orig_run_id: &str, round: u8) -> String {
    format!("{orig_run_id}-rev{round}")
}

/// ステージング適用（`BlueprintFull`）＋スコア計算を行う。
fn evaluate_staged_proposal(
    base_engine: &PatchEngine,
    batch: &PatchBatch,
    cfg: &ValidationConfig,
) -> Result<(ProjectDocument, ValidationReport, PlanQualityScore), String> {
    let mut staged = base_engine.clone();
    staged.set_validation_config(ValidationConfig {
        profile: ValidationProfile::BlueprintFull,
        ..cfg.clone()
    });
    let apply_res = staged
        .apply_with_profile(batch, ValidationProfile::BlueprintFull)
        .map_err(|e| e.to_string())?;
    let score = score_floorplan_quality(staged.document(), &apply_res.report);
    Ok((staged.document().clone(), apply_res.report, score))
}

pub(crate) struct AutoReviewContext<'a> {
    pub base_engine: &'a PatchEngine,
    pub zoning: &'a ZoningPlan,
    pub budget: &'a AreaBudgetReport,
    pub last_blueprint: &'a CompileFloorplanBlueprintArgs,
    pub designer_provider: &'a dyn LlmProvider,
    pub designer_model_name: &'a str,
    pub reviewer: &'a ReviewerConfig,
    pub thinking_effort: ThinkingEffort,
    pub user_prompt: &'a str,
    pub secrets: &'a [String],
}

pub(crate) struct AutoReviewResult {
    pub proposal: PendingProposal,
    pub token_usage: TokenUsage,
    pub tool_calls: Vec<String>,
    pub validation_reports: Vec<ValidationReport>,
    pub cancelled: bool,
}

/// Stage 3 Blueprint 合格直後の自動壁打ちレビュー（1..=2 ラウンド）。
pub(crate) async fn run_auto_review_rounds(
    ctx: AutoReviewContext<'_>,
    initial_proposal: PendingProposal,
    cancel_rx: &mut Option<tokio::sync::watch::Receiver<bool>>,
    emit_activity: &mut impl FnMut(AiActivityItem),
) -> AutoReviewResult {
    let orig_run_id = initial_proposal.run_id.clone();
    let cfg = ctx.base_engine.validation_config().clone();
    let mut usage = TokenUsage::default();
    let mut tool_calls = Vec::new();
    let mut validation_reports = Vec::new();

    let (mut best_doc, mut best_rep, mut best_score) =
        match evaluate_staged_proposal(ctx.base_engine, &initial_proposal.batch, &cfg) {
            Ok(v) => v,
            Err(_) => {
                return AutoReviewResult {
                    proposal: initial_proposal,
                    token_usage: usage,
                    tool_calls,
                    validation_reports,
                    cancelled: false,
                };
            }
        };
    let mut best_proposal = initial_proposal;
    let mut last_blueprint = ctx.last_blueprint.clone();
    let mut all_secrets: Vec<String> = ctx.secrets.to_vec();
    for s in &ctx.reviewer.secrets {
        if !all_secrets.contains(s) {
            all_secrets.push(s.clone());
        }
    }
    let all_secrets = all_secrets.as_slice();
    let max_rounds = ctx.reviewer.max_rounds.clamp(1, 2);

    for round in 1..=max_rounds {
        if cancel_rx.as_ref().is_some_and(|rx| *rx.borrow()) {
            return AutoReviewResult {
                proposal: best_proposal,
                token_usage: usage,
                tool_calls,
                validation_reports,
                cancelled: true,
            };
        }

        let rid = format!("review-r{round}");
        emit_activity(AiActivityItem {
            id: rid.clone(),
            kind: AiActivityKind::Review,
            status: AiActivityStatus::Running,
            summary: format!("別 AI レビューを実行中 (ラウンド {round}/{max_rounds})"),
            detail: None,
            duration_ms: None,
            badge: Some(format!("{}点", best_score.total)),
        });

        let report_text = build_reviewer_input_report(&best_doc, &best_rep, &best_score);
        let review_req = LlmRequest {
            model_name: ctx.reviewer.model_name.clone(),
            system_instruction: reviewer_system_instruction().to_string(),
            user_prompt: "以下の Rust 計測済み間取りレポートを客観レビューしてください。"
                .to_string(),
            context_json: sanitize_secrets(&report_text, all_secrets),
            feedback_diagnostics: None,
            attempt: round - 1,
            conversation_history: Vec::new(),
            thinking_effort: ctx.thinking_effort,
            tool_mode: AiToolMode::ReviewerReadOnly,
        };
        tool_calls.push("review_floorplan".to_string());
        let review_resp_opt = tokio::select! {
            res = ctx.reviewer.provider.generate(review_req) => Some(res),
            _ = async {
                if let Some(rx) = cancel_rx.as_mut() {
                    while !*rx.borrow() {
                        if rx.changed().await.is_err() {
                            std::future::pending::<()>().await;
                        }
                    }
                } else {
                    std::future::pending::<()>().await;
                }
            } => None,
        };
        let Some(review_resp_res) = review_resp_opt else {
            return AutoReviewResult {
                proposal: best_proposal,
                token_usage: usage,
                tool_calls,
                validation_reports,
                cancelled: true,
            };
        };
        let resp = match review_resp_res {
            Ok(r) => r,
            Err(err) => {
                emit_activity(AiActivityItem {
                    id: rid,
                    kind: AiActivityKind::Review,
                    status: AiActivityStatus::Failed,
                    summary: "レビュー AI 通信エラーのため最良案を維持".to_string(),
                    detail: Some(sanitize_secrets(&err.to_string(), all_secrets)),
                    duration_ms: None,
                    badge: Some("最良案維持".to_string()),
                });
                break;
            }
        };
        usage.input_tokens += resp.token_usage.input_tokens;
        usage.output_tokens += resp.token_usage.output_tokens;

        let raw_review = resp
            .tool_calls
            .iter()
            .find(|c| c.name == "review_floorplan")
            .map(|c| c.arguments_json.as_str())
            .or(resp.assistant_message.as_deref())
            .unwrap_or("");
        let review_report = match parse_review_report(raw_review) {
            Ok(r) => r,
            Err(err) => {
                emit_activity(AiActivityItem {
                    id: rid,
                    kind: AiActivityKind::Review,
                    status: AiActivityStatus::Failed,
                    summary: "レビュー結果の形式不正のため最良案を維持".to_string(),
                    detail: Some(sanitize_secrets(&err, all_secrets)),
                    duration_ms: None,
                    badge: Some("最良案維持".to_string()),
                });
                break;
            }
        };

        emit_activity(AiActivityItem {
            id: rid,
            kind: AiActivityKind::Review,
            status: AiActivityStatus::Completed,
            summary: match review_report.verdict {
                ReviewVerdict::Approve => format!("レビュー完了: 承認 ({}点)", best_score.total),
                ReviewVerdict::Revise => format!(
                    "レビュー完了: 改善指摘 {}件",
                    review_report.actionable_issues.len()
                ),
            },
            detail: Some(sanitize_secrets(
                &format_review_detail(&review_report),
                all_secrets,
            )),
            duration_ms: None,
            badge: Some(match review_report.verdict {
                ReviewVerdict::Approve => "承認".to_string(),
                ReviewVerdict::Revise => "要改善".to_string(),
            }),
        });

        if review_report.verdict == ReviewVerdict::Approve || !has_critical_or_major(&review_report)
        {
            break;
        }

        if cancel_rx.as_ref().is_some_and(|rx| *rx.borrow()) {
            return AutoReviewResult {
                proposal: best_proposal,
                token_usage: usage,
                tool_calls,
                validation_reports,
                cancelled: true,
            };
        }

        // 設計 AI へ改善指摘を渡して修正 Blueprint を生成
        let feedback = format!(
            "Independent review requested revisions:\n{}\nRevise your previous blueprint to address these issues while keeping all validation rules passing.",
            format_review_detail(&review_report)
        );
        let stage3_ctx = serde_json::json!({
            "area_budget": ctx.budget,
            "zoning_plan": ctx.zoning,
            "previous_blueprint": last_blueprint,
            "current_quality_score": best_score,
        });
        let revise_req = LlmRequest {
            model_name: ctx.designer_model_name.to_string(),
            system_instruction: crate::stage_pipeline_system_instruction().to_string(),
            user_prompt: ctx.user_prompt.to_string(),
            context_json: sanitize_secrets(&stage3_ctx.to_string(), all_secrets),
            feedback_diagnostics: Some(sanitize_secrets(&feedback, all_secrets)),
            attempt: round,
            conversation_history: Vec::new(),
            thinking_effort: ctx.thinking_effort,
            tool_mode: AiToolMode::Stage3Blueprint,
        };
        tool_calls.push("compile_floorplan_blueprint".to_string());
        let rev_resp_opt = tokio::select! {
            res = ctx.designer_provider.generate(revise_req) => Some(res),
            _ = async {
                if let Some(rx) = cancel_rx.as_mut() {
                    while !*rx.borrow() {
                        if rx.changed().await.is_err() {
                            std::future::pending::<()>().await;
                        }
                    }
                } else {
                    std::future::pending::<()>().await;
                }
            } => None,
        };
        let Some(rev_resp_res) = rev_resp_opt else {
            return AutoReviewResult {
                proposal: best_proposal,
                token_usage: usage,
                tool_calls,
                validation_reports,
                cancelled: true,
            };
        };
        let rev_resp = match rev_resp_res {
            Ok(r) => r,
            Err(_) => {
                emit_activity(AiActivityItem {
                    id: format!("review-keep-r{round}"),
                    kind: AiActivityKind::Review,
                    status: AiActivityStatus::Completed,
                    summary: "レビュー改善案が検証未達／退行のため最良案を維持".to_string(),
                    detail: Some(
                        "設計 AI の修正応答取得に失敗したため最良案を保持しました。".to_string(),
                    ),
                    duration_ms: None,
                    badge: Some("最良案維持".to_string()),
                });
                break;
            }
        };
        usage.input_tokens += rev_resp.token_usage.input_tokens;
        usage.output_tokens += rev_resp.token_usage.output_tokens;

        let raw_bp = rev_resp
            .tool_calls
            .iter()
            .find(|c| c.name == "compile_floorplan_blueprint")
            .map(|c| c.arguments_json.as_str())
            .unwrap_or("");
        let parsed_bp: CompileFloorplanBlueprintArgs =
            match serde_json::from_str(strip_markdown_json_fence(raw_bp)) {
                Ok(b) => b,
                Err(_) => {
                    emit_activity(AiActivityItem {
                        id: format!("review-keep-r{round}"),
                        kind: AiActivityKind::Review,
                        status: AiActivityStatus::Completed,
                        summary: "レビュー改善案が検証未達／退行のため最良案を維持".to_string(),
                        detail: Some(
                            "修正 Blueprint の JSON 形式が不正だったため最良案を保持しました。"
                                .to_string(),
                        ),
                        duration_ms: None,
                        badge: Some("最良案維持".to_string()),
                    });
                    break;
                }
            };

        let compiled = match compile_floorplan_blueprint(
            ctx.base_engine,
            &parsed_bp,
            Some(ctx.zoning),
            &cfg,
        ) {
            Ok(c) => c,
            Err(err) => {
                emit_activity(AiActivityItem {
                    id: format!("review-keep-r{round}"),
                    kind: AiActivityKind::Review,
                    status: AiActivityStatus::Completed,
                    summary: "レビュー改善案が検証未達／退行のため最良案を維持".to_string(),
                    detail: Some(sanitize_secrets(
                        &format!("修正 Blueprint が BlueprintFull 検証に失敗: {err}"),
                        all_secrets,
                    )),
                    duration_ms: None,
                    badge: Some("最良案維持".to_string()),
                });
                break;
            }
        };

        let mut rev_batch = compiled.batch;
        let new_idempotency = Uuid::new_v4().to_string();
        rev_batch.idempotency_key = new_idempotency.clone();
        let (rev_doc, rev_rep, rev_score) =
            match evaluate_staged_proposal(ctx.base_engine, &rev_batch, &cfg) {
                Ok(v) => v,
                Err(err) => {
                    emit_activity(AiActivityItem {
                        id: format!("review-keep-r{round}"),
                        kind: AiActivityKind::Review,
                        status: AiActivityStatus::Completed,
                        summary: "レビュー改善案が検証未達／退行のため最良案を維持".to_string(),
                        detail: Some(sanitize_secrets(&err, all_secrets)),
                        duration_ms: None,
                        badge: Some("最良案維持".to_string()),
                    });
                    break;
                }
            };

        if rev_score.total < best_score.total {
            emit_activity(AiActivityItem {
                id: format!("review-keep-r{round}"),
                kind: AiActivityKind::Review,
                status: AiActivityStatus::Completed,
                summary: "レビュー改善案が検証未達／退行のため最良案を維持".to_string(),
                detail: Some(format!(
                    "スコアが {}点 → {}点 へ退行したため改善案を破棄し、最良案を維持しました。",
                    best_score.total, rev_score.total
                )),
                duration_ms: None,
                badge: Some("最良案維持".to_string()),
            });
            break;
        }

        validation_reports.push(rev_rep.clone());
        let new_run_id = make_revised_run_id(&orig_run_id, round);
        let safe_rat = sanitize_secrets(&rev_batch.description, all_secrets);
        emit_activity(AiActivityItem {
            id: format!("review-adopt-r{round}"),
            kind: AiActivityKind::Review,
            status: AiActivityStatus::Completed,
            summary: format!(
                "レビュー改善案を採用 ({}点 → {}点)",
                best_score.total, rev_score.total
            ),
            detail: None,
            duration_ms: None,
            badge: Some("改善採用".to_string()),
        });
        best_proposal = PendingProposal {
            run_id: new_run_id,
            base_revision: best_proposal.base_revision,
            batch: rev_batch,
            rationale: safe_rat,
            report: rev_rep.clone(),
        };
        best_doc = rev_doc;
        best_rep = rev_rep;
        best_score = rev_score;
        last_blueprint = parsed_bp;
    }

    AutoReviewResult {
        proposal: best_proposal,
        token_usage: usage,
        tool_calls,
        validation_reports,
        cancelled: false,
    }
}

/// 手動トリガーの 1 ラウンド別 AI レビュー（ロック外実行）。
pub async fn execute_detached_review_with_activities(
    input: &DetachedReviewInput,
    designer_provider: &dyn LlmProvider,
    reviewer_provider: &dyn LlmProvider,
    cancel_rx: tokio::sync::watch::Receiver<bool>,
    activity_tx: Option<tokio::sync::mpsc::UnboundedSender<crate::AiActivityEvent>>,
) -> DetachedReviewOutcome {
    let orig = input.pending_proposal.clone();
    let orig_run_id = orig.run_id.clone();
    let mut recorder =
        crate::ActivityRecorder::new(orig_run_id.clone(), input.secrets.clone(), activity_tx);
    let mut usage = TokenUsage::default();

    let cfg = input.engine_snapshot.validation_config().clone();
    // Rust 先行制約: 仮適用して BlueprintFull 検証に通る図面のみレビュー AI へ渡す
    let (best_doc, best_rep, best_score) = match evaluate_staged_proposal(
        &input.engine_snapshot,
        &orig.batch,
        &cfg,
    ) {
        Ok(v) => v,
        Err(err) => {
            let safe_err = sanitize_secrets(&err, &input.secrets);
            recorder.emit(AiActivityItem {
                id: "review-precheck".to_string(),
                kind: AiActivityKind::Review,
                status: AiActivityStatus::Failed,
                summary: "Rust 厳格検証（BlueprintFull）未達のためレビューをスキップ".to_string(),
                detail: Some(safe_err.clone()),
                duration_ms: None,
                badge: Some("検証未達".to_string()),
            });
            return DetachedReviewOutcome {
                session_id: input.session_id.clone(),
                original_run_id: orig_run_id,
                final_proposal: orig,
                replaced: false,
                cancelled: false,
                review_report: None,
                token_usage: usage,
                activities: recorder.finish(),
                summary_message: format!(
                    "Rust 厳格検証を通過していない提案のため、レビュー AI を呼ばず元の提案を維持しました: {safe_err}"
                ),
            };
        }
    };

    if *cancel_rx.borrow() {
        return DetachedReviewOutcome {
            session_id: input.session_id.clone(),
            original_run_id: orig_run_id,
            final_proposal: orig,
            replaced: false,
            cancelled: true,
            review_report: None,
            token_usage: usage,
            activities: recorder.finish(),
            summary_message: "レビューをキャンセルしました（元の提案を維持）。".to_string(),
        };
    }

    let rid = recorder.next_id("review");
    recorder.emit(AiActivityItem {
        id: rid.clone(),
        kind: AiActivityKind::Review,
        status: AiActivityStatus::Running,
        summary: "別 AI レビューを実行中".to_string(),
        detail: None,
        duration_ms: None,
        badge: Some(format!("{}点", best_score.total)),
    });

    let report_text = build_reviewer_input_report(&best_doc, &best_rep, &best_score);
    let review_req = LlmRequest {
        model_name: input.reviewer_model_name.clone(),
        system_instruction: reviewer_system_instruction().to_string(),
        user_prompt: "以下の Rust 計測済み間取りレポートを客観レビューしてください。".to_string(),
        context_json: sanitize_secrets(&report_text, &input.secrets),
        feedback_diagnostics: None,
        attempt: 0,
        conversation_history: Vec::new(),
        thinking_effort: input.thinking_effort,
        tool_mode: AiToolMode::ReviewerReadOnly,
    };

    let mut cancel_opt = Some(cancel_rx);
    let review_resp_opt = tokio::select! {
        res = reviewer_provider.generate(review_req) => Some(res),
        _ = async {
            if let Some(rx) = cancel_opt.as_mut() {
                while !*rx.borrow() {
                    if rx.changed().await.is_err() {
                        std::future::pending::<()>().await;
                    }
                }
            }
        } => None,
    };

    let Some(review_resp_res) = review_resp_opt else {
        return DetachedReviewOutcome {
            session_id: input.session_id.clone(),
            original_run_id: orig_run_id,
            final_proposal: orig,
            replaced: false,
            cancelled: true,
            review_report: None,
            token_usage: usage,
            activities: recorder.finish(),
            summary_message: "レビューをキャンセルしました（元の提案を維持）。".to_string(),
        };
    };

    let review_resp = match review_resp_res {
        Ok(r) => r,
        Err(err) => {
            let safe_err = sanitize_secrets(&err.to_string(), &input.secrets);
            recorder.emit(AiActivityItem {
                id: rid,
                kind: AiActivityKind::Review,
                status: AiActivityStatus::Failed,
                summary: "レビュー AI 通信エラーのため最良案を維持".to_string(),
                detail: Some(safe_err.clone()),
                duration_ms: None,
                badge: Some("最良案維持".to_string()),
            });
            return DetachedReviewOutcome {
                session_id: input.session_id.clone(),
                original_run_id: orig_run_id,
                final_proposal: orig,
                replaced: false,
                cancelled: false,
                review_report: None,
                token_usage: usage,
                activities: recorder.finish(),
                summary_message: format!(
                    "レビュー AI エラーのため元の提案を維持しました: {safe_err}"
                ),
            };
        }
    };
    usage.input_tokens += review_resp.token_usage.input_tokens;
    usage.output_tokens += review_resp.token_usage.output_tokens;

    let raw_review = review_resp
        .tool_calls
        .iter()
        .find(|c| c.name == "review_floorplan")
        .map(|c| c.arguments_json.as_str())
        .or(review_resp.assistant_message.as_deref())
        .unwrap_or("");
    let review_report = match parse_review_report(raw_review) {
        Ok(r) => r,
        Err(err) => {
            let safe_err = sanitize_secrets(&err, &input.secrets);
            recorder.emit(AiActivityItem {
                id: rid,
                kind: AiActivityKind::Review,
                status: AiActivityStatus::Failed,
                summary: "レビュー結果の形式不正のため最良案を維持".to_string(),
                detail: Some(safe_err.clone()),
                duration_ms: None,
                badge: Some("最良案維持".to_string()),
            });
            return DetachedReviewOutcome {
                session_id: input.session_id.clone(),
                original_run_id: orig_run_id,
                final_proposal: orig,
                replaced: false,
                cancelled: false,
                review_report: None,
                token_usage: usage,
                activities: recorder.finish(),
                summary_message: format!(
                    "レビュー結果の JSON パースに失敗したため元の提案を維持しました: {safe_err}"
                ),
            };
        }
    };

    let safe_detail = sanitize_secrets(&format_review_detail(&review_report), &input.secrets);
    recorder.emit(AiActivityItem {
        id: rid,
        kind: AiActivityKind::Review,
        status: AiActivityStatus::Completed,
        summary: match review_report.verdict {
            ReviewVerdict::Approve => format!("レビュー完了: 承認 ({}点)", best_score.total),
            ReviewVerdict::Revise => format!(
                "レビュー完了: 改善指摘 {}件",
                review_report.actionable_issues.len()
            ),
        },
        detail: Some(safe_detail.clone()),
        duration_ms: None,
        badge: Some(match review_report.verdict {
            ReviewVerdict::Approve => "承認".to_string(),
            ReviewVerdict::Revise => "要改善".to_string(),
        }),
    });

    if review_report.verdict == ReviewVerdict::Approve || !has_critical_or_major(&review_report) {
        return DetachedReviewOutcome {
            session_id: input.session_id.clone(),
            original_run_id: orig_run_id,
            final_proposal: orig,
            replaced: false,
            cancelled: false,
            review_report: Some(review_report.clone()),
            token_usage: usage,
            activities: recorder.finish(),
            summary_message: format!(
                "別 AI レビューで承認されました:\n{}",
                sanitize_secrets(&review_report.summary, &input.secrets)
            ),
        };
    }

    if cancel_opt.as_ref().is_some_and(|rx| *rx.borrow()) {
        return DetachedReviewOutcome {
            session_id: input.session_id.clone(),
            original_run_id: orig_run_id,
            final_proposal: orig,
            replaced: false,
            cancelled: true,
            review_report: Some(review_report),
            token_usage: usage,
            activities: recorder.finish(),
            summary_message: "レビュー修正中にキャンセルしました（元の提案を維持）。".to_string(),
        };
    }

    // 設計 AI へ修正パッチを依頼（IncrementalPatchOnly）し、元提案と合成後に BlueprintFull 検証＆非退行チェック
    let (doc_ctx_str, _) = crate::build_sanitized_context(&best_doc, "", &input.secrets);
    let revise_req = LlmRequest {
        model_name: input.designer_model_name.clone(),
        system_instruction: crate::core_v2_system_instruction().to_string(),
        user_prompt: format!(
            "以下のレビュー指摘を反映し、提案中の間取りを改善する最小限の propose_layout_patch を返してください。\n\n{}",
            sanitize_secrets(&report_text, &input.secrets)
        ),
        context_json: doc_ctx_str,
        feedback_diagnostics: Some(safe_detail),
        attempt: 1,
        conversation_history: Vec::new(),
        thinking_effort: input.thinking_effort,
        tool_mode: AiToolMode::IncrementalPatchOnly,
    };

    let rev_resp_opt = tokio::select! {
        res = designer_provider.generate(revise_req) => Some(res),
        _ = async {
            if let Some(rx) = cancel_opt.as_mut() {
                while !*rx.borrow() {
                    if rx.changed().await.is_err() {
                        std::future::pending::<()>().await;
                    }
                }
            }
        } => None,
    };

    let Some(rev_resp_res) = rev_resp_opt else {
        return DetachedReviewOutcome {
            session_id: input.session_id.clone(),
            original_run_id: orig_run_id,
            final_proposal: orig,
            replaced: false,
            cancelled: true,
            review_report: Some(review_report),
            token_usage: usage,
            activities: recorder.finish(),
            summary_message: "レビュー修正中にキャンセルしました（元の提案を維持）。".to_string(),
        };
    };

    let rev_resp = match rev_resp_res {
        Ok(r) => r,
        Err(err) => {
            let safe_err = sanitize_secrets(&err.to_string(), &input.secrets);
            let keep_id = recorder.next_id("review-keep");
            recorder.emit(AiActivityItem {
                id: keep_id,
                kind: AiActivityKind::Review,
                status: AiActivityStatus::Completed,
                summary: "レビュー改善案が検証未達／退行のため最良案を維持".to_string(),
                detail: Some(safe_err),
                duration_ms: None,
                badge: Some("最良案維持".to_string()),
            });
            return DetachedReviewOutcome {
                session_id: input.session_id.clone(),
                original_run_id: orig_run_id,
                final_proposal: orig,
                replaced: false,
                cancelled: false,
                review_report: Some(review_report),
                token_usage: usage,
                activities: recorder.finish(),
                summary_message: "設計 AI の修正取得に失敗したため最良案を維持しました。"
                    .to_string(),
            };
        }
    };
    usage.input_tokens += rev_resp.token_usage.input_tokens;
    usage.output_tokens += rev_resp.token_usage.output_tokens;

    let raw_patch = rev_resp
        .tool_calls
        .iter()
        .find(|c| c.name == "propose_layout_patch")
        .map(|c| c.arguments_json.as_str())
        .or_else(|| {
            if !rev_resp.raw_tool_json.trim().is_empty() {
                Some(rev_resp.raw_tool_json.as_str())
            } else {
                None
            }
        })
        .unwrap_or("");
    let prefilled_patch =
        crate::prefill_missing_patch_defaults(strip_markdown_json_fence(raw_patch), &best_doc);
    let mut patch_args: ProposeLayoutPatchArgs = match serde_json::from_str(&prefilled_patch) {
        Ok(p) => p,
        Err(err) => {
            let safe_err = sanitize_secrets(&err.to_string(), &input.secrets);
            let keep_id = recorder.next_id("review-keep");
            recorder.emit(AiActivityItem {
                id: keep_id,
                kind: AiActivityKind::Review,
                status: AiActivityStatus::Completed,
                summary: "レビュー改善案が検証未達／退行のため最良案を維持".to_string(),
                detail: Some(safe_err),
                duration_ms: None,
                badge: Some("最良案維持".to_string()),
            });
            return DetachedReviewOutcome {
                session_id: input.session_id.clone(),
                original_run_id: orig_run_id,
                final_proposal: orig,
                replaced: false,
                cancelled: false,
                review_report: Some(review_report),
                token_usage: usage,
                activities: recorder.finish(),
                summary_message: "修正パッチの JSON が不正だったため最良案を維持しました。"
                    .to_string(),
            };
        }
    };

    // 手動レビュー修正パッチへの SetLock / UpdateDesignBrief 混入を拒否
    if patch_args.patches.iter().any(|op| {
        matches!(
            op,
            PatchOp::SetLock { .. } | PatchOp::UpdateDesignBrief { .. }
        )
    }) {
        let keep_id = recorder.next_id("review-keep");
        recorder.emit(AiActivityItem {
            id: keep_id,
            kind: AiActivityKind::Review,
            status: AiActivityStatus::Completed,
            summary: "レビュー改善案が検証未達／退行のため最良案を維持".to_string(),
            detail: Some(
                "レビュー修正パッチに許可されない操作（set_lock / update_design_brief）が含まれたため破棄しました。"
                    .to_string(),
            ),
            duration_ms: None,
            badge: Some("最良案維持".to_string()),
        });
        return DetachedReviewOutcome {
            session_id: input.session_id.clone(),
            original_run_id: orig_run_id,
            final_proposal: orig,
            replaced: false,
            cancelled: false,
            review_report: Some(review_report),
            token_usage: usage,
            activities: recorder.finish(),
            summary_message:
                "レビュー修正パッチに許可されない操作が含まれたため最良案を維持しました。"
                    .to_string(),
        };
    }

    // 元提案バッチに改善パッチを安全順序ソートして合成し、新規 idempotency_key で BlueprintFull 検証
    patch_args.patches.sort_by_key(crate::op_priority_bucket);
    let mut combined_ops: Vec<PatchOp> = orig.batch.operations.clone();
    combined_ops.extend(patch_args.patches);
    let combined_batch = PatchBatch {
        idempotency_key: Uuid::new_v4().to_string(),
        source: ChangeSource::AiProposal,
        description: sanitize_secrets(
            &format!("{}（レビュー改善反映）", patch_args.rationale),
            &input.secrets,
        ),
        operations: combined_ops,
    };

    let (_, rev_rep, rev_score) =
        match evaluate_staged_proposal(&input.engine_snapshot, &combined_batch, &cfg) {
            Ok(v) => v,
            Err(err) => {
                let safe_err = sanitize_secrets(&err, &input.secrets);
                let keep_id = recorder.next_id("review-keep");
                recorder.emit(AiActivityItem {
                    id: keep_id,
                    kind: AiActivityKind::Review,
                    status: AiActivityStatus::Completed,
                    summary: "レビュー改善案が検証未達／退行のため最良案を維持".to_string(),
                    detail: Some(safe_err),
                    duration_ms: None,
                    badge: Some("最良案維持".to_string()),
                });
                return DetachedReviewOutcome {
                    session_id: input.session_id.clone(),
                    original_run_id: orig_run_id,
                    final_proposal: orig,
                    replaced: false,
                    cancelled: false,
                    review_report: Some(review_report),
                    token_usage: usage,
                    activities: recorder.finish(),
                    summary_message:
                        "レビュー改善案が BlueprintFull 検証に失敗したため最良案を維持しました。"
                            .to_string(),
                };
            }
        };

    if rev_score.total < best_score.total {
        let keep_id = recorder.next_id("review-keep");
        recorder.emit(AiActivityItem {
            id: keep_id,
            kind: AiActivityKind::Review,
            status: AiActivityStatus::Completed,
            summary: "レビュー改善案が検証未達／退行のため最良案を維持".to_string(),
            detail: Some(format!(
                "スコアが {}点 → {}点 へ退行したため改善案を破棄しました。",
                best_score.total, rev_score.total
            )),
            duration_ms: None,
            badge: Some("最良案維持".to_string()),
        });
        return DetachedReviewOutcome {
            session_id: input.session_id.clone(),
            original_run_id: orig_run_id,
            final_proposal: orig,
            replaced: false,
            cancelled: false,
            review_report: Some(review_report),
            token_usage: usage,
            activities: recorder.finish(),
            summary_message: format!(
                "レビュー改善案が品質退行（{}点 → {}点）したため最良案を維持しました。",
                best_score.total, rev_score.total
            ),
        };
    }

    let new_run_id = make_revised_run_id(&orig_run_id, 1);
    let safe_rat = sanitize_secrets(&combined_batch.description, &input.secrets);
    let adopt_id = recorder.next_id("review-adopt");
    recorder.emit(AiActivityItem {
        id: adopt_id,
        kind: AiActivityKind::Review,
        status: AiActivityStatus::Completed,
        summary: format!(
            "レビュー改善案を採用 ({}点 → {}点)",
            best_score.total, rev_score.total
        ),
        detail: None,
        duration_ms: None,
        badge: Some("改善採用".to_string()),
    });

    DetachedReviewOutcome {
        session_id: input.session_id.clone(),
        original_run_id: orig_run_id,
        final_proposal: PendingProposal {
            run_id: new_run_id,
            base_revision: orig.base_revision,
            batch: combined_batch,
            rationale: safe_rat,
            report: rev_rep,
        },
        replaced: true,
        cancelled: false,
        review_report: Some(review_report),
        token_usage: usage,
        activities: recorder.finish(),
        summary_message: format!(
            "別 AI レビュー指摘を反映した改善案を採用しました（{}点 → {}点）。",
            best_score.total, rev_score.total
        ),
    }
}
