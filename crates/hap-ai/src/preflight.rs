use std::collections::{BTreeMap, BTreeSet};

use hap_model::{
    IntakeAnswerStatus, IntakeSiteMode, IntakeValue, ProjectDocument, ProjectIntake,
    RequirementItem, RequirementPolarity, RequirementPriority, RoomKind,
};
use serde::{Deserialize, Serialize};

/// 生成前ゲートの 3 状態（009 01 §4）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum PreflightGateStatus {
    /// 要確認（必須項目に欠落あり）
    NeedsConfirmation,
    /// 条件調整（必須同士の矛盾、ロック変更、明らかな面積不足）
    NeedsAdjustment,
    /// 生成可（矛盾なし・承認済み）
    ReadyToGenerate,
}

/// 階ごとの事前面積検査入力。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FloorEnvelopeInput {
    pub floor_index: i32,
    /// 承認済み外形内の総セル数。
    pub total_cells: usize,
    /// 外部予約・吹抜等の使用不能セルID集合（重複を集合として一度だけ除く）。
    #[serde(default)]
    pub unusable_cell_keys: BTreeSet<String>,
    /// 固定室・ロック済み室が占有するセル数。
    #[serde(default)]
    pub fixed_room_occupied_cells: usize,
    /// 上記固定室が既に充足している必須室ID一覧（二重計上防止）。
    #[serde(default)]
    pub satisfied_room_ids: BTreeSet<String>,
    /// この階で未確保の階段等の必須セル数。
    #[serde(default)]
    pub unplaced_required_core_cells: usize,
}

/// 事前面積検査で扱う室要求。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PreflightRoomRequirement {
    pub requirement_id: String,
    pub room_id: String,
    pub name: String,
    pub kind: RoomKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub floor_index: Option<i32>,
    pub min_area_mm2: i64,
    #[serde(default)]
    pub sharable: bool,
}

/// `preflight_area_check` の入力。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PreflightAreaCheckInput {
    /// 1 セルの面積（mm²、例: 910*910 = 828_100）。
    pub cell_area_mm2: i64,
    pub floors: Vec<FloorEnvelopeInput>,
    pub rooms: Vec<PreflightRoomRequirement>,
    /// 推奨収納・廊下率等の概算追加セル（超過は Warning 止まり）。
    #[serde(default)]
    pub recommended_extra_cells_by_floor: BTreeMap<i32, usize>,
    /// 延床上限や土地形状が未確認の場合 true（成立を断定しない）。
    #[serde(default)]
    pub envelope_unconfirmed: bool,
}

/// 面積不足時の具体的な調整案と再検査結果。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AreaAdjustmentOption {
    pub description: String,
    pub rechecked_feasible: bool,
    pub remaining_shortfall_cells: usize,
}

/// 階ごとの事前面積検査結果。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FloorAreaCheckResult {
    pub floor_index: i32,
    pub usable_cells: usize,
    pub required_room_cells: usize,
    pub required_core_cells: usize,
    pub shortfall_cells: usize,
    pub related_requirement_ids: Vec<String>,
    pub warnings: Vec<String>,
}

/// `preflight_area_check` の出力。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PreflightAreaCheckReport {
    pub feasible: bool,
    pub feasibility_confirmed: bool,
    pub floor_results: Vec<FloorAreaCheckResult>,
    pub total_usable_cells: usize,
    pub total_required_cells: usize,
    pub total_shortfall_cells: usize,
    pub flexible_or_unspecified_room_ids: Vec<String>,
    pub warnings: Vec<String>,
    pub adjustment_options: Vec<AreaAdjustmentOption>,
}

fn ceil_div_i64(num: i64, den: i64) -> usize {
    if num <= 0 || den <= 0 {
        return 0;
    }
    ((num as i128 + den as i128 - 1) / den as i128) as usize
}

