use std::sync::{Arc, Mutex};

use hap_app_api::{
    AppController, DomainEvent, ExternalProposalPayload, IpcServerState, ModuleGrid, UiCommand,
    start_loopback_ipc_server,
};
use hap_engine::{ChangeSource, PatchBatch, PatchOp};
use hap_model::fixtures::{empty_project, starter_project};
use hap_model::{
    EvaluationCategory, Point2, ProjectIntake, RequirementItem, RequirementPolarity,
    RequirementPredicate, RequirementPriority, RequirementTimeScope, Room, RoomKind,
};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

fn sample_update_brief_batch(key: &str) -> PatchBatch {
    PatchBatch {
        idempotency_key: key.to_string(),
        source: ChangeSource::AiProposal,
        description: "外部MCP提案".to_string(),
        operations: vec![PatchOp::UpdateDesignBrief { brief: None }],
    }
}

#[tokio::test]
async fn tcp_post_proposal_triggers_callback_ingests_into_controller_and_emits_event() {
    let mut doc = empty_project("IPC Callback Test", ModuleGrid::Shaku910 {});
    doc.intake = Some(ProjectIntake {
        requirements_version: 2,
        ..ProjectIntake::default()
    });
    let project_id = doc.id.to_string();
    let rev = doc.revision;

    let ctrl = Arc::new(Mutex::new(AppController::with_default_store(
        doc.clone(),
        None,
    )));
    let captured_events: Arc<Mutex<Vec<DomainEvent>>> = Arc::new(Mutex::new(Vec::new()));

    let ipc_state = Arc::new(Mutex::new(IpcServerState {
        document: doc,
        validation_config: ctrl.lock().unwrap().validation_config().clone(),
        has_pending_proposal: false,
        last_accepted_proposal: None,
        on_proposal_accepted: Some(Arc::new({
            let ctrl = Arc::clone(&ctrl);
            let captured_events = Arc::clone(&captured_events);
            move |payload, _outcome| {
                let mut g = ctrl.lock().unwrap();
                let (out, evs) = g.ingest_external_proposal(payload);
                assert_eq!(out.status_code, 200);
                captured_events.lock().unwrap().extend(evs);
            }
        })),
    }));

    let handle = start_loopback_ipc_server(ipc_state, None, None)
        .await
        .unwrap();
    let payload = ExternalProposalPayload {
        project_id,
        base_revision: rev,
        requirements_version: 2,
        preview_only: false,
        rationale: "IPC 経由の提案".to_string(),
        batch: sample_update_brief_batch("ipc-cb-k1"),
    };
    let body = serde_json::to_string(&payload).unwrap();
    let req = format!(
        "POST /v1/proposals HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nAuthorization: Bearer {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
        handle.port,
        handle.token,
        body.len(),
        body
    );

    let mut stream = TcpStream::connect(("127.0.0.1", handle.port))
        .await
        .unwrap();
    stream.write_all(req.as_bytes()).await.unwrap();
    stream.flush().await.unwrap();
    let mut resp = String::new();
    stream.read_to_string(&mut resp).await.unwrap();
    handle.shutdown();

    assert!(resp.starts_with("HTTP/1.1 200 "));
    assert!(ctrl.lock().unwrap().has_pending_proposal());
    let evs = captured_events.lock().unwrap();
    assert!(evs.iter().any(|e| matches!(
        e,
        DomainEvent::AiStateChanged { state_name, .. } if state_name == "waiting_for_approval"
    )));
}

