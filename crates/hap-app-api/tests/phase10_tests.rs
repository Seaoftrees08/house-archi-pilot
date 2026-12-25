use std::fs;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use hap_app_api::{
    AiSettings, AiWorkflowState, AppController, DomainEvent, InMemoryCredentialStore, Mm,
    ModuleGrid, Point2, ProviderKind, ProviderProfile, SecretRef, SelectedElementProperties,
    SelectionTarget, UiCommand, save_ai_settings, snap_point_to_grid,
};
use hap_engine::{ChangeSource, PatchBatch, PatchOp};
use hap_model::fixtures::{empty_project, sample_two_story_house};
use hap_model::{
    Floor, FloorId, LockTarget, RoadEdge, Room, RoomId, RoomKind, Site, SiteRegulations, Wall,
    WallId, WallRole,
};
use serde_json::json;
use uuid::Uuid;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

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

#[test]
fn t_t01_dirty_flag_undo_redo_and_selection_lock_inheritance() {
    let temp = TempDirGuard::new("hap-tt01");
    let save_path = temp.path.join("project.hap-savefile");

    let mut ctrl = AppController::new_empty("初期", ModuleGrid::Shaku910 {}, None);
    assert!(!ctrl.view_model().properties.is_dirty);
    assert!(!ctrl.view_model().properties.can_undo);
    assert!(!ctrl.view_model().properties.can_redo);

    ctrl.dispatch_sync(UiCommand::NewProject {
        name: "状態遷移テスト".to_string(),
        grid: ModuleGrid::Meter1000 {},
    })
    .unwrap();
    assert!(!ctrl.view_model().properties.is_dirty);

    let f1_id = ctrl
        .view_model()
        .properties
        .active_floor_id
        .expect("starter 1F should exist");
    let f2_id = FloorId::new_v4();
    let room_id = RoomId::new_v4();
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
            idempotency_key: "tt01-add-floor".to_string(),
            source: ChangeSource::Human,
            description: "add 2F and LDK".to_string(),
            operations: vec![
                PatchOp::UpdateSite { site },
                PatchOp::AddRoom {
                    floor_id: f1_id,
                    room: Room {
                        id: room_id,
                        name: "LDK".to_string(),
                        kind: RoomKind::Living,
                        polygon: rect(0, 0, 6_000, 5_000),
                        ceiling_height_override: None,
                        is_void: false,
                        finish_ref_id: None,
                        notes: String::new(),
                    },
                },
                PatchOp::AddFloor {
                    floor: Floor {
                        id: f2_id,
                        floor_index: 2,
                        name: "2F".to_string(),
                        fl_elevation: Mm(3_350),
                        floor_height: Mm(2_900),
                        default_ceiling_height: Mm(2_400),
                        rooms: vec![],
                        walls: vec![],
                        columns: vec![],
                        openings: vec![],
                        stairs: vec![],
                        fixtures: Vec::new(),
                    },
                },
            ],
        },
    })
    .unwrap();

    let vm_dirty = ctrl.view_model();
    assert!(vm_dirty.properties.is_dirty);
    assert!(vm_dirty.properties.can_undo);
    assert!(!vm_dirty.properties.can_redo);
    assert_eq!(vm_dirty.properties.active_floor_id, Some(f1_id));

    // 1F をロックし、部屋を選択したときの継承ロックフラグを確認
    ctrl.dispatch_sync(UiCommand::SetLock {
        target: LockTarget::Floor(f1_id),
        locked: true,
    })
    .unwrap();
    let ev_sel = ctrl
        .dispatch_sync(UiCommand::SelectElement {
            target: SelectionTarget::Room { id: room_id },
        })
        .unwrap();
    assert!(matches!(ev_sel[0], DomainEvent::SelectionChanged { .. }));
    match ctrl.view_model().properties.selected_properties {
        Some(SelectedElementProperties::Room {
            is_effectively_locked,
            ..
        }) => {
            assert!(
                is_effectively_locked,
                "floor lock must inherit to selected room"
            );
        }
        other => panic!("expected Room properties, got {other:?}"),
    }

    // 保存で is_dirty == false、current_file_path 設定
    ctrl.dispatch_sync(UiCommand::SaveProject {
        path: save_path.clone(),
    })
    .unwrap();
    let vm_saved = ctrl.view_model();
    assert!(!vm_saved.properties.is_dirty);
    assert_eq!(
        vm_saved.properties.current_file_path.as_deref(),
        Some(save_path.to_string_lossy().as_ref())
    );

    // Undo で保存済み状態から戻るため is_dirty == true、Redo で再び false
    ctrl.dispatch_sync(UiCommand::Undo).unwrap();
    assert!(ctrl.view_model().properties.is_dirty);
    assert!(ctrl.view_model().properties.can_redo);

    ctrl.dispatch_sync(UiCommand::Redo).unwrap();
    assert!(!ctrl.view_model().properties.is_dirty);

    // 新規状態から 1 回編集して Undo で元へ戻すと is_dirty == false かつ履歴整合
    ctrl.dispatch_sync(UiCommand::NewProject {
        name: "Undo整合".to_string(),
        grid: ModuleGrid::Shaku910 {},
    })
    .unwrap();
    assert!(!ctrl.view_model().properties.is_dirty);
    ctrl.dispatch_sync(UiCommand::SetLock {
        target: LockTarget::Site,
        locked: true,
    })
    .unwrap();
    assert!(ctrl.view_model().properties.is_dirty);
    ctrl.dispatch_sync(UiCommand::Undo).unwrap();
    assert!(!ctrl.view_model().properties.is_dirty);
    assert!(!ctrl.view_model().properties.can_undo);
    assert!(ctrl.view_model().properties.can_redo);
}

