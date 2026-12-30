use std::collections::{BTreeMap, BTreeSet, VecDeque};

use hap_geometry::abs_double_area;
use hap_model::{
    ALL_EVALUATION_CATEGORIES, EvaluationCategory, HandoverOpenItem, OpenItemOwner,
    ProjectDocument, ProjectIntake, RequirementItem, RequirementPolarity, RequirementPredicate,
    RequirementPriority, RoomId, RoomKind,
};
use serde::{Deserialize, Serialize};

use crate::circulation::{BuildingCirculationGraph, CirculationEdgeKind, CirculationNode};

/// 条件ごとの評価状態（009 02 §1.1）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum RequirementEvaluationStatus {
    Satisfied,
    Unsatisfied,
    Undetermined,
    NotApplicable,
}

impl RequirementEvaluationStatus {
    pub fn label_ja(self) -> &'static str {
        match self {
            Self::Satisfied => "達成",
            Self::Unsatisfied => "未達",
            Self::Undetermined => "未判定",
            Self::NotApplicable => "対象外",
        }
    }
}

/// 個別条件の評価根拠レコード。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RequirementEvaluationItem {
    pub requirement_id: String,
    pub category: EvaluationCategory,
    pub priority: RequirementPriority,
    pub polarity: RequirementPolarity,
    pub status: RequirementEvaluationStatus,
    pub requirements_version: u64,
    pub document_revision: u64,
    pub target_ids: Vec<String>,
    pub expected: String,
    pub observed: String,
    pub method: String,
    pub confirmation_owner: OpenItemOwner,
}

/// 8項目ごとの集計行。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EvaluationCategoryRow {
    pub category: EvaluationCategory,
    pub label_ja: String,
    pub items: Vec<RequirementEvaluationItem>,
    pub satisfied_count: usize,
    pub unsatisfied_count: usize,
    pub undetermined_count: usize,
    pub not_applicable_count: usize,
}

/// 8項目評価レポート全体（集計は ID 単位で重複なし、コンセプトは全条件内訳を再掲）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FloorplanEvaluationReport {
    pub requirements_version: u64,
    pub document_revision: u64,
    pub must_total: usize,
    pub must_satisfied: usize,
    pub must_unsatisfied: usize,
    pub must_undetermined: usize,
    pub must_not_applicable: usize,
    pub categories: Vec<EvaluationCategoryRow>,
    pub summary_line: String,
}

/// 2案比較での条件変化差分。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EvaluationDiffEntry {
    pub requirement_id: String,
    pub before: RequirementEvaluationStatus,
    pub after: RequirementEvaluationStatus,
    pub note: String,
}

/// 動線グラフ上で `origin -> via[0] -> ... -> destination` の到達性を検査する。
/// 接続グラフ自体が空（部屋数 0 または複数室に対して辺が完全に無い）の場合のみ `None`（未判定）。
/// 部屋が存在する完全な図面で起点室・終点室が不在の場合は `Some(false)`（未達）を返す。
fn check_reachability_in_graph(
    doc: &ProjectDocument,
    origin_kind: RoomKind,
    via_kinds: &[RoomKind],
    destination_kind: RoomKind,
    forbidden_kinds: &[RoomKind],
    disallow_stairs: bool,
    same_floor_only: bool,
) -> Option<bool> {
    let total_rooms: usize = doc.building.floors.iter().map(|f| f.rooms.len()).sum();
    if total_rooms == 0 {
        return None;
    }
    let graph = BuildingCirculationGraph::build(doc);
    if graph.room_meta.is_empty() || (total_rooms > 1 && graph.edges.is_empty()) {
        return None;
    }

    // 経由順を区間ごとに BFS で検査（OpenPassage・扉・階段の辺を CIRC-* 正本グラフと共用）
    let mut sequence = Vec::with_capacity(via_kinds.len() + 2);
    sequence.push(origin_kind);
    sequence.extend_from_slice(via_kinds);
    sequence.push(destination_kind);

    let mut current_candidates: Vec<CirculationNode> = graph
        .room_meta
        .iter()
        .filter(|(_, (_, _, kind, _, _))| *kind == sequence[0])
        .map(|(rid, (fid, _, _, _, _))| CirculationNode::Room(*fid, *rid))
        .collect();
    if current_candidates.is_empty() {
        // 部屋が存在し接続グラフもある状態で起点室が無いのは「室削除による回避」を許さず未達扱い
        return Some(false);
    }

    for target_kind in &sequence[1..] {
        let mut next_reached = BTreeSet::new();
        for start in &current_candidates {
            let start_floor = match start {
                CirculationNode::Room(fid, _) => Some(*fid),
                _ => None,
            };
            let mut visited = BTreeSet::new();
            let mut queue = VecDeque::new();
            visited.insert(*start);
            queue.push_back(*start);

            while let Some(u) = queue.pop_front() {
                if u != *start
                    && let CirculationNode::Room(_, rid) = u
                    && let Some((_, _, uk, _, _)) = graph.room_meta.get(&rid)
                {
                    if *uk == *target_kind {
                        next_reached.insert(u);
                        continue;
                    }
                    if forbidden_kinds.contains(uk) {
                        continue;
                    }
                }
                if let Some(edge_indices) = graph.adj.get(&u) {
                    for &ei in edge_indices {
                        let edge = &graph.edges[ei];
                        if disallow_stairs
                            && matches!(
                                edge.kind,
                                CirculationEdgeKind::StairEntry | CirculationEdgeKind::StairExit
                            )
                        {
                            continue;
                        }
                        let v = if edge.from == u { edge.to } else { edge.from };
                        if same_floor_only
                            && let Some(sf) = start_floor
                            && let CirculationNode::Room(vf, _) = v
                            && vf != sf
                        {
                            continue;
                        }
                        if same_floor_only
                            && matches!(
                                edge.kind,
                                CirculationEdgeKind::StairEntry | CirculationEdgeKind::StairExit
                            )
                        {
                            continue;
                        }
                        if visited.insert(v) {
                            queue.push_back(v);
                        }
                    }
                }
            }
        }
        if next_reached.is_empty() {
            return Some(false);
        }
        current_candidates = next_reached.into_iter().collect();
    }

    Some(true)
}

