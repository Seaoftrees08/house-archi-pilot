use std::fs;
use std::path::PathBuf;
use std::sync::Arc;

use hap_ai::{
    InMemoryCredentialStore, LlmResponse, MockLlmProvider, ProposeLayoutPatchArgs, TokenUsage,
};
use hap_app_api::{AppController, CalculationKind, DomainEvent, UiCommand};
use hap_engine::{ChangeSource, PatchBatch, PatchOp};
use hap_model::fixtures::empty_project;
use hap_model::{
    Floor, FloorId, LockTarget, Mm, ModuleGrid, PluginId, Point2, RoadEdge, Room, RoomId, RoomKind,
    Site, SiteRegulations, Wall, WallId, WallRole,
};
use hap_plugin_api::{PluginCapability, PluginExtensionPatch, PluginKind, PluginManifest};
use hap_storage::LIVE_SCENE_FILENAME;
use uuid::Uuid;

struct TempDirGuard {
    path: PathBuf,
}

impl TempDirGuard {
    fn new(prefix: &str) -> Self {
        let path = std::env::temp_dir().join(format!("{prefix}-{}", Uuid::new_v4()));
        fs::create_dir_all(&path).unwrap();
        Self { path }
    }
}

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn rect(x0: i64, y0: i64, x1: i64, y1: i64) -> Vec<Point2> {
    vec![
        Point2::new(x0, y0),
        Point2::new(x1, y0),
        Point2::new(x1, y1),
        Point2::new(x0, y1),
    ]
}

#[tokio::test]
async fn t_u02_headless_e2e_lifecycle_via_app_controller() {
    let temp = TempDirGuard::new("hap-e2e");
    let runtime_dir = temp.path.join("runtime");
    let save_path = temp.path.join("e2e_house.hap-savefile");

    let store = Arc::new(InMemoryCredentialStore::default());
    let mut ctrl = AppController::new(
        empty_project("初期", ModuleGrid::Meter1000 {}),
        Some(runtime_dir.clone()),
        store,
    );

    // 1. 新規プロジェクト作成
    let ev1 = ctrl
        .dispatch_sync(UiCommand::NewProject {
            name: "E2E注文住宅".to_string(),
            grid: ModuleGrid::Meter1000 {},
        })
        .unwrap();
    assert!(
        ev1.iter()
            .any(|e| matches!(e, DomainEvent::LiveSceneSynced { .. }))
    );

    // 2. 敷地更新 + 1F と「小さい部屋」(最小面積未満 -> 整合性エラー検知確認) を追加
    let f1_id = FloorId::new_v4();
    let tiny_room_id = RoomId::new_v4();
    let site = Site {
        boundary: rect(0, 0, 15_000, 15_000),
        north_azimuth_deg: 0.0,
        road_edges: vec![RoadEdge {
            edge_index: 0,
            width: Mm(6_000),
            setback_required: false,
        }],
        regulations: SiteRegulations {
            building_coverage_limit_percent: 60.0,
            floor_area_ratio_limit_percent: 200.0,
            max_height: Some(Mm(10_000)),
            north_slant: None,
        },
    };

    ctrl.dispatch_sync(UiCommand::ApplyHumanPatch {
        batch: PatchBatch {
            idempotency_key: "step2-init-floor".to_string(),
            source: ChangeSource::Human,
            description: "1Fと極小部屋を追加".to_string(),
            operations: vec![
                PatchOp::UpdateSite { site },
                PatchOp::AddFloor {
                    floor: Floor {
                        id: f1_id,
                        floor_index: 1,
                        name: "1F".to_string(),
                        fl_elevation: Mm(450),
                        floor_height: Mm(2_900),
                        default_ceiling_height: Mm(2_400),
                        rooms: vec![Room {
                            id: tiny_room_id,
                            name: "極小仮部屋".to_string(),
                            kind: RoomKind::Storage,
                            polygon: rect(0, 0, 200, 200), // 0.04 m2 -> ROOM-002 エラー
                            ceiling_height_override: None,
                            is_void: false,
                            finish_ref_id: None,
                            notes: String::new(),
                        }],
                        walls: vec![],
                        columns: vec![],
                        openings: vec![],
                        stairs: vec![],
                    },
                },
            ],
        },
    })
    .unwrap();

    // 整合性エラー (ROOM-002) が ViewModel に反映されていること
    let vm_err = ctrl.view_model();
    assert!(vm_err.diagnostics.report.has_rule("ROOM-002"));

    // 3. AI パッチ提案で 10m x 10m = 100m2 部屋へ修正 + 外壁追加 -> 承認
    let fixed_room = Room {
        id: tiny_room_id,
        name: "LDK".to_string(),
        kind: RoomKind::Living,
        polygon: rect(0, 0, 10_000, 10_000),
        ceiling_height_override: None,
        is_void: false,
        finish_ref_id: None,
        notes: String::new(),
    };
    let south_wall = Wall {
        id: WallId::new_v4(),
        start: Point2::new(0, 0),
        end: Point2::new(10_000, 0),
        thickness: Mm(120),
        height: Mm(2_900),
        role: WallRole::Exterior,
        is_load_bearing: true,
        material_ref_id: None,
    };

    let mock = MockLlmProvider::new(
        "openai",
        vec![Ok(LlmResponse {
            raw_tool_json: serde_json::to_string(&ProposeLayoutPatchArgs {
                patches: vec![
                    PatchOp::UpdateRoom {
                        floor_id: f1_id,
                        room: fixed_room,
                    },
                    PatchOp::AddWall {
                        floor_id: f1_id,
                        wall: south_wall,
                    },
                ],
                idempotency_key: "ai-fix-room".to_string(),
                rationale: "LDKを100m2へ整形".to_string(),
            })
            .unwrap(),
            token_usage: TokenUsage {
                input_tokens: 120,
                output_tokens: 80,
            },
        })],
    );

    ctrl.dispatch_ai_prompt(&mock, "gpt-test", None, "LDKを100m2に修正して")
        .await;
    let pending = ctrl
        .view_model()
        .pending_ai_diff
        .expect("pending_ai_diff must be present");

    ctrl.dispatch_sync(UiCommand::ApproveAiProposal {
        run_id: pending.run_id,
        idempotency_key: pending.idempotency_key,
        expected_base_revision: pending.base_revision,
    })
    .unwrap();

    // 4. 整合性エラー解消 & 概算更新確認 (100m2 = 22,687,500円)
    let vm_ok = ctrl.view_model();
    assert!(!vm_ok.diagnostics.report.has_errors());
    assert_eq!(
        vm_ok.estimate.summary.as_ref().unwrap().estimated_price_jpy,
        22_687_500
    );

    // 5. 重量計算トリガー枠確認
    let heavy = ctrl
        .dispatch_sync(UiCommand::TriggerHeavyCalculation {
            kind: CalculationKind::WallQuantityMilestone3,
        })
        .unwrap();
    assert!(matches!(
        heavy[0],
        DomainEvent::HeavyCalculationQueued {
            kind: CalculationKind::WallQuantityMilestone3
        }
    ));

    // 6. .hap-savefile 保存 & 再読込 & live-scene.json 出力確認
    let expected_rev = vm_ok.properties.revision;
    ctrl.dispatch_sync(UiCommand::SaveProject {
        path: save_path.clone(),
    })
    .unwrap();
    assert!(save_path.exists());
    assert!(runtime_dir.join(LIVE_SCENE_FILENAME).exists());

    // 別コントローラで再読込して完全一致を確認
    let mut ctrl2 = AppController::with_default_store(
        empty_project("temp", ModuleGrid::Shaku910 {}),
        Some(runtime_dir.clone()),
    );
    ctrl2
        .dispatch_sync(UiCommand::OpenProject { path: save_path })
        .unwrap();
    assert_eq!(ctrl2.view_model().properties.revision, expected_rev);
    assert_eq!(ctrl2.view_model().properties.project_name, "E2E注文住宅");
}