/// Rust Core 内部の事前面積検査（009 01 §4）。
///
/// - 外部予約・吹抜は集合として外形から除く
/// - 固定室・ロック室は占有分と充足分を対で除き、二重計上しない
/// - 兼用室・階未指定室は配置先を推測せず、全体下限でのみ照合する
/// - 推奨値の超過は Warning のみで不成立（誤停止）にしない
pub fn preflight_area_check(input: &PreflightAreaCheckInput) -> PreflightAreaCheckReport {
    let mut floor_results = Vec::new();
    let mut total_usable_cells = 0usize;
    let mut total_required_cells = 0usize;
    let mut all_warnings = Vec::new();
    let mut flexible_or_unspecified_room_ids = Vec::new();
    let mut flexible_cells_sum = 0usize;

    let mut satisfied_global = BTreeSet::new();
    for f in &input.floors {
        satisfied_global.extend(f.satisfied_room_ids.iter().cloned());
    }

    // 兼用室・階未指定室は特定階に仮配置せず全体下限で扱う
    for room in &input.rooms {
        if satisfied_global.contains(&room.room_id) {
            continue;
        }
        if room.sharable || room.floor_index.is_none() {
            flexible_or_unspecified_room_ids.push(room.room_id.clone());
            flexible_cells_sum += ceil_div_i64(room.min_area_mm2, input.cell_area_mm2);
        }
    }

    let mut any_floor_shortfall = false;
    let mut adjustment_options = Vec::new();

    for f in &input.floors {
        let unusable_count = f.unusable_cell_keys.len();
        let after_unusable = f.total_cells.saturating_sub(unusable_count);
        let usable_cells = after_unusable.saturating_sub(f.fixed_room_occupied_cells);

        let mut required_room_cells = 0usize;
        let mut related_req_ids = Vec::new();
        for room in &input.rooms {
            if room.sharable || room.floor_index != Some(f.floor_index) {
                continue;
            }
            if satisfied_global.contains(&room.room_id) {
                continue;
            }
            required_room_cells += ceil_div_i64(room.min_area_mm2, input.cell_area_mm2);
            related_req_ids.push(room.requirement_id.clone());
        }

        let required_core_cells = f.unplaced_required_core_cells;
        let required_total = required_room_cells + required_core_cells;
        let shortfall_cells = required_total.saturating_sub(usable_cells);

        let mut floor_warnings = Vec::new();
        if let Some(&extra) = input.recommended_extra_cells_by_floor.get(&f.floor_index)
            && required_total + extra > usable_cells
            && shortfall_cells == 0
        {
            let msg = format!(
                "{}階は必須下限に収まりますが、推奨収納・廊下を含めると{}セル超過します（警告のみ）",
                f.floor_index,
                (required_total + extra).saturating_sub(usable_cells)
            );
            floor_warnings.push(msg.clone());
            all_warnings.push(msg);
        }

        if shortfall_cells > 0 {
            any_floor_shortfall = true;
            // 調整案1: この階の外形を不足分以上広げられるか再検査
            let mut expanded = input.clone();
            if let Some(ef) = expanded
                .floors
                .iter_mut()
                .find(|ef| ef.floor_index == f.floor_index)
            {
                ef.total_cells += shortfall_cells;
            }
            let recheck = recheck_without_options(&expanded);
            adjustment_options.push(AreaAdjustmentOption {
                description: format!(
                    "{}階の外形を{}セル以上広げられるか確認する",
                    f.floor_index, shortfall_cells
                ),
                rechecked_feasible: recheck.0,
                remaining_shortfall_cells: recheck.1,
            });

            // 調整案2: 独立室を別階へ移動して再検査
            if let Some(other_floor) = input.floors.iter().find(|o| o.floor_index != f.floor_index)
                && let Some(movable) = input.rooms.iter().find(|r| {
                    !r.sharable
                        && r.floor_index == Some(f.floor_index)
                        && !satisfied_global.contains(&r.room_id)
                        && ceil_div_i64(r.min_area_mm2, input.cell_area_mm2) >= shortfall_cells
                })
            {
                let mut moved = input.clone();
                if let Some(mr) = moved
                    .rooms
                    .iter_mut()
                    .find(|r| r.room_id == movable.room_id)
                {
                    mr.floor_index = Some(other_floor.floor_index);
                }
                let recheck_move = recheck_without_options(&moved);
                adjustment_options.push(AreaAdjustmentOption {
                    description: format!(
                        "「{}」（{}セル）を{}階へ移す",
                        movable.name,
                        ceil_div_i64(movable.min_area_mm2, input.cell_area_mm2),
                        other_floor.floor_index
                    ),
                    rechecked_feasible: recheck_move.0,
                    remaining_shortfall_cells: recheck_move.1,
                });
            }
        }

        total_usable_cells += usable_cells;
        total_required_cells += required_total;
        floor_results.push(FloorAreaCheckResult {
            floor_index: f.floor_index,
            usable_cells,
            required_room_cells,
            required_core_cells,
            shortfall_cells,
            related_requirement_ids: related_req_ids,
            warnings: floor_warnings,
        });
    }

    total_required_cells += flexible_cells_sum;
    let global_shortfall = total_required_cells.saturating_sub(total_usable_cells);
    let max_floor_shortfall: usize = floor_results.iter().map(|r| r.shortfall_cells).sum();
    let total_shortfall_cells = global_shortfall.max(max_floor_shortfall);
    let feasible = !any_floor_shortfall && global_shortfall == 0;

    if input.envelope_unconfirmed {
        all_warnings.push("延床上限・土地形状が未確認のため成立を断定しません".to_string());
    }

    PreflightAreaCheckReport {
        feasible,
        feasibility_confirmed: feasible && !input.envelope_unconfirmed,
        floor_results,
        total_usable_cells,
        total_required_cells,
        total_shortfall_cells,
        flexible_or_unspecified_room_ids,
        warnings: all_warnings,
        adjustment_options,
    }
}