#[derive(Debug, Clone)]
struct ActualRoomInfo {
    id: RoomId,
    floor_index: i32,
    kind: RoomKind,
    name: String,
    area_mm2: i64,
}

/// 同名・同種別室を区別するため、`target_room_id` を実室へ排他的に割り当てる。
///
/// 1. `target_room_id` が実際の `RoomId` 文字列と一致する室を最優先で割当
/// 2. `intake.snapshot.room_key_mapping` の `(floor_index, room_key)` に一致する室を割当
/// 3. 未割当の同種別複数 `target_room_id` は要求最小面積降順で未使用の実室へ排他割当（二重計上防止）
fn resolve_target_room_assignments(
    doc: &ProjectDocument,
    intake: &ProjectIntake,
) -> BTreeMap<String, ActualRoomInfo> {
    let mut rooms: Vec<ActualRoomInfo> = Vec::new();
    for f in &doc.building.floors {
        for r in &f.rooms {
            if r.is_void {
                continue;
            }
            let area_mm2 = (abs_double_area(&r.polygon) / 2) as i64;
            rooms.push(ActualRoomInfo {
                id: r.id,
                floor_index: f.floor_index,
                kind: r.kind,
                name: r.name.clone(),
                area_mm2,
            });
        }
    }

    let mut assigned: BTreeMap<String, ActualRoomInfo> = BTreeMap::new();
    let mut used_room_ids: BTreeSet<RoomId> = BTreeSet::new();

    // 1. 直接 UUID 一致 & 2. snapshot.room_key_mapping 一致
    let mut pending_targets: Vec<(String, RoomKind, Option<i64>, Option<i32>)> = Vec::new();
    let mut seen_targets: BTreeSet<String> = BTreeSet::new();

    for req in &intake.requirements {
        if req.not_applicable {
            continue;
        }
        let (target_id, kind, min_area, pref_floor) = match &req.predicate {
            RequirementPredicate::RoomFloor {
                target_room_id,
                room_kind,
                floor_index,
            } => (target_room_id.clone(), *room_kind, None, Some(*floor_index)),
            RequirementPredicate::RoomAreaRangeMm2 {
                target_room_id,
                room_kind,
                min_area_mm2,
                ..
            } => (target_room_id.clone(), *room_kind, *min_area_mm2, None),
            _ => continue,
        };
        if target_id.trim().is_empty() {
            continue;
        }

        if let Some(existing_entry) = pending_targets
            .iter_mut()
            .find(|(id, _, _, _)| id == &target_id)
        {
            if let Some(m) = min_area {
                existing_entry.2 = Some(existing_entry.2.map_or(m, |prev| prev.max(m)));
            }
            if existing_entry.3.is_none() {
                existing_entry.3 = pref_floor;
            }
            continue;
        }
        if !seen_targets.insert(target_id.clone()) {
            continue;
        }

        if let Some(found) = rooms
            .iter()
            .find(|r| r.id.to_string() == target_id && !used_room_ids.contains(&r.id))
        {
            used_room_ids.insert(found.id);
            assigned.insert(target_id, found.clone());
            continue;
        }

        if let Some(snapshot) = &intake.snapshot
            && let Some((snap_floor, snap_key)) = snapshot.room_key_mapping.get(&target_id)
            && let Some(found) = rooms.iter().find(|r| {
                r.floor_index == *snap_floor
                    && (r.name == *snap_key || r.id.to_string() == *snap_key)
                    && !used_room_ids.contains(&r.id)
            })
        {
            used_room_ids.insert(found.id);
            assigned.insert(target_id, found.clone());
            continue;
        }

        pending_targets.push((target_id, kind, min_area, pref_floor));
    }

    // 3. 未割当ターゲットを最小面積降順で未使用実室へ排他割当
    pending_targets.sort_by(|a, b| {
        b.2.unwrap_or(0)
            .cmp(&a.2.unwrap_or(0))
            .then_with(|| a.0.cmp(&b.0))
    });

    for (target_id, kind, min_area, pref_floor) in pending_targets {
        let mut candidates: Vec<&ActualRoomInfo> = rooms
            .iter()
            .filter(|r| r.kind == kind && !used_room_ids.contains(&r.id))
            .collect();
        // 階・面積条件に合う実室を優先して割当て（無ければ同種別の未使用最大室）
        candidates.sort_by(|a, b| {
            let a_floor_ok = pref_floor.is_none_or(|pf| a.floor_index == pf);
            let b_floor_ok = pref_floor.is_none_or(|pf| b.floor_index == pf);
            let a_area_ok = min_area.is_none_or(|m| a.area_mm2 >= m);
            let b_area_ok = min_area.is_none_or(|m| b.area_mm2 >= m);
            (b_floor_ok, b_area_ok, b.area_mm2).cmp(&(a_floor_ok, a_area_ok, a.area_mm2))
        });
        if let Some(chosen) = candidates.first() {
            used_room_ids.insert(chosen.id);
            assigned.insert(target_id, (*chosen).clone());
        }
    }

    assigned
}