#[test]
fn t_t02_snap_point_to_grid_supports_shaku_meter_and_custom() {
    let shaku = ModuleGrid::Shaku910 {};
    assert_eq!(
        snap_point_to_grid(Point2::new(454, -455), shaku),
        Point2::new(0, -910)
    );
    assert_eq!(
        snap_point_to_grid(Point2::new(1_365, 2_275), shaku),
        Point2::new(1_820, 2_730)
    );

    let meter = ModuleGrid::Meter1000 {};
    assert_eq!(
        snap_point_to_grid(Point2::new(1_499, 1_500), meter),
        Point2::new(1_000, 2_000)
    );

    let custom = ModuleGrid::Custom { pitch: Mm(455) };
    assert_eq!(
        snap_point_to_grid(Point2::new(680, -228), custom),
        Point2::new(455, -455)
    );

    // i64 境界付近でもサイレントラップアラウンドしないこと
    let extreme = snap_point_to_grid(Point2::new(i64::MAX, i64::MIN), shaku);
    assert!(extreme.x.0 > 0);
    assert!(extreme.y.0 < 0);
}

#[tokio::test]
async fn t_t03_detached_ai_nonblocking_cancel_and_credential_hydration() {
    let temp = TempDirGuard::new("hap-tt03");
    let settings_path = temp.path.join("ai-settings.json");

    let server = MockServer::start().await;
    let doc = sample_two_story_house();
    let f1_id = doc.building.floors[0].id;
    let initial_rev = doc.revision;

    let dummy_token = ["dummy", "app", "api", "token"].join("-");

    // 1. 遅延応答モック：待機中に view_model() と cancel() がブロックされないことを検証
    Mock::given(method("POST"))
        .and(path("/slow/chat/completions"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_delay(Duration::from_secs(5))
                .set_body_json(json!({"choices":[{"message":{"content":"{}"}}]})),
        )
        .mount(&server)
        .await;

    let wall = Wall {
        id: WallId::new_v4(),
        start: Point2::new(5_460, 3_640),
        end: Point2::new(7_280, 3_640),
        thickness: Mm(120),
        height: Mm(2_900),
        role: WallRole::InteriorPartition,
        is_load_bearing: false,
        material_ref_id: None,
    };
    let fast_payload = json!({
        "patches": [{
            "op": "add_wall",
            "floor_id": f1_id,
            "wall": wall
        }],
        "idempotency_key": "tt03-fast-key",
        "rationale": "間仕切壁を追加"
    })
    .to_string();

    Mock::given(method("POST"))
        .and(path("/fast/chat/completions"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "choices": [{
                "message": {
                    "tool_calls": [{
                        "id": "call_fast",
                        "type": "function",
                        "function": {
                            "name": "propose_layout_patch",
                            "arguments": fast_payload
                        }
                    }]
                }
            }],
            "usage": {
                "prompt_tokens": 50,
                "completion_tokens": 25
            }
        })))
        .mount(&server)
        .await;

    // 起動時設定保存とストア準備
    let settings = AiSettings {
        active_profile_id: Some("slow-profile".to_string()),
        profiles: vec![
            ProviderProfile {
                id: "slow-profile".to_string(),
                kind: ProviderKind::OpenAi,
                display_name: "Slow Mock".to_string(),
                model_name: "gpt-mock".to_string(),
                endpoint_url: Some(format!("{}/slow", server.uri())),
                cli_command: None,
                cli_args: vec![],
                secret_ref: Some(SecretRef {
                    key_id: "openai_key".to_string(),
                }),
                timeout_secs: 30,
            },
            ProviderProfile {
                id: "fast-profile".to_string(),
                kind: ProviderKind::OpenAi,
                display_name: "Fast Mock".to_string(),
                model_name: "gpt-mock".to_string(),
                endpoint_url: Some(format!("{}/fast", server.uri())),
                cli_command: None,
                cli_args: vec![],
                secret_ref: Some(SecretRef {
                    key_id: "openai_key".to_string(),
                }),
                timeout_secs: 30,
            },
        ],
        registered_secret_keys: vec!["openai_key".to_string()],
        max_retries: 2,
        ..AiSettings::default()
    };
    save_ai_settings(&settings_path, &settings).unwrap();

    let store = Arc::new(InMemoryCredentialStore::default());
    store.insert("openai_key", &dummy_token);

    let ctrl_arc = Arc::new(Mutex::new(AppController::with_managed_store(
        doc,
        None,
        store,
        Some(settings_path),
    )));
    {
        let mut guard = ctrl_arc.lock().unwrap();
        guard.hydrate_credentials().unwrap();
        let vm = guard.view_model();
        assert_eq!(vm.configured_secret_keys, vec!["openai_key".to_string()]);
    }

    // Stage 1: begin_ai_prompt (短時間ロック)
    let (prepared, cancel_handle) = {
        let mut guard = ctrl_arc.lock().unwrap();
        guard.begin_ai_prompt("壁を追加".to_string()).unwrap()
    };

    // Stage 2: ロック外で実行中に view_model() 読み取りとキャンセルが即座に完了すること
    let bg = tokio::spawn(async move { AppController::execute_ai_prompt_detached(prepared).await });
    tokio::time::sleep(Duration::from_millis(50)).await;

    {
        let guard = ctrl_arc
            .try_lock()
            .expect("controller lock must NOT be held during async AI execution");
        assert!(matches!(
            guard.view_model().ai_state,
            AiWorkflowState::GeneratingPatch
        ));
    }

    assert!(cancel_handle.cancel());
    let outcome = tokio::time::timeout(Duration::from_secs(2), bg)
        .await
        .expect("cancelled task must finish immediately")
        .unwrap();
    assert!(outcome.cancelled);

    // Stage 3: キャンセル反映してもドキュメント不変かつ Idle に戻ること
    {
        let mut guard = ctrl_arc.lock().unwrap();
        guard.finish_ai_prompt(outcome).unwrap();
        let vm = guard.view_model();
        assert!(matches!(vm.ai_state, AiWorkflowState::Idle));
        assert_eq!(vm.properties.revision, initial_rev);
        assert_eq!(
            vm.last_ai_trace.as_ref().unwrap().stop_reason,
            "cancelled_by_user"
        );
    }

    // fast-profile へ切り替えて正常完了 -> WaitingForApproval + last_ai_trace 反映
    {
        let mut guard = ctrl_arc.lock().unwrap();
        let mut fast_settings = guard.ai_settings().clone();
        fast_settings.active_profile_id = Some("fast-profile".to_string());
        guard
            .dispatch_sync(UiCommand::UpdateAiSettings {
                settings: fast_settings,
            })
            .unwrap();
    }

    let (prepared_fast, _cancel2) = {
        let mut guard = ctrl_arc.lock().unwrap();
        guard.begin_ai_prompt("壁を追加".to_string()).unwrap()
    };
    let outcome_fast = AppController::execute_ai_prompt_detached(prepared_fast).await;
    {
        let mut guard = ctrl_arc.lock().unwrap();
        guard.finish_ai_prompt(outcome_fast).unwrap();
        let vm = guard.view_model();
        assert!(matches!(
            vm.ai_state,
            AiWorkflowState::WaitingForApproval(_)
        ));
        assert!(vm.pending_ai_diff.is_some());
        let trace = vm.last_ai_trace.as_ref().unwrap();
        assert_eq!(trace.stop_reason, "waiting_for_approval");
        assert_eq!(trace.token_usage.input_tokens, 50);
    }

    let _ = empty_project("unused", ModuleGrid::Shaku910 {});
}