fn recheck_without_options(input: &PreflightAreaCheckInput) -> (bool, usize) {
    let mut satisfied_global = BTreeSet::new();
    for f in &input.floors {
        satisfied_global.extend(f.satisfied_room_ids.iter().cloned());
    }
    let mut total_usable = 0usize;
    let mut total_req = 0usize;
    let mut floor_shortfall_sum = 0usize;
    for f in &input.floors {
        let usable = f
            .total_cells
            .saturating_sub(f.unusable_cell_keys.len())
            .saturating_sub(f.fixed_room_occupied_cells);
        let mut req = f.unplaced_required_core_cells;
        for room in &input.rooms {
            if !room.sharable
                && room.floor_index == Some(f.floor_index)
                && !satisfied_global.contains(&room.room_id)
            {
                req += ceil_div_i64(room.min_area_mm2, input.cell_area_mm2);
            }
        }
        total_usable += usable;
        total_req += req;
        floor_shortfall_sum += req.saturating_sub(usable);
    }
    for room in &input.rooms {
        if (room.sharable || room.floor_index.is_none())
            && !satisfied_global.contains(&room.room_id)
        {
            total_req += ceil_div_i64(room.min_area_mm2, input.cell_area_mm2);
        }
    }
    let global_shortfall = total_req.saturating_sub(total_usable);
    let total_short = global_shortfall.max(floor_shortfall_sum);
    (total_short == 0, total_short)
}

/// 要件・衝突・欠落をまとめて評価する生成前ゲート結果。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PreflightGateReport {
    pub status: PreflightGateStatus,
    pub site_mode: IntakeSiteMode,
    pub missing_items: Vec<String>,
    pub conflicts: Vec<String>,
    pub assumptions: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub area_check: Option<PreflightAreaCheckReport>,
}

/// 必須と禁止の衝突やロック済み居室への変更要求を検出する。
pub fn detect_requirement_conflicts(doc: &ProjectDocument, intake: &ProjectIntake) -> Vec<String> {
    let mut conflicts = Vec::new();
    let active_reqs: Vec<&RequirementItem> = intake
        .requirements
        .iter()
        .filter(|r| !r.not_applicable)
        .collect();

    for i in 0..active_reqs.len() {
        for j in (i + 1)..active_reqs.len() {
            let a = active_reqs[i];
            let b = active_reqs[j];
            if a.priority == RequirementPriority::Must
                && b.priority == RequirementPriority::Must
                && a.polarity != b.polarity
                && a.predicate == b.predicate
            {
                conflicts.push(format!(
                    "必須条件 [{}] と禁止条件 [{}] が衝突しています",
                    a.id, b.id
                ));
            }
        }
    }

    // ロック済み居室に対する削除・禁止（Avoid）要求を検出
    for floor in &doc.building.floors {
        for room in &floor.rooms {
            if !doc
                .locks
                .is_effectively_locked(doc, &hap_model::LockTarget::Room(room.id))
            {
                continue;
            }
            for req in &active_reqs {
                if req.polarity == RequirementPolarity::Avoid
                    && req.priority == RequirementPriority::Must
                    && req.target_room_ids.contains(&room.id.to_string())
                {
                    conflicts.push(format!(
                        "必須回避条件 [{}] がロック済み居室「{}」と衝突しています",
                        req.id, room.name
                    ));
                }
            }
        }
    }

    conflicts
}

