use hap_app_api::{AppController, ModuleGrid, UiCommand};
use hap_engine::{ChangeSource, PatchBatch, PatchOp};
use hap_model::fixtures::starter_project;
use hap_model::{ConstructionMethod, MaterialRefId, Mm, Point2, Wall, WallId, WallRole};

#[test]
fn t_r01_starter_project_and_new_project_have_initial_1f() {
    let doc = starter_project("Test", ModuleGrid::Shaku910 {});
    assert_eq!(doc.building.floors.len(), 1);
    assert_eq!(doc.building.floors[0].name, "1F");
    assert_eq!(doc.building.floors[0].floor_index, 1);
    assert_eq!(doc.building.floors[0].fl_elevation, Mm(450));
    assert_eq!(doc.building.floors[0].floor_height, Mm(2_900));
    assert_eq!(doc.building.floors[0].default_ceiling_height, Mm(2_400));

    let mut ctrl = AppController::new_empty("Init", ModuleGrid::Shaku910 {}, None);
    let vm = ctrl.view_model();
    assert_eq!(vm.floorplan.floors.len(), 1);
    let f1_id = vm.floorplan.floors[0].id.clone();
    assert_eq!(
        vm.properties.active_floor_id.map(|id| id.to_string()),
        Some(f1_id)
    );

    ctrl.dispatch_sync(UiCommand::NewProject {
        name: "NewProj".to_string(),
        grid: ModuleGrid::Meter1000 {},
    })
    .expect("new_project should succeed");
    let vm2 = ctrl.view_model();
    assert_eq!(vm2.floorplan.floors.len(), 1);
    assert_eq!(vm2.floorplan.floors[0].name, "1F");
    assert_eq!(
        vm2.properties.active_floor_id.map(|id| id.to_string()),
        Some(vm2.floorplan.floors[0].id.clone())
    );
}

#[test]
fn t_r02_viewmodel_projects_new_floor_wall_and_building_fields() {
    let mut ctrl = AppController::new_empty("Proj", ModuleGrid::Shaku910 {}, None);
    let floor_id = ctrl
        .view_model()
        .properties
        .active_floor_id
        .expect("1F should be active");
    let mat_id = MaterialRefId::new_v4();

    let batch = PatchBatch {
        idempotency_key: "t-r02-key".to_string(),
        source: ChangeSource::Human,
        description: "add wall with height and material".to_string(),
        operations: vec![PatchOp::AddWall {
            floor_id,
            wall: Wall {
                id: WallId::new_v4(),
                start: Point2::new(0, 0),
                end: Point2::new(3_640, 0),
                thickness: Mm(120),
                height: Mm(2_650),
                role: WallRole::Exterior,
                is_load_bearing: true,
                material_ref_id: Some(mat_id),
            },
        }],
    };

    ctrl.dispatch_sync(UiCommand::ApplyHumanPatch { batch })
        .expect("apply wall patch");

    let vm = ctrl.view_model();
    assert_eq!(
        vm.properties.construction_method,
        ConstructionMethod::WoodPostAndBeam
    );
    assert_eq!(vm.floorplan.floors[0].default_ceiling_height_mm, 2_400);
    assert_eq!(vm.floorplan.floors[0].walls.len(), 1);
    let wall = &vm.floorplan.floors[0].walls[0];
    assert_eq!(wall.height_mm, 2_650);
    assert_eq!(wall.material_ref_id, Some(mat_id));
}

#[tokio::test]
async fn t_r06_ai_chat_history_persisted_in_hap_savefile() {
    use hap_ai::{LlmResponse, MockLlmProvider, TokenUsage};
    use std::sync::Arc;

    let temp_dir =
        std::env::temp_dir().join(format!("hap-chat-persist-{}", hap_model::FloorId::new_v4()));
    std::fs::create_dir_all(&temp_dir).unwrap();
    let save_path = temp_dir.join("chat_test.hap-savefile");

    let mut ctrl = AppController::new_empty("ChatTest", ModuleGrid::Shaku910 {}, None);
    let reply = LlmResponse {
        raw_tool_json: String::new(),
        token_usage: TokenUsage::default(),
        assistant_message: Some("何帖のLDKをご希望ですか？".to_string()),
        raw_questions_json: None,
        tool_calls: Vec::new(),
        thinking_summary: None,
        citations: Vec::new(),
    };
    let provider = Arc::new(MockLlmProvider::new("openai", vec![Ok(reply)]));
    let (prepared, _cancel) = ctrl
        .begin_ai_prompt_with_provider(
            "3LDKを作りたい".to_string(),
            provider,
            "gpt-test".to_string(),
        )
        .unwrap();
    let outcome = AppController::execute_ai_prompt_detached(prepared).await;
    ctrl.finish_ai_prompt(outcome).unwrap();

    assert_eq!(ctrl.view_model().ai_chat_history.len(), 2);

    ctrl.dispatch_sync(UiCommand::SaveProject {
        path: save_path.clone(),
    })
    .unwrap();

    let mut ctrl2 = AppController::new_empty("Other", ModuleGrid::Shaku910 {}, None);
    ctrl2
        .dispatch_sync(UiCommand::OpenProject { path: save_path })
        .unwrap();

    let restored = ctrl2.view_model().ai_chat_history;
    assert_eq!(restored.len(), 2);
    assert_eq!(restored[0].role, "user");
    assert_eq!(restored[0].text, "3LDKを作りたい");
    assert_eq!(restored[1].role, "assistant");
    assert_eq!(restored[1].text, "何帖のLDKをご希望ですか？");

    let _ = std::fs::remove_dir_all(&temp_dir);
}
