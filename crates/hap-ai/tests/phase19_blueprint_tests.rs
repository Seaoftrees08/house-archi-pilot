use std::sync::Arc;

use hap_ai::{
    AiOrchestrator, AiToolMode, AiWorkflowState, BlueprintCompileError, BlueprintDoor,
    BlueprintFloor, BlueprintRoom, BlueprintScope, BlueprintStair, BlueprintWindow,
    CalculateAreaBudgetArgs, CardinalSide, CompileFloorplanBlueprintArgs, DoorPreference,
    FloorVolumePlan, GridRect, InMemoryCredentialStore, LlmResponse, LlmToolCall, MockLlmProvider,
    RoomBudgetRequest, WindowStyle, ZoneRegion, ZoningPlan, calculate_area_budget,
    compile_floorplan_blueprint, derive_site_orientations, execute_detached_ai,
    validate_zoning_plan, validate_zoning_plan_with_locked_floors,
};
use hap_engine::{ChangeSource, PatchBatch, PatchEngine, PatchOp};
use hap_model::fixtures::empty_project;
use hap_model::{
    Floor, FloorId, LockTarget, Mm, ModuleGrid, OpeningKind, Point2, RoadEdge, RoofKind, RoomKind,
    StairKind, WallRole,
};
use hap_validator::{ValidationConfig, ValidationProfile};

fn setup_doc(grid: ModuleGrid, north_deg: f64, road_edge_idx: usize) -> hap_model::ProjectDocument {
    let mut doc = empty_project("bp-test", grid);
    doc.site.boundary = vec![
        Point2::new(0, 0),
        Point2::new(15_000, 0),
        Point2::new(15_000, 15_000),
        Point2::new(0, 15_000),
    ];
    doc.site.north_azimuth_deg = north_deg;
    doc.site.road_edges = vec![RoadEdge {
        edge_index: road_edge_idx,
        width: Mm(6_000),
        setback_required: false,
    }];
    doc.building.building_footprint_offset = Point2::new(0, 0);
    doc.building.floors.push(Floor {
        id: FloorId::new_v4(),
        floor_index: 1,
        name: "1F".to_string(),
        fl_elevation: Mm(0),
        floor_height: Mm(2_900),
        default_ceiling_height: Mm(2_400),
        rooms: Vec::new(),
        walls: Vec::new(),
        columns: Vec::new(),
        openings: Vec::new(),
        stairs: Vec::new(),
        fixtures: Vec::new(),
    });
    doc
}

fn bp_val_cfg() -> ValidationConfig {
    ValidationConfig {
        profile: ValidationProfile::BlueprintFull,
        ..ValidationConfig::default()
    }
}

fn sample_two_story_blueprint() -> CompileFloorplanBlueprintArgs {
    // 10x8 グリッド（910mm）。南道路、1F/2F とも隙間ゼロ・全室ドア接続・窓付き。
    // 1F:
    //   y=6..8: BT(0..2) SC(2..4) LD(4..10)
    //   y=4..6: WR(0..2) ST(2..4) LD(4..10)
    //   y=2..4: HL(0..4)          LD(4..10)
    //   y=0..2: TO(0..2) EN(2..4) LD(4..10)
    let f1 = BlueprintFloor {
        floor_index: 1,
        name: "1F".to_string(),
        rooms: vec![
            BlueprintRoom {
                key: "EN".to_string(),
                name: "玄関".to_string(),
                kind: RoomKind::Entrance,
                rects: vec![GridRect {
                    x: 2,
                    y: 0,
                    w: 2,
                    h: 2,
                }],
                ceiling_height_override: None,
            },
            BlueprintRoom {
                key: "TO".to_string(),
                name: "トイレ".to_string(),
                kind: RoomKind::Toilet,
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
                name: "1Fホール".to_string(),
                kind: RoomKind::Hallway,
                rects: vec![GridRect {
                    x: 0,
                    y: 2,
                    w: 4,
                    h: 2,
                }],
                ceiling_height_override: None,
            },
            BlueprintRoom {
                key: "WR".to_string(),
                name: "洗面".to_string(),
                kind: RoomKind::Washroom,
                rects: vec![GridRect {
                    x: 0,
                    y: 4,
                    w: 2,
                    h: 2,
                }],
                ceiling_height_override: None,
            },
            BlueprintRoom {
                key: "BT".to_string(),
                name: "浴室".to_string(),
                kind: RoomKind::Bathroom,
                rects: vec![GridRect {
                    x: 0,
                    y: 6,
                    w: 2,
                    h: 2,
                }],
                ceiling_height_override: None,
            },
            BlueprintRoom {
                key: "SC".to_string(),
                name: "収納".to_string(),
                kind: RoomKind::Storage,
                rects: vec![GridRect {
                    x: 2,
                    y: 6,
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
                    x: 4,
                    y: 0,
                    w: 6,
                    h: 8,
                }],
                ceiling_height_override: None,
            },
        ],
        doors: vec![
            BlueprintDoor {
                from: "EXTERIOR".to_string(),
                to: "EN".to_string(),
                prefer: DoorPreference::Hinged,
            },
            BlueprintDoor {
                from: "EN".to_string(),
                to: "HL".to_string(),
                prefer: DoorPreference::OpenPassage,
            },
            BlueprintDoor {
                from: "HL".to_string(),
                to: "TO".to_string(),
                prefer: DoorPreference::Hinged,
            },
            BlueprintDoor {
                from: "HL".to_string(),
                to: "LD".to_string(),
                prefer: DoorPreference::OpenPassage,
            },
            BlueprintDoor {
                from: "HL".to_string(),
                to: "WR".to_string(),
                prefer: DoorPreference::Hinged,
            },
            BlueprintDoor {
                from: "WR".to_string(),
                to: "BT".to_string(),
                prefer: DoorPreference::Sliding,
            },
            BlueprintDoor {
                from: "LD".to_string(),
                to: "SC".to_string(),
                prefer: DoorPreference::Hinged,
            },
        ],
        windows: vec![BlueprintWindow {
            room: "LD".to_string(),
            side: CardinalSide::South,
            style: WindowStyle::SweepWindow,
        }],
    };

    // 2F (10x8): 階段吹抜 ST(2,4,2x2)、exit_side_2f = South
    //   y=6..8: CL(0..4)          B1(4..10)
    //   y=4..6: CL(0..2) ST(2..4) B1(4..10)
    //   y=2..4: H2(0..4)          B1(4..10)
    //   y=0..2: B2(0..4)          B1(4..10)
    let f2 = BlueprintFloor {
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
                    w: 4,
                    h: 2,
                }],
                ceiling_height_override: None,
            },
            BlueprintRoom {
                key: "CL".to_string(),
                name: "2F WIC".to_string(),
                kind: RoomKind::Storage,
                rects: vec![
                    GridRect {
                        x: 0,
                        y: 4,
                        w: 2,
                        h: 4,
                    },
                    GridRect {
                        x: 2,
                        y: 6,
                        w: 2,
                        h: 2,
                    },
                ],
                ceiling_height_override: None,
            },
            BlueprintRoom {
                key: "B2".to_string(),
                name: "子ども室".to_string(),
                kind: RoomKind::Bedroom,
                rects: vec![GridRect {
                    x: 0,
                    y: 0,
                    w: 4,
                    h: 2,
                }],
                ceiling_height_override: None,
            },
            BlueprintRoom {
                key: "B1".to_string(),
                name: "主寝室".to_string(),
                kind: RoomKind::Bedroom,
                rects: vec![GridRect {
                    x: 4,
                    y: 0,
                    w: 6,
                    h: 8,
                }],
                ceiling_height_override: None,
            },
        ],
        doors: vec![
            BlueprintDoor {
                from: "H2".to_string(),
                to: "B1".to_string(),
                prefer: DoorPreference::Hinged,
            },
            BlueprintDoor {
                from: "H2".to_string(),
                to: "B2".to_string(),
                prefer: DoorPreference::Hinged,
            },
            BlueprintDoor {
                from: "H2".to_string(),
                to: "CL".to_string(),
                prefer: DoorPreference::Hinged,
            },
        ],
        windows: vec![
            BlueprintWindow {
                room: "B1".to_string(),
                side: CardinalSide::South,
                style: WindowStyle::StandardWindow,
            },
            BlueprintWindow {
                room: "B2".to_string(),
                side: CardinalSide::South,
                style: WindowStyle::StandardWindow,
            },
        ],
    };

    CompileFloorplanBlueprintArgs {
        scope: BlueprintScope::FullBuilding,
        subdivision: 1,
        grid_cols: 10,
        grid_rows: 8,
        floors: vec![f1, f2],
        stairs: vec![BlueprintStair {
            rect: GridRect {
                x: 2,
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
            corner_style: Default::default(),
        }],
        roof_kind: Some(RoofKind::Gable),
        idempotency_key: "bp-sample-2f".to_string(),
        rationale: "標準2階建て".to_string(),
    }
}

