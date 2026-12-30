use std::collections::BTreeSet;
use std::sync::Arc;

use hap_engine::{ChangeSource, PatchBatch, PatchEngine, PatchOp};
use hap_model::{
    AiActivityItem, AiActivityKind, AiActivityStatus, DesignBrief, DesignPrincipleAxis,
    OpeningKind, ProjectDocument, RoomKind,
};
use hap_validator::geometry::{abs_double_area, is_valid_simple_polygon};
use hap_validator::{
    PlanQualityScore, Severity, ValidationConfig, ValidationProfile, ValidationReport,
    compute_circulation_hops, compute_exterior_wall_support_ratio_percent, score_floorplan_quality,
};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::blueprint::CompileFloorplanBlueprintArgs;
use crate::blueprint_compiler::compile_floorplan_blueprint;
use crate::budget::AreaBudgetReport;
use crate::floorplan_preview::{build_floorplan_legend_text, render_floorplan_preview_bundle};
use crate::zoning::ZoningPlan;
use crate::{
    AiProviderError, AiToolMode, LlmProvider, LlmRequest, LlmResponse, PendingProposal,
    ProposeLayoutPatchArgs, ThinkingEffort, TokenUsage, sanitize_secrets,
    strip_markdown_json_fence,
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

/// 必須要望（`must_haves`）充足チェック項目（Rust 確証 vs AI 未検証を明確に分離）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RequirementCheckItem {
    pub requirement: String,
    pub verified_by_rust: bool,
    pub satisfied: Option<bool>,
    pub evidence: String,
}

/// レビュー AI 向け Read-Only システム指示。
pub fn reviewer_system_instruction() -> &'static str {
    concat!(
        "You are an independent architectural floorplan reviewer (READ-ONLY).\n",
        "- Call the `review_floorplan` tool EXACTLY once.\n",
        "- You MUST NOT propose patches or blueprints directly.\n",
        "- Base ALL findings strictly on the Rust-measured ASCII grids (with D=Door, W=Window, UP=StairUp, DN=StairDown, and road edges), room dimensions/aspect ratios/max_inscribed rectangles, areas (tatami), hallway/storage ratios, circulation hops, quality score, Must-Haves Checklist, and DesignBrief provided.\n",
        "- When PNG floorplan preview images are attached, cross-check the visual layout (spatial proportions, circulation, daylighting, stairs, fixtures) against the Rust-measured metrics using the 1:1 `PNG Image Legend` mapping ASCII codes inside the PNG to Japanese room names.\n",
        "- Any unsatisfied `must_haves` requirement (whether verified_by_rust=true with satisfied=false, OR verified_by_rust=false and missing from the plan) MUST be reported as `critical` severity.\n",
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

/// 軸平行ポリゴンに対して、頂点のユニーク座標分割グリッド＋ヒストグラム法で最大内接矩形 (w_mm, d_mm) を返す。
fn compute_max_inscribed_rect_mm(poly: &[hap_model::Point2]) -> Option<(i64, i64)> {
    if poly.len() < 4 || !is_valid_simple_polygon(poly) {
        return None;
    }
    let mut xs: Vec<i64> = poly.iter().map(|p| p.x.0).collect();
    let mut ys: Vec<i64> = poly.iter().map(|p| p.y.0).collect();
    xs.sort_unstable();
    xs.dedup();
    ys.sort_unstable();
    ys.dedup();
    if xs.len() < 2 || ys.len() < 2 {
        return None;
    }
    let cols = xs.len() - 1;
    let rows = ys.len() - 1;
    let widths: Vec<i64> = xs.windows(2).map(|w| w[1] - w[0]).collect();
    let heights: Vec<i64> = ys.windows(2).map(|w| w[1] - w[0]).collect();

    let mut inside = vec![false; cols * rows];
    for r in 0..rows {
        let cy = ys[r] + heights[r] / 2;
        for c in 0..cols {
            let cx = xs[c] + widths[c] / 2;
            inside[r * cols + c] = point_in_poly_even_odd(cx, cy, poly);
        }
    }

    let mut best_area: i128 = 0;
    let mut best_wh: Option<(i64, i64)> = None;
    let mut col_h = vec![0_i64; cols];
    for r in 0..rows {
        for c in 0..cols {
            if inside[r * cols + c] {
                col_h[c] += heights[r];
            } else {
                col_h[c] = 0;
            }
        }
        // 各連続区間 [c0..=c1] の最大面積矩形を評価
        for c0 in 0..cols {
            let mut min_h = col_h[c0];
            if min_h <= 0 {
                continue;
            }
            let mut span_w = 0_i64;
            for c1 in c0..cols {
                min_h = min_h.min(col_h[c1]);
                if min_h <= 0 {
                    break;
                }
                span_w += widths[c1];
                let area = span_w as i128 * min_h as i128;
                if area > best_area {
                    best_area = area;
                    best_wh = Some((span_w, min_h));
                }
            }
        }
    }
    best_wh
}

fn polygon_bbox_wh(poly: &[hap_model::Point2]) -> Option<(i64, i64)> {
    let min_x = poly.iter().map(|p| p.x.0).min()?;
    let max_x = poly.iter().map(|p| p.x.0).max()?;
    let min_y = poly.iter().map(|p| p.y.0).min()?;
    let max_y = poly.iter().map(|p| p.y.0).max()?;
    if max_x <= min_x || max_y <= min_y {
        return None;
    }
    Some((max_x - min_x, max_y - min_y))
}

fn road_side_labels(doc: &ProjectDocument) -> BTreeSet<&'static str> {
    let mut sides = BTreeSet::new();
    let b = &doc.site.boundary;
    if b.len() < 3 {
        return sides;
    }
    let mut cx = 0_i128;
    let mut cy = 0_i128;
    for p in b {
        cx += p.x.0 as i128;
        cy += p.y.0 as i128;
    }
    let n = b.len() as i128;
    let cx = cx / n;
    let cy = cy / n;
    for edge in &doc.site.road_edges {
        if let (Some(a), Some(c)) = (
            b.get(edge.edge_index),
            b.get((edge.edge_index + 1) % b.len()),
        ) {
            let mx = (a.x.0 as i128 + c.x.0 as i128) / 2;
            let my = (a.y.0 as i128 + c.y.0 as i128) / 2;
            let dx = mx - cx;
            let dy = my - cy;
            if dx.abs() >= dy.abs() {
                sides.insert(if dx >= 0 { "E" } else { "W" });
            } else {
                sides.insert(if dy >= 0 { "N" } else { "S" });
            }
        }
    }
    sides
}