#[test]
fn plugin_extension_preserves_undo_history_and_set_lock_survives_undo() {
    let mut ctrl = AppController::new_empty("履歴テスト", ModuleGrid::Shaku910 {}, None);
    let p_id = PluginId::new("sample-ext").unwrap();
    ctrl.plugin_host_mut()
        .register(PluginManifest {
            id: p_id.clone(),
            version: "1.0.0".to_string(),
            min_core_schema: 1,
            kind: PluginKind::Declarative,
            capabilities: vec![
                PluginCapability::ReadModel,
                PluginCapability::AppendNamespace,
            ],
        })
        .unwrap();

    // 1. SetLock(Site, true) -> rev 1
    ctrl.dispatch_sync(UiCommand::SetLock {
        target: LockTarget::Site,
        locked: true,
    })
    .unwrap();
    assert!(ctrl.view_model().properties.site_locked);

    // 2. プラグイン拡張を書き込んでも Undo 履歴が消えないこと
    ctrl.apply_plugin_extension(
        &p_id,
        PluginExtensionPatch {
            actor_plugin_id: p_id.clone(),
            target_namespace: p_id.clone(),
            payload: serde_json::json!({"note": "ok"}),
        },
    )
    .unwrap();
    assert!(ctrl.document().plugin_extensions.contains_key(&p_id));

    // 3. Undo で site_locked が false に戻ること
    ctrl.dispatch_sync(UiCommand::Undo).unwrap();
    assert!(!ctrl.view_model().properties.site_locked);

    // 4. Undo 後に別の対象 (Roof) を SetLock してもキー衝突で無視されないこと
    ctrl.dispatch_sync(UiCommand::SetLock {
        target: LockTarget::Roof,
        locked: true,
    })
    .unwrap();
    assert!(ctrl.view_model().properties.roof_locked);
}
