use hap_ai::blueprint::{
    BlueprintDoor, BlueprintFloor, BlueprintRoom, BlueprintScope, BlueprintStair,
    CompileFloorplanBlueprintArgs, GridRect,
};
use hap_ai::budget::{
    ApproachSideInfo, AreaBudgetReport, CalculateAreaBudgetArgs, FloorBudget, GridCandidate,
    RoomBudgetRequest, calculate_area_budget,
};
use hap_ai::{compile_floorplan_blueprint, select_skeletal_few_shot};
use hap_engine::{PatchEngine, PatchOp};
use hap_model::fixtures::empty_project;
use hap_model::{CardinalSide, ModuleGrid, OpeningKind, RoomKind, StairCornerStyle, StairKind};
use hap_validator::ValidationConfig;

#[test]
fn t_st_05_stage1_over_budget_warning_and_few_shot_selector() {
    let doc = empty_project("budget-mismatch", ModuleGrid::Shaku910 {});
    let args = CalculateAreaBudgetArgs {
        target_floors: 2,
        target_total_tsubo: Some(20.0), // 希望合計に対し極端に小さい
        subdivision: 1,
        desired_rooms: vec![
            RoomBudgetRequest {
                name: "LDK".to_string(),
                kind: RoomKind::Living,
                floor_index: 1,
                desired_tatami: 24.0,
            },
            RoomBudgetRequest {
                name: "主寝室".to_string(),
                kind: RoomKind::Bedroom,
                floor_index: 2,
                desired_tatami: 12.0,
            },
            RoomBudgetRequest {
                name: "洋室A".to_string(),
                kind: RoomKind::Bedroom,
                floor_index: 2,
                desired_tatami: 8.0,
            },
            RoomBudgetRequest {
                name: "洋室B".to_string(),
                kind: RoomKind::Bedroom,
                floor_index: 2,
                desired_tatami: 8.0,
            },
        ],
    };
    let mut rep = calculate_area_budget(&doc, &args, &ValidationConfig::default()).unwrap();
    assert!(rep.over_budget_warning.is_some());
    assert!(rep.adjusted_target_cells.is_some());

    // 5パターン Few-shot 選択
    let base_rep = |floors: u8, side: CardinalSide, partial: bool| -> AreaBudgetReport {
        let mut r = rep.clone();
        r.target_floors = floors;
        r.derived_site.approach_sides = vec![ApproachSideInfo {
            side,
            road_width_mm: 6_000,
            assumed_default: false,
        }];
        r.floor_budgets = vec![FloorBudget {
            floor_index: 2,
            required_room_cells: 10,
            stair_cells: 4,
            recommended_storage_cells: 2,
            max_hallway_cells: 2,
            estimated_total_cells: 18,
            recommended_grids: if partial {
                vec![GridCandidate {
                    label: "部分二階 (推奨縮小)".to_string(),
                    cols: 6,
                    rows: 6,
                    total_cells: 36,
                    surplus_cells: 18,
                    surplus_ratio_percent: 50.0,
                }]
            } else {
                vec![]
            },
            advice: vec![],
            room_cell_breakdown: vec![],
        }];
        r
    };
    assert!(
        select_skeletal_few_shot(&base_rep(1, CardinalSide::South, false)).contains("SingleStory")
    );
    assert!(
        select_skeletal_few_shot(&base_rep(2, CardinalSide::South, true)).contains("Partial-2F")
    );
    assert!(
        select_skeletal_few_shot(&base_rep(2, CardinalSide::North, false)).contains("North-2F")
    );
    assert!(
        select_skeletal_few_shot(&base_rep(2, CardinalSide::East, false)).contains("EastWest-2F")
    );
    assert!(
        select_skeletal_few_shot(&base_rep(2, CardinalSide::South, false)).contains("South-2F")
    );
    rep.target_floors = 1;
    assert!(select_skeletal_few_shot(&rep).contains("SingleStory"));
}