fn opening_marker(kind: OpeningKind) -> char {
    match kind {
        OpeningKind::HingedDoor | OpeningKind::SlidingDoor | OpeningKind::DoubleDoor => 'D',
        OpeningKind::Window | OpeningKind::FixedWindow => 'W',
    }
}

fn render_doc_floor_ascii(doc: &ProjectDocument, floor: &hap_model::Floor) -> String {
    let pitch = doc.building.module_grid.pitch_mm().0.max(1);
    let incoming_stairs: Vec<&hap_model::Stair> = doc
        .building
        .floors
        .iter()
        .filter(|f| f.id != floor.id)
        .flat_map(|f| f.stairs.iter())
        .filter(|s| s.to_floor == floor.id)
        .collect();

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
    for s in floor.stairs.iter().chain(incoming_stairs.iter().copied()) {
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
            if floor
                .stairs
                .iter()
                .any(|s| point_in_poly_even_odd(cx, cy, &s.footprint))
            {
                cells[y * cols + x] = Some("UP");
            } else if incoming_stairs
                .iter()
                .any(|s| point_in_poly_even_odd(cx, cy, &s.footprint))
            {
                cells[y * cols + x] = Some("DN");
            } else if let Some((idx, _)) = floor
                .rooms
                .iter()
                .enumerate()
                .find(|(_, r)| point_in_poly_even_odd(cx, cy, &r.polygon))
            {
                cells[y * cols + x] = Some(labels[idx].as_str());
            }
        }
    }

    // 建具中心位置に対応する壁境界（水平・垂直）を D / W マーカー化
    let mut h_edges: Vec<Vec<char>> = vec![vec!['-'; cols]; rows + 1];
    let mut v_edges: Vec<Vec<char>> = vec![vec!['|'; cols + 1]; rows];
    for op in &floor.openings {
        let Some(wall) = floor.walls.iter().find(|w| w.id == op.wall_id) else {
            continue;
        };
        let dx = (wall.end.x.0 - wall.start.x.0) as f64;
        let dy = (wall.end.y.0 - wall.start.y.0) as f64;
        let len = (dx * dx + dy * dy).sqrt();
        if len <= 1.0 {
            continue;
        }
        let mid_dist = op.offset_from_start.0 as f64 + op.width.0 as f64 / 2.0;
        let t = (mid_dist / len).clamp(0.0, 1.0);
        let mx = wall.start.x.0 as f64 + dx * t;
        let my = wall.start.y.0 as f64 + dy * t;
        let marker = opening_marker(op.kind);
        if dx.abs() >= dy.abs() {
            // 水平壁
            let col = (((mx - min_x as f64) / pitch as f64).floor() as isize)
                .clamp(0, cols.saturating_sub(1) as isize) as usize;
            let row_edge = (((my - min_y as f64) / pitch as f64).round() as isize)
                .clamp(0, rows as isize) as usize;
            h_edges[row_edge][col] = marker;
        } else {
            // 垂直壁
            let col_edge = (((mx - min_x as f64) / pitch as f64).round() as isize)
                .clamp(0, cols as isize) as usize;
            let row = (((my - min_y as f64) / pitch as f64).floor() as isize)
                .clamp(0, rows.saturating_sub(1) as isize) as usize;
            v_edges[row][col_edge] = marker;
        }
    }

    let roads = road_side_labels(doc);
    let side_hdr = |s: &str| {
        if roads.contains(s) {
            format!("{s} (Road)")
        } else {
            s.to_string()
        }
    };

    let mut out = String::new();
    out.push_str(&format!(
        "[{} ASCII Grid (cell={pitch}mm, {cols}x{rows})]\n",
        floor.name
    ));
    let road_order: Vec<&str> = ["N", "E", "S", "W"]
        .into_iter()
        .filter(|s| roads.contains(s))
        .collect();
    if !road_order.is_empty() {
        out.push_str(&format!("Road Sides: {}\n", road_order.join(", ")));
    }
    out.push_str(&format!("        {}\n", side_hdr("N")));
    out.push_str("    ");
    for x in 0..cols {
        out.push_str(&format!(" {x:>2}"));
    }
    out.push('\n');

    let push_h_border = |out: &mut String, row_edge: usize| {
        out.push_str("    +");
        for &ch in h_edges[row_edge].iter().take(cols) {
            if ch == 'D' || ch == 'W' {
                out.push(ch);
                out.push(ch);
            } else {
                // 内壁/外壁ともに視認できるよう境界線
                out.push_str("--");
            }
            out.push('+');
        }
        out.push('\n');
    };

    push_h_border(&mut out, rows);
    for y in (0..rows).rev() {
        let left_lbl = if y == rows / 2 {
            side_hdr("W")
        } else {
            String::new()
        };
        if left_lbl.is_empty() {
            out.push_str(&format!(" {y:>2} "));
        } else {
            out.push_str(&format!("{left_lbl} {y:>2} "));
        }
        for x in 0..cols {
            let vch = v_edges[y][x];
            let show_v = vch == 'D'
                || vch == 'W'
                || x == 0
                || cells[y * cols + x] != cells[y * cols + (x - 1)];
            out.push(if show_v { vch } else { ' ' });
            let tok = cells[y * cols + x].unwrap_or(".");
            let short: String = tok.chars().take(2).collect();
            out.push_str(&format!("{short:>2}"));
        }
        let end_v = v_edges[y][cols];
        out.push(end_v);
        if y == rows / 2 {
            out.push_str(&format!(" {}", side_hdr("E")));
        }
        out.push('\n');
        push_h_border(&mut out, y);
    }
    out.push_str(&format!("        {}\n", side_hdr("S")));
    out.push_str("Legend: D=Door, W=Window, UP=StairUp, DN=StairDown\n");
    out
}

