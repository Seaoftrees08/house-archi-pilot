use std::fs::File;
use std::io::Write;
use std::path::PathBuf;

use hap_model::fixtures::sample_two_story_house;
use hap_model::{
    AiActivityItem, AiActivityKind, AiActivityStatus, AiChatMessageRecord, AiSessionRecord,
    SCHEMA_VERSION, ThinkingEffort,
};
use hap_storage::{SavefileManifest, StorageError, load_project, save_project};
use sha2::{Digest, Sha256};
use uuid::Uuid;
use zip::ZipWriter;
use zip::write::SimpleFileOptions;

struct TempDirGuard {
    path: PathBuf,
}

impl TempDirGuard {
    fn new(prefix: &str) -> Self {
        let path = std::env::temp_dir().join(format!("{prefix}-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&path).unwrap();
        Self { path }
    }

    fn path(&self) -> &std::path::Path {
        &self.path
    }
}

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

fn sha256_hex(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    hasher
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect::<String>()
}

#[test]
fn t_20_01_v2_activities_roundtrip_and_v1_migration_and_v3_rejection() {
    let dir = TempDirGuard::new("hap-t20-01");
    assert_eq!(SCHEMA_VERSION, 3);

    let activity = AiActivityItem {
        id: "thinking-1".to_string(),
        kind: AiActivityKind::Thinking,
        status: AiActivityStatus::Completed,
        summary: "Thought for 7s".to_string(),
        detail: Some("南側採光と家事動線を検討しました。".to_string()),
        duration_ms: Some(7_250),
        badge: Some("Stage 1".to_string()),
    };

    // 1. v3 activities 往復一致（ai_sessions + ai_chat_history）
    let mut doc = sample_two_story_house();
    let msg = AiChatMessageRecord {
        id: "msg-1".to_string(),
        role: "assistant".to_string(),
        text: "間取り案を作成しました。".to_string(),
        run_id: Some("run-1".to_string()),
        outcome: Some("waiting_for_approval".to_string()),
        diagnostics: vec![],
        questions: vec![],
        activities: vec![activity.clone()],
        citations: vec![],
        timestamp: "2026-12-23T11:00:00Z".to_string(),
    };
    doc.ai_chat_history.push(msg.clone());
    doc.ai_sessions.push(AiSessionRecord {
        session_id: "default".to_string(),
        title: "既定セッション".to_string(),
        created_at: "2026-12-23T11:00:00Z".to_string(),
        updated_at: "2026-12-23T11:00:00Z".to_string(),
        profile_id: None,
        thinking_effort: ThinkingEffort::Medium,
        messages: vec![msg],
    });

    let v3_cur_path = dir.path().join("v3.hap-savefile");
    save_project(&v3_cur_path, &doc, &[]).unwrap();
    let loaded_v3 = load_project(&v3_cur_path).unwrap();
    assert_eq!(loaded_v3.document.schema_version, 3);
    assert_eq!(
        loaded_v3.document.ai_chat_history[0].activities,
        vec![activity.clone()]
    );
    assert_eq!(
        loaded_v3.document.ai_sessions[0].messages[0].activities,
        vec![activity]
    );

    // 2. 旧 v1 ファイル（manifest=1, project=1, activities キー欠落）を透過マイグレーションして読込
    let mut v1_val = serde_json::to_value(sample_two_story_house()).unwrap();
    let v1_obj = v1_val.as_object_mut().unwrap();
    v1_obj.insert("schema_version".to_string(), serde_json::json!(1));
    v1_obj.insert(
        "ai_chat_history".to_string(),
        serde_json::json!([
            {
                "id": "legacy-msg-1",
                "role": "assistant",
                "text": "旧v1メッセージ",
                "timestamp": "2026-12-01T00:00:00Z"
            }
        ]),
    );
    v1_obj.insert(
        "ai_sessions".to_string(),
        serde_json::json!([
            {
                "session_id": "legacy",
                "title": "旧セッション",
                "created_at": "2026-12-01T00:00:00Z",
                "updated_at": "2026-12-01T00:00:00Z",
                "messages": [
                    {
                        "id": "legacy-sess-msg-1",
                        "role": "assistant",
                        "text": "旧v1セッションメッセージ",
                        "timestamp": "2026-12-01T00:00:00Z"
                    }
                ]
            }
        ]),
    );
    let v1_bytes = serde_json::to_vec(&v1_val).unwrap();
    let v1_manifest = SavefileManifest {
        format_version: 1,
        schema_version: 1,
        app_version: "0.1.0".to_string(),
        project_sha256: sha256_hex(&v1_bytes),
        assets: vec![],
    };
    let v1_path = dir.path().join("legacy_v1.hap-savefile");
    {
        let f = File::create(&v1_path).unwrap();
        let mut zw = ZipWriter::new(f);
        let opts = SimpleFileOptions::default();
        zw.start_file("manifest.json", opts).unwrap();
        zw.write_all(&serde_json::to_vec(&v1_manifest).unwrap())
            .unwrap();
        zw.start_file("project.json", opts).unwrap();
        zw.write_all(&v1_bytes).unwrap();
        zw.finish().unwrap();
    }
    let loaded_v1 = load_project(&v1_path).expect("v1 savefile must migrate transparently to v3");
    assert_eq!(loaded_v1.document.schema_version, 3);
    assert!(loaded_v1.document.ai_chat_history[0].activities.is_empty());
    assert!(
        loaded_v1.document.ai_sessions[0].messages[0]
            .activities
            .is_empty()
    );

    // 2b. 旧 v2 ファイル（manifest=2, project=2, stair新フィールド欠落）を透過マイグレーションして読込
    let mut v2_val = serde_json::to_value(sample_two_story_house()).unwrap();
    let v2_obj = v2_val.as_object_mut().unwrap();
    v2_obj.insert("schema_version".to_string(), serde_json::json!(2));
    if let Some(stair) = v2_obj
        .get_mut("building")
        .and_then(|b| b.get_mut("floors"))
        .and_then(|fs| fs.get_mut(0))
        .and_then(|f| f.get_mut("stairs"))
        .and_then(|ss| ss.get_mut(0))
        .and_then(|s| s.as_object_mut())
    {
        stair.remove("entry_side");
        stair.remove("exit_side");
        stair.remove("turn_direction");
        stair.remove("corner_style");
    }
    let v2_bytes = serde_json::to_vec(&v2_val).unwrap();
    let v2_manifest = SavefileManifest {
        format_version: 1,
        schema_version: 2,
        app_version: "0.1.0".to_string(),
        project_sha256: sha256_hex(&v2_bytes),
        assets: vec![],
    };
    let v2_path = dir.path().join("legacy_v2.hap-savefile");
    {
        let f = File::create(&v2_path).unwrap();
        let mut zw = ZipWriter::new(f);
        let opts = SimpleFileOptions::default();
        zw.start_file("manifest.json", opts).unwrap();
        zw.write_all(&serde_json::to_vec(&v2_manifest).unwrap())
            .unwrap();
        zw.start_file("project.json", opts).unwrap();
        zw.write_all(&v2_bytes).unwrap();
        zw.finish().unwrap();
    }
    let loaded_v2 = load_project(&v2_path).expect("v2 savefile must migrate transparently to v3");
    assert_eq!(loaded_v2.document.schema_version, 3);
    assert_eq!(
        loaded_v2.document.building.floors[0].stairs[0].entry_side,
        None
    );

    // 3. 未来 v4 ファイル（manifest=4）は UnsupportedSchemaVersion(4) で拒否
    let mut v4_doc = sample_two_story_house();
    v4_doc.schema_version = 4;
    let v4_bytes = serde_json::to_vec(&v4_doc).unwrap();
    let v4_manifest = SavefileManifest {
        format_version: 1,
        schema_version: 4,
        app_version: "2.0.0".to_string(),
        project_sha256: sha256_hex(&v4_bytes),
        assets: vec![],
    };
    let v4_path = dir.path().join("future_v4.hap-savefile");
    {
        let f = File::create(&v4_path).unwrap();
        let mut zw = ZipWriter::new(f);
        let opts = SimpleFileOptions::default();
        zw.start_file("manifest.json", opts).unwrap();
        zw.write_all(&serde_json::to_vec(&v4_manifest).unwrap())
            .unwrap();
        zw.start_file("project.json", opts).unwrap();
        zw.write_all(&v4_bytes).unwrap();
        zw.finish().unwrap();
    }
    assert!(matches!(
        load_project(&v4_path),
        Err(StorageError::UnsupportedSchemaVersion(4))
    ));
}