#[test]
fn t_19b_01_derive_site_orientations_all_azimuths() {
    let cases = [
        (0.0, 0, CardinalSide::South, CardinalSide::South),
        (90.0, 1, CardinalSide::East, CardinalSide::West),
        (180.0, 2, CardinalSide::North, CardinalSide::North),
        (270.0, 3, CardinalSide::West, CardinalSide::East),
    ];
    for (az, road_idx, expected_app, expected_daylight) in cases {
        let doc = setup_doc(ModuleGrid::Shaku910 {}, az, road_idx);
        let (apps, day, _) = derive_site_orientations(&doc);
        assert_eq!(apps[0].side, expected_app, "az={az}, road={road_idx}");
        assert_eq!(day, expected_daylight, "az={az}");
    }
}

#[test]
fn t_19b_02_budget_suggests_partial_upper_floor_when_surplus_high() {
    let doc = setup_doc(ModuleGrid::Shaku910 {}, 0.0, 0);
    let args = CalculateAreaBudgetArgs {
        target_floors: 2,
        target_total_tsubo: Some(32.0),
        subdivision: 1,
        desired_rooms: vec![
            RoomBudgetRequest {
                name: "LDK".to_string(),
                kind: RoomKind::Living,
                floor_index: 1,
                desired_tatami: 20.0,
            },
            RoomBudgetRequest {
                name: "主寝室".to_string(),
                kind: RoomKind::Bedroom,
                floor_index: 1,
                desired_tatami: 8.0,
            },
            RoomBudgetRequest {
                name: "浴室".to_string(),
                kind: RoomKind::Bathroom,
                floor_index: 1,
                desired_tatami: 2.0,
            },
            RoomBudgetRequest {
                name: "子ども室".to_string(),
                kind: RoomKind::Bedroom,
                floor_index: 2,
                desired_tatami: 6.0,
            },
        ],
    };
    let rep = calculate_area_budget(&doc, &args, &bp_val_cfg()).unwrap();
    let f2 = rep
        .floor_budgets
        .iter()
        .find(|f| f.floor_index == 2)
        .unwrap();
    assert!(
        f2.recommended_grids
            .iter()
            .any(|g| g.label.contains("部分二階")),
        "expected partial upper floor suggestion, got {:?}",
        f2.recommended_grids
    );
    assert!(!f2.advice.is_empty());
}

#[test]
fn t_19b_03_budget_respects_meter1000_module_grid() {
    let doc = setup_doc(ModuleGrid::Meter1000 {}, 0.0, 0);
    let args = CalculateAreaBudgetArgs {
        target_floors: 1,
        target_total_tsubo: None,
        subdivision: 1,
        desired_rooms: vec![RoomBudgetRequest {
            name: "LDK".to_string(),
            kind: RoomKind::Living,
            floor_index: 1,
            desired_tatami: 16.0,
        }],
    };
    let rep = calculate_area_budget(&doc, &args, &bp_val_cfg()).unwrap();
    assert_eq!(rep.derived_site.cell_mm, 1_000);
}

#[test]
fn t_19b_04_zoning_rejects_mismatched_entrance_and_overhang() {
    let doc = setup_doc(ModuleGrid::Shaku910 {}, 0.0, 0); // South road
    let budget = calculate_area_budget(
        &doc,
        &CalculateAreaBudgetArgs {
            target_floors: 2,
            target_total_tsubo: None,
            subdivision: 1,
            desired_rooms: vec![RoomBudgetRequest {
                name: "LDK".to_string(),
                kind: RoomKind::Living,
                floor_index: 1,
                desired_tatami: 16.0,
            }],
        },
        &bp_val_cfg(),
    )
    .unwrap();

    let bad = ZoningPlan {
        entrance_side: CardinalSide::North, // mismatch!
        daylight_rooms_side: CardinalSide::South,
        stair_region: None, // missing!
        wet_zone_region: ZoneRegion::NorthWest,
        floor_volumes: vec![
            FloorVolumePlan {
                floor_index: 1,
                cols: 6,
                rows: 6,
                is_partial_upper_floor: false,
                hallway_hub_connected_rooms: vec![],
            },
            FloorVolumePlan {
                floor_index: 2,
                cols: 8, // overhang!
                rows: 6,
                is_partial_upper_floor: false,
                hallway_hub_connected_rooms: vec![],
            },
        ],
        acoustic_buffer_strategy: "WIC緩衝".to_string(),
        rationale: "テスト".to_string(),
    };
    let res = validate_zoning_plan(&bad, &budget);
    assert!(!res.is_ok());
    assert!(res.rule_ids.contains(&"ZONING-ENTRANCE".to_string()));
    assert!(res.rule_ids.contains(&"ZONING-STAIR".to_string()));
    assert!(res.rule_ids.contains(&"ZONING-OVERHANG".to_string()));
}

#[test]
fn t_19b_05_06_07_10_compile_two_story_blueprint_l_shape_stair_corner_hug_load_bearing() {
    let doc = setup_doc(ModuleGrid::Shaku910 {}, 0.0, 0);
    let engine = PatchEngine::new(doc);
    let bp = sample_two_story_blueprint();
    let out = compile_floorplan_blueprint(&engine, &bp, None, &bp_val_cfg())
        .expect("sample 2-story blueprint must compile cleanly under BlueprintFull");

    // T-19B-05: L字 WIC (2F) 単純 CCW ポリゴン生成（6 頂点）
    let mut applied = engine.clone();
    applied.apply(&out.batch).unwrap();
    let f1 = applied
        .document()
        .building
        .floors
        .iter()
        .find(|f| f.floor_index == 1)
        .unwrap();
    let f2 = applied
        .document()
        .building
        .floors
        .iter()
        .find(|f| f.floor_index == 2)
        .unwrap();
    let wic = f2.rooms.iter().find(|r| r.name == "2F WIC").unwrap();
    assert_eq!(
        wic.polygon.len(),
        6,
        "L-shape 2F WIC should have 6 vertices"
    );

    // T-19B-06: 1F 階段 + 2F Void (0mm 一致)
    assert_eq!(f1.stairs.len(), 1);
    let void_room = f2.rooms.iter().find(|r| r.is_void).unwrap();
    assert_eq!(f1.stairs[0].footprint, void_room.polygon);

    // T-19B-07: ドア隅寄せ適用
    assert!(out.total_hinged_or_converted_doors > 0);
    assert!(out.corner_hugged_doors > 0);

    // T-19B-10: 2F 壁のうち下階被覆区間のみ is_load_bearing = true
    assert!(f2.walls.iter().any(|w| w.is_load_bearing));
    assert!(f2.walls.iter().any(|w| !w.is_load_bearing));
}