#[test]
fn t_st_05_compiler_auto_entrance_door_and_safe_2f_windows_and_stair_upgrade() {
    let mut doc = empty_project("compiler-auto-b2", ModuleGrid::Shaku910 {});
    doc.site.boundary = vec![
        hap_model::Point2::new(-5_000, -5_000),
        hap_model::Point2::new(20_000, -5_000),
        hap_model::Point2::new(20_000, 20_000),
        hap_model::Point2::new(-5_000, 20_000),
    ];
    doc.building.building_footprint_offset = hap_model::Point2::new(0, 0);
    let engine = PatchEngine::new(doc);

    // 玄関外壁ドアを意図的に省略し、2x2P U字階段を FlatLanding で渡す
    let bp = CompileFloorplanBlueprintArgs {
        scope: BlueprintScope::FullBuilding,
        subdivision: 1,
        grid_cols: 6,
        grid_rows: 6,
        floors: vec![
            BlueprintFloor {
                floor_index: 1,
                name: "1F".to_string(),
                rooms: vec![
                    BlueprintRoom {
                        key: "EN".to_string(),
                        name: "玄関".to_string(),
                        kind: RoomKind::Entrance,
                        rects: vec![GridRect {
                            x: 0,
                            y: 0,
                            w: 2,
                            h: 2,
                        }],
                        ceiling_height_override: None,
                    },
                    BlueprintRoom {
                        key: "HL".to_string(),
                        name: "ホール".to_string(),
                        kind: RoomKind::Hallway,
                        rects: vec![GridRect {
                            x: 0,
                            y: 2,
                            w: 2,
                            h: 2,
                        }],
                        ceiling_height_override: None,
                    },
                    BlueprintRoom {
                        key: "LD".to_string(),
                        name: "LDK".to_string(),
                        kind: RoomKind::Living,
                        rects: vec![GridRect {
                            x: 2,
                            y: 0,
                            w: 4,
                            h: 6,
                        }],
                        ceiling_height_override: None,
                    },
                ],
                doors: vec![
                    BlueprintDoor {
                        from: "EN".to_string(),
                        to: "HL".to_string(),
                        prefer: hap_ai::blueprint::DoorPreference::Hinged,
                    },
                    BlueprintDoor {
                        from: "HL".to_string(),
                        to: "LD".to_string(),
                        prefer: hap_ai::blueprint::DoorPreference::Hinged,
                    },
                ],
                windows: vec![],
            },
            BlueprintFloor {
                floor_index: 2,
                name: "2F".to_string(),
                rooms: vec![
                    BlueprintRoom {
                        key: "H2".to_string(),
                        name: "2Fホール".to_string(),
                        kind: RoomKind::Hallway,
                        rects: vec![GridRect {
                            x: 0,
                            y: 2,
                            w: 2,
                            h: 2,
                        }],
                        ceiling_height_override: None,
                    },
                    BlueprintRoom {
                        key: "B1".to_string(),
                        name: "主寝室".to_string(),
                        kind: RoomKind::Bedroom,
                        rects: vec![GridRect {
                            x: 2,
                            y: 0,
                            w: 4,
                            h: 6,
                        }],
                        ceiling_height_override: None,
                    },
                    BlueprintRoom {
                        key: "B2".to_string(),
                        name: "洋室".to_string(),
                        kind: RoomKind::Bedroom,
                        rects: vec![GridRect {
                            x: 0,
                            y: 0,
                            w: 2,
                            h: 2,
                        }],
                        ceiling_height_override: None,
                    },
                ],
                doors: vec![
                    BlueprintDoor {
                        from: "H2".to_string(),
                        to: "B1".to_string(),
                        prefer: hap_ai::blueprint::DoorPreference::Hinged,
                    },
                    BlueprintDoor {
                        from: "H2".to_string(),
                        to: "B2".to_string(),
                        prefer: hap_ai::blueprint::DoorPreference::Hinged,
                    },
                ],
                windows: vec![],
            },
        ],
        stairs: vec![BlueprintStair {
            rect: GridRect {
                x: 0,
                y: 4,
                w: 2,
                h: 2,
            },
            kind: StairKind::UShaped,
            from_floor_index: 1,
            to_floor_index: 2,
            entry_side_1f: CardinalSide::South,
            exit_side_2f: CardinalSide::South,
            turn_direction: Default::default(),
            corner_style: StairCornerStyle::FlatLanding,
        }],
        roof_kind: None,
        idempotency_key: "t-st-05-compiler".to_string(),
        rationale: "Slice B-2 コンパイラ自動補正テスト".to_string(),
    };

    let out = compile_floorplan_blueprint(&engine, &bp, None, &ValidationConfig::default())
        .expect("blueprint compile should succeed with auto entrance door and safe 2F windows");

    // 1. 2x2P U字階段が FlatLanding -> Winder2Per90 に自動昇格されていること
    let compiled_stair = out
        .batch
        .operations
        .iter()
        .find_map(|op| match op {
            PatchOp::AddStair { stair, .. } => Some(stair),
            _ => None,
        })
        .expect("compiled stair must exist");
    assert_eq!(compiled_stair.corner_style, StairCornerStyle::Winder2Per90);

    // 2. 2F 非バルコニー外壁に自動追加された窓は絶対に sill_height == 0（掃き出し窓）ではないこと
    let f2_id = out
        .batch
        .operations
        .iter()
        .find_map(|op| match op {
            PatchOp::AddFloor { floor } if floor.floor_index == 2 => Some(floor.id),
            _ => None,
        })
        .unwrap();
    for op in &out.batch.operations {
        if let PatchOp::AddOpening { floor_id, opening } = op
            && *floor_id == f2_id
            && matches!(opening.kind, OpeningKind::Window | OpeningKind::FixedWindow)
        {
            assert!(
                opening.sill_height.0 >= 800,
                "2F non-balcony window must NOT be sill_height=0, got {}",
                opening.sill_height.0
            );
        }
    }

    // 3. propose_circulation_preferences ツールが LLM 定義に登録されていること
    let tools = hap_ai::providers::tool_definitions_for_mode(hap_ai::AiToolMode::DesignRouter);
    let circ_tool = tools
        .iter()
        .find(|t| t.name == "propose_circulation_preferences")
        .expect("propose_circulation_preferences must be registered in Stage1OrPatch");
    assert!(
        circ_tool.parameters["properties"]["lifestyle_goals"].is_object(),
        "tool schema must declare lifestyle_goals"
    );
}