fn evaluate_single_requirement(
    doc: &ProjectDocument,
    req_version: u64,
    req: &RequirementItem,
    room_assignments: &BTreeMap<String, ActualRoomInfo>,
) -> RequirementEvaluationItem {
    if req.not_applicable {
        return RequirementEvaluationItem {
            requirement_id: req.id.clone(),
            category: req.category,
            priority: req.priority,
            polarity: req.polarity,
            status: RequirementEvaluationStatus::NotApplicable,
            requirements_version: req_version,
            document_revision: doc.revision,
            target_ids: req.target_room_ids.clone(),
            expected: "対象外".to_string(),
            observed: "施主により対象外に設定".to_string(),
            method: "manual".to_string(),
            confirmation_owner: OpenItemOwner::Client,
        };
    }

    let is_avoid = req.polarity == RequirementPolarity::Avoid;
    let (status, expected, observed, method, owner) = match &req.predicate {
        RequirementPredicate::RoomCount {
            room_kind,
            floor_index,
            min_count,
            max_count,
        } => {
            let count = doc
                .building
                .floors
                .iter()
                .filter(|f| floor_index.is_none_or(|idx| f.floor_index == idx))
                .flat_map(|f| f.rooms.iter())
                .filter(|r| r.kind == *room_kind && !r.is_void)
                .count() as u32;
            let raw_ok = count >= *min_count && max_count.is_none_or(|m| count <= m);
            let ok = if is_avoid { !raw_ok } else { raw_ok };
            (
                if ok {
                    RequirementEvaluationStatus::Satisfied
                } else {
                    RequirementEvaluationStatus::Unsatisfied
                },
                format!("室数 {:?} >= {min_count}", room_kind),
                format!("実測 {count}室"),
                "room_count".to_string(),
                OpenItemOwner::Client,
            )
        }
        RequirementPredicate::RoomFloor {
            target_room_id,
            room_kind,
            floor_index,
        } => {
            let (found, obs_text) = if !target_room_id.trim().is_empty() {
                if let Some(assigned) = room_assignments.get(target_room_id) {
                    let ok_floor = assigned.floor_index == *floor_index;
                    (
                        ok_floor,
                        format!(
                            "対象ID={target_room_id} → {} ({}F)",
                            assigned.name, assigned.floor_index
                        ),
                    )
                } else {
                    (false, format!("対象ID={target_room_id} に対応する実室なし"))
                }
            } else {
                let any = doc
                    .building
                    .floors
                    .iter()
                    .find(|f| f.floor_index == *floor_index)
                    .is_some_and(|f| f.rooms.iter().any(|r| r.kind == *room_kind && !r.is_void));
                (
                    any,
                    if any {
                        format!("{floor_index}Fに配置あり")
                    } else {
                        format!("{floor_index}Fに配置なし")
                    },
                )
            };
            let ok = if is_avoid { !found } else { found };
            (
                if ok {
                    RequirementEvaluationStatus::Satisfied
                } else {
                    RequirementEvaluationStatus::Unsatisfied
                },
                format!("{floor_index}Fに{room_kind:?} (target={target_room_id})"),
                obs_text,
                "room_floor".to_string(),
                OpenItemOwner::Client,
            )
        }
        RequirementPredicate::RoomAreaRangeMm2 {
            target_room_id,
            room_kind,
            min_area_mm2,
            max_area_mm2,
        } => {
            if !target_room_id.trim().is_empty() {
                if let Some(assigned) = room_assignments.get(target_room_id) {
                    let raw_ok = min_area_mm2.is_none_or(|min_a| assigned.area_mm2 >= min_a)
                        && max_area_mm2.is_none_or(|max_a| assigned.area_mm2 <= max_a);
                    let ok = if is_avoid { !raw_ok } else { raw_ok };
                    (
                        if ok {
                            RequirementEvaluationStatus::Satisfied
                        } else {
                            RequirementEvaluationStatus::Unsatisfied
                        },
                        format!(
                            "{room_kind:?} (target={target_room_id}) min={min_area_mm2:?} max={max_area_mm2:?} mm²"
                        ),
                        format!("{} 実測 {} mm²", assigned.name, assigned.area_mm2),
                        "room_area".to_string(),
                        OpenItemOwner::Client,
                    )
                } else {
                    (
                        if is_avoid {
                            RequirementEvaluationStatus::Satisfied
                        } else {
                            RequirementEvaluationStatus::Unsatisfied
                        },
                        format!("{room_kind:?} (target={target_room_id}) 面積条件"),
                        format!("対象ID={target_room_id} に対応する実室なし"),
                        "room_area".to_string(),
                        OpenItemOwner::Client,
                    )
                }
            } else {
                let areas: Vec<i64> = doc
                    .building
                    .floors
                    .iter()
                    .flat_map(|f| f.rooms.iter())
                    .filter(|r| r.kind == *room_kind && !r.is_void)
                    .map(|r| (abs_double_area(&r.polygon) / 2) as i64)
                    .collect();
                if areas.is_empty() {
                    (
                        if is_avoid {
                            RequirementEvaluationStatus::Satisfied
                        } else {
                            RequirementEvaluationStatus::Unsatisfied
                        },
                        format!("{room_kind:?} 面積条件"),
                        "対象室なし".to_string(),
                        "room_area".to_string(),
                        OpenItemOwner::Client,
                    )
                } else {
                    let raw_ok = areas.iter().any(|a| {
                        min_area_mm2.is_none_or(|min_a| *a >= min_a)
                            && max_area_mm2.is_none_or(|max_a| *a <= max_a)
                    });
                    let ok = if is_avoid { !raw_ok } else { raw_ok };
                    (
                        if ok {
                            RequirementEvaluationStatus::Satisfied
                        } else {
                            RequirementEvaluationStatus::Unsatisfied
                        },
                        format!("min={min_area_mm2:?} max={max_area_mm2:?} mm²"),
                        format!("実測最大 {} mm²", areas.iter().max().unwrap_or(&0)),
                        "room_area".to_string(),
                        OpenItemOwner::Client,
                    )
                }
            }
        }
        RequirementPredicate::Reachability {
            origin_kind,
            via_kinds,
            destination_kind,
            forbidden_kinds,
            disallow_stairs,
            same_floor_only,
            ..
        } => {
            let res = check_reachability_in_graph(
                doc,
                *origin_kind,
                via_kinds,
                *destination_kind,
                forbidden_kinds,
                *disallow_stairs,
                *same_floor_only,
            );
            match res {
                None => (
                    RequirementEvaluationStatus::Undetermined,
                    format!("{origin_kind:?}→{destination_kind:?}（接続データ不足）"),
                    "未判定（動線グラフに必要室・接続データなし）".to_string(),
                    "circulation_graph".to_string(),
                    OpenItemOwner::Architect,
                ),
                Some(raw_ok) => {
                    let ok = if is_avoid { !raw_ok } else { raw_ok };
                    (
                        if ok {
                            RequirementEvaluationStatus::Satisfied
                        } else {
                            RequirementEvaluationStatus::Unsatisfied
                        },
                        format!(
                            "{origin_kind:?}→{via_kinds:?}→{destination_kind:?}（禁止={forbidden_kinds:?}, 同階限定={same_floor_only}）"
                        ),
                        if raw_ok {
                            "到達可能".to_string()
                        } else {
                            "経路なし（禁止室または階移動制約）".to_string()
                        },
                        "circulation_graph".to_string(),
                        OpenItemOwner::Client,
                    )
                }
            }
        }
        RequirementPredicate::TotalFloorAreaMaxMm2 { max_area_mm2 } => {
            let total: i128 = doc
                .building
                .floors
                .iter()
                .flat_map(|f| f.rooms.iter())
                .filter(|r| !r.is_void && r.kind != RoomKind::Void && r.kind != RoomKind::Balcony)
                .map(|r| abs_double_area(&r.polygon) / 2)
                .sum();
            let raw_ok = total <= *max_area_mm2 as i128;
            let ok = if is_avoid { !raw_ok } else { raw_ok };
            (
                if ok {
                    RequirementEvaluationStatus::Satisfied
                } else {
                    RequirementEvaluationStatus::Unsatisfied
                },
                format!("延床 <= {max_area_mm2} mm²"),
                format!("実測 {total} mm²"),
                "total_area".to_string(),
                OpenItemOwner::Builder,
            )
        }
        RequirementPredicate::SiteNoOverlap { reserved_label, .. } => (
            RequirementEvaluationStatus::Undetermined,
            format!("予約範囲「{reserved_label}」と非重複"),
            "未判定（外構・予約範囲の幾何照合が必要）".to_string(),
            "site_overlap".to_string(),
            OpenItemOwner::Architect,
        ),
        RequirementPredicate::SubjectiveOrUnverifiable { description } => (
            RequirementEvaluationStatus::Undetermined,
            description.clone(),
            "未判定（主観評価または後続モジュール計算が必要）".to_string(),
            "undetermined".to_string(),
            OpenItemOwner::Architect,
        ),
    };

    RequirementEvaluationItem {
        requirement_id: req.id.clone(),
        category: req.category,
        priority: req.priority,
        polarity: req.polarity,
        status,
        requirements_version: req_version,
        document_revision: doc.revision,
        target_ids: req.target_room_ids.clone(),
        expected,
        observed,
        method,
        confirmation_owner: owner,
    }
}