#[test]
fn t_19b_08_09_narrow_wall_and_sliding_fallback() {
    let doc = setup_doc(ModuleGrid::Shaku910 {}, 0.0, 0);
    let engine = PatchEngine::new(doc);
    let bp = CompileFloorplanBlueprintArgs {
        scope: BlueprintScope::FullBuilding,
        subdivision: 1,
        grid_cols: 4,
        grid_rows: 4,
        floors: vec![BlueprintFloor {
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
                        h: 4,
                    }],
                    ceiling_height_override: None,
                },
                BlueprintRoom {
                    key: "TO".to_string(),
                    name: "トイレ".to_string(),
                    kind: RoomKind::Toilet,
                    rects: vec![GridRect {
                        x: 2,
                        y: 0,
                        w: 1,
                        h: 2,
                    }],
                    ceiling_height_override: None,
                },
                BlueprintRoom {
                    key: "SC".to_string(),
                    name: "リビング".to_string(),
                    kind: RoomKind::Living,
                    rects: vec![GridRect {
                        x: 2,
                        y: 2,
                        w: 2,
                        h: 2,
                    }],
                    ceiling_height_override: None,
                },
                BlueprintRoom {
                    key: "CL".to_string(),
                    name: "納戸".to_string(),
                    kind: RoomKind::Storage,
                    rects: vec![GridRect {
                        x: 3,
                        y: 0,
                        w: 1,
                        h: 2,
                    }],
                    ceiling_height_override: None,
                },
            ],
            doors: vec![
                BlueprintDoor {
                    from: "EXTERIOR".to_string(),
                    to: "EN".to_string(),
                    prefer: DoorPreference::Hinged,
                },
                // TO <-> SC 共有壁は 1P=910mm (< 700 + 600) の狭い壁
                BlueprintDoor {
                    from: "TO".to_string(),
                    to: "SC".to_string(),
                    prefer: DoorPreference::Hinged,
                },
                BlueprintDoor {
                    from: "EN".to_string(),
                    to: "SC".to_string(),
                    prefer: DoorPreference::Hinged,
                },
                BlueprintDoor {
                    from: "SC".to_string(),
                    to: "CL".to_string(),
                    prefer: DoorPreference::Hinged,
                },
            ],
            windows: vec![],
        }],
        stairs: vec![],
        roof_kind: Some(RoofKind::Flat),
        idempotency_key: "narrow-wall-test".to_string(),
        rationale: "狭い壁テスト".to_string(),
    };
    let out = compile_floorplan_blueprint(&engine, &bp, None, &bp_val_cfg())
        .expect("narrow wall should compile via center/sliding fallback");
    // 全ドアが生成されている
    let door_count = out
        .batch
        .operations
        .iter()
        .filter(|op| {
            matches!(
                op,
                PatchOp::AddOpening { opening, .. }
                    if matches!(
                        opening.kind,
                        OpeningKind::HingedDoor | OpeningKind::SlidingDoor | OpeningKind::DoubleDoor
                    )
            )
        })
        .count();
    assert_eq!(door_count, 4);
}

#[test]
fn t_19b_11_floor_only_preserves_locked_1f_uuids() {
    let doc = setup_doc(ModuleGrid::Shaku910 {}, 0.0, 0);
    let mut engine = PatchEngine::new(doc);
    let bp = sample_two_story_blueprint();
    let initial = compile_floorplan_blueprint(&engine, &bp, None, &bp_val_cfg()).unwrap();
    engine.apply(&initial.batch).unwrap();

    let f1_before = engine
        .document()
        .building
        .floors
        .iter()
        .find(|f| f.floor_index == 1)
        .unwrap()
        .clone();
    let f2_id = engine
        .document()
        .building
        .floors
        .iter()
        .find(|f| f.floor_index == 2)
        .unwrap()
        .id;

    // 1F をロック
    engine
        .apply(&PatchBatch {
            idempotency_key: "lock-f1".to_string(),
            source: ChangeSource::Human,
            description: "lock 1F".to_string(),
            operations: vec![PatchOp::SetLock {
                target: LockTarget::Floor(f1_before.id),
                locked: true,
            }],
        })
        .unwrap();

    // 2F のみ FloorOnly 再設計
    let mut f2_only = bp.floors[1].clone();
    f2_only.rooms[2].name = "新主寝室".to_string();
    let bp2 = CompileFloorplanBlueprintArgs {
        scope: BlueprintScope::FloorOnly { floor_id: f2_id },
        subdivision: 1,
        grid_cols: 10,
        grid_rows: 8,
        floors: vec![f2_only],
        stairs: vec![],
        roof_kind: None,
        idempotency_key: "f2-redesign".to_string(),
        rationale: "2Fのみ再設計".to_string(),
    };
    let out2 = compile_floorplan_blueprint(&engine, &bp2, None, &bp_val_cfg())
        .expect("floor_only 2F redesign with locked 1F must succeed");
    engine.apply(&out2.batch).unwrap();

    let f1_after = engine
        .document()
        .building
        .floors
        .iter()
        .find(|f| f.floor_index == 1)
        .unwrap();
    assert_eq!(
        f1_before, *f1_after,
        "locked 1F must be bit-for-bit unchanged"
    );
}

#[test]
fn t_19b_12_floor_only_on_locked_floor_returns_error_and_fallback() {
    let doc = setup_doc(ModuleGrid::Shaku910 {}, 0.0, 0);
    let mut engine = PatchEngine::new(doc);
    let f1_id = engine.document().building.floors[0].id;
    engine
        .apply(&PatchBatch {
            idempotency_key: "lock-f1-err".to_string(),
            source: ChangeSource::Human,
            description: "lock 1F".to_string(),
            operations: vec![PatchOp::SetLock {
                target: LockTarget::Floor(f1_id),
                locked: true,
            }],
        })
        .unwrap();

    let mut bp = sample_two_story_blueprint();
    bp.scope = BlueprintScope::FloorOnly { floor_id: f1_id };
    bp.floors = vec![bp.floors[0].clone()];
    let err = compile_floorplan_blueprint(&engine, &bp, None, &bp_val_cfg()).unwrap_err();
    assert_eq!(
        err,
        BlueprintCompileError::FloorContainsLockedElement { floor_id: f1_id }
    );
}

#[test]
fn t_19b_13_ascii_grid_reports_void_and_collision() {
    let doc = setup_doc(ModuleGrid::Shaku910 {}, 0.0, 0);
    let engine = PatchEngine::new(doc);
    let bp = CompileFloorplanBlueprintArgs {
        scope: BlueprintScope::FullBuilding,
        subdivision: 1,
        grid_cols: 3,
        grid_rows: 3,
        floors: vec![BlueprintFloor {
            floor_index: 1,
            name: "1F".to_string(),
            rooms: vec![
                BlueprintRoom {
                    key: "A".to_string(),
                    name: "南".to_string(),
                    kind: RoomKind::Living,
                    rects: vec![GridRect {
                        x: 0,
                        y: 0,
                        w: 3,
                        h: 1,
                    }],
                    ceiling_height_override: None,
                },
                BlueprintRoom {
                    key: "B".to_string(),
                    name: "北".to_string(),
                    kind: RoomKind::Bedroom,
                    rects: vec![GridRect {
                        x: 0,
                        y: 2,
                        w: 3,
                        h: 1,
                    }],
                    ceiling_height_override: None,
                },
                BlueprintRoom {
                    key: "C".to_string(),
                    name: "西".to_string(),
                    kind: RoomKind::Storage,
                    rects: vec![GridRect {
                        x: 0,
                        y: 1,
                        w: 1,
                        h: 1,
                    }],
                    ceiling_height_override: None,
                },
                BlueprintRoom {
                    key: "D".to_string(),
                    name: "東".to_string(),
                    kind: RoomKind::Storage,
                    rects: vec![
                        GridRect {
                            x: 2,
                            y: 1,
                            w: 1,
                            h: 1,
                        },
                        GridRect {
                            x: 2,
                            y: 0,
                            w: 1,
                            h: 1,
                        }, // 衝突 !
                    ],
                    ceiling_height_override: None,
                },
            ],
            doors: vec![],
            windows: vec![],
        }],
        stairs: vec![],
        roof_kind: None,
        idempotency_key: "ascii-err".to_string(),
        rationale: "test".to_string(),
    };
    let err = compile_floorplan_blueprint(&engine, &bp, None, &bp_val_cfg()).unwrap_err();
    match err {
        BlueprintCompileError::ValidationFailed { ascii_grid, .. } => {
            assert!(
                ascii_grid.contains('?'),
                "expected '?' void marker:\n{ascii_grid}"
            );
            assert!(
                ascii_grid.contains('!'),
                "expected '!' collision marker:\n{ascii_grid}"
            );
            assert!(ascii_grid.contains("[Room Metrics]"));
        }
        other => panic!("expected ValidationFailed, got {other:?}"),
    }
}