#[tokio::test]
async fn t_t03_stage2_new_project_rejects_stale_ai_outcome_and_save_syncs_live_scene() {
    let temp = TempDirGuard::new("hap-tt03-toctou");
    let live_dir = temp.path.join("live-scene");
    let save_path = temp.path.join("saved.hap-savefile");

    let server = MockServer::start().await;
    let doc = sample_two_story_house();
    let f1_id = doc.building.floors[0].id;
    let wall = Wall {
        id: WallId::new_v4(),
        start: Point2::new(5_460, 3_640),
        end: Point2::new(7_280, 3_640),
        thickness: Mm(120),
        height: Mm(2_900),
        role: WallRole::InteriorPartition,
        is_load_bearing: false,
        material_ref_id: None,
    };
    let fast_payload = json!({
        "patches": [{
            "op": "add_wall",
            "floor_id": f1_id,
            "wall": wall
        }],
        "idempotency_key": "tt03-toctou-key",
        "rationale": "旧プロジェクト向け提案"
    })
    .to_string();
    Mock::given(method("POST"))
        .and(path("/v1/chat/completions"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "choices": [{
                "message": {
                    "tool_calls": [{
                        "id": "call_1",
                        "type": "function",
                        "function": {
                            "name": "propose_layout_patch",
                            "arguments": fast_payload
                        }
                    }]
                }
            }]
        })))
        .mount(&server)
        .await;

    let store = Arc::new(InMemoryCredentialStore::default());
    store.insert("openai_key", "dummy-toctou-token");
    let settings = AiSettings {
        active_profile_id: Some("p1".to_string()),
        profiles: vec![ProviderProfile {
            id: "p1".to_string(),
            kind: ProviderKind::OpenAi,
            display_name: "Mock".to_string(),
            model_name: "gpt-mock".to_string(),
            endpoint_url: Some(format!("{}/v1", server.uri())),
            cli_command: None,
            cli_args: vec![],
            secret_ref: Some(SecretRef {
                key_id: "openai_key".to_string(),
            }),
            timeout_secs: 30,
        }],
        registered_secret_keys: vec!["openai_key".to_string()],
        max_retries: 2,
        ..AiSettings::default()
    };

    let mut ctrl = AppController::with_managed_store(doc, Some(live_dir), store, None);
    ctrl.dispatch_sync(UiCommand::UpdateAiSettings { settings })
        .unwrap();

    // 1. Stage 1 開始後に、Stage 2 実行途中で NewProject を実行
    let (prepared, _cancel) = ctrl.begin_ai_prompt("壁を追加".to_string()).unwrap();
    let old_run_id = prepared.run_id().to_string();
    let stale_outcome = AppController::execute_ai_prompt_detached(prepared).await;

    let new_evs = ctrl
        .dispatch_sync(UiCommand::NewProject {
            name: "新プロジェクト".to_string(),
            grid: ModuleGrid::Meter1000 {},
        })
        .unwrap();
    assert!(new_evs.iter().any(|e| matches!(
        e,
        DomainEvent::AiStateChanged { state_name, .. } if state_name == "idle"
    )));

    // 2. 旧タスクの outcome を finish_ai_prompt へ渡しても新プロジェクトを汚染しないこと
    let finish_evs = ctrl.finish_ai_prompt(stale_outcome).unwrap();
    assert!(finish_evs.is_empty());
    let vm = ctrl.view_model();
    assert!(matches!(vm.ai_state, AiWorkflowState::Idle));
    assert!(vm.pending_ai_diff.is_none());
    assert!(vm.last_ai_trace.is_none());

    // 3. abort_ai_prompt で GeneratingPatch 固着を解除できること
    let (prepared2, _cancel2) = ctrl.begin_ai_prompt("中断テスト".to_string()).unwrap();
    let run_id2 = prepared2.run_id().to_string();
    assert!(matches!(
        ctrl.view_model().ai_state,
        AiWorkflowState::GeneratingPatch
    ));
    let abort_evs = ctrl.abort_ai_prompt(&run_id2);
    assert!(!abort_evs.is_empty());
    assert!(matches!(ctrl.view_model().ai_state, AiWorkflowState::Idle));
    assert_ne!(old_run_id, run_id2);

    // 4. SaveProject で LiveSceneSynced イベントも発火されること
    let save_evs = ctrl
        .dispatch_sync(UiCommand::SaveProject { path: save_path })
        .unwrap();
    assert!(
        save_evs
            .iter()
            .any(|e| matches!(e, DomainEvent::Saved { .. }))
    );
    assert!(
        save_evs
            .iter()
            .any(|e| matches!(e, DomainEvent::LiveSceneSynced { .. }))
    );
}