/// 8項目評価レポートを決定論的に生成する（集計は ID 単位で 1 度だけ）。
pub fn evaluate_floorplan_against_intake(doc: &ProjectDocument) -> FloorplanEvaluationReport {
    let Some(intake) = doc.intake.as_ref() else {
        return FloorplanEvaluationReport {
            requirements_version: 0,
            document_revision: doc.revision,
            must_total: 0,
            must_satisfied: 0,
            must_unsatisfied: 0,
            must_undetermined: 0,
            must_not_applicable: 0,
            categories: ALL_EVALUATION_CATEGORIES
                .iter()
                .map(|c| EvaluationCategoryRow {
                    category: *c,
                    label_ja: c.label_ja().to_string(),
                    items: vec![],
                    satisfied_count: 0,
                    unsatisfied_count: 0,
                    undetermined_count: 0,
                    not_applicable_count: 0,
                })
                .collect(),
            summary_line: "承認済み条件なし（requirements_version = 0）".to_string(),
        };
    };

    let room_assignments = resolve_target_room_assignments(doc, intake);
    let all_items: Vec<RequirementEvaluationItem> = intake
        .requirements
        .iter()
        .map(|req| {
            evaluate_single_requirement(doc, intake.requirements_version, req, &room_assignments)
        })
        .collect();

    // 必須集計は ID 単位で一度だけ
    let mut must_total = 0usize;
    let mut must_satisfied = 0usize;
    let mut must_unsatisfied = 0usize;
    let mut must_undetermined = 0usize;
    let mut must_not_applicable = 0usize;
    for item in &all_items {
        if item.priority == RequirementPriority::Must {
            must_total += 1;
            match item.status {
                RequirementEvaluationStatus::Satisfied => must_satisfied += 1,
                RequirementEvaluationStatus::Unsatisfied => must_unsatisfied += 1,
                RequirementEvaluationStatus::Undetermined => must_undetermined += 1,
                RequirementEvaluationStatus::NotApplicable => must_not_applicable += 1,
            }
        }
    }

    let categories: Vec<EvaluationCategoryRow> = ALL_EVALUATION_CATEGORIES
        .iter()
        .map(|cat| {
            // コンセプトには全条件の内訳を再掲する（009 02 §1.1）
            let items: Vec<RequirementEvaluationItem> = if *cat == EvaluationCategory::Concept {
                all_items.clone()
            } else {
                all_items
                    .iter()
                    .filter(|i| i.category == *cat)
                    .cloned()
                    .collect()
            };
            EvaluationCategoryRow {
                category: *cat,
                label_ja: cat.label_ja().to_string(),
                satisfied_count: items
                    .iter()
                    .filter(|i| i.status == RequirementEvaluationStatus::Satisfied)
                    .count(),
                unsatisfied_count: items
                    .iter()
                    .filter(|i| i.status == RequirementEvaluationStatus::Unsatisfied)
                    .count(),
                undetermined_count: items
                    .iter()
                    .filter(|i| i.status == RequirementEvaluationStatus::Undetermined)
                    .count(),
                not_applicable_count: items
                    .iter()
                    .filter(|i| i.status == RequirementEvaluationStatus::NotApplicable)
                    .count(),
                items,
            }
        })
        .collect();

    let summary_line = format!(
        "必須{must_total}件中、達成{must_satisfied}・未達{must_unsatisfied}・未判定{must_undetermined}"
    );

    FloorplanEvaluationReport {
        requirements_version: intake.requirements_version,
        document_revision: doc.revision,
        must_total,
        must_satisfied,
        must_unsatisfied,
        must_undetermined,
        must_not_applicable,
        categories,
        summary_line,
    }
}