#[tokio::test]
async fn t_19b_14_orchestrator_three_stage_pipeline_retries_and_succeeds() {
    let doc = setup_doc(ModuleGrid::Shaku910 {}, 0.0, 0);
    let mut engine = PatchEngine::new(doc);
    engine.set_validation_config(bp_val_cfg());
    let store = Arc::new(InMemoryCredentialStore::default());

    let budget_resp = LlmResponse {
        tool_calls: vec![LlmToolCall {
            name: "calculate_area_budget".to_string(),
            arguments_json: serde_json::to_string(&CalculateAreaBudgetArgs {
                target_floors: 2,
                target_total_tsubo: Some(30.0),
                subdivision: 1,
                desired_rooms: vec![RoomBudgetRequest {
                    name: "LDK".to_string(),
                    kind: RoomKind::Living,
                    floor_index: 1,
                    desired_tatami: 18.0,
                }],
            })
            .unwrap(),
        }],
        ..Default::default()
    };

    let zoning_resp = LlmResponse {
        tool_calls: vec![LlmToolCall {
            name: "plan_architectural_zoning".to_string(),
            arguments_json: serde_json::to_string(&ZoningPlan {
                entrance_side: CardinalSide::South,
                daylight_rooms_side: CardinalSide::South,
                stair_region: Some(ZoneRegion::Center),
                wet_zone_region: ZoneRegion::NorthWest,
                floor_volumes: vec![
                    FloorVolumePlan {
                        floor_index: 1,
                        cols: 10,
                        rows: 8,
                        is_partial_upper_floor: false,
                        hallway_hub_connected_rooms: vec![],
                    },
                    FloorVolumePlan {
                        floor_index: 2,
                        cols: 10,
                        rows: 8,
                        is_partial_upper_floor: false,
                        hallway_hub_connected_rooms: vec![
                            "主寝室".to_string(),
                            "子ども室".to_string(),
                        ],
                    },
                ],
                acoustic_buffer_strategy: "WIC緩衝".to_string(),
                rationale: "標準総二階".to_string(),
            })
            .unwrap(),
        }],
        ..Default::default()
    };

    // Stage 3 初回: 廊下過大 (PLAN-002)
    let mut bad_bp = sample_two_story_blueprint();
    bad_bp.floors[1].rooms = vec![
        BlueprintRoom {
            key: "H2".to_string(),
            name: "巨大ホール".to_string(),
            kind: RoomKind::Hallway,
            rects: vec![GridRect {
                x: 0,
                y: 0,
                w: 6,
                h: 4,
            }], // 24 cells!
            ceiling_height_override: None,
        },
        BlueprintRoom {
            key: "B1".to_string(),
            name: "寝室1".to_string(),
            kind: RoomKind::Bedroom,
            rects: vec![GridRect {
                x: 6,
                y: 0,
                w: 4,
                h: 8,
            }],
            ceiling_height_override: None,
        },
        BlueprintRoom {
            key: "B2".to_string(),
            name: "寝室2".to_string(),
            kind: RoomKind::Bedroom,
            rects: vec![GridRect {
                x: 0,
                y: 4,
                w: 2,
                h: 4,
            }],
            ceiling_height_override: None,
        },
        BlueprintRoom {
            key: "ST2".to_string(),
            name: "納戸".to_string(),
            kind: RoomKind::Storage,
            rects: vec![GridRect {
                x: 2,
                y: 6,
                w: 4,
                h: 2,
            }],
            ceiling_height_override: None,
        },
        BlueprintRoom {
            key: "ST3".to_string(),
            name: "WIC".to_string(),
            kind: RoomKind::Storage,
            rects: vec![GridRect {
                x: 4,
                y: 4,
                w: 2,
                h: 2,
            }],
            ceiling_height_override: None,
        },
    ];
    bad_bp.floors[1].doors = vec![
        BlueprintDoor {
            from: "H2".to_string(),
            to: "B1".to_string(),
            prefer: DoorPreference::Hinged,
        },
        BlueprintDoor {
            from: "H2".to_string(),
            to: "B2".to_string(),
            prefer: DoorPreference::Hinged,
        },
        BlueprintDoor {
            from: "H2".to_string(),
            to: "ST3".to_string(),
            prefer: DoorPreference::Hinged,
        },
        BlueprintDoor {
            from: "ST3".to_string(),
            to: "ST2".to_string(),
            prefer: DoorPreference::Hinged,
        },
    ];
    let bp_bad_resp = LlmResponse {
        tool_calls: vec![LlmToolCall {
            name: "compile_floorplan_blueprint".to_string(),
            arguments_json: serde_json::to_string(&bad_bp).unwrap(),
        }],
        ..Default::default()
    };

    let bp_good_resp = LlmResponse {
        tool_calls: vec![LlmToolCall {
            name: "compile_floorplan_blueprint".to_string(),
            arguments_json: serde_json::to_string(&sample_two_story_blueprint()).unwrap(),
        }],
        ..Default::default()
    };

    let mock = MockLlmProvider::new(
        "openai",
        vec![
            Ok(budget_resp),
            Ok(zoning_resp),
            Ok(bp_bad_resp),
            Ok(bp_good_resp),
        ],
    );
    let mut orch = AiOrchestrator::new(store);
    let input = orch.prepare_detached_run(&engine, "gpt-test", "30坪総二階を作って");
    let (_tx, rx) = tokio::sync::watch::channel(false);
    let outcome = execute_detached_ai(&input, &mock, rx).await;

    assert!(
        matches!(outcome.next_state, AiWorkflowState::WaitingForApproval(_)),
        "expected WaitingForApproval, got {:?}",
        outcome.next_state
    );
    let reqs = mock.recorded_requests();
    assert_eq!(reqs.len(), 4);
    assert_eq!(reqs[0].tool_mode, AiToolMode::DesignRouter);
    assert_eq!(reqs[1].tool_mode, AiToolMode::Stage2Zoning);
    assert_eq!(reqs[2].tool_mode, AiToolMode::Stage3Blueprint);
    assert_eq!(reqs[3].tool_mode, AiToolMode::Stage3Blueprint);
    assert!(
        reqs[3]
            .feedback_diagnostics
            .as_deref()
            .unwrap()
            .contains("PLAN-002")
    );
}

