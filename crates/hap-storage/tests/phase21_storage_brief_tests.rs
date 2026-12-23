use std::path::PathBuf;

use hap_model::fixtures::sample_two_story_house;
use hap_model::{ALL_DESIGN_PRINCIPLE_AXES, DesignBrief, SCHEMA_VERSION};
use hap_storage::{load_project, save_project};
use uuid::Uuid;

struct TempDirGuard(PathBuf);

impl TempDirGuard {
    fn new(prefix: &str) -> Self {
        let path = std::env::temp_dir().join(format!("{prefix}-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&path).unwrap();
        Self(path)
    }
}

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn t21_01_savefile_roundtrip_with_and_without_design_brief() {
    let dir = TempDirGuard::new("hap-t21-01-storage");
    assert_eq!(SCHEMA_VERSION, 2);

    // 1. design_brief = None
    let doc_none = sample_two_story_house();
    let path_none = dir.0.join("none.hap-savefile");
    save_project(&path_none, &doc_none, &[]).unwrap();
    let loaded_none = load_project(&path_none).unwrap();
    assert_eq!(loaded_none.document.design_brief, None);

    // 2. design_brief = Some(...)
    let mut doc_some = sample_two_story_house();
    doc_some.design_brief = Some(DesignBrief {
        priority_ranking: ALL_DESIGN_PRINCIPLE_AXES.to_vec(),
        must_haves: vec!["LDK20畳".to_string(), "玄関土間収納".to_string()],
        avoid_list: vec!["北側リビング".to_string()],
        tradeoff_summary: "家事動線と収納を最優先".to_string(),
    });
    let path_some = dir.0.join("some.hap-savefile");
    save_project(&path_some, &doc_some, &[]).unwrap();
    let loaded_some = load_project(&path_some).unwrap();
    assert_eq!(loaded_some.document.design_brief, doc_some.design_brief);
}