/// 生成前 3 状態ゲートを評価する。
pub fn evaluate_preflight_gate(
    doc: &ProjectDocument,
    intake: &ProjectIntake,
    area_input: Option<&PreflightAreaCheckInput>,
) -> PreflightGateReport {
    let mut missing_items = Vec::new();
    let conflicts = detect_requirement_conflicts(doc, intake);

    if doc.site.boundary.len() < 3 {
        missing_items.push("敷地境界が未設定です（仮敷地を承認して進めることも可能）".to_string());
    }
    if doc.site.road_edges.is_empty() {
        missing_items.push("接道辺が未設定です".to_string());
    }
    let has_b6 = intake.answers.iter().any(|a| {
        a.question_id == "B6"
            && matches!(
                a.status,
                IntakeAnswerStatus::Answered | IntakeAnswerStatus::NotApplicable
            )
    });
    if !has_b6 && intake.requirements.is_empty() {
        missing_items.push("必要な部屋と最低限置きたい物（B6）が未回答です".to_string());
    }

    let area_check = area_input.map(preflight_area_check);
    let area_failed = area_check.as_ref().is_some_and(|a| !a.feasible);

    let status = if !conflicts.is_empty() || area_failed {
        PreflightGateStatus::NeedsAdjustment
    } else if !missing_items.is_empty() || intake.requirements_version == 0 {
        PreflightGateStatus::NeedsConfirmation
    } else {
        PreflightGateStatus::ReadyToGenerate
    };

    PreflightGateReport {
        status,
        site_mode: intake.site_mode,
        missing_items,
        conflicts,
        assumptions: intake.assumptions.clone(),
        area_check,
    }
}

/// `calculate_area_budget` へ渡せる「階と希望畳数が確定した室」だけを抽出し、
/// 階未指定の室は仮の `floor_index` を割り当てず推奨値対象外として返す。
pub fn partition_budget_rooms_from_intake(
    intake: &ProjectIntake,
) -> (Vec<crate::budget::RoomBudgetRequest>, Vec<String>) {
    let mut eligible = Vec::new();
    let mut excluded_unspecified = Vec::new();
    for ans in &intake.answers {
        if let IntakeValue::RoomRequest { value } = &ans.value {
            match (value.floor_index, &value.preferred_area) {
                (Some(floor_index), Some(area)) if area.area_mm2 > 0 => {
                    let tatami = area.area_mm2 as f64 / 1_656_200.0;
                    eligible.push(crate::budget::RoomBudgetRequest {
                        name: value.name.clone(),
                        kind: value.room_kind,
                        floor_index,
                        desired_tatami: tatami,
                    });
                }
                _ => {
                    excluded_unspecified.push(value.target_room_id.clone());
                }
            }
        }
    }
    (eligible, excluded_unspecified)
}

#[cfg(test)]
mod tests {
    use super::*;
    use hap_model::{
        EvaluationCategory, LockTarget, ModuleGrid, RequirementPredicate, RequirementTimeScope,
        fixtures::sample_two_story_house,
    };

    #[test]
    fn preflight_area_check_detects_4_cell_shortfall_and_rechecks_options() {
        let input = PreflightAreaCheckInput {
            cell_area_mm2: 828_100, // 910x910
            floors: vec![
                FloorEnvelopeInput {
                    floor_index: 1,
                    total_cells: 90,
                    unusable_cell_keys: (0..10).map(|i| format!("porch-{i}")).collect(),
                    fixed_room_occupied_cells: 0,
                    satisfied_room_ids: BTreeSet::new(),
                    unplaced_required_core_cells: 8, // 階段8セル
                },
                FloorEnvelopeInput {
                    floor_index: 2,
                    total_cells: 40,
                    unusable_cell_keys: BTreeSet::new(),
                    fixed_room_occupied_cells: 0,
                    satisfied_room_ids: BTreeSet::new(),
                    unplaced_required_core_cells: 0,
                },
            ],
            rooms: vec![
                PreflightRoomRequirement {
                    requirement_id: "REQ-LDK".to_string(),
                    room_id: "r-ldk".to_string(),
                    name: "LDK".to_string(),
                    kind: RoomKind::Living,
                    floor_index: Some(1),
                    min_area_mm2: 70 * 828_100,
                    sharable: false,
                },
                PreflightRoomRequirement {
                    requirement_id: "REQ-STUDY".to_string(),
                    room_id: "r-study".to_string(),
                    name: "書斎".to_string(),
                    kind: RoomKind::Bedroom,
                    floor_index: Some(1),
                    min_area_mm2: 6 * 828_100,
                    sharable: false,
                },
            ],
            recommended_extra_cells_by_floor: BTreeMap::new(),
            envelope_unconfirmed: false,
        };

        let report = preflight_area_check(&input);
        assert!(!report.feasible);
        assert_eq!(report.floor_results[0].usable_cells, 80);
        assert_eq!(report.floor_results[0].required_room_cells, 76);
        assert_eq!(report.floor_results[0].required_core_cells, 8);
        assert_eq!(report.floor_results[0].shortfall_cells, 4);
        assert!(
            report.floor_results[0]
                .related_requirement_ids
                .contains(&"REQ-STUDY".to_string())
        );
        assert!(
            report
                .adjustment_options
                .iter()
                .any(|o| o.rechecked_feasible)
        );
    }