#[tokio::test]
async fn t_19b_15_orchestrator_halts_on_two_consecutive_identical_violations() {
    let doc = setup_doc(ModuleGrid::Shaku910 {}, 0.0, 0);
    let mut engine = PatchEngine::new(doc);
    engine.set_validation_config(bp_val_cfg());
    let store = Arc::new(InMemoryCredentialStore::default());

    let budget_resp = LlmResponse {
        tool_calls: vec![LlmToolCall {
            name: "calculate_area_budget".to_string(),
            arguments_json: serde_json::to_string(&CalculateAreaBudgetArgs {
                target_floors: 1,
                target_total_tsubo: None,
                subdivision: 1,
                desired_rooms: vec![RoomBudgetRequest {
                    name: "LDK".to_string(),
                    kind: RoomKind::Living,
                    floor_index: 1,
                    desired_tatami: 12.0,
                }],
            })
            .unwrap(),
        }],
        ..Default::default()
    };
    let zoning_resp = LlmResponse {
        tool_calls: vec![LlmToolCall {
            name: "plan_architectural_zoning".to_string(),
            arguments_json: serde_json::to_string(&ZoningPlan {
                entrance_side: CardinalSide::South,
                daylight_rooms_side: CardinalSide::South,
                stair_region: None,
                wet_zone_region: ZoneRegion::NorthWest,
                floor_volumes: vec![FloorVolumePlan {
                    floor_index: 1,
                    cols: 3,
                    rows: 3,
                    is_partial_upper_floor: false,
                    hallway_hub_connected_rooms: vec![],
                }],
                acoustic_buffer_strategy: "平屋".to_string(),
                rationale: "平屋".to_string(),
            })
            .unwrap(),
        }],
        ..Default::default()
    };
    // 同じ PLAN-001 違反を 3 回並べておき、2 回連続で打ち切られる（計 4 回呼び出し）ことを確認
    let bad_bp = CompileFloorplanBlueprintArgs {
        scope: BlueprintScope::FullBuilding,
        subdivision: 1,
        grid_cols: 3,
        grid_rows: 3,
        floors: vec![BlueprintFloor {
            floor_index: 1,
            name: "1F".to_string(),
            rooms: vec![
                BlueprintRoom {
                    key: "A".to_string(),
                    name: "南".to_string(),
                    kind: RoomKind::Living,
                    rects: vec![GridRect {
                        x: 0,
                        y: 0,
                        w: 3,
                        h: 1,
                    }],
                    ceiling_height_override: None,
                },
                BlueprintRoom {
                    key: "B".to_string(),
                    name: "北".to_string(),
                    kind: RoomKind::Bedroom,
                    rects: vec![GridRect {
                        x: 0,
                        y: 2,
                        w: 3,
                        h: 1,
                    }],
                    ceiling_height_override: None,
                },
                BlueprintRoom {
                    key: "C".to_string(),
                    name: "西".to_string(),
                    kind: RoomKind::Storage,
                    rects: vec![GridRect {
                        x: 0,
                        y: 1,
                        w: 1,
                        h: 1,
                    }],
                    ceiling_height_override: None,
                },
                BlueprintRoom {
                    key: "D".to_string(),
                    name: "東".to_string(),
                    kind: RoomKind::Storage,
                    rects: vec![GridRect {
                        x: 2,
                        y: 1,
                        w: 1,
                        h: 1,
                    }],
                    ceiling_height_override: None,
                },
            ],
            doors: vec![],
            windows: vec![],
        }],
        stairs: vec![],
        roof_kind: None,
        idempotency_key: "loop-guard".to_string(),
        rationale: "loop".to_string(),
    };
    let make_bad = || {
        Ok(LlmResponse {
            tool_calls: vec![LlmToolCall {
                name: "compile_floorplan_blueprint".to_string(),
                arguments_json: serde_json::to_string(&bad_bp).unwrap(),
            }],
            ..Default::default()
        })
    };

    let mock = MockLlmProvider::new(
        "openai",
        vec![
            Ok(budget_resp),
            Ok(zoning_resp),
            make_bad(),
            make_bad(),
            make_bad(),
        ],
    );
    let mut orch = AiOrchestrator::new(store);
    let input = orch.prepare_detached_run(&engine, "gpt-test", "平屋を作って");
    let (_tx, rx) = tokio::sync::watch::channel(false);
    let outcome = execute_detached_ai(&input, &mock, rx).await;

    assert!(matches!(
        outcome.next_state,
        AiWorkflowState::Escalated { .. }
    ));
    assert_eq!(
        mock.call_count(),
        4,
        "must halt after 2 consecutive identical PLAN-001 errors"
    );
    assert!(mock.call_count() <= hap_ai::MAX_TOTAL_LLM_CALLS);
}

#[test]
fn t_19b_16_partial_two_story_zoning_volume_uses_per_floor_occupied_span() {
    let doc = setup_doc(ModuleGrid::Shaku910 {}, 0.0, 0);
    let engine = PatchEngine::new(doc);

    // 全体グリッドは 8x6。1F は 8x6、2F は 5x6 を占有する部分二階。
    let f1 = BlueprintFloor {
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
                    h: 4,
                }],
                ceiling_height_override: None,
            },
            BlueprintRoom {
                key: "LD".to_string(),
                name: "LDK".to_string(),
                kind: RoomKind::Living,
                rects: vec![GridRect {
                    x: 4,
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
                prefer: DoorPreference::OpenPassage,
            },
            BlueprintDoor {
                from: "HL".to_string(),
                to: "LD".to_string(),
                prefer: DoorPreference::Sliding,
            },
        ],
        windows: vec![BlueprintWindow {
            room: "LD".to_string(),
            side: CardinalSide::South,
            style: WindowStyle::SweepWindow,
        }],
    };
    let f2 = BlueprintFloor {
        floor_index: 2,
        name: "2F".to_string(),
        rooms: vec![
            BlueprintRoom {
                key: "HL2".to_string(),
                name: "2Fホール".to_string(),
                kind: RoomKind::Hallway,
                rects: vec![GridRect {
                    x: 0,
                    y: 0,
                    w: 2,
                    h: 6,
                }],
                ceiling_height_override: None,
            },
            BlueprintRoom {
                key: "BR".to_string(),
                name: "主寝室".to_string(),
                kind: RoomKind::Bedroom,
                rects: vec![GridRect {
                    x: 4,
                    y: 0,
                    w: 1,
                    h: 6,
                }],
                ceiling_height_override: None,
            },
        ],
        doors: vec![],
        windows: vec![BlueprintWindow {
            room: "BR".to_string(),
            side: CardinalSide::South,
            style: WindowStyle::StandardWindow,
        }],
    };
    let bp = CompileFloorplanBlueprintArgs {
        scope: BlueprintScope::FullBuilding,
        subdivision: 1,
        grid_cols: 8,
        grid_rows: 6,
        floors: vec![f1, f2],
        stairs: vec![BlueprintStair {
            rect: GridRect {
                x: 2,
                y: 0,
                w: 2,
                h: 6,
            },
            kind: StairKind::Straight,
            from_floor_index: 1,
            to_floor_index: 2,
            entry_side_1f: CardinalSide::West,
            exit_side_2f: CardinalSide::West,
            turn_direction: Default::default(),
            corner_style: Default::default(),
        }],
        roof_kind: Some(RoofKind::Gable),
        idempotency_key: "partial-2f-span".to_string(),
        rationale: "部分二階実占有スパン検証".to_string(),
    };

    // 2F ZoningPlan 上限が 5x6 なら、全体グリッド 8x6 でも 2F 実占有 5x6 なので通過する
    let zoning_ok = ZoningPlan {
        entrance_side: CardinalSide::South,
        daylight_rooms_side: CardinalSide::South,
        stair_region: Some(ZoneRegion::Center),
        wet_zone_region: ZoneRegion::NorthWest,
        floor_volumes: vec![
            FloorVolumePlan {
                floor_index: 1,
                cols: 8,
                rows: 6,
                is_partial_upper_floor: false,
                hallway_hub_connected_rooms: vec![],
            },
            FloorVolumePlan {
                floor_index: 2,
                cols: 5,
                rows: 6,
                is_partial_upper_floor: true,
                hallway_hub_connected_rooms: vec!["主寝室".to_string()],
            },
        ],
        acoustic_buffer_strategy: "階段緩衝".to_string(),
        rationale: "部分二階テスト".to_string(),
    };
    // 2F の BR 幅が 1P だと PLAN-005B になるため、ZONING-VOLUME 自体を通過したことを確認
    match compile_floorplan_blueprint(&engine, &bp, Some(&zoning_ok), &bp_val_cfg()) {
        Ok(_) => {}
        Err(BlueprintCompileError::ValidationFailed { rule_ids, .. }) => {
            assert!(
                !rule_ids.iter().any(|r| r == "ZONING-VOLUME"),
                "partial 2F (5x6 inside 8x6 grid) must NOT fail ZONING-VOLUME, got {rule_ids:?}"
            );
        }
        Err(other) => panic!("unexpected error: {other}"),
    }

    // 2F ZoningPlan 上限が 4x6 なら実占有 5x6 を超過するため ZONING-VOLUME で拒否される
    let mut zoning_small = zoning_ok;
    zoning_small.floor_volumes[1].cols = 4;
    let err = compile_floorplan_blueprint(&engine, &bp, Some(&zoning_small), &bp_val_cfg())
        .expect_err("2F spanning 5x6 must fail when zoning allows 4x6");
    match err {
        BlueprintCompileError::ValidationFailed { rule_ids, .. } => {
            assert!(
                rule_ids.iter().any(|r| r == "ZONING-VOLUME"),
                "expected ZONING-VOLUME, got {rule_ids:?}"
            );
        }
        other => panic!("expected ValidationFailed ZONING-VOLUME, got {other}"),
    }
}

