use hap_model::{
    AreaUnit, AreaValue, EvaluationCategory, IntakeAnswer, IntakeAnswerStatus, IntakeSiteMode,
    IntakeSource, IntakeValue, ProjectIntake, RequirementItem, RequirementPolarity,
    RequirementPredicate, RequirementPriority, RequirementTimeScope, RoomKind, RoomRequestValue,
};
use serde::{Deserialize, Serialize};

/// 02 §2.3 比較試験用の匿名固定入力ケース。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EvalCaseFixture {
    pub case_id: String,
    /// 類型（hiraya / two_story / partial_two_story / narrow / two_family / aging_1f / infeasible）
    pub archetype: String,
    pub feasible: bool,
    pub summary: String,
    pub intake: ProjectIntake,
}

fn area_jo(jo: f64) -> AreaValue {
    let area_mm2 = (jo * 1_656_200.0).round() as i64;
    AreaValue {
        original_value: jo,
        original_unit: AreaUnit::Jo,
        conversion_basis: "1帖=1.6562㎡(910mmモジュール2マス)".to_string(),
        area_mm2,
    }
}

fn make_room_answer(
    id: &str,
    room_id: &str,
    kind: RoomKind,
    name: &str,
    floor_index: Option<i32>,
    min_jo: f64,
    sharable: bool,
) -> IntakeAnswer {
    IntakeAnswer {
        answer_id: id.to_string(),
        question_id: "B6".to_string(),
        instance_id: Some(room_id.to_string()),
        status: IntakeAnswerStatus::Answered,
        priority: Some(RequirementPriority::Must),
        polarity: Some(RequirementPolarity::Affirm),
        value: IntakeValue::RoomRequest {
            value: RoomRequestValue {
                target_room_id: room_id.to_string(),
                room_kind: kind,
                name: name.to_string(),
                floor_index,
                min_area: Some(area_jo(min_jo)),
                preferred_area: Some(area_jo(min_jo + 1.0)),
                sharable,
                furniture_dims_mm: vec![],
            },
        },
        free_text: None,
        source: IntakeSource::Client,
        confirmed: true,
    }
}

fn base_case(case_id: &str, archetype: &str, feasible: bool, summary: &str) -> EvalCaseFixture {
    EvalCaseFixture {
        case_id: case_id.to_string(),
        archetype: archetype.to_string(),
        feasible,
        summary: summary.to_string(),
        intake: ProjectIntake {
            requirements_version: 1,
            site_mode: IntakeSiteMode::Provisional,
            answers: vec![
                make_room_answer(
                    "a-ldk",
                    "r-ldk",
                    RoomKind::Living,
                    "LDK",
                    Some(1),
                    16.0,
                    false,
                ),
                make_room_answer(
                    "a-ent",
                    "r-ent",
                    RoomKind::Entrance,
                    "玄関",
                    Some(1),
                    3.0,
                    false,
                ),
                make_room_answer(
                    "a-wash",
                    "r-wash",
                    RoomKind::Washroom,
                    "洗面脱衣",
                    Some(1),
                    2.0,
                    false,
                ),
                make_room_answer(
                    "a-bath",
                    "r-bath",
                    RoomKind::Bathroom,
                    "浴室",
                    Some(1),
                    2.0,
                    false,
                ),
                make_room_answer(
                    "a-wc1",
                    "r-wc1",
                    RoomKind::Toilet,
                    "1Fトイレ",
                    Some(1),
                    1.0,
                    false,
                ),
            ],
            requirements: vec![RequirementItem {
                id: "REQ-LDK".to_string(),
                source_answer_ids: vec!["a-ldk".to_string()],
                category: EvaluationCategory::PlanRationalityA,
                purpose: "家族が集まるLDKを1階に確保".to_string(),
                means: None,
                target_room_ids: vec!["r-ldk".to_string()],
                phase_scope: RequirementTimeScope::Both,
                priority: RequirementPriority::Must,
                polarity: RequirementPolarity::Affirm,
                predicate: RequirementPredicate::RoomCount {
                    room_kind: RoomKind::Living,
                    floor_index: Some(1),
                    min_count: 1,
                    max_count: None,
                },
                confirmed_by: Some("fixture".to_string()),
                rationale: "評価基準".to_string(),
                not_applicable: false,
            }],
            assumptions: vec!["仮敷地・標準仕様".to_string()],
            open_items: vec![],
            snapshot: None,
            needs_reconfirm_ids: vec![],
        },
    }
}