/// 2案の評価結果を比較し、判定が変わった根拠を抽出する。
pub fn diff_evaluation_reports(
    before: &FloorplanEvaluationReport,
    after: &FloorplanEvaluationReport,
) -> Vec<EvaluationDiffEntry> {
    let b_map: BTreeMap<&str, RequirementEvaluationStatus> = before
        .categories
        .first()
        .map(|c| {
            c.items
                .iter()
                .map(|i| (i.requirement_id.as_str(), i.status))
                .collect()
        })
        .unwrap_or_default();
    let a_map: BTreeMap<&str, RequirementEvaluationStatus> = after
        .categories
        .first()
        .map(|c| {
            c.items
                .iter()
                .map(|i| (i.requirement_id.as_str(), i.status))
                .collect()
        })
        .unwrap_or_default();

    let mut diffs = Vec::new();
    for (id, &a_status) in &a_map {
        let b_status = b_map
            .get(id)
            .copied()
            .unwrap_or(RequirementEvaluationStatus::Undetermined);
        if b_status != a_status {
            diffs.push(EvaluationDiffEntry {
                requirement_id: (*id).to_string(),
                before: b_status,
                after: a_status,
                note: format!("{} → {}", b_status.label_ja(), a_status.label_ja()),
            });
        }
    }
    diffs
}