#[test]
fn t_19b_17_floor_only_inherited_stair_out_of_grid_returns_error_not_panic() {
    let doc = hap_model::fixtures::sample_two_story_house();
    let f2_id = doc
        .building
        .floors
        .iter()
        .find(|f| f.floor_index == 2)
        .unwrap()
        .id;
    let engine = PatchEngine::new(doc);

    // sample_two_story_house の 1F 階段は grid x=2..4, y=2..3。2x2 グリッドでは範囲外。
    let bp = CompileFloorplanBlueprintArgs {
        scope: BlueprintScope::FloorOnly { floor_id: f2_id },
        subdivision: 1,
        grid_cols: 2,
        grid_rows: 2,
        floors: vec![BlueprintFloor {
            floor_index: 2,
            name: "2F".to_string(),
            rooms: vec![BlueprintRoom {
                key: "HL2".to_string(),
                name: "2F廊下".to_string(),
                kind: RoomKind::Hallway,
                rects: vec![GridRect {
                    x: 0,
                    y: 0,
                    w: 2,
                    h: 2,
                }],
                ceiling_height_override: None,
            }],
            doors: vec![],
            windows: vec![],
        }],
        stairs: vec![],
        roof_kind: None,
        idempotency_key: "stair-bounds".to_string(),
        rationale: "範囲外階段吹抜の非パニック確認".to_string(),
    };
    let err = compile_floorplan_blueprint(&engine, &bp, None, &bp_val_cfg())
        .expect_err("out-of-bounds inherited stair must return ValidationFailed, not panic");
    match err {
        BlueprintCompileError::ValidationFailed { rule_ids, .. } => {
            assert!(
                rule_ids.iter().any(|r| r == "STAIR-BOUNDS"),
                "expected STAIR-BOUNDS, got {rule_ids:?}"
            );
        }
        other => panic!("expected ValidationFailed STAIR-BOUNDS, got {other}"),
    }
}

#[test]
fn t_19b_18_floor_only_preserves_columns_and_ignores_untouched_locked_1f_preexisting_plan_errors() {
    let doc = hap_model::fixtures::sample_two_story_house();
    let f1_id = doc.building.floors[0].id;
    let f2_id = doc.building.floors[1].id;
    let f1_before = doc.building.floors[0].clone();
    let f2_cols_before = doc.building.floors[1].columns.len();
    assert_eq!(f2_cols_before, 4);

    let mut engine = PatchEngine::new(doc);
    engine
        .apply(&PatchBatch {
            idempotency_key: "lock-f1-e05".to_string(),
            source: ChangeSource::Human,
            description: "lock 1F".to_string(),
            operations: vec![PatchOp::SetLock {
                target: LockTarget::Floor(f1_id),
                locked: true,
            }],
        })
        .unwrap();

    // sample_two_story_house の 1F は 10x8、階段は (x=2..4, y=2..3)。
    // 2F は階段吹抜矩形を空けたまま 10x8 を隙間なく埋める有効な再設計案。
    let bp = CompileFloorplanBlueprintArgs {
        scope: BlueprintScope::FloorOnly { floor_id: f2_id },
        subdivision: 1,
        grid_cols: 10,
        grid_rows: 8,
        floors: vec![BlueprintFloor {
            floor_index: 2,
            name: "2F".to_string(),
            rooms: vec![
                BlueprintRoom {
                    key: "HL2".to_string(),
                    name: "2Fホール".to_string(),
                    kind: RoomKind::Hallway,
                    rects: vec![
                        GridRect {
                            x: 0,
                            y: 0,
                            w: 4,
                            h: 2,
                        },
                        GridRect {
                            x: 0,
                            y: 2,
                            w: 2,
                            h: 2,
                        },
                    ],
                    ceiling_height_override: None,
                },
                BlueprintRoom {
                    key: "BR1".to_string(),
                    name: "洋室1".to_string(),
                    kind: RoomKind::Bedroom,
                    rects: vec![
                        GridRect {
                            x: 0,
                            y: 4,
                            w: 4,
                            h: 4,
                        },
                        GridRect {
                            x: 2,
                            y: 3,
                            w: 2,
                            h: 1,
                        },
                    ],
                    ceiling_height_override: None,
                },
                BlueprintRoom {
                    key: "BR2".to_string(),
                    name: "主寝室".to_string(),
                    kind: RoomKind::Bedroom,
                    rects: vec![GridRect {
                        x: 4,
                        y: 0,
                        w: 6,
                        h: 8,
                    }],
                    ceiling_height_override: None,
                },
            ],
            doors: vec![
                BlueprintDoor {
                    from: "HL2".to_string(),
                    to: "BR1".to_string(),
                    prefer: DoorPreference::Hinged,
                },
                BlueprintDoor {
                    from: "HL2".to_string(),
                    to: "BR2".to_string(),
                    prefer: DoorPreference::Hinged,
                },
            ],
            windows: vec![
                BlueprintWindow {
                    room: "BR1".to_string(),
                    side: CardinalSide::North,
                    style: WindowStyle::StandardWindow,
                },
                BlueprintWindow {
                    room: "BR2".to_string(),
                    side: CardinalSide::South,
                    style: WindowStyle::StandardWindow,
                },
            ],
        }],
        stairs: vec![],
        roof_kind: None,
        idempotency_key: "f2-floor-only-e05".to_string(),
        rationale: "1Fロック維持・2F通し柱保持の検証".to_string(),
    };

    let out = compile_floorplan_blueprint(&engine, &bp, None, &bp_val_cfg())
        .expect("FloorOnly 2F redesign must preserve columns and ignore untouched locked 1F pre-existing PLAN-003");
    engine
        .apply_with_profile(&out.batch, ValidationProfile::IncrementalPatch)
        .expect("IncrementalPatch apply must succeed");

    let f1_after = &engine.document().building.floors[0];
    let f2_after = &engine.document().building.floors[1];
    assert_eq!(
        f1_after, &f1_before,
        "locked 1F must be bit-for-bit unchanged"
    );
    assert_eq!(
        f2_after.columns.len(),
        f2_cols_before,
        "2F through-columns must be preserved on FloorOnly redesign"
    );
}