fn extract_number_before(text: &str, units: &[&str]) -> Option<f64> {
    for unit in units {
        if let Some(idx) = text.find(unit) {
            let prefix = &text[..idx];
            let num_chars: String = prefix
                .chars()
                .rev()
                .skip_while(|c| c.is_whitespace())
                .take_while(|c| c.is_ascii_digit() || *c == '.')
                .collect::<String>()
                .chars()
                .rev()
                .collect();
            if let Ok(v) = num_chars.parse::<f64>() {
                return Some(v);
            }
        }
    }
    None
}

/// `DesignBrief.must_haves` の充足状態を Rust 確証 vs AI 未検証に厳密分離して評価する。
/// 否定語を含む文および曖昧表現は誤爆防止のため必ず `verified_by_rust = false, satisfied = None` とする。
pub fn evaluate_must_have_checks(doc: &ProjectDocument) -> Vec<RequirementCheckItem> {
    let Some(brief) = &doc.design_brief else {
        return Vec::new();
    };
    const NEGATION_TOKENS: &[&str] = &[
        "不要",
        "なし",
        "無し",
        "避け",
        "いらない",
        "置かない",
        "作らない",
        "設けない",
        "禁止",
    ];
    const UPPER_BOUND_TOKENS: &[&str] = &["以下", "以内", "未満", "最大", "抑え"];
    const NON_FLOOR_AREA_TOKENS: &[&str] = &[
        "敷地",
        "土地",
        "庭",
        "駐車場",
        "駐車",
        "ガレージ",
        "バルコニー",
        "ベランダ",
    ];
    let total_m2: f64 = doc
        .building
        .floors
        .iter()
        .flat_map(|f| f.rooms.iter())
        .filter(|r| !r.is_void && r.kind != RoomKind::Void && r.kind != RoomKind::Balcony)
        .filter(|r| is_valid_simple_polygon(&r.polygon))
        .map(|r| abs_double_area(&r.polygon) as f64 / 2_000_000.0)
        .sum();
    let total_tsubo = total_m2 / 3.305785;

    let has_room_matching = |pred: &dyn Fn(&hap_model::Floor, &hap_model::Room) -> bool| -> bool {
        doc.building
            .floors
            .iter()
            .any(|f| f.rooms.iter().any(|r| pred(f, r)))
    };

    brief
        .must_haves
        .iter()
        .map(|req| {
            let trimmed = req.trim();
            if NEGATION_TOKENS.iter().any(|tok| trimmed.contains(tok)) {
                return RequirementCheckItem {
                    requirement: trimmed.to_string(),
                    verified_by_rust: false,
                    satisfied: None,
                    evidence: "否定表現を含むためAIレビュー判定対象".to_string(),
                };
            }

            let lower = trimmed.to_ascii_lowercase();

            // 1. 部屋面積数値目標（例: LDK 16畳以上 / 主寝室8畳以上）
            if let Some(target_tatami) = extract_number_before(trimmed, &["畳", "帖"]) {
                if UPPER_BOUND_TOKENS.iter().any(|tok| trimmed.contains(tok)) {
                    return RequirementCheckItem {
                        requirement: trimmed.to_string(),
                        verified_by_rust: false,
                        satisfied: None,
                        evidence: "上限・条件表現を含むためAIレビュー判定対象".to_string(),
                    };
                }
                let target_kind = if lower.contains("ldk") || trimmed.contains("リビング") {
                    Some(RoomKind::Living)
                } else if trimmed.contains("主寝室") || trimmed.contains("寝室") {
                    Some(RoomKind::Bedroom)
                } else {
                    None
                };
                if let Some(kind) = target_kind {
                    let best = doc
                        .building
                        .floors
                        .iter()
                        .flat_map(|f| f.rooms.iter())
                        .filter(|r| r.kind == kind && is_valid_simple_polygon(&r.polygon))
                        .map(|r| abs_double_area(&r.polygon) as f64 / 2_000_000.0 / 1.6562)
                        .fold(0.0_f64, f64::max);
                    let ok = best + 0.05 >= target_tatami;
                    return RequirementCheckItem {
                        requirement: trimmed.to_string(),
                        verified_by_rust: true,
                        satisfied: Some(ok),
                        evidence: format!("実測最大 {best:.1}畳 (目標 {target_tatami:.1}畳)"),
                    };
                }
            }

            // 2. 延床坪数目標（敷地・土地等および上限表現は誤爆防止のため AI 判定へ倒す）
            if let Some(target_tsubo) = extract_number_before(trimmed, &["坪"]) {
                if NON_FLOOR_AREA_TOKENS
                    .iter()
                    .any(|tok| trimmed.contains(tok))
                    || UPPER_BOUND_TOKENS.iter().any(|tok| trimmed.contains(tok))
                {
                    return RequirementCheckItem {
                        requirement: trimmed.to_string(),
                        verified_by_rust: false,
                        satisfied: None,
                        evidence: "敷地・上限等の条件付き坪数表現のためAIレビュー判定対象"
                            .to_string(),
                    };
                }
                let ok = if trimmed.contains("以上") {
                    total_tsubo + 0.05 >= target_tsubo
                } else {
                    (total_tsubo - target_tsubo).abs() <= 2.0
                };
                return RequirementCheckItem {
                    requirement: trimmed.to_string(),
                    verified_by_rust: true,
                    satisfied: Some(ok),
                    evidence: format!("実測延床 {total_tsubo:.1}坪 (目安 {target_tsubo:.1}坪)"),
                };
            }

            // 3. 階数目標
            if trimmed.contains("平屋") {
                let ok = doc.building.floors.len() == 1;
                return RequirementCheckItem {
                    requirement: trimmed.to_string(),
                    verified_by_rust: true,
                    satisfied: Some(ok),
                    evidence: format!("階数 {}階", doc.building.floors.len()),
                };
            }
            if trimmed.contains("2階建") {
                let ok = doc.building.floors.len() == 2;
                return RequirementCheckItem {
                    requirement: trimmed.to_string(),
                    verified_by_rust: true,
                    satisfied: Some(ok),
                    evidence: format!("階数 {}階", doc.building.floors.len()),
                };
            }
            if trimmed.contains("3階建") {
                let ok = doc.building.floors.len() == 3;
                return RequirementCheckItem {
                    requirement: trimmed.to_string(),
                    verified_by_rust: true,
                    satisfied: Some(ok),
                    evidence: format!("階数 {}階", doc.building.floors.len()),
                };
            }

            // 4. 明確な部屋/設備存在パターン
            let presence_rules: &[(&[&str], &str)] = &[
                (&["2階トイレ", "2fトイレ"], "2Fトイレ"),
                (&["パントリー", "食品庫", "食料庫"], "パントリー"),
                (
                    &["シューズクローク", "scl", "土間収納", "玄関収納"],
                    "シューズクローク",
                ),
                (
                    &["ウォークインクローゼット", "wic"],
                    "ウォークインクローゼット",
                ),
                (
                    &["ファミリークローゼット", "ファミクロ"],
                    "ファミリークローゼット",
                ),
                (&["和室", "畳コーナー"], "和室"),
                (&["書斎", "ワークスペース", "テレワーク"], "書斎"),
                (&["バルコニー", "ベランダ"], "バルコニー"),
                (&["吹抜", "吹き抜け"], "吹抜"),
                (&["ランドリー", "脱衣室"], "ランドリー/脱衣室"),
            ];
            for (keys, label) in presence_rules {
                if keys
                    .iter()
                    .any(|k| lower.contains(k) || trimmed.contains(k))
                {
                    let ok = if *label == "2Fトイレ" {
                        has_room_matching(&|f, r| f.floor_index == 2 && r.kind == RoomKind::Toilet)
                    } else if *label == "バルコニー" {
                        has_room_matching(&|_, r| {
                            r.kind == RoomKind::Balcony
                                || r.name.contains("バルコニー")
                                || r.name.contains("ベランダ")
                        })
                    } else if *label == "吹抜" {
                        has_room_matching(&|_, r| {
                            r.is_void || r.kind == RoomKind::Void || r.name.contains("吹")
                        })
                    } else {
                        has_room_matching(&|_, r| {
                            let rn = r.name.to_ascii_lowercase();
                            keys.iter().any(|k| rn.contains(k) || r.name.contains(k))
                        })
                    };
                    return RequirementCheckItem {
                        requirement: trimmed.to_string(),
                        verified_by_rust: true,
                        satisfied: Some(ok),
                        evidence: if ok {
                            format!("{label}あり")
                        } else {
                            format!("{label}未配置")
                        },
                    };
                }
            }

            RequirementCheckItem {
                requirement: trimmed.to_string(),
                verified_by_rust: false,
                satisfied: None,
                evidence: "AIレビュー判定対象".to_string(),
            }
        })
        .collect()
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
            let dims_info = match (
                polygon_bbox_wh(&r.polygon),
                compute_max_inscribed_rect_mm(&r.polygon),
            ) {
                (Some((w, d)), Some((iw, id))) => {
                    let long = w.max(d) as f64;
                    let short = w.min(d).max(1) as f64;
                    format!(
                        ", {w}×{d}mm, aspect={:.2}, max_inscribed={iw}×{id}mm",
                        long / short
                    )
                }
                (Some((w, d)), None) => {
                    let long = w.max(d) as f64;
                    let short = w.min(d).max(1) as f64;
                    format!(", {w}×{d}mm, aspect={:.2}", long / short)
                }
                _ => String::new(),
            };
            out.push_str(&format!(
                "  - {} ({:?}): {:.1}畳 ({:.2}m²{dims_info})\n",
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

    let checks = evaluate_must_have_checks(doc);
    if !checks.is_empty() {
        out.push_str("\nMust-Haves Checklist:\n");
        for item in &checks {
            let status = match (item.verified_by_rust, item.satisfied) {
                (true, Some(true)) => "[RUST:OK]",
                (true, Some(false)) => "[RUST:MISSING]",
                _ => "[AI:CHECK]",
            };
            out.push_str(&format!(
                "  - {status} {} ({})\n",
                item.requirement, item.evidence
            ));
        }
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

    // Stair specs summary (Slice B-2)
    let mut stair_lines = Vec::new();
    for floor in &doc.building.floors {
        for s in &floor.stairs {
            let g = hap_validator::geometry::compute_stair_geometry(s);
            let winder_info = match g.min_winder_tread_at_300mm {
                Some(w) => format!(", winder300={w}mm"),
                None => String::new(),
            };
            stair_lines.push(format!(
                "  - {} stair {:?}/{:?}: width={}mm, steps={}, riser={}mm, tread={}mm, entry={:?}, exit={:?}{winder_info}",
                floor.name,
                s.kind,
                s.corner_style,
                s.width.0,
                s.step_count,
                s.riser_height.0,
                s.tread_depth.0,
                g.resolved_entry_side,
                g.resolved_exit_side
            ));
        }
    }
    if !stair_lines.is_empty() {
        out.push_str("\nStair Specifications:\n");
        for line in stair_lines {
            out.push_str(&line);
            out.push('\n');
        }
    }

    // Lifestyle circulation goals summary (Slice B-2)
    let circ = hap_validator::analyze_building_circulation(doc);
    if !circ.lifestyle_goal_results.is_empty() {
        out.push_str("\nLifestyle Circulation Goals:\n");
        for gr in &circ.lifestyle_goal_results {
            out.push_str(&format!(
                "  - [{:?}] {}: {}\n",
                gr.status, gr.name, gr.detail
            ));
        }
    }

    // PNG preview 1:1 ASCII-to-Japanese legend (Slice C)
    let legend_text = build_floorplan_legend_text(doc);
    if !legend_text.is_empty() {
        out.push('\n');
        out.push_str(&legend_text);
    }
    out
}

/// 画像対応宣言プロバイダでもモデル側が画像入力を拒否した（HTTP 400/422 vision/image 等）か判定する。
fn is_multimodal_rejection_error(err: &AiProviderError) -> bool {
    let AiProviderError::Other(msg) = err else {
        return false;
    };
    let lower = msg.to_ascii_lowercase();
    let is_client_err = lower.contains("http 400") || lower.contains("http 422");
    if !is_client_err {
        return false;
    }
    const KEYWORDS: &[&str] = &[
        "image",
        "vision",
        "multimodal",
        "inlinedata",
        "inline_data",
        "image_url",
        "media_type",
        "expected a string",
        "unsupported content",
    ];
    KEYWORDS.iter().any(|kw| lower.contains(kw))
}

async fn await_generate_or_cancel(
    provider: &dyn LlmProvider,
    req: LlmRequest,
    cancel_rx: &mut Option<tokio::sync::watch::Receiver<bool>>,
) -> Option<Result<LlmResponse, AiProviderError>> {
    tokio::select! {
        res = provider.generate(req) => Some(res),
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
    }
}

/// VLM PNG 添付＋非対応プロバイダ/HTTP 400 拒否時の自動テキストフォールバック付きレビュー送信。
#[allow(clippy::too_many_arguments)]
async fn send_review_request_with_vlm_fallback(
    provider: &dyn LlmProvider,
    doc: &ProjectDocument,
    mut review_req: LlmRequest,
    activity_id_prefix: &str,
    secrets: &[String],
    vlm_disabled: &mut bool,
    cancel_rx: &mut Option<tokio::sync::watch::Receiver<bool>>,
    emit_activity: &mut impl FnMut(AiActivityItem),
) -> Option<Result<LlmResponse, AiProviderError>> {
    if !*vlm_disabled && provider.supports_image_attachments() {
        let preview = render_floorplan_preview_bundle(doc);
        let attachments = preview.to_image_attachments();
        if !attachments.is_empty() {
            let count = attachments.len();
            emit_activity(AiActivityItem {
                id: format!("{activity_id_prefix}-vlm"),
                kind: AiActivityKind::Review,
                status: AiActivityStatus::Completed,
                summary: format!("VLM画像レビュー (PNG {count}枚)"),
                detail: Some(
                    "ASCII 短縮記号付き 2D 平面図 PNG と凡例テキストを添付してレビューを実行します。"
                        .to_string(),
                ),
                duration_ms: None,
                badge: Some(format!("PNG {count}枚")),
            });
            review_req.image_attachments = attachments;
        }
    } else if !*vlm_disabled {
        emit_activity(AiActivityItem {
            id: format!("{activity_id_prefix}-vlm-skip"),
            kind: AiActivityKind::Review,
            status: AiActivityStatus::Completed,
            summary: "テキスト＋リッチASCIIレビュー（画像非対応モデル）".to_string(),
            detail: None,
            duration_ms: None,
            badge: Some("ASCII".to_string()),
        });
    }

    let had_images = !review_req.image_attachments.is_empty();
    let first_res = await_generate_or_cancel(provider, review_req.clone(), cancel_rx).await?;
    match first_res {
        Err(ref err) if had_images && is_multimodal_rejection_error(err) => {
            if cancel_rx.as_ref().is_some_and(|rx| *rx.borrow()) {
                return None;
            }
            *vlm_disabled = true;
            let safe_err = sanitize_secrets(&err.to_string(), secrets);
            emit_activity(AiActivityItem {
                id: format!("{activity_id_prefix}-vlm-fallback"),
                kind: AiActivityKind::Review,
                status: AiActivityStatus::Completed,
                summary: "画像非対応モデルのためテキスト＋リッチASCIIへ自動フォールバック"
                    .to_string(),
                detail: Some(safe_err),
                duration_ms: None,
                badge: Some("フォールバック".to_string()),
            });
            review_req.image_attachments.clear();
            await_generate_or_cancel(provider, review_req, cancel_rx).await
        }
        other => Some(other),
    }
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
    let baseline_score = best_proposal
        .baseline_score_total
        .unwrap_or(best_score.total);
    best_proposal.baseline_score_total = Some(baseline_score);
    let mut last_blueprint = ctx.last_blueprint.clone();
    let mut all_secrets: Vec<String> = ctx.secrets.to_vec();
    for s in &ctx.reviewer.secrets {
        if !all_secrets.contains(s) {
            all_secrets.push(s.clone());
        }
    }
    let all_secrets = all_secrets.as_slice();
    let max_rounds = ctx.reviewer.max_rounds.clamp(1, 2);
    let mut vlm_disabled = false;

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
            allow_web_search_tool: false,
            allow_web_fetch_tool: false,
            enable_native_web_search: false,
            image_attachments: Vec::new(),
        };
        tool_calls.push("review_floorplan".to_string());
        let review_resp_opt = send_review_request_with_vlm_fallback(
            ctx.reviewer.provider.as_ref(),
            &best_doc,
            review_req,
            &rid,
            all_secrets,
            &mut vlm_disabled,
            cancel_rx,
            emit_activity,
        )
        .await;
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

        // 設計 AI へ改善指摘を渡して修正 Blueprint を生成（JSON不正/コンパイル失敗時は最大 1 回自己修正リトライ）
        let mut retry_feedback = format!(
            "Independent review requested revisions:\n{}\nRevise your previous blueprint to address these issues while keeping all validation rules passing.",
            format_review_detail(&review_report)
        );
        let mut adopted_this_round = false;
        let mut last_failure_detail: Option<String> = None;
        for rev_attempt in 0..=1u8 {
            if cancel_rx.as_ref().is_some_and(|rx| *rx.borrow()) {
                return AutoReviewResult {
                    proposal: best_proposal,
                    token_usage: usage,
                    tool_calls,
                    validation_reports,
                    cancelled: true,
                };
            }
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
                feedback_diagnostics: Some(sanitize_secrets(&retry_feedback, all_secrets)),
                attempt: round + rev_attempt,
                conversation_history: Vec::new(),
                thinking_effort: ctx.thinking_effort,
                tool_mode: AiToolMode::Stage3Blueprint,
                allow_web_search_tool: false,
                allow_web_fetch_tool: false,
                enable_native_web_search: false,
                image_attachments: Vec::new(),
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
                    last_failure_detail = Some(
                        "設計 AI の修正応答取得に失敗したため最良案を保持しました。".to_string(),
                    );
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
            let parsed_bp: CompileFloorplanBlueprintArgs = match serde_json::from_str(
                strip_markdown_json_fence(raw_bp),
            ) {
                Ok(b) => b,
                Err(err) => {
                    let safe_err = sanitize_secrets(&err.to_string(), all_secrets);
                    last_failure_detail = Some(format!(
                        "修正 Blueprint の JSON 形式が不正だったため最良案を保持しました: {safe_err}"
                    ));
                    retry_feedback = format!(
                        "Previous compile_floorplan_blueprint JSON failed to parse: {safe_err}\nFix the JSON and call compile_floorplan_blueprint again."
                    );
                    continue;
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
                    let safe_err = sanitize_secrets(
                        &format!("修正 Blueprint が BlueprintFull 検証に失敗: {err}"),
                        all_secrets,
                    );
                    last_failure_detail = Some(safe_err.clone());
                    retry_feedback = format!(
                        "Blueprint compilation failed (attempt {}): {safe_err}\nFix and call compile_floorplan_blueprint again.",
                        rev_attempt + 1
                    );
                    continue;
                }
            };

            let mut rev_batch = compiled.batch;
            let new_idempotency = Uuid::new_v4().to_string();
            rev_batch.idempotency_key = new_idempotency;
            let (rev_doc, rev_rep, rev_score) = match evaluate_staged_proposal(
                ctx.base_engine,
                &rev_batch,
                &cfg,
            ) {
                Ok(v) => v,
                Err(err) => {
                    let safe_err = sanitize_secrets(&err, all_secrets);
                    last_failure_detail = Some(safe_err.clone());
                    retry_feedback = format!(
                        "BlueprintFull validation failed: {safe_err}\nFix and call compile_floorplan_blueprint again."
                    );
                    continue;
                }
            };

            if rev_score.total + 3 < baseline_score {
                last_failure_detail = Some(format!(
                    "スコアが {}点 → {}点（初回基準 {}点比 -3点超過）へ退行したため改善案を破棄し、最良案を維持しました。",
                    best_score.total, rev_score.total, baseline_score
                ));
                break;
            }

            let delta = rev_score.total as i32 - best_score.total as i32;
            validation_reports.push(rev_rep.clone());
            let new_run_id = make_revised_run_id(&orig_run_id, round);
            let safe_rat = sanitize_secrets(&rev_batch.description, all_secrets);
            emit_activity(AiActivityItem {
                id: format!("review-adopt-r{round}"),
                kind: AiActivityKind::Review,
                status: AiActivityStatus::Completed,
                summary: format!(
                    "レビュー改善案を採用 ({}点 → {}点, {:+})",
                    best_score.total, rev_score.total, delta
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
                designer_profile_id: best_proposal.designer_profile_id.clone(),
                baseline_score_total: Some(baseline_score),
                source_blueprint: Some(parsed_bp.clone()),
                source_budget: best_proposal.source_budget.clone(),
                source_zoning: best_proposal.source_zoning.clone(),
                preview_only: best_proposal.preview_only,
                requirements_version: best_proposal.requirements_version,
            };
            best_doc = rev_doc;
            best_rep = rev_rep;
            best_score = rev_score;
            last_blueprint = parsed_bp;
            adopted_this_round = true;
            break;
        }
        if !adopted_this_round {
            emit_activity(AiActivityItem {
                id: format!("review-keep-r{round}"),
                kind: AiActivityKind::Review,
                status: AiActivityStatus::Completed,
                summary: "レビュー改善案が検証未達／退行のため最良案を維持".to_string(),
                detail: last_failure_detail,
                duration_ms: None,
                badge: Some("最良案維持".to_string()),
            });
            break;
        }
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
        allow_web_search_tool: false,
        allow_web_fetch_tool: false,
        enable_native_web_search: false,
        image_attachments: Vec::new(),
    };

    let mut cancel_opt = Some(cancel_rx);
    let mut vlm_disabled = false;
    let review_resp_opt = send_review_request_with_vlm_fallback(
        reviewer_provider,
        &best_doc,
        review_req,
        &rid,
        &input.secrets,
        &mut vlm_disabled,
        &mut cancel_opt,
        &mut |item| recorder.emit(item),
    )
    .await;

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

    // 手動レビューで source_blueprint がありいずれの階・要素もロックされていない場合は Stage3Blueprint 再コンパイル（最大1回リトライ）
    let baseline_score = orig.baseline_score_total.unwrap_or(best_score.total);
    let doc_for_lock = input.engine_snapshot.document();
    let any_floor_locked = doc_for_lock
        .building
        .floors
        .iter()
        .any(|f| crate::floor_has_any_locked_element(doc_for_lock, f));
    if let Some(prev_bp) = orig.source_blueprint.clone()
        && !any_floor_locked
    {
        let mut retry_feedback = format!(
            "Independent review requested revisions:\n{}\nRevise your previous blueprint to address these issues while keeping all validation rules passing.",
            safe_detail
        );
        let mut last_err_msg = String::new();
        for rev_attempt in 0..=1u8 {
            let stage3_ctx = serde_json::json!({
                "area_budget": orig.source_budget,
                "zoning_plan": orig.source_zoning,
                "previous_blueprint": prev_bp,
                "current_quality_score": best_score,
            });
            let revise_req = LlmRequest {
                model_name: input.designer_model_name.clone(),
                system_instruction: crate::stage_pipeline_system_instruction().to_string(),
                user_prompt: "レビュー指摘を反映して直前 Blueprint を部分修正し、compile_floorplan_blueprint を呼び出してください。".to_string(),
                context_json: sanitize_secrets(&stage3_ctx.to_string(), &input.secrets),
                feedback_diagnostics: Some(sanitize_secrets(&retry_feedback, &input.secrets)),
                attempt: rev_attempt,
                conversation_history: Vec::new(),
                thinking_effort: input.thinking_effort,
                tool_mode: AiToolMode::Stage3Blueprint,
                allow_web_search_tool: false,
                allow_web_fetch_tool: false,
                enable_native_web_search: false,
                image_attachments: Vec::new(),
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
                    } else {
                        std::future::pending::<()>().await;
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
                    summary_message: "レビュー修正中にキャンセルしました（元の提案を維持）。"
                        .to_string(),
                };
            };
            let rev_resp = match rev_resp_res {
                Ok(r) => r,
                Err(err) => {
                    last_err_msg = sanitize_secrets(&err.to_string(), &input.secrets);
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
            let parsed_bp: CompileFloorplanBlueprintArgs = match serde_json::from_str(
                strip_markdown_json_fence(raw_bp),
            ) {
                Ok(b) => b,
                Err(err) => {
                    last_err_msg = sanitize_secrets(&err.to_string(), &input.secrets);
                    retry_feedback = format!(
                        "Previous compile_floorplan_blueprint JSON failed to parse: {last_err_msg}\nFix the JSON and call compile_floorplan_blueprint again."
                    );
                    continue;
                }
            };
            let compiled = match compile_floorplan_blueprint(
                &input.engine_snapshot,
                &parsed_bp,
                orig.source_zoning.as_ref(),
                &cfg,
            ) {
                Ok(c) => c,
                Err(err) => {
                    last_err_msg = sanitize_secrets(&err.to_string(), &input.secrets);
                    retry_feedback = format!(
                        "Blueprint compilation failed (attempt {}): {last_err_msg}\nAddress both the review issues and this error, then call compile_floorplan_blueprint again.",
                        rev_attempt + 1
                    );
                    continue;
                }
            };

            let mut rev_batch = compiled.batch;
            rev_batch.idempotency_key = Uuid::new_v4().to_string();
            let (_, rev_rep, rev_score) = match evaluate_staged_proposal(
                &input.engine_snapshot,
                &rev_batch,
                &cfg,
            ) {
                Ok(v) => v,
                Err(err) => {
                    last_err_msg = sanitize_secrets(&err, &input.secrets);
                    retry_feedback = format!(
                        "BlueprintFull validation failed: {last_err_msg}\nFix and call compile_floorplan_blueprint again."
                    );
                    continue;
                }
            };

            if rev_score.total + 3 < baseline_score {
                let keep_id = recorder.next_id("review-keep");
                recorder.emit(AiActivityItem {
                    id: keep_id,
                    kind: AiActivityKind::Review,
                    status: AiActivityStatus::Completed,
                    summary: "レビュー改善案が検証未達／退行のため最良案を維持".to_string(),
                    detail: Some(format!(
                        "スコアが {}点 → {}点（初回基準 {}点比 -3点超過）へ退行したため改善案を破棄しました。",
                        best_score.total, rev_score.total, baseline_score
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
                        "レビュー改善案が品質退行（{}点 → {}点、初回基準 {}点比 -3点超過）したため最良案を維持しました。",
                        best_score.total, rev_score.total, baseline_score
                    ),
                };
            }

            let delta = rev_score.total as i32 - best_score.total as i32;
            let new_run_id = make_revised_run_id(&orig_run_id, 1);
            let safe_rat = sanitize_secrets(&rev_batch.description, &input.secrets);
            let adopt_id = recorder.next_id("review-adopt");
            recorder.emit(AiActivityItem {
                id: adopt_id,
                kind: AiActivityKind::Review,
                status: AiActivityStatus::Completed,
                summary: format!(
                    "レビュー改善案を採用 ({}点 → {}点, {:+})",
                    best_score.total, rev_score.total, delta
                ),
                detail: None,
                duration_ms: None,
                badge: Some("改善採用".to_string()),
            });
            return DetachedReviewOutcome {
                session_id: input.session_id.clone(),
                original_run_id: orig_run_id,
                final_proposal: PendingProposal {
                    run_id: new_run_id,
                    base_revision: orig.base_revision,
                    batch: rev_batch,
                    rationale: safe_rat,
                    report: rev_rep,
                    designer_profile_id: orig.designer_profile_id.clone(),
                    baseline_score_total: Some(baseline_score),
                    source_blueprint: Some(parsed_bp),
                    source_budget: orig.source_budget.clone(),
                    source_zoning: orig.source_zoning.clone(),
                    preview_only: orig.preview_only,
                    requirements_version: orig.requirements_version,
                },
                replaced: true,
                cancelled: false,
                review_report: Some(review_report),
                token_usage: usage,
                activities: recorder.finish(),
                summary_message: format!(
                    "別 AI レビュー指摘を Blueprint 再コンパイルで反映しました（{}点 → {}点, {:+}、初回基準 {}点）。",
                    best_score.total, rev_score.total, delta, baseline_score
                ),
            };
        }

        let keep_id = recorder.next_id("review-keep");
        recorder.emit(AiActivityItem {
            id: keep_id,
            kind: AiActivityKind::Review,
            status: AiActivityStatus::Completed,
            summary: "レビュー改善案が検証未達／退行のため最良案を維持".to_string(),
            detail: Some(last_err_msg.clone()),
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
                "レビュー改善案の Blueprint 再コンパイルに失敗したため最良案を維持しました: {last_err_msg}"
            ),
        };
    }

    // フォールバック: source_blueprint がない／ロック階あり時は IncrementalPatchOnly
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
        allow_web_search_tool: false,
        allow_web_fetch_tool: false,
        enable_native_web_search: false,
        image_attachments: Vec::new(),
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
            } else {
                std::future::pending::<()>().await;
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

    // フォールバック時は厳格な非退行判定（rev_score < best_score で破棄）を維持する。
    // （Blueprint 再コンパイル経路のみ、Critical/Major 指摘修正向けに初回基準 -3 点以内を許容）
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

    let delta = rev_score.total as i32 - best_score.total as i32;
    let new_run_id = make_revised_run_id(&orig_run_id, 1);
    let safe_rat = sanitize_secrets(&combined_batch.description, &input.secrets);
    let adopt_id = recorder.next_id("review-adopt");
    recorder.emit(AiActivityItem {
        id: adopt_id,
        kind: AiActivityKind::Review,
        status: AiActivityStatus::Completed,
        summary: format!(
            "レビュー改善案を採用 ({}点 → {}点, {:+})",
            best_score.total, rev_score.total, delta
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
            designer_profile_id: orig.designer_profile_id.clone(),
            baseline_score_total: Some(baseline_score),
            source_blueprint: orig.source_blueprint.clone(),
            source_budget: orig.source_budget.clone(),
            source_zoning: orig.source_zoning.clone(),
            preview_only: orig.preview_only,
            requirements_version: orig.requirements_version,
        },
        replaced: true,
        cancelled: false,
        review_report: Some(review_report),
        token_usage: usage,
        activities: recorder.finish(),
        summary_message: format!(
            "別 AI レビュー指摘を反映した改善案を採用しました（{}点 → {}点, {:+}）。",
            best_score.total, rev_score.total, delta
        ),
    }
}