/// 6類型×2件（12件）＋成立不能2件（面積矛盾・配置不能）の匿名固定ケース一式を返す。
pub fn default_eval_fixtures() -> Vec<EvalCaseFixture> {
    let mut cases = vec![
        base_case("hiraya-01", "hiraya", true, "平屋3LDKコンパクト"),
        base_case("hiraya-02", "hiraya", true, "平屋2LDK回遊動線"),
        base_case("two-story-01", "two_story", true, "総二階4LDK標準"),
        base_case("two-story-02", "two_story", true, "総二階3LDK+書斎"),
        base_case(
            "partial-2f-01",
            "partial_two_story",
            true,
            "部分二階32〜35坪（008事例相当）",
        ),
        base_case(
            "partial-2f-02",
            "partial_two_story",
            true,
            "部分二階南バルコニー付",
        ),
        base_case("narrow-01", "narrow", true, "狭小間口5.46m 2階建て"),
        base_case("narrow-02", "narrow", true, "狭小縦長敷地3LDK"),
        base_case(
            "two-family-01",
            "two_family",
            true,
            "二世帯一部共用（1F親・2F子）",
        ),
        base_case("two-family-02", "two_family", true, "二世帯玄関分離"),
        base_case(
            "aging-1f-01",
            "aging_1f",
            true,
            "将来1階完結（1F主寝室+水回り）",
        ),
        base_case(
            "aging-1f-02",
            "aging_1f",
            true,
            "将来1階完結（夜間トイレ近接）",
        ),
        base_case(
            "infeasible-area-01",
            "infeasible",
            false,
            "面積矛盾: 80セルに84セル必須要求",
        ),
        base_case(
            "infeasible-conflict-01",
            "infeasible",
            false,
            "必須と禁止の衝突ケース",
        ),
    ];

    // 面積矛盾ケースへ追加の必須室を付与
    if let Some(c) = cases.iter_mut().find(|c| c.case_id == "infeasible-area-01") {
        c.intake.answers.push(make_room_answer(
            "a-study",
            "r-study",
            RoomKind::Bedroom,
            "書斎",
            Some(1),
            3.0,
            false,
        ));
    }

    // 必須と禁止の衝突ケースへ矛盾条件を付与
    if let Some(c) = cases
        .iter_mut()
        .find(|c| c.case_id == "infeasible-conflict-01")
    {
        c.intake.requirements.push(RequirementItem {
            id: "REQ-NO-LDK".to_string(),
            source_answer_ids: vec!["a-ldk".to_string()],
            category: EvaluationCategory::Concept,
            purpose: "1階LDKを避ける（意図的矛盾テスト）".to_string(),
            means: None,
            target_room_ids: vec!["r-ldk".to_string()],
            phase_scope: RequirementTimeScope::Current,
            priority: RequirementPriority::Must,
            polarity: RequirementPolarity::Avoid,
            predicate: RequirementPredicate::RoomCount {
                room_kind: RoomKind::Living,
                floor_index: Some(1),
                min_count: 1,
                max_count: None,
            },
            confirmed_by: Some("fixture".to_string()),
            rationale: "衝突検出テスト".to_string(),
            not_applicable: false,
        });
    }

    cases
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_eval_fixtures_cover_all_six_archetypes_and_infeasible_cases() {
        let fixtures = default_eval_fixtures();
        assert_eq!(fixtures.len(), 14);
        assert_eq!(fixtures.iter().filter(|f| f.feasible).count(), 12);
        assert_eq!(fixtures.iter().filter(|f| !f.feasible).count(), 2);
    }
}