#[test]
fn t_19b_19_zoning_skips_underfloor_on_locked_floor_only() {
    let doc = setup_doc(ModuleGrid::Shaku910 {}, 0.0, 0);
    // 1F は所要室合計が 80 マス (10x8) を超えるよう設定、2F は 80 マス未満に収まる設定
    let budget = calculate_area_budget(
        &doc,
        &CalculateAreaBudgetArgs {
            target_floors: 2,
            target_total_tsubo: Some(36.0),
            subdivision: 1,
            desired_rooms: vec![
                RoomBudgetRequest {
                    name: "LDK".to_string(),
                    kind: RoomKind::Living,
                    floor_index: 1,
                    desired_tatami: 28.0,
                },
                RoomBudgetRequest {
                    name: "主寝室".to_string(),
                    kind: RoomKind::Bedroom,
                    floor_index: 1,
                    desired_tatami: 12.0,
                },
                RoomBudgetRequest {
                    name: "洋室1".to_string(),
                    kind: RoomKind::Bedroom,
                    floor_index: 2,
                    desired_tatami: 8.0,
                },
                RoomBudgetRequest {
                    name: "洋室2".to_string(),
                    kind: RoomKind::Bedroom,
                    floor_index: 2,
                    desired_tatami: 8.0,
                },
            ],
        },
        &bp_val_cfg(),
    )
    .unwrap();
    assert!(
        budget.floor_budgets[0].required_room_cells + budget.floor_budgets[0].stair_cells > 80,
        "test fixture expects 1F core > 80 cells, got {:?}",
        budget.floor_budgets[0]
    );

    let make_plan = |f2_cols: u16, f2_rows: u16| ZoningPlan {
        entrance_side: CardinalSide::South,
        daylight_rooms_side: CardinalSide::South,
        stair_region: Some(ZoneRegion::Center),
        wet_zone_region: ZoneRegion::NorthWest,
        floor_volumes: vec![
            FloorVolumePlan {
                floor_index: 1,
                cols: 10,
                rows: 8,
                is_partial_upper_floor: false,
                hallway_hub_connected_rooms: vec![],
            },
            FloorVolumePlan {
                floor_index: 2,
                cols: f2_cols,
                rows: f2_rows,
                is_partial_upper_floor: false,
                hallway_hub_connected_rooms: vec!["洋室1".to_string(), "洋室2".to_string()],
            },
        ],
        acoustic_buffer_strategy: "階段緩衝".to_string(),
        rationale: "ロック済み1Fテスト".to_string(),
    };

    // 1. 未ロック時は 1F 10x8=80 < core のため ZONING-UNDERFLOOR で拒否
    let plan_10x8 = make_plan(10, 8);
    let r_unlocked = validate_zoning_plan(&plan_10x8, &budget);
    assert!(
        r_unlocked.rule_ids.iter().any(|r| r == "ZONING-UNDERFLOOR"),
        "unlocked 1F must still fail ZONING-UNDERFLOOR, got {:?}",
        r_unlocked.rule_ids
    );

    // 2. 1F ロック済みなら既存外形 10x8 は通過する
    let r_locked_ok = validate_zoning_plan_with_locked_floors(&plan_10x8, &budget, &[1]);
    assert!(
        r_locked_ok.is_ok(),
        "locked 1F must skip ZONING-UNDERFLOOR, got {:?}",
        r_locked_ok.errors
    );

    // 3. 未ロック 2F が面積不足なら引き続き ZONING-UNDERFLOOR で拒否
    let r_f2_small = validate_zoning_plan_with_locked_floors(&make_plan(4, 4), &budget, &[1]);
    assert!(
        r_f2_small.rule_ids.iter().any(|r| r == "ZONING-UNDERFLOOR"),
        "unlocked 2F must still fail ZONING-UNDERFLOOR, got {:?}",
        r_f2_small.rule_ids
    );

    // 4. 2F がロック済み 1F (10x8) からはみ出せば引き続き ZONING-OVERHANG で拒否
    let r_overhang = validate_zoning_plan_with_locked_floors(&make_plan(11, 8), &budget, &[1]);
    assert!(
        r_overhang.rule_ids.iter().any(|r| r == "ZONING-OVERHANG"),
        "2F overhanging locked 1F must still fail ZONING-OVERHANG, got {:?}",
        r_overhang.rule_ids
    );
}

#[test]
fn t_19b_20_living_void_coexists_with_stair_void_and_stair_open_edge_keeps_exterior_wall() {
    let doc = setup_doc(ModuleGrid::Shaku910 {}, 0.0, 0);
    let engine = PatchEngine::new(doc);
    let floor1_id = engine.document().building.floors[0].id;

    // L字型 8x6 グリッド（910mm）。1F・2F の外周フットプリントは 42 セルで完全一致。
    // 階段 ST=(x=0..2, y=4..6) が北西に 1 セル突出し、entry_side_1f / exit_side_2f はともに East。
    // 東辺 (x=2, y=4..6) のうち下半分 (2, 4) は通行可能部屋（HL / HL2）に接して開放（壁なし）、
    // 上半分 (2, 5) は屋外（非通行）に接するため外壁（WallRole::Exterior）が保持される。
    // 2F は自動生成の「階段吹抜」と別個のリビング吹抜 RoomKind::Void（「リビング吹抜」）を併用。
    let f1 = BlueprintFloor {
        floor_index: 1,
        name: "1F".to_string(),
        rooms: vec![
            BlueprintRoom {
                key: "BR1".to_string(),
                name: "1F洋室".to_string(),
                kind: RoomKind::Bedroom,
                rects: vec![GridRect {
                    x: 0,
                    y: 0,
                    w: 2,
                    h: 4,
                }],
                ceiling_height_override: None,
            },
            BlueprintRoom {
                key: "EN".to_string(),
                name: "玄関".to_string(),
                kind: RoomKind::Entrance,
                rects: vec![GridRect {
                    x: 2,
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
                    x: 2,
                    y: 2,
                    w: 2,
                    h: 4,
                }],
                ceiling_height_override: None,
            },
            BlueprintRoom {
                key: "LD".to_string(),
                name: "LDK".to_string(),
                kind: RoomKind::Living,
                rects: vec![GridRect {
                    x: 4,
                    y: 0,
                    w: 4,
                    h: 6,
                }],
                ceiling_height_override: None,
            },
        ],
        doors: vec![
            BlueprintDoor {
                from: "EXTERIOR".to_string(),
                to: "EN".to_string(),
                prefer: DoorPreference::Hinged,
            },
            BlueprintDoor {
                from: "EN".to_string(),
                to: "HL".to_string(),
                prefer: DoorPreference::OpenPassage,
            },
            BlueprintDoor {
                from: "HL".to_string(),
                to: "BR1".to_string(),
                prefer: DoorPreference::Hinged,
            },
            BlueprintDoor {
                from: "HL".to_string(),
                to: "LD".to_string(),
                prefer: DoorPreference::Sliding,
            },
        ],
        windows: vec![
            BlueprintWindow {
                room: "BR1".to_string(),
                side: CardinalSide::West,
                style: WindowStyle::StandardWindow,
            },
            BlueprintWindow {
                room: "LD".to_string(),
                side: CardinalSide::South,
                style: WindowStyle::SweepWindow,
            },
        ],
    };
    let f2 = BlueprintFloor {
        floor_index: 2,
        name: "2F".to_string(),
        rooms: vec![
            BlueprintRoom {
                key: "HL2".to_string(),
                name: "2Fホール".to_string(),
                kind: RoomKind::Hallway,
                rects: vec![GridRect {
                    x: 2,
                    y: 3,
                    w: 2,
                    h: 2,
                }],
                ceiling_height_override: None,
            },
            BlueprintRoom {
                key: "BR2".to_string(),
                name: "主寝室".to_string(),
                kind: RoomKind::Bedroom,
                rects: vec![
                    GridRect {
                        x: 0,
                        y: 0,
                        w: 2,
                        h: 4,
                    },
                    GridRect {
                        x: 2,
                        y: 0,
                        w: 2,
                        h: 3,
                    },
                ],
                ceiling_height_override: None,
            },
            BlueprintRoom {
                key: "BR3".to_string(),
                name: "子ども部屋".to_string(),
                kind: RoomKind::Bedroom,
                rects: vec![GridRect {
                    x: 4,
                    y: 2,
                    w: 4,
                    h: 3,
                }],
                ceiling_height_override: None,
            },
            BlueprintRoom {
                key: "LV".to_string(),
                name: "リビング吹抜".to_string(),
                kind: RoomKind::Void,
                rects: vec![GridRect {
                    x: 4,
                    y: 0,
                    w: 4,
                    h: 2,
                }],
                ceiling_height_override: None,
            },
        ],
        doors: vec![
            BlueprintDoor {
                from: "HL2".to_string(),
                to: "BR2".to_string(),
                prefer: DoorPreference::Hinged,
            },
            BlueprintDoor {
                from: "HL2".to_string(),
                to: "BR3".to_string(),
                prefer: DoorPreference::Hinged,
            },
        ],
        windows: vec![
            BlueprintWindow {
                room: "BR2".to_string(),
                side: CardinalSide::South,
                style: WindowStyle::StandardWindow,
            },
            BlueprintWindow {
                room: "BR3".to_string(),
                side: CardinalSide::North,
                style: WindowStyle::StandardWindow,
            },
        ],
    };
    let bp = CompileFloorplanBlueprintArgs {
        scope: BlueprintScope::FullBuilding,
        subdivision: 1,
        grid_cols: 8,
        grid_rows: 6,
        floors: vec![f1, f2],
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
            entry_side_1f: CardinalSide::East,
            exit_side_2f: CardinalSide::East,
            turn_direction: hap_model::StairTurnDirection::CounterClockwise,
            corner_style: Default::default(),
        }],
        roof_kind: Some(RoofKind::Gable),
        idempotency_key: "void-coexist-and-stair-ext".to_string(),
        rationale: "リビング吹抜共存と階段非通行側外壁保護".to_string(),
    };
    let out = compile_floorplan_blueprint(&engine, &bp, None, &bp_val_cfg())
        .expect("living Void coexistence and stair non-passable exterior wall must compile Ok");
    assert!(!out.report.has_rule("PLAN-001"));
    assert!(!out.report.has_rule("WALL-001"));
    assert!(!out.report.has_rule("STRUCT-003"));

    let floor2_id = out
        .batch
        .operations
        .iter()
        .find_map(|op| match op {
            PatchOp::AddFloor { floor } if floor.floor_index == 2 => Some(floor.id),
            _ => None,
        })
        .expect("2F AddFloor must exist");

    // 2F 吹抜共存: 自動生成「階段吹抜」と「リビング吹抜」のちょうど 2 件
    let f2_voids: Vec<_> = out
        .batch
        .operations
        .iter()
        .filter_map(|op| match op {
            PatchOp::AddRoom { floor_id, room }
                if *floor_id == floor2_id && room.kind == RoomKind::Void =>
            {
                Some(room)
            }
            _ => None,
        })
        .collect();
    assert_eq!(
        f2_voids.len(),
        2,
        "2F must contain exactly 2 Void rooms (stair void + living void), got {:?}",
        f2_voids.iter().map(|r| &r.name).collect::<Vec<_>>()
    );
    assert!(
        f2_voids
            .iter()
            .any(|r| r.name == "リビング吹抜" && r.is_void),
        "2F must contain 'リビング吹抜' with is_void == true"
    );
    assert!(
        f2_voids.iter().any(|r| r.name == "階段吹抜" && r.is_void),
        "2F must contain '階段吹抜' with is_void == true"
    );

    // 階段東辺 (x = st_x1): 下半分 [st_y0, mid_y] は通行可能側で壁なし、
    // 上半分 [mid_y, st_y1] は屋外（非通行側）で WallRole::Exterior の壁を保持する
    let stair = out
        .batch
        .operations
        .iter()
        .find_map(|op| match op {
            PatchOp::AddStair { floor_id, stair } if *floor_id == floor1_id => Some(stair),
            _ => None,
        })
        .expect("1F AddStair must exist");
    let st_x1 = stair.footprint.iter().map(|p| p.x.0).max().unwrap();
    let st_y0 = stair.footprint.iter().map(|p| p.y.0).min().unwrap();
    let st_y1 = stair.footprint.iter().map(|p| p.y.0).max().unwrap();
    let mid_y = st_y0 + 910;

    for (label, fid) in [("1F", floor1_id), ("2F", floor2_id)] {
        let east_edge_walls: Vec<_> = out
            .batch
            .operations
            .iter()
            .filter_map(|op| match op {
                PatchOp::AddWall { floor_id, wall }
                    if *floor_id == fid && wall.start.x.0 == st_x1 && wall.end.x.0 == st_x1 =>
                {
                    let wy0 = wall.start.y.0.min(wall.end.y.0);
                    let wy1 = wall.start.y.0.max(wall.end.y.0);
                    Some((wall, wy0, wy1))
                }
                _ => None,
            })
            .collect();

        if fid == floor2_id {
            assert!(
                east_edge_walls
                    .iter()
                    .any(|(w, wy0, wy1)| w.role == WallRole::Exterior
                        && *wy0 <= mid_y
                        && *wy1 >= st_y1),
                "{label} stair non-passable east half [{mid_y}, {st_y1}] at x={st_x1} must retain Exterior wall, got {east_edge_walls:?}"
            );
            assert!(
                !east_edge_walls
                    .iter()
                    .any(|(_, wy0, wy1)| *wy0 < mid_y && *wy1 > st_y0),
                "{label} stair passable east half ({st_y0}, {mid_y}) at x={st_x1} must stay open without wall, got {east_edge_walls:?}"
            );
        } else {
            assert!(
                !east_edge_walls
                    .iter()
                    .any(|(_, wy0, wy1)| *wy0 < st_y1 && *wy1 > mid_y),
                "{label} stair entry east half ({mid_y}, {st_y1}) at x={st_x1} must stay open without wall, got {east_edge_walls:?}"
            );
        }
    }
}

