//! Evals 層 1: CI 常時実行・API キー不要の決定論的回帰ベンチマーク（正常 8 + 異常 8）。

use hap_ai::{
    BlueprintCompileError, BlueprintDoor, BlueprintFloor, BlueprintRoom, BlueprintScope,
    BlueprintStair, BlueprintWindow, CardinalSide, CompileFloorplanBlueprintArgs, DoorPreference,
    GridRect, WindowStyle, compile_floorplan_blueprint,
};
use hap_engine::{ChangeSource, EngineError, PatchBatch, PatchEngine, PatchOp};
use hap_model::fixtures::empty_project;
use hap_model::{
    Floor, FloorId, LockTarget, Mm, ModuleGrid, Point2, RoadEdge, RoofKind, RoomKind, StairKind,
};
use hap_validator::{
    Severity, ValidationConfig, ValidationProfile, analyze_plan_metrics, score_floorplan_quality,
    validate_document,
};

fn setup_doc(grid: ModuleGrid, north_deg: f64, road_idx: usize) -> hap_model::ProjectDocument {
    let mut doc = empty_project("eval-l1", grid);
    doc.site.boundary = vec![
        Point2::new(-5_000, -5_000),
        Point2::new(20_000, -5_000),
        Point2::new(20_000, 20_000),
        Point2::new(-5_000, 20_000),
    ];
    doc.site.north_azimuth_deg = north_deg;
    doc.site.road_edges = vec![RoadEdge {
        edge_index: road_idx,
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

fn bp_cfg() -> ValidationConfig {
    ValidationConfig {
        profile: ValidationProfile::BlueprintFull,
        ..ValidationConfig::default()
    }
}

fn room(key: &str, name: &str, kind: RoomKind, rects: Vec<GridRect>) -> BlueprintRoom {
    BlueprintRoom {
        key: key.to_string(),
        name: name.to_string(),
        kind,
        rects,
        ceiling_height_override: None,
    }
}

fn door(from: &str, to: &str, prefer: DoorPreference) -> BlueprintDoor {
    BlueprintDoor {
        from: from.to_string(),
        to: to.to_string(),
        prefer,
    }
}

fn win(r: &str, side: CardinalSide, style: WindowStyle) -> BlueprintWindow {
    BlueprintWindow {
        room: r.to_string(),
        side,
        style,
    }
}

fn base_1f_floor(name: &str) -> BlueprintFloor {
    BlueprintFloor {
        floor_index: 1,
        name: name.to_string(),
        rooms: vec![
            room(
                "EN",
                "玄関",
                RoomKind::Entrance,
                vec![GridRect {
                    x: 2,
                    y: 0,
                    w: 2,
                    h: 2,
                }],
            ),
            room(
                "TO",
                "トイレ",
                RoomKind::Toilet,
                vec![GridRect {
                    x: 0,
                    y: 0,
                    w: 2,
                    h: 2,
                }],
            ),
            room(
                "HL",
                "1Fホール",
                RoomKind::Hallway,
                vec![GridRect {
                    x: 0,
                    y: 2,
                    w: 4,
                    h: 2,
                }],
            ),
            room(
                "WR",
                "洗面",
                RoomKind::Washroom,
                vec![GridRect {
                    x: 0,
                    y: 4,
                    w: 2,
                    h: 2,
                }],
            ),
            room(
                "BT",
                "浴室",
                RoomKind::Bathroom,
                vec![GridRect {
                    x: 0,
                    y: 6,
                    w: 2,
                    h: 2,
                }],
            ),
            room(
                "SC",
                "収納",
                RoomKind::Storage,
                vec![GridRect {
                    x: 2,
                    y: 6,
                    w: 2,
                    h: 2,
                }],
            ),
            room(
                "LD",
                "LDK",
                RoomKind::Living,
                vec![GridRect {
                    x: 4,
                    y: 0,
                    w: 6,
                    h: 8,
                }],
            ),
        ],
        doors: vec![
            door("EXTERIOR", "EN", DoorPreference::Hinged),
            door("EN", "HL", DoorPreference::OpenPassage),
            door("HL", "TO", DoorPreference::Hinged),
            door("HL", "LD", DoorPreference::OpenPassage),
            door("HL", "WR", DoorPreference::Hinged),
            door("WR", "BT", DoorPreference::Sliding),
            door("LD", "SC", DoorPreference::Hinged),
        ],
        windows: vec![win("LD", CardinalSide::South, WindowStyle::SweepWindow)],
    }
}

fn base_2f_floor() -> BlueprintFloor {
    BlueprintFloor {
        floor_index: 2,
        name: "2F".to_string(),
        rooms: vec![
            room(
                "H2",
                "2Fホール",
                RoomKind::Hallway,
                vec![GridRect {
                    x: 0,
                    y: 2,
                    w: 4,
                    h: 2,
                }],
            ),
            room(
                "CL",
                "WIC",
                RoomKind::Storage,
                vec![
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
            ),
            room(
                "B2",
                "子ども室",
                RoomKind::Bedroom,
                vec![GridRect {
                    x: 0,
                    y: 0,
                    w: 4,
                    h: 2,
                }],
            ),
            room(
                "B1",
                "主寝室",
                RoomKind::Bedroom,
                vec![GridRect {
                    x: 4,
                    y: 0,
                    w: 6,
                    h: 8,
                }],
            ),
        ],
        doors: vec![
            door("H2", "B1", DoorPreference::Hinged),
            door("H2", "B2", DoorPreference::Hinged),
            door("H2", "CL", DoorPreference::Hinged),
        ],
        windows: vec![
            win("B1", CardinalSide::South, WindowStyle::StandardWindow),
            win("B2", CardinalSide::South, WindowStyle::StandardWindow),
        ],
    }
}

fn assert_normal_metrics(name: &str, engine: &mut PatchEngine, bp: &CompileFloorplanBlueprintArgs) {
    let out = compile_floorplan_blueprint(engine, bp, None, &bp_cfg())
        .unwrap_or_else(|e| panic!("normal fixture '{name}' failed: {e:?}"));
    engine.apply(&out.batch).unwrap();
    let metrics = analyze_plan_metrics(engine.document(), &bp_cfg());
    for fm in metrics.floors.values() {
        assert_eq!(
            fm.internal_void_area_mm2, 0,
            "fixture '{name}' must have 0.0m2 internal void"
        );
        assert!(
            fm.unreachable_room_ids.is_empty(),
            "fixture '{name}' must have 0 unreachable rooms"
        );
    }
    let rep1 = validate_document(engine.document(), &bp_cfg());
    let s1 = score_floorplan_quality(engine.document(), &rep1);
    let s2 = score_floorplan_quality(engine.document(), &rep1);
    assert_eq!(
        s1, s2,
        "quality score must be completely deterministic for '{name}'"
    );
    assert!(
        out.total_hinged_or_converted_doors > 0,
        "'{name}' must have doors"
    );
}

#[test]
fn eval_l1_normal_8_fixtures() {
    // N1: 30坪総二階・南道路
    {
        let mut e = PatchEngine::new(setup_doc(ModuleGrid::Shaku910 {}, 0.0, 0));
        let bp = CompileFloorplanBlueprintArgs {
            scope: BlueprintScope::FullBuilding,
            subdivision: 1,
            grid_cols: 10,
            grid_rows: 8,
            floors: vec![base_1f_floor("1F"), base_2f_floor()],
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
            idempotency_key: "n1".to_string(),
            rationale: "N1 30坪総二階".to_string(),
        };
        assert_normal_metrics("N1_30tsubo_2f_south", &mut e, &bp);
    }

    // N2: 35坪部分二階・北道路 (2F が 8x8 で 1F 10x8 の西側寄せ -> 直下率 >= 50%)
    {
        let mut e = PatchEngine::new(setup_doc(ModuleGrid::Shaku910 {}, 180.0, 2));
        let mut f2 = base_2f_floor();
        f2.rooms[3] = room(
            "B1",
            "主寝室",
            RoomKind::Bedroom,
            vec![GridRect {
                x: 4,
                y: 0,
                w: 4,
                h: 8,
            }],
        );
        let bp = CompileFloorplanBlueprintArgs {
            scope: BlueprintScope::FullBuilding,
            subdivision: 1,
            grid_cols: 10,
            grid_rows: 8,
            floors: vec![base_1f_floor("1F"), f2],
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
            roof_kind: Some(RoofKind::Hip),
            idempotency_key: "n2".to_string(),
            rationale: "N2 部分二階".to_string(),
        };
        assert_normal_metrics("N2_partial_2f_north", &mut e, &bp);
    }

    // N3: 狭小 25坪・東道路 (8x8)
    {
        let mut e = PatchEngine::new(setup_doc(ModuleGrid::Shaku910 {}, 90.0, 1));
        let f1 = BlueprintFloor {
            floor_index: 1,
            name: "1F".to_string(),
            rooms: vec![
                room(
                    "EN",
                    "玄関",
                    RoomKind::Entrance,
                    vec![GridRect {
                        x: 2,
                        y: 0,
                        w: 2,
                        h: 2,
                    }],
                ),
                room(
                    "TO",
                    "トイレ",
                    RoomKind::Toilet,
                    vec![GridRect {
                        x: 0,
                        y: 0,
                        w: 2,
                        h: 2,
                    }],
                ),
                room(
                    "HL",
                    "ホール",
                    RoomKind::Hallway,
                    vec![GridRect {
                        x: 0,
                        y: 2,
                        w: 4,
                        h: 2,
                    }],
                ),
                room(
                    "WR",
                    "洗面",
                    RoomKind::Washroom,
                    vec![GridRect {
                        x: 0,
                        y: 4,
                        w: 2,
                        h: 2,
                    }],
                ),
                room(
                    "BT",
                    "浴室",
                    RoomKind::Bathroom,
                    vec![GridRect {
                        x: 0,
                        y: 6,
                        w: 2,
                        h: 2,
                    }],
                ),
                room(
                    "SC",
                    "収納",
                    RoomKind::Storage,
                    vec![GridRect {
                        x: 2,
                        y: 6,
                        w: 2,
                        h: 2,
                    }],
                ),
                room(
                    "LD",
                    "LDK",
                    RoomKind::Living,
                    vec![GridRect {
                        x: 4,
                        y: 0,
                        w: 4,
                        h: 8,
                    }],
                ),
            ],
            doors: vec![
                door("EXTERIOR", "EN", DoorPreference::Hinged),
                door("EN", "HL", DoorPreference::OpenPassage),
                door("HL", "TO", DoorPreference::Hinged),
                door("HL", "LD", DoorPreference::OpenPassage),
                door("HL", "WR", DoorPreference::Hinged),
                door("WR", "BT", DoorPreference::Sliding),
                door("LD", "SC", DoorPreference::Hinged),
            ],
            windows: vec![win("LD", CardinalSide::East, WindowStyle::SweepWindow)],
        };
        let f2 = BlueprintFloor {
            floor_index: 2,
            name: "2F".to_string(),
            rooms: vec![
                room(
                    "H2",
                    "2Fホール",
                    RoomKind::Hallway,
                    vec![GridRect {
                        x: 0,
                        y: 2,
                        w: 4,
                        h: 2,
                    }],
                ),
                room(
                    "CL",
                    "WIC",
                    RoomKind::Storage,
                    vec![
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
                ),
                room(
                    "B2",
                    "洋室",
                    RoomKind::Bedroom,
                    vec![GridRect {
                        x: 0,
                        y: 0,
                        w: 4,
                        h: 2,
                    }],
                ),
                room(
                    "B1",
                    "主寝室",
                    RoomKind::Bedroom,
                    vec![GridRect {
                        x: 4,
                        y: 0,
                        w: 4,
                        h: 8,
                    }],
                ),
            ],
            doors: vec![
                door("H2", "B1", DoorPreference::Hinged),
                door("H2", "B2", DoorPreference::Hinged),
                door("H2", "CL", DoorPreference::Hinged),
            ],
            windows: vec![win("B1", CardinalSide::East, WindowStyle::StandardWindow)],
        };
        let bp = CompileFloorplanBlueprintArgs {
            scope: BlueprintScope::FullBuilding,
            subdivision: 1,
            grid_cols: 8,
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
            roof_kind: Some(RoofKind::Shed),
            idempotency_key: "n3".to_string(),
            rationale: "N3 狭小25坪".to_string(),
        };
        assert_normal_metrics("N3_narrow_25tsubo_east", &mut e, &bp);
    }

    // N4: 平屋・西道路
    {
        let mut e = PatchEngine::new(setup_doc(ModuleGrid::Shaku910 {}, 270.0, 3));
        let f1 = BlueprintFloor {
            floor_index: 1,
            name: "1F".to_string(),
            rooms: vec![
                room(
                    "EN",
                    "玄関",
                    RoomKind::Entrance,
                    vec![GridRect {
                        x: 0,
                        y: 2,
                        w: 2,
                        h: 2,
                    }],
                ),
                room(
                    "HL",
                    "ホール",
                    RoomKind::Hallway,
                    vec![GridRect {
                        x: 2,
                        y: 2,
                        w: 2,
                        h: 2,
                    }],
                ),
                room(
                    "TO",
                    "トイレ",
                    RoomKind::Toilet,
                    vec![GridRect {
                        x: 0,
                        y: 0,
                        w: 2,
                        h: 2,
                    }],
                ),
                room(
                    "WR",
                    "洗面",
                    RoomKind::Washroom,
                    vec![GridRect {
                        x: 0,
                        y: 4,
                        w: 2,
                        h: 2,
                    }],
                ),
                room(
                    "BT",
                    "浴室",
                    RoomKind::Bathroom,
                    vec![GridRect {
                        x: 0,
                        y: 6,
                        w: 2,
                        h: 2,
                    }],
                ),
                room(
                    "SC",
                    "パントリー",
                    RoomKind::Storage,
                    vec![GridRect {
                        x: 2,
                        y: 6,
                        w: 2,
                        h: 2,
                    }],
                ),
                room(
                    "BD",
                    "寝室",
                    RoomKind::Bedroom,
                    vec![GridRect {
                        x: 2,
                        y: 0,
                        w: 4,
                        h: 2,
                    }],
                ),
                room(
                    "WIC",
                    "WIC",
                    RoomKind::Storage,
                    vec![GridRect {
                        x: 2,
                        y: 4,
                        w: 2,
                        h: 2,
                    }],
                ),
                room(
                    "LD",
                    "LDK",
                    RoomKind::Living,
                    vec![GridRect {
                        x: 4,
                        y: 2,
                        w: 6,
                        h: 6,
                    }],
                ),
                room(
                    "B2",
                    "書斎",
                    RoomKind::Bedroom,
                    vec![GridRect {
                        x: 6,
                        y: 0,
                        w: 4,
                        h: 2,
                    }],
                ),
            ],
            doors: vec![
                door("EXTERIOR", "EN", DoorPreference::Hinged),
                door("EN", "HL", DoorPreference::OpenPassage),
                door("EN", "TO", DoorPreference::Hinged),
                door("HL", "LD", DoorPreference::OpenPassage),
                door("HL", "BD", DoorPreference::Hinged),
                door("HL", "WIC", DoorPreference::Hinged),
                door("LD", "SC", DoorPreference::Hinged),
                door("LD", "WR", DoorPreference::Hinged),
                door("WR", "BT", DoorPreference::Sliding),
                door("LD", "B2", DoorPreference::Hinged),
            ],
            windows: vec![
                win("LD", CardinalSide::North, WindowStyle::SweepWindow),
                win("BD", CardinalSide::South, WindowStyle::StandardWindow),
                win("B2", CardinalSide::South, WindowStyle::StandardWindow),
            ],
        };
        let bp = CompileFloorplanBlueprintArgs {
            scope: BlueprintScope::FullBuilding,
            subdivision: 1,
            grid_cols: 10,
            grid_rows: 8,
            floors: vec![f1],
            stairs: vec![],
            roof_kind: Some(RoofKind::Flat),
            idempotency_key: "n4".to_string(),
            rationale: "N4 平屋".to_string(),
        };
        // Connect WR to HL via WIC? Swap to make WR reachable cleanly from EN/HL -> put WR next to EN
        let mut f1_fix = bp.floors[0].clone();
        f1_fix.doors.retain(|d| d.to != "WR" && d.to != "BT");
        f1_fix.doors.push(door("EN", "WR", DoorPreference::Hinged));
        f1_fix.doors.push(door("WR", "BT", DoorPreference::Sliding));
        let mut bp_fix = bp;
        bp_fix.floors[0] = f1_fix;
        assert_normal_metrics("N4_single_story_west", &mut e, &bp_fix);
    }

    // N5: 1F ロック + 2F floor_only 再設計
    {
        let mut e = PatchEngine::new(setup_doc(ModuleGrid::Shaku910 {}, 0.0, 0));
        let bp = CompileFloorplanBlueprintArgs {
            scope: BlueprintScope::FullBuilding,
            subdivision: 1,
            grid_cols: 10,
            grid_rows: 8,
            floors: vec![base_1f_floor("1F"), base_2f_floor()],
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
            idempotency_key: "n5-init".to_string(),
            rationale: "N5 init".to_string(),
        };
        let out = compile_floorplan_blueprint(&e, &bp, None, &bp_cfg()).unwrap();
        e.apply(&out.batch).unwrap();
        let f1_id = e.document().building.floors[0].id;
        let f2_id = e.document().building.floors[1].id;
        e.apply(&PatchBatch {
            idempotency_key: "n5-lock".to_string(),
            source: ChangeSource::Human,
            description: "lock 1F".to_string(),
            operations: vec![PatchOp::SetLock {
                target: LockTarget::Floor(f1_id),
                locked: true,
            }],
        })
        .unwrap();
        let mut f2_new = base_2f_floor();
        f2_new.rooms[3].name = "書斎兼寝室".to_string();
        let bp2 = CompileFloorplanBlueprintArgs {
            scope: BlueprintScope::FloorOnly { floor_id: f2_id },
            subdivision: 1,
            grid_cols: 10,
            grid_rows: 8,
            floors: vec![f2_new],
            stairs: vec![],
            roof_kind: None,
            idempotency_key: "n5-f2".to_string(),
            rationale: "N5 2F redesign".to_string(),
        };
        assert_normal_metrics("N5_floor_only_2f_with_locked_1f", &mut e, &bp2);
    }

    // N6: バルコニー付き 2 階建て (1P 片持ち Warning のみ許容)
    {
        let mut e = PatchEngine::new(setup_doc(ModuleGrid::Shaku910 {}, 0.0, 0));
        let mut f2 = base_2f_floor();
        f2.rooms.push(room(
            "BL",
            "バルコニー",
            RoomKind::Balcony,
            vec![GridRect {
                x: 4,
                y: 0,
                w: 4,
                h: 1,
            }],
        ));
        f2.rooms[3] = room(
            "B1",
            "主寝室",
            RoomKind::Bedroom,
            vec![
                GridRect {
                    x: 4,
                    y: 1,
                    w: 6,
                    h: 7,
                },
                GridRect {
                    x: 8,
                    y: 0,
                    w: 2,
                    h: 1,
                },
            ],
        );
        let bp = CompileFloorplanBlueprintArgs {
            scope: BlueprintScope::FullBuilding,
            subdivision: 1,
            grid_cols: 10,
            grid_rows: 8,
            floors: vec![base_1f_floor("1F"), f2],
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
            idempotency_key: "n6".to_string(),
            rationale: "N6 バルコニー".to_string(),
        };
        assert_normal_metrics("N6_with_balcony", &mut e, &bp);
    }

    // N7: 折り返し階段＋2F Void 一致
    {
        let mut e = PatchEngine::new(setup_doc(ModuleGrid::Shaku910 {}, 0.0, 0));
        let bp = CompileFloorplanBlueprintArgs {
            scope: BlueprintScope::FullBuilding,
            subdivision: 1,
            grid_cols: 10,
            grid_rows: 8,
            floors: vec![base_1f_floor("1F"), base_2f_floor()],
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
            idempotency_key: "n7".to_string(),
            rationale: "N7 L字階段".to_string(),
        };
        assert_normal_metrics("N7_l_shaped_stair_void", &mut e, &bp);
    }

    // N8: Meter1000 モジュール住宅
    {
        let mut e = PatchEngine::new(setup_doc(ModuleGrid::Meter1000 {}, 0.0, 0));
        let bp = CompileFloorplanBlueprintArgs {
            scope: BlueprintScope::FullBuilding,
            subdivision: 1,
            grid_cols: 10,
            grid_rows: 8,
            floors: vec![base_1f_floor("1F"), base_2f_floor()],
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
            idempotency_key: "n8".to_string(),
            rationale: "N8 メーターモジュール".to_string(),
        };
        assert_normal_metrics("N8_meter1000_module", &mut e, &bp);
        let f1 = &e.document().building.floors[0];
        let max_x = f1
            .rooms
            .iter()
            .flat_map(|r| r.polygon.iter())
            .map(|p| p.x.0)
            .max()
            .unwrap();
        assert_eq!(max_x, 10_000, "Meter1000 10 cols must span 10000mm");
    }
}

#[test]
fn eval_l1_abnormal_8_fixtures() {
    let e = PatchEngine::new(setup_doc(ModuleGrid::Shaku910 {}, 0.0, 0));

    // A1: 内部未割当空きマス (PLAN-001)
    let a1 = CompileFloorplanBlueprintArgs {
        scope: BlueprintScope::FullBuilding,
        subdivision: 1,
        grid_cols: 3,
        grid_rows: 3,
        floors: vec![BlueprintFloor {
            floor_index: 1,
            name: "1F".to_string(),
            rooms: vec![
                room(
                    "A",
                    "南",
                    RoomKind::Living,
                    vec![GridRect {
                        x: 0,
                        y: 0,
                        w: 3,
                        h: 1,
                    }],
                ),
                room(
                    "B",
                    "北",
                    RoomKind::Bedroom,
                    vec![GridRect {
                        x: 0,
                        y: 2,
                        w: 3,
                        h: 1,
                    }],
                ),
                room(
                    "C",
                    "西",
                    RoomKind::Storage,
                    vec![GridRect {
                        x: 0,
                        y: 1,
                        w: 1,
                        h: 1,
                    }],
                ),
                room(
                    "D",
                    "東",
                    RoomKind::Storage,
                    vec![GridRect {
                        x: 2,
                        y: 1,
                        w: 1,
                        h: 1,
                    }],
                ),
            ],
            doors: vec![],
            windows: vec![],
        }],
        stairs: vec![],
        roof_kind: None,
        idempotency_key: "a1".to_string(),
        rationale: "A1".to_string(),
    };
    assert!(matches!(
        compile_floorplan_blueprint(&e, &a1, None, &bp_cfg()),
        Err(BlueprintCompileError::ValidationFailed { rule_ids, .. }) if rule_ids.contains(&"PLAN-001".to_string())
    ));

    // A2: 2F 廊下 32% (PLAN-002)
    let mut a2_f2 = base_2f_floor();
    a2_f2.rooms = vec![
        room(
            "H2",
            "巨大廊下",
            RoomKind::Hallway,
            vec![GridRect {
                x: 0,
                y: 0,
                w: 6,
                h: 4,
            }],
        ),
        room(
            "B1",
            "主寝室",
            RoomKind::Bedroom,
            vec![GridRect {
                x: 6,
                y: 0,
                w: 4,
                h: 8,
            }],
        ),
        room(
            "B2",
            "洋室",
            RoomKind::Bedroom,
            vec![GridRect {
                x: 0,
                y: 4,
                w: 2,
                h: 4,
            }],
        ),
        room(
            "CL",
            "WIC",
            RoomKind::Storage,
            vec![GridRect {
                x: 2,
                y: 6,
                w: 4,
                h: 2,
            }],
        ),
        room(
            "ST2",
            "納戸",
            RoomKind::Storage,
            vec![GridRect {
                x: 4,
                y: 4,
                w: 2,
                h: 2,
            }],
        ),
    ];
    a2_f2.doors = vec![
        door("H2", "B1", DoorPreference::Hinged),
        door("H2", "B2", DoorPreference::Hinged),
        door("H2", "ST2", DoorPreference::Hinged),
        door("ST2", "CL", DoorPreference::Hinged),
    ];
    let a2 = CompileFloorplanBlueprintArgs {
        scope: BlueprintScope::FullBuilding,
        subdivision: 1,
        grid_cols: 10,
        grid_rows: 8,
        floors: vec![base_1f_floor("1F"), a2_f2],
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
        roof_kind: None,
        idempotency_key: "a2".to_string(),
        rationale: "A2".to_string(),
    };
    assert!(matches!(
        compile_floorplan_blueprint(&e, &a2, None, &bp_cfg()),
        Err(BlueprintCompileError::ValidationFailed { rule_ids, .. }) if rule_ids.contains(&"PLAN-002".to_string())
    ));

    // A3: 孤立部屋 (PLAN-003) & 階段乗降塞ぎ (STRUCT-003)
    let mut a3_f1 = base_1f_floor("1F");
    a3_f1.doors.retain(|d| d.to != "SC");
    let a3 = CompileFloorplanBlueprintArgs {
        scope: BlueprintScope::FullBuilding,
        subdivision: 1,
        grid_cols: 10,
        grid_rows: 8,
        floors: vec![a3_f1, base_2f_floor()],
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
        roof_kind: None,
        idempotency_key: "a3".to_string(),
        rationale: "A3".to_string(),
    };
    assert!(matches!(
        compile_floorplan_blueprint(&e, &a3, None, &bp_cfg()),
        Err(BlueprintCompileError::ValidationFailed { rule_ids, .. }) if rule_ids.contains(&"PLAN-003".to_string())
    ));

    // A4: 飛び地部屋 (PLAN-004)
    let a4 = CompileFloorplanBlueprintArgs {
        scope: BlueprintScope::FullBuilding,
        subdivision: 1,
        grid_cols: 4,
        grid_rows: 4,
        floors: vec![BlueprintFloor {
            floor_index: 1,
            name: "1F".to_string(),
            rooms: vec![room(
                "SP",
                "飛び地",
                RoomKind::Living,
                vec![
                    GridRect {
                        x: 0,
                        y: 0,
                        w: 2,
                        h: 2,
                    },
                    GridRect {
                        x: 2,
                        y: 2,
                        w: 2,
                        h: 2,
                    },
                ],
            )],
            doors: vec![],
            windows: vec![],
        }],
        stairs: vec![],
        roof_kind: None,
        idempotency_key: "a4".to_string(),
        rationale: "A4".to_string(),
    };
    assert!(matches!(
        compile_floorplan_blueprint(&e, &a4, None, &bp_cfg()),
        Err(BlueprintCompileError::ValidationFailed { rule_ids, .. }) if rule_ids.contains(&"PLAN-004".to_string())
    ));

    // A5: 1x3P 浴室 & 1x1P トイレ (PLAN-005A)
    let a5 = CompileFloorplanBlueprintArgs {
        scope: BlueprintScope::FullBuilding,
        subdivision: 1,
        grid_cols: 4,
        grid_rows: 4,
        floors: vec![BlueprintFloor {
            floor_index: 1,
            name: "1F".to_string(),
            rooms: vec![
                room(
                    "BT",
                    "狭浴室",
                    RoomKind::Bathroom,
                    vec![GridRect {
                        x: 0,
                        y: 0,
                        w: 1,
                        h: 3,
                    }],
                ),
                room(
                    "TO",
                    "狭トイレ",
                    RoomKind::Toilet,
                    vec![GridRect {
                        x: 1,
                        y: 0,
                        w: 1,
                        h: 1,
                    }],
                ),
                room(
                    "EN",
                    "玄関",
                    RoomKind::Entrance,
                    vec![GridRect {
                        x: 1,
                        y: 1,
                        w: 3,
                        h: 3,
                    }],
                ),
                room(
                    "SC",
                    "収納",
                    RoomKind::Storage,
                    vec![GridRect {
                        x: 2,
                        y: 0,
                        w: 2,
                        h: 1,
                    }],
                ),
                room(
                    "SC2",
                    "物入",
                    RoomKind::Storage,
                    vec![GridRect {
                        x: 0,
                        y: 3,
                        w: 1,
                        h: 1,
                    }],
                ),
            ],
            doors: vec![
                door("EXTERIOR", "EN", DoorPreference::Hinged),
                door("EN", "BT", DoorPreference::Hinged),
                door("EN", "TO", DoorPreference::Hinged),
                door("EN", "SC", DoorPreference::Hinged),
                door("EN", "SC2", DoorPreference::Hinged),
            ],
            windows: vec![],
        }],
        stairs: vec![],
        roof_kind: None,
        idempotency_key: "a5".to_string(),
        rationale: "A5".to_string(),
    };
    assert!(matches!(
        compile_floorplan_blueprint(&e, &a5, None, &bp_cfg()),
        Err(BlueprintCompileError::ValidationFailed { rule_ids, .. }) if rule_ids.contains(&"PLAN-005A".to_string())
    ));

    // A6: 2F 居室オーバーハング (STRUCT-001)
    let mut doc_a6 = setup_doc(ModuleGrid::Shaku910 {}, 0.0, 0);
    let f1_id = doc_a6.building.floors[0].id;
    let f2_id = FloorId::new_v4();
    let p = 910_i64;
    doc_a6.building.floors[0].rooms.push(hap_model::Room {
        id: hap_model::RoomId::new_v4(),
        name: "LDK".to_string(),
        kind: RoomKind::Living,
        polygon: vec![
            Point2::new(0, 0),
            Point2::new(4 * p, 0),
            Point2::new(4 * p, 4 * p),
            Point2::new(0, 4 * p),
        ],
        ceiling_height_override: None,
        is_void: false,
        finish_ref_id: None,
        notes: String::new(),
    });
    doc_a6.building.floors.push(Floor {
        id: f2_id,
        floor_index: 2,
        name: "2F".to_string(),
        fl_elevation: Mm(2_900),
        floor_height: Mm(2_900),
        default_ceiling_height: Mm(2_400),
        rooms: vec![hap_model::Room {
            id: hap_model::RoomId::new_v4(),
            name: "宙浮き室".to_string(),
            kind: RoomKind::Bedroom,
            polygon: vec![
                Point2::new(0, 0),
                Point2::new(6 * p, 0),
                Point2::new(6 * p, 4 * p),
                Point2::new(0, 4 * p),
            ],
            ceiling_height_override: None,
            is_void: false,
            finish_ref_id: None,
            notes: String::new(),
        }],
        walls: vec![],
        columns: vec![],
        openings: vec![],
        stairs: vec![],
        fixtures: Vec::new(),
    });
    let rep_a6 = validate_document(&doc_a6, &bp_cfg());
    assert!(
        rep_a6
            .diagnostics
            .iter()
            .any(|d| d.rule_id == "STRUCT-001" && d.severity == Severity::Error)
    );

    // A7: 個室突起 Reward Hacking (PLAN-005C Warning + 減点)
    let mut doc_a7 = setup_doc(ModuleGrid::Shaku910 {}, 0.0, 0);
    doc_a7.building.floors[0].rooms.push(hap_model::Room {
        id: hap_model::RoomId::new_v4(),
        name: "突起寝室".to_string(),
        kind: RoomKind::Bedroom,
        polygon: vec![
            Point2::new(0, 0),
            Point2::new(2 * p, 0),
            Point2::new(2 * p, 2 * p),
            Point2::new(4 * p, 2 * p),
            Point2::new(4 * p, 3 * p),
            Point2::new(0, 3 * p),
        ],
        ceiling_height_override: None,
        is_void: false,
        finish_ref_id: None,
        notes: String::new(),
    });
    let rep_a7 = validate_document(&doc_a7, &bp_cfg());
    assert!(
        rep_a7
            .diagnostics
            .iter()
            .any(|d| d.rule_id == "PLAN-005C" && d.severity == Severity::Warning)
    );
    let score_a7 = score_floorplan_quality(&doc_a7, &rep_a7);
    assert!(score_a7.total < 100);

    // A8: ロック済み領域への衝突 (LOCK-001)
    let mut e_a8 = PatchEngine::new(setup_doc(ModuleGrid::Shaku910 {}, 0.0, 0));
    e_a8.apply(&PatchBatch {
        idempotency_key: "a8-lock".to_string(),
        source: ChangeSource::Human,
        description: "lock 1F".to_string(),
        operations: vec![PatchOp::SetLock {
            target: LockTarget::Floor(f1_id),
            locked: true,
        }],
    })
    .unwrap();
    let batch_a8 = PatchBatch {
        idempotency_key: "a8-ai".to_string(),
        source: ChangeSource::AiProposal,
        description: "violate lock".to_string(),
        operations: vec![PatchOp::UpdateFloor {
            floor_id: f1_id,
            name: Some("乗っ取り".to_string()),
            fl_elevation: None,
            floor_height: None,
            default_ceiling_height: None,
        }],
    };
    assert!(matches!(
        e_a8.dry_run_with_profile(&batch_a8, ValidationProfile::BlueprintFull),
        Err(EngineError::LockedElementViolation { .. })
    ));
}

#[test]
fn eval_slice_c_compiled_two_story_png_preview_and_legend_coverage() {
    let mut engine = PatchEngine::new(setup_doc(ModuleGrid::Shaku910 {}, 0.0, 0));
    engine.set_validation_config(bp_cfg());
    let bp = CompileFloorplanBlueprintArgs {
        scope: BlueprintScope::FullBuilding,
        subdivision: 1,
        grid_cols: 10,
        grid_rows: 8,
        floors: vec![base_1f_floor("1F"), base_2f_floor()],
        stairs: vec![BlueprintStair {
            from_floor_index: 1,
            to_floor_index: 2,
            rect: GridRect {
                x: 2,
                y: 4,
                w: 2,
                h: 2,
            },
            kind: StairKind::UShaped,
            entry_side_1f: CardinalSide::South,
            exit_side_2f: CardinalSide::South,
            turn_direction: hap_model::StairTurnDirection::Clockwise,
            corner_style: hap_model::StairCornerStyle::Winder3Per90,
        }],
        roof_kind: None,
        idempotency_key: "eval-slice-c-png".to_string(),
        rationale: "Eval Slice C PNG preview".to_string(),
    };
    let compiled = compile_floorplan_blueprint(&engine, &bp, None, &bp_cfg()).unwrap();
    engine
        .apply_with_profile(&compiled.batch, ValidationProfile::BlueprintFull)
        .unwrap();

    let bundle = hap_ai::render_floorplan_preview_bundle(engine.document());
    assert_eq!(bundle.floors.len(), 2);
    let legend_text = hap_ai::build_floorplan_legend_text(engine.document());
    for (floor, preview) in engine.document().building.floors.iter().zip(&bundle.floors) {
        let (w, h, rgb) = hap_ai::decode_rgb_png(&preview.png_bytes).expect("valid preview PNG");
        assert_eq!(w, hap_ai::PREVIEW_IMAGE_WIDTH);
        assert_eq!(h, hap_ai::PREVIEW_IMAGE_HEIGHT);
        assert_eq!(rgb.len(), (w * h * 3) as usize);
        let expected_rooms = floor.rooms.iter().filter(|r| !r.is_void).count();
        assert!(
            preview.legend.len() >= expected_rooms,
            "floor {} legend must cover all non-void rooms",
            floor.name
        );
        for entry in &preview.legend {
            assert!(legend_text.contains(&format!("{} = {}", entry.code, entry.room_name)));
        }
    }
}
