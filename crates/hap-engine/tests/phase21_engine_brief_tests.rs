use hap_engine::{ChangeSource, PatchBatch, PatchEngine, PatchOp};
use hap_model::fixtures::sample_two_story_house;
use hap_model::{ALL_DESIGN_PRINCIPLE_AXES, DesignBrief, DesignPrincipleAxis};

#[test]
fn update_design_brief_supports_undo_redo_and_ignores_member_locks() {
    let mut doc = sample_two_story_house();
    // 全部材をロックした状態でも DesignBrief 更新は LockSet 対象外で許可される
    doc.locks.site_locked = true;
    doc.locks.roof_locked = true;
    let mut engine = PatchEngine::new(doc);

    let brief = DesignBrief {
        priority_ranking: vec![
            DesignPrincipleAxis::StructureCost,
            DesignPrincipleAxis::StorageFirst,
            DesignPrincipleAxis::DailyCirculation,
            DesignPrincipleAxis::ZoningAcoustics,
            DesignPrincipleAxis::PassiveSite,
            DesignPrincipleAxis::SpatialComfort,
            DesignPrincipleAxis::FutureFlexibility,
        ],
        must_haves: vec!["1Fファミリークローゼット".to_string()],
        avoid_list: vec!["無駄な廊下".to_string()],
        tradeoff_summary: "箱形総二階でコストと耐震を優先".to_string(),
    };

    let res = engine
        .apply(&PatchBatch {
            idempotency_key: "brief-1".to_string(),
            source: ChangeSource::AiProposal,
            description: "Update brief".to_string(),
            operations: vec![PatchOp::UpdateDesignBrief {
                brief: Some(brief.clone()),
            }],
        })
        .unwrap();
    assert_eq!(res.revision, 2);
    assert_eq!(engine.document().design_brief.as_ref(), Some(&brief));

    // Undo / Redo
    engine.undo().unwrap();
    assert_eq!(engine.document().design_brief, None);
    engine.redo().unwrap();
    assert_eq!(engine.document().design_brief.as_ref(), Some(&brief));

    // 不変条件違反の brief は拒否される
    let mut bad = brief;
    bad.priority_ranking = ALL_DESIGN_PRINCIPLE_AXES[..5].to_vec();
    let err = engine.apply(&PatchBatch {
        idempotency_key: "brief-bad".to_string(),
        source: ChangeSource::Human,
        description: "Invalid brief".to_string(),
        operations: vec![PatchOp::UpdateDesignBrief { brief: Some(bad) }],
    });
    assert!(err.is_err());
}