#[test]
fn pending_diff_evaluates_staged_doc_and_approve_rejects_preview_only_and_version_mismatch() {
    let mut doc = starter_project("Approval Guard Test", ModuleGrid::Shaku910 {});
    let floor_id = doc.building.floors[0].id;
    doc.intake = Some(ProjectIntake {
        requirements_version: 4,
        requirements: vec![RequirementItem {
            id: "REQ-LDK".to_string(),
            source_answer_ids: Vec::new(),
            category: EvaluationCategory::PlanRationalityA,
            purpose: "団らん".to_string(),
            means: Some("LDK".to_string()),
            target_room_ids: Vec::new(),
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
            rationale: "必須".to_string(),
            not_applicable: false,
        }],
        ..ProjectIntake::default()
    });
    let project_id = doc.id.to_string();
    let rev = doc.revision;

    let mut ctrl = AppController::with_default_store(doc, None);
    // 1. preview_only 提案は承認不可
    let preview_payload = ExternalProposalPayload {
        project_id: project_id.clone(),
        base_revision: rev,
        requirements_version: 4,
        preview_only: true,
        rationale: "閲覧専用案".to_string(),
        batch: sample_update_brief_batch("prev-only-1"),
    };
    let (out, _) = ctrl.ingest_external_proposal(preview_payload);
    assert_eq!(out.status_code, 200);
    let vm = ctrl.view_model();
    let pending = vm.pending_ai_diff.expect("pending_ai_diff must exist");
    assert!(pending.preview_only);
    assert_eq!(pending.requirements_version, 4);

    let err = ctrl.dispatch_sync(UiCommand::ApproveAiProposal {
        run_id: pending.run_id.clone(),
        idempotency_key: pending.idempotency_key.clone(),
        expected_base_revision: pending.base_revision,
    });
    assert!(err.is_err());

    // 2. 提案後ドキュメント（LDK 追加）で評価が更新されることを確認
    ctrl.dispatch_sync(UiCommand::RejectAiProposal {
        run_id: pending.run_id,
        reason: None,
    })
    .unwrap();
    let p0 = Point2::new(0, 0);
    let p1 = Point2::new(3640, 0);
    let p2 = Point2::new(3640, 2730);
    let p3 = Point2::new(0, 2730);
    let ldk_room = Room {
        id: hap_model::RoomId::new_v4(),
        name: "LDK".to_string(),
        kind: RoomKind::Living,
        polygon: vec![p0, p1, p2, p3],
        ceiling_height_override: None,
        is_void: false,
        finish_ref_id: None,
        notes: String::new(),
    };
    let make_wall = |start: Point2, end: Point2| hap_app_api::Wall {
        id: hap_app_api::WallId::new_v4(),
        start,
        end,
        thickness: hap_app_api::Mm(120),
        height: hap_app_api::Mm(2900),
        role: hap_app_api::WallRole::Exterior,
        is_load_bearing: true,
        material_ref_id: None,
    };
    let south_wall = make_wall(p0, p1);
    let door = hap_app_api::Opening {
        id: hap_app_api::OpeningId::new_v4(),
        wall_id: south_wall.id,
        kind: hap_app_api::OpeningKind::HingedDoor,
        offset_from_start: hap_app_api::Mm(910),
        width: hap_app_api::Mm(910),
        height: hap_app_api::Mm(2000),
        sill_height: hap_app_api::Mm(0),
        swing_side: hap_app_api::SwingSide::Left,
        swing_direction: hap_app_api::SwingDirection::Push,
    };
    let add_ldk_batch = PatchBatch {
        idempotency_key: "add-ldk-1".to_string(),
        source: ChangeSource::AiProposal,
        description: "LDK追加".to_string(),
        operations: vec![
            PatchOp::AddRoom {
                floor_id,
                room: ldk_room,
            },
            PatchOp::AddWall {
                floor_id,
                wall: south_wall,
            },
            PatchOp::AddWall {
                floor_id,
                wall: make_wall(p1, p2),
            },
            PatchOp::AddWall {
                floor_id,
                wall: make_wall(p2, p3),
            },
            PatchOp::AddWall {
                floor_id,
                wall: make_wall(p3, p0),
            },
            PatchOp::AddOpening {
                floor_id,
                opening: door,
            },
        ],
    };
    let (out2, _) = ctrl.ingest_external_proposal(ExternalProposalPayload {
        project_id: project_id.clone(),
        base_revision: rev,
        requirements_version: 4,
        preview_only: false,
        rationale: "LDK追加案".to_string(),
        batch: add_ldk_batch,
    });
    assert_eq!(out2.status_code, 200, "out2={out2:?}");
    let vm2 = ctrl.view_model();
    let pending2 = vm2.pending_ai_diff.expect("pending_ai_diff 2");
    assert!(!pending2.preview_only);
    let post_eval = pending2
        .evaluation_report
        .expect("evaluation_report must exist");
    assert_eq!(post_eval.must_satisfied, 1);
    assert_eq!(post_eval.must_unsatisfied, 0);
    // 提案前ドキュメントの評価では REQ-LDK は未達
    let pre_eval = vm2.evaluation_report.expect("pre evaluation_report");
    assert_eq!(pre_eval.must_satisfied, 0);
    assert_eq!(pre_eval.must_unsatisfied, 1);

    // 3. requirements_version 不一致（別条件承認後）の提案は承認拒否
    let mut updated_intake = ctrl.document().intake.clone().unwrap();
    updated_intake.requirements_version = 4; // ApproveIntakeRequirements が +1 して 5 にする
    ctrl.dispatch_sync(UiCommand::ApproveIntakeRequirements {
        expected_base_revision: ctrl.document().revision,
        intake: Box::new(updated_intake),
        design_brief: None,
        circulation_preferences: None,
        site: None,
    })
    .unwrap();
    let err2 = ctrl.dispatch_sync(UiCommand::ApproveAiProposal {
        run_id: pending2.run_id,
        idempotency_key: pending2.idempotency_key,
        expected_base_revision: ctrl.document().revision,
    });
    assert!(err2.is_err());
}

#[test]
fn import_pending_proposal_file_accepts_valid_and_rejects_conflict() {
    let dir = std::env::temp_dir().join(format!("hap-prop-file-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    let file_path = dir.join("test.pending-proposal.json");

    let mut doc = empty_project("Import File Test", ModuleGrid::Shaku910 {});
    doc.intake = Some(ProjectIntake {
        requirements_version: 1,
        ..ProjectIntake::default()
    });
    let project_id = doc.id.to_string();
    let rev = doc.revision;
    let mut ctrl = AppController::with_default_store(doc, None);

    // 409 Conflict（requirements_version 不一致）
    let bad_payload = ExternalProposalPayload {
        project_id: project_id.clone(),
        base_revision: rev,
        requirements_version: 99,
        preview_only: false,
        rationale: "stale".to_string(),
        batch: sample_update_brief_batch("imp-bad-1"),
    };
    std::fs::write(&file_path, serde_json::to_vec(&bad_payload).unwrap()).unwrap();
    assert!(
        ctrl.dispatch_sync(UiCommand::ImportPendingProposalFile {
            path: file_path.clone(),
        })
        .is_err()
    );

    // 正常読込
    let ok_payload = ExternalProposalPayload {
        project_id,
        base_revision: rev,
        requirements_version: 1,
        preview_only: false,
        rationale: "ok".to_string(),
        batch: sample_update_brief_batch("imp-ok-1"),
    };
    std::fs::write(&file_path, serde_json::to_vec(&ok_payload).unwrap()).unwrap();
    let evs = ctrl
        .dispatch_sync(UiCommand::ImportPendingProposalFile {
            path: file_path.clone(),
        })
        .unwrap();
    assert!(ctrl.has_pending_proposal());
    assert!(
        evs.iter()
            .any(|e| matches!(e, DomainEvent::AiStateChanged { .. }))
    );

    let _ = std::fs::remove_dir_all(&dir);
}