    #[test]
    fn preflight_area_check_does_not_double_count_fixed_rooms_or_fail_on_recommended_only() {
        let mut satisfied = BTreeSet::new();
        satisfied.insert("r-fixed".to_string());
        let input = PreflightAreaCheckInput {
            cell_area_mm2: 828_100,
            floors: vec![FloorEnvelopeInput {
                floor_index: 1,
                total_cells: 50,
                unusable_cell_keys: BTreeSet::new(),
                fixed_room_occupied_cells: 20,
                satisfied_room_ids: satisfied,
                unplaced_required_core_cells: 0,
            }],
            rooms: vec![
                PreflightRoomRequirement {
                    requirement_id: "REQ-FIXED".to_string(),
                    room_id: "r-fixed".to_string(),
                    name: "既存固定室".to_string(),
                    kind: RoomKind::Living,
                    floor_index: Some(1),
                    min_area_mm2: 20 * 828_100,
                    sharable: false,
                },
                PreflightRoomRequirement {
                    requirement_id: "REQ-OPT".to_string(),
                    room_id: "r-opt".to_string(),
                    name: "予備室".to_string(),
                    kind: RoomKind::Storage,
                    floor_index: None,
                    min_area_mm2: 10 * 828_100,
                    sharable: true,
                },
            ],
            recommended_extra_cells_by_floor: BTreeMap::from([(1, 40)]), // 推奨超過のみ
            envelope_unconfirmed: false,
        };
        let report = preflight_area_check(&input);
        assert!(report.feasible);
        assert_eq!(report.total_shortfall_cells, 0);
        assert_eq!(report.flexible_or_unspecified_room_ids, vec!["r-opt"]);
        assert!(!report.warnings.is_empty());
    }

    #[test]
    fn detect_conflicts_catches_must_vs_avoid_and_locked_room() {
        let mut doc = sample_two_story_house();
        let locked_room_id = doc.building.floors[0].rooms[0].id;
        doc.locks
            .set_locked(&LockTarget::Room(locked_room_id), true);

        let intake = ProjectIntake {
            requirements_version: 0,
            site_mode: IntakeSiteMode::Real,
            requirements: vec![
                RequirementItem {
                    id: "REQ-1".to_string(),
                    source_answer_ids: vec![],
                    category: EvaluationCategory::Concept,
                    purpose: "1Fリビング必須".to_string(),
                    means: None,
                    target_room_ids: vec![],
                    phase_scope: RequirementTimeScope::Current,
                    priority: RequirementPriority::Must,
                    polarity: RequirementPolarity::Affirm,
                    predicate: RequirementPredicate::RoomCount {
                        room_kind: RoomKind::Living,
                        floor_index: Some(1),
                        min_count: 1,
                        max_count: None,
                    },
                    confirmed_by: None,
                    rationale: String::new(),
                    not_applicable: false,
                },
                RequirementItem {
                    id: "REQ-2".to_string(),
                    source_answer_ids: vec![],
                    category: EvaluationCategory::Concept,
                    purpose: "1Fリビング回避".to_string(),
                    means: None,
                    target_room_ids: vec![],
                    phase_scope: RequirementTimeScope::Current,
                    priority: RequirementPriority::Must,
                    polarity: RequirementPolarity::Avoid,
                    predicate: RequirementPredicate::RoomCount {
                        room_kind: RoomKind::Living,
                        floor_index: Some(1),
                        min_count: 1,
                        max_count: None,
                    },
                    confirmed_by: None,
                    rationale: String::new(),
                    not_applicable: false,
                },
                RequirementItem {
                    id: "REQ-3".to_string(),
                    source_answer_ids: vec![],
                    category: EvaluationCategory::Concept,
                    purpose: "ロック室を避ける".to_string(),
                    means: None,
                    target_room_ids: vec![locked_room_id.to_string()],
                    phase_scope: RequirementTimeScope::Current,
                    priority: RequirementPriority::Must,
                    polarity: RequirementPolarity::Avoid,
                    predicate: RequirementPredicate::SubjectiveOrUnverifiable {
                        description: "avoid".to_string(),
                    },
                    confirmed_by: None,
                    rationale: String::new(),
                    not_applicable: false,
                },
            ],
            ..Default::default()
        };

        let _ = ModuleGrid::Shaku910 {};
        let conflicts = detect_requirement_conflicts(&doc, &intake);
        assert_eq!(conflicts.len(), 2);
        let gate = evaluate_preflight_gate(&doc, &intake, None);
        assert_eq!(gate.status, PreflightGateStatus::NeedsAdjustment);
    }
}