/// 工務店に持っていく確認メモ（009 02 §1.2）。個人情報・チャット全文を一切含めない。
pub fn build_handover_memo_markdown(
    doc: &ProjectDocument,
    eval: &FloorplanEvaluationReport,
    adopted_rationale: &str,
    rejected_notes: &[String],
) -> String {
    let mut out = String::new();
    out.push_str(&format!(
        "# 工務店・設計士向け 確認メモ（{} / 図面rev={} / 条件版v{}）\n\n",
        doc.metadata.name, eval.document_revision, eval.requirements_version
    ));
    out.push_str("## ① 家づくりの目的と上位希望\n");
    out.push_str(&format!("- 評価サマリ: {}\n", eval.summary_line));
    if let Some(brief) = &doc.design_brief {
        out.push_str(&format!("- 優先順位: {:?}\n", brief.priority_ranking));
    }

    out.push_str("\n## ② 敷地・前提と仮定\n");
    if let Some(intake) = &doc.intake {
        out.push_str(&format!(
            "- 敷地区分: {}\n",
            match intake.site_mode {
                hap_model::IntakeSiteMode::Real => "実敷地",
                hap_model::IntakeSiteMode::Provisional => "仮敷地（要現地確認）",
            }
        ));
        for a in &intake.assumptions {
            out.push_str(&format!("- 仮定: {a}\n"));
        }
    }
    out.push_str("- ※住所・氏名・家族詳細・予算原文・チャット全文は含めていません。\n");

    out.push_str("\n## ③ 採用案と代替案を見送った理由\n");
    out.push_str(&format!("- 採用理由: {adopted_rationale}\n"));
    for r in rejected_notes {
        out.push_str(&format!("- 見送り理由: {r}\n"));
    }

    out.push_str("\n## ④ 8項目の根拠と未達・未判定\n");
    for cat in &eval.categories {
        out.push_str(&format!(
            "- {}: 達成{} / 未達{} / 未判定{} / 対象外{}\n",
            cat.label_ja,
            cat.satisfied_count,
            cat.unsatisfied_count,
            cat.undetermined_count,
            cat.not_applicable_count
        ));
    }

    out.push_str("\n## ⑤ 担当者別の宿題\n");
    let open_items: &[HandoverOpenItem] =
        doc.intake.as_ref().map_or(&[], |i| i.open_items.as_slice());
    if open_items.is_empty() {
        out.push_str("- 施主: 家具・乾燥機等の実寸確認\n");
        out.push_str("- 工務店: 標準仕様との差額・見積確認\n");
        out.push_str("- 設計士: 構造（耐力壁・柱）・法規・採光・隣家視線の現地確認\n");
    } else {
        for item in open_items {
            out.push_str(&format!(
                "- [{}] {}: {}\n",
                item.owner.label_ja(),
                item.topic,
                item.detail
            ));
        }
    }

    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use hap_model::{
        IntakeSiteMode, ProjectIntake, RequirementTimeScope, fixtures::sample_two_story_house,
    };

    #[test]
    fn evaluation_keeps_uncomputed_performance_as_undetermined_and_counts_unique_ids() {
        let mut doc = sample_two_story_house();
        doc.intake = Some(ProjectIntake {
            requirements_version: 1,
            site_mode: IntakeSiteMode::Provisional,
            requirements: vec![
                RequirementItem {
                    id: "REQ-THERMAL".to_string(),
                    source_answer_ids: vec![],
                    category: EvaluationCategory::WinterCold,
                    purpose: "冬の断熱性能を確認".to_string(),
                    means: None,
                    target_room_ids: vec![],
                    phase_scope: RequirementTimeScope::Current,
                    priority: RequirementPriority::Must,
                    polarity: RequirementPolarity::Affirm,
                    predicate: RequirementPredicate::SubjectiveOrUnverifiable {
                        description: "断熱等級6相当の計算結果確認".to_string(),
                    },
                    confirmed_by: None,
                    rationale: String::new(),
                    not_applicable: false,
                },
                RequirementItem {
                    id: "REQ-LDK".to_string(),
                    source_answer_ids: vec![],
                    category: EvaluationCategory::PlanRationalityA,
                    purpose: "1FにLDK".to_string(),
                    means: None,
                    target_room_ids: vec![],
                    phase_scope: RequirementTimeScope::Current,
                    priority: RequirementPriority::Must,
                    polarity: RequirementPolarity::Affirm,
                    predicate: RequirementPredicate::RoomFloor {
                        target_room_id: "r-ldk".to_string(),
                        room_kind: RoomKind::Living,
                        floor_index: 1,
                    },
                    confirmed_by: None,
                    rationale: String::new(),
                    not_applicable: false,
                },
            ],
            assumptions: vec!["仮敷地".to_string()],
            ..Default::default()
        });

        let report = evaluate_floorplan_against_intake(&doc);
        assert_eq!(report.must_total, 2);
        assert_eq!(report.must_satisfied, 1);
        assert_eq!(report.must_undetermined, 1);
        assert_eq!(report.summary_line, "必須2件中、達成1・未達0・未判定1");

        let memo = build_handover_memo_markdown(&doc, &report, "採光と動線の両立", &[]);
        assert!(memo.contains("工務店・設計士向け 確認メモ"));
        assert!(memo.contains("仮敷地"));
        assert!(memo.contains("必須2件中、達成1・未達0・未判定1"));
    }

    #[test]
    fn evaluation_reachability_detects_laundry_same_floor_and_missing_origin_as_unsatisfied() {
        let mut doc = sample_two_story_house();
        doc.intake = Some(ProjectIntake {
            requirements_version: 1,
            requirements: vec![
                RequirementItem {
                    id: "REQ-LAUNDRY-SAME".to_string(),
                    source_answer_ids: vec![],
                    category: EvaluationCategory::PlanStorageCirculationB,
                    purpose: "洗濯室から同階で寝室へ".to_string(),
                    means: None,
                    target_room_ids: vec![],
                    phase_scope: RequirementTimeScope::Current,
                    priority: RequirementPriority::Must,
                    polarity: RequirementPolarity::Affirm,
                    predicate: RequirementPredicate::Reachability {
                        origin_room_id: "r-wash".to_string(),
                        origin_kind: RoomKind::Washroom,
                        via_kinds: vec![],
                        destination_room_id: "r-bed".to_string(),
                        destination_kind: RoomKind::Bedroom,
                        forbidden_kinds: vec![],
                        disallow_stairs: true,
                        same_floor_only: true,
                    },
                    confirmed_by: None,
                    rationale: String::new(),
                    not_applicable: false,
                },
                RequirementItem {
                    id: "REQ-MISSING-ORIGIN".to_string(),
                    source_answer_ids: vec![],
                    category: EvaluationCategory::PlanStorageCirculationB,
                    purpose: "存在しない起点室からの到達".to_string(),
                    means: None,
                    target_room_ids: vec![],
                    phase_scope: RequirementTimeScope::Current,
                    priority: RequirementPriority::Must,
                    polarity: RequirementPolarity::Affirm,
                    predicate: RequirementPredicate::Reachability {
                        origin_room_id: "r-toilet".to_string(),
                        origin_kind: RoomKind::Toilet,
                        via_kinds: vec![],
                        destination_room_id: "r-ldk".to_string(),
                        destination_kind: RoomKind::Living,
                        forbidden_kinds: vec![],
                        disallow_stairs: false,
                        same_floor_only: false,
                    },
                    confirmed_by: None,
                    rationale: String::new(),
                    not_applicable: false,
                },
            ],
            ..Default::default()
        });

        let report = evaluate_floorplan_against_intake(&doc);
        // 両方とも Unsatisfied（起点室削除でも Undetermined で回避できない）
        assert_eq!(report.must_unsatisfied, 2);
        assert_eq!(report.must_undetermined, 0);
    }

    #[test]
    fn evaluation_distinguishes_same_kind_rooms_by_target_room_id_and_respects_avoid_empty() {
        let mut doc = sample_two_story_house();
        // 2Fの寝室を1室だけ残す（もう1室ある場合は別）
        doc.building.floors[1]
            .rooms
            .retain(|r| r.kind != RoomKind::Bedroom);
        let bed1_poly = vec![
            hap_model::Point2::new(0, 0),
            hap_model::Point2::new(3_640, 0),
            hap_model::Point2::new(3_640, 3_640),
            hap_model::Point2::new(0, 3_640),
        ]; // 13.25 m2
        doc.building.floors[1].rooms.push(hap_model::Room {
            id: RoomId::new_v4(),
            name: "子供室".to_string(),
            kind: RoomKind::Bedroom,
            polygon: bed1_poly,
            ceiling_height_override: None,
            is_void: false,
            finish_ref_id: None,
            notes: String::new(),
        });

        doc.intake = Some(ProjectIntake {
            requirements_version: 1,
            requirements: vec![
                RequirementItem {
                    id: "REQ-CHILD-1".to_string(),
                    source_answer_ids: vec![],
                    category: EvaluationCategory::PlanRationalityA,
                    purpose: "子供室1 2F 7.45m2以上".to_string(),
                    means: None,
                    target_room_ids: vec!["child-1".to_string()],
                    phase_scope: RequirementTimeScope::Current,
                    priority: RequirementPriority::Must,
                    polarity: RequirementPolarity::Affirm,
                    predicate: RequirementPredicate::RoomAreaRangeMm2 {
                        target_room_id: "child-1".to_string(),
                        room_kind: RoomKind::Bedroom,
                        min_area_mm2: Some(7_452_900),
                        max_area_mm2: None,
                    },
                    confirmed_by: None,
                    rationale: String::new(),
                    not_applicable: false,
                },
                RequirementItem {
                    id: "REQ-CHILD-2".to_string(),
                    source_answer_ids: vec![],
                    category: EvaluationCategory::PlanRationalityA,
                    purpose: "子供室2 2F 9.93m2以上".to_string(),
                    means: None,
                    target_room_ids: vec!["child-2".to_string()],
                    phase_scope: RequirementTimeScope::Current,
                    priority: RequirementPriority::Must,
                    polarity: RequirementPolarity::Affirm,
                    predicate: RequirementPredicate::RoomAreaRangeMm2 {
                        target_room_id: "child-2".to_string(),
                        room_kind: RoomKind::Bedroom,
                        min_area_mm2: Some(9_937_200),
                        max_area_mm2: None,
                    },
                    confirmed_by: None,
                    rationale: String::new(),
                    not_applicable: false,
                },
                RequirementItem {
                    id: "REQ-AVOID-EMPTY".to_string(),
                    source_answer_ids: vec![],
                    category: EvaluationCategory::Concept,
                    purpose: "バルコニーなし".to_string(),
                    means: None,
                    target_room_ids: vec![],
                    phase_scope: RequirementTimeScope::Current,
                    priority: RequirementPriority::Must,
                    polarity: RequirementPolarity::Avoid,
                    predicate: RequirementPredicate::RoomAreaRangeMm2 {
                        target_room_id: String::new(),
                        room_kind: RoomKind::Balcony,
                        min_area_mm2: Some(1_000_000),
                        max_area_mm2: None,
                    },
                    confirmed_by: None,
                    rationale: String::new(),
                    not_applicable: false,
                },
            ],
            ..Default::default()
        });

        let report = evaluate_floorplan_against_intake(&doc);
        // 寝室が1室しかないため REQ-CHILD-2 は達成、REQ-CHILD-1 は未達（二重割当しない）
        // REQ-AVOID-EMPTY は対象室0室かつ is_avoid=true のため達成
        assert_eq!(report.must_total, 3);
        assert_eq!(report.must_satisfied, 2);
        assert_eq!(report.must_unsatisfied, 1);
    }
}
