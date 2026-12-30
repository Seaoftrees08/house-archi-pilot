use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};

use hap_model::{ProjectId, ProjectIntake};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{StorageError, atomic_replace_file};

/// アプリローカル領域に保存する未確定の事前票下書き。
///
/// `.hap-savefile` や `ProjectDocument.revision` は一切変更しない。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct IntakeDraftFile {
    pub project_id: ProjectId,
    pub base_revision: u64,
    pub saved_at_utc: String,
    pub draft: ProjectIntake,
}

/// 下書き再開時のステータス（版差分の有無を明示）。
#[derive(Debug, Clone, PartialEq)]
pub struct IntakeDraftResumeStatus {
    pub file: IntakeDraftFile,
    pub revision_diverged: bool,
    pub current_revision: u64,
}

fn intake_draft_path(local_data_dir: &Path, project_id: ProjectId) -> PathBuf {
    local_data_dir
        .join("intake-drafts")
        .join(format!("{project_id}.json"))
}

/// 未確定の事前票下書きをアプリローカル領域へ原子的に保存する。
pub fn save_intake_draft(
    local_data_dir: &Path,
    project_id: ProjectId,
    base_revision: u64,
    saved_at_utc: &str,
    draft: &ProjectIntake,
) -> Result<PathBuf, StorageError> {
    draft.validate_invariants()?;
    let target = intake_draft_path(local_data_dir, project_id);
    if let Some(parent) = target.parent() {
        fs::create_dir_all(parent)?;
    }

    let payload = IntakeDraftFile {
        project_id,
        base_revision,
        saved_at_utc: saved_at_utc.to_string(),
        draft: draft.clone(),
    };
    let bytes = serde_json::to_vec_pretty(&payload)?;

    let tmp_path = target.with_extension(format!("tmp-{}", Uuid::new_v4()));
    {
        let mut f = File::create(&tmp_path)?;
        f.write_all(&bytes)?;
        f.sync_all()?;
    }
    if let Err(err) = atomic_replace_file(&tmp_path, &target) {
        let _ = fs::remove_file(&tmp_path);
        return Err(StorageError::Io(err));
    }
    Ok(target)
}

/// 保存済みの事前票下書きを読み込み、現在リビジョンとの差異を返す。
pub fn load_intake_draft(
    local_data_dir: &Path,
    project_id: ProjectId,
    current_revision: u64,
) -> Result<Option<IntakeDraftResumeStatus>, StorageError> {
    let target = intake_draft_path(local_data_dir, project_id);
    if !target.exists() {
        return Ok(None);
    }
    let bytes = fs::read(&target)?;
    let file: IntakeDraftFile = serde_json::from_slice(&bytes)?;
    file.draft.validate_invariants()?;
    Ok(Some(IntakeDraftResumeStatus {
        revision_diverged: file.base_revision != current_revision,
        current_revision,
        file,
    }))
}

/// 保存済みの事前票下書きを削除する（存在しなくても Ok）。
pub fn delete_intake_draft(
    local_data_dir: &Path,
    project_id: ProjectId,
) -> Result<(), StorageError> {
    let target = intake_draft_path(local_data_dir, project_id);
    if target.exists() {
        fs::remove_file(&target)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use hap_model::{
        AreaUnit, AreaValue, IntakeAnswer, IntakeAnswerStatus, IntakeSource, IntakeValue,
        ProjectDocument, RequirementPolarity, RequirementPriority, RoomKind, RoomRequestValue,
        fixtures::empty_project,
    };
    use hap_model::ModuleGrid;

    #[test]
    fn old_document_without_intake_loads_as_none() {
        let doc = empty_project("Legacy Project", ModuleGrid::Shaku910 {});
        let mut value = serde_json::to_value(&doc).unwrap();
        value.as_object_mut().unwrap().remove("intake");
        let loaded: ProjectDocument = serde_json::from_value(value).unwrap();
        assert!(loaded.intake.is_none());
        assert_eq!(loaded.revision, 0);
    }

    #[test]
    fn save_and_resume_intake_draft_preserves_distinct_room_ids_and_detects_revision_diff() {
        let dir = std::env::temp_dir().join(format!("hap-intake-draft-test-{}", Uuid::new_v4()));
        let project_id = ProjectId::new_v4();
        let draft = ProjectIntake {
            answers: vec![
                IntakeAnswer {
                    answer_id: "ans-child-1".to_string(),
                    question_id: "B6".to_string(),
                    instance_id: Some("room-child-1".to_string()),
                    status: IntakeAnswerStatus::Answered,
                    priority: Some(RequirementPriority::Must),
                    polarity: Some(RequirementPolarity::Affirm),
                    value: IntakeValue::RoomRequest {
                        value: RoomRequestValue {
                            target_room_id: "room-child-1".to_string(),
                            room_kind: RoomKind::Bedroom,
                            name: "子供室".to_string(),
                            floor_index: Some(2),
                            min_area: Some(AreaValue {
                                original_value: 4.5,
                                original_unit: AreaUnit::Jo,
                                conversion_basis: "1帖=1.6562㎡(910mmモジュール2マス)".to_string(),
                                area_mm2: 7_452_900,
                            }),
                            preferred_area: None,
                            sharable: false,
                            furniture_dims_mm: vec![],
                        },
                    },
                    free_text: None,
                    source: IntakeSource::Client,
                    confirmed: false,
                },
                IntakeAnswer {
                    answer_id: "ans-child-2".to_string(),
                    question_id: "B6".to_string(),
                    instance_id: Some("room-child-2".to_string()),
                    status: IntakeAnswerStatus::Answered,
                    priority: Some(RequirementPriority::Must),
                    polarity: Some(RequirementPolarity::Affirm),
                    value: IntakeValue::RoomRequest {
                        value: RoomRequestValue {
                            target_room_id: "room-child-2".to_string(),
                            room_kind: RoomKind::Bedroom,
                            name: "子供室".to_string(),
                            floor_index: Some(2),
                            min_area: Some(AreaValue {
                                original_value: 4.5,
                                original_unit: AreaUnit::Jo,
                                conversion_basis: "1帖=1.6562㎡(910mmモジュール2マス)".to_string(),
                                area_mm2: 7_452_900,
                            }),
                            preferred_area: None,
                            sharable: false,
                            furniture_dims_mm: vec![],
                        },
                    },
                    free_text: None,
                    source: IntakeSource::Client,
                    confirmed: false,
                },
            ],
            ..Default::default()
        };

        save_intake_draft(&dir, project_id, 3, "2026-12-30T00:00:00Z", &draft).unwrap();
        let resumed_same = load_intake_draft(&dir, project_id, 3).unwrap().unwrap();
        assert!(!resumed_same.revision_diverged);
        assert_eq!(resumed_same.file.draft.answers.len(), 2);

        let resumed_diverged = load_intake_draft(&dir, project_id, 4).unwrap().unwrap();
        assert!(resumed_diverged.revision_diverged);
        assert_eq!(resumed_diverged.file.base_revision, 3);
        assert_eq!(resumed_diverged.current_revision, 4);

        delete_intake_draft(&dir, project_id).unwrap();
        assert!(load_intake_draft(&dir, project_id, 4).unwrap().is_none());
        let _ = fs::remove_dir_all(&dir);
    }
}