#[test]
fn t_19b_21_zoning_entrance_side_enforced_hard_on_1f_entrance() {
    let doc = setup_doc(ModuleGrid::Shaku910 {}, 0.0, 0);
    let engine = PatchEngine::new(doc);

    // 玄関 EN が北外壁 (y=4) のみに接する 1F
    let bp = CompileFloorplanBlueprintArgs {
        scope: BlueprintScope::FullBuilding,
        subdivision: 1,
        grid_cols: 4,
        grid_rows: 4,
        floors: vec![BlueprintFloor {
            floor_index: 1,
            name: "1F".to_string(),
            rooms: vec![
                BlueprintRoom {
                    key: "EN".to_string(),
                    name: "玄関".to_string(),
                    kind: RoomKind::Entrance,
                    rects: vec![GridRect {
                        x: 1,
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
                    rects: vec![
                        GridRect {
                            x: 0,
                            y: 0,
                            w: 4,
                            h: 2,
                        },
                        GridRect {
                            x: 0,
                            y: 2,
                            w: 1,
                            h: 2,
                        },
                        GridRect {
                            x: 3,
                            y: 2,
                            w: 1,
                            h: 2,
                        },
                    ],
                    ceiling_height_override: None,
                },
            ],
            doors: vec![
                BlueprintDoor {
                    from: "EXTERIOR".to_string(),
                    to: "EN".to_string(),
                    prefer: DoorPreference::Hinged,
                },
                BlueprintDoor {
                    from: "EN".to_string(),
                    to: "LD".to_string(),
                    prefer: DoorPreference::OpenPassage,
                },
            ],
            windows: vec![BlueprintWindow {
                room: "LD".to_string(),
                side: CardinalSide::South,
                style: WindowStyle::SweepWindow,
            }],
        }],
        stairs: vec![],
        roof_kind: Some(RoofKind::Flat),
        idempotency_key: "zoning-entrance-mismatch".to_string(),
        rationale: "玄関方位不一致テスト".to_string(),
    };
    let zoning_south = ZoningPlan {
        entrance_side: CardinalSide::South,
        daylight_rooms_side: CardinalSide::South,
        stair_region: None,
        wet_zone_region: ZoneRegion::NorthWest,
        floor_volumes: vec![FloorVolumePlan {
            floor_index: 1,
            cols: 4,
            rows: 4,
            is_partial_upper_floor: false,
            hallway_hub_connected_rooms: vec![],
        }],
        acoustic_buffer_strategy: "平屋".to_string(),
        rationale: "南玄関指定".to_string(),
    };
    let err = compile_floorplan_blueprint(&engine, &bp, Some(&zoning_south), &bp_val_cfg())
        .expect_err(
            "north-facing 1F entrance must fail ZONING-ENTRANCE when zoning requires South",
        );
    match err {
        BlueprintCompileError::ValidationFailed { rule_ids, .. } => {
            assert!(
                rule_ids.iter().any(|r| r == "ZONING-ENTRANCE"),
                "expected ZONING-ENTRANCE, got {rule_ids:?}"
            );
        }
        other => panic!("expected ValidationFailed ZONING-ENTRANCE, got {other}"),
    }
}
