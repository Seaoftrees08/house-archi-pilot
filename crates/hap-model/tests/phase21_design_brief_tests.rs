use hap_model::fixtures::empty_project;
use hap_model::{
    ALL_DESIGN_PRINCIPLE_AXES, CoreError, DesignBrief, DesignPrincipleAxis,
    MAX_DESIGN_BRIEF_AVOIDS, MAX_DESIGN_BRIEF_ITEM_CHARS, MAX_DESIGN_BRIEF_MUST_HAVES,
    MAX_DESIGN_BRIEF_TRADEOFF_CHARS,
    ModuleGrid, ProjectDocument,
};

fn valid_brief() -> DesignBrief {
    DesignBrief {
        priority_ranking: ALL_DESIGN_PRINCIPLE_AXES.to_vec(),
        must_haves: vec!["南向きLDK".to_string(), "パントリー".to_string()],
        avoid_list: vec!["リビング横トイレ".to_string()],
        tradeoff_summary: "収納と動線を優先し、廊下は最小限にする。".to_string(),
    }
}

#[test]
fn t21_01_design_brief_none_omitted_and_some_roundtrips() {
    let mut doc = empty_project("brief-test", ModuleGrid::Shaku910 {});
    assert!(doc.design_brief.is_none());

    let json_none = serde_json::to_value(&doc).unwrap();
    assert!(
        json_none.get("design_brief").is_none(),
        "design_brief=None must not emit key"
    );

    // 後方互換: design_brief 欠落 JSON をそのまま復元できる
    let decoded_none: ProjectDocument = serde_json::from_value(json_none).unwrap();
    assert_eq!(decoded_none.design_brief, None);
    decoded_none.validate_invariants().unwrap();

    // Some(brief) の往復一致
    doc.design_brief = Some(valid_brief());
    doc.validate_invariants().unwrap();
    let json_some = serde_json::to_string(&doc).unwrap();
    assert!(json_some.contains("\"design_brief\""));
    let decoded_some: ProjectDocument = serde_json::from_str(&json_some).unwrap();
    assert_eq!(decoded_some.design_brief, doc.design_brief);
    decoded_some.validate_invariants().unwrap();
}

#[test]
fn t21_01_invariants_reject_invalid_ranking_hap_model_130() {
    let mut doc = empty_project("bad-rank", ModuleGrid::Shaku910 {});

    // 欠落（6軸）
    let mut b_short = valid_brief();
    b_short.priority_ranking.pop();
    doc.design_brief = Some(b_short);
    assert!(matches!(
        doc.validate_invariants(),
        Err(CoreError::InvariantViolation {
            code: "HAP-MODEL-130",
            ..
        })
    ));

    // 重複あり（7要素だがユニーク6軸）
    let mut b_dup = valid_brief();
    b_dup.priority_ranking[6] = DesignPrincipleAxis::ZoningAcoustics;
    doc.design_brief = Some(b_dup);
    assert!(matches!(
        doc.validate_invariants(),
        Err(CoreError::InvariantViolation {
            code: "HAP-MODEL-130",
            ..
        })
    ));
}

#[test]
fn t21_01_invariants_reject_oversized_fields_hap_model_131() {
    let mut doc = empty_project("bad-size", ModuleGrid::Shaku910 {});

    // must_haves 件数超過（21件拒否）
    let mut b_many = valid_brief();
    b_many.must_haves = (0..=MAX_DESIGN_BRIEF_MUST_HAVES)
        .map(|i| format!("item-{i}"))
        .collect();
    doc.design_brief = Some(b_many);
    assert!(matches!(
        doc.validate_invariants(),
        Err(CoreError::InvariantViolation {
            code: "HAP-MODEL-131",
            ..
        })
    ));

    // must_haves 文字数超過（UTF-8日本語文字数境界）
    let mut b_long_must = valid_brief();
    b_long_must.must_haves = vec!["あ".repeat(MAX_DESIGN_BRIEF_ITEM_CHARS + 1)];
    doc.design_brief = Some(b_long_must);
    assert!(matches!(
        doc.validate_invariants(),
        Err(CoreError::InvariantViolation {
            code: "HAP-MODEL-131",
            ..
        })
    ));

    // avoid_list 件数超過（13件拒否）
    let mut b_many_avoid = valid_brief();
    b_many_avoid.avoid_list = (0..=MAX_DESIGN_BRIEF_AVOIDS)
        .map(|i| format!("avoid-{i}"))
        .collect();
    doc.design_brief = Some(b_many_avoid);
    assert!(matches!(
        doc.validate_invariants(),
        Err(CoreError::InvariantViolation {
            code: "HAP-MODEL-131",
            ..
        })
    ));

    // avoid_list 文字数超過
    let mut b_long_avoid = valid_brief();
    b_long_avoid.avoid_list = vec!["い".repeat(MAX_DESIGN_BRIEF_ITEM_CHARS + 1)];
    doc.design_brief = Some(b_long_avoid);
    assert!(matches!(
        doc.validate_invariants(),
        Err(CoreError::InvariantViolation {
            code: "HAP-MODEL-131",
            ..
        })
    ));

    // tradeoff_summary 文字数超過
    let mut b_long_summary = valid_brief();
    b_long_summary.tradeoff_summary = "う".repeat(MAX_DESIGN_BRIEF_TRADEOFF_CHARS + 1);
    doc.design_brief = Some(b_long_summary);
    assert!(matches!(
        doc.validate_invariants(),
        Err(CoreError::InvariantViolation {
            code: "HAP-MODEL-131",
            ..
        })
    ));

    // 境界値ちょうど（80文字 / 240文字 / must_haves=20件 / avoid_list=12件）は通過
    let b_exact = DesignBrief {
        priority_ranking: ALL_DESIGN_PRINCIPLE_AXES.to_vec(),
        must_haves: vec!["あ".repeat(MAX_DESIGN_BRIEF_ITEM_CHARS); MAX_DESIGN_BRIEF_MUST_HAVES],
        avoid_list: vec!["い".repeat(MAX_DESIGN_BRIEF_ITEM_CHARS); MAX_DESIGN_BRIEF_AVOIDS],
        tradeoff_summary: "う".repeat(MAX_DESIGN_BRIEF_TRADEOFF_CHARS),
    };
    doc.design_brief = Some(b_exact);
    doc.validate_invariants().unwrap();
}
