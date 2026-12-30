use std::collections::BTreeMap;

use uuid::Uuid;

use crate::{
    Building, Column, ColumnId, ColumnKind, ConstructionMethod, EstimateGrade, EstimateProfile,
    Floor, FloorId, LockSet, Mm, ModuleGrid, Opening, OpeningId, OpeningKind, Point2,
    ProjectDocument, ProjectId, ProjectMetadata, RoadEdge, Roof, RoofKind, Room, RoomId, RoomKind,
    SCHEMA_VERSION, Site, SiteRegulations, Stair, StairCornerStyle, StairId, StairKind,
    StairTurnDirection, SwingDirection, SwingSide, Wall, WallId, WallRole,
};

fn rect(x0: i64, y0: i64, x1: i64, y1: i64) -> Vec<Point2> {
    vec![
        Point2::new(x0, y0),
        Point2::new(x1, y0),
        Point2::new(x1, y1),
        Point2::new(x0, y1),
    ]
}

fn id_from_u128(n: u128) -> Uuid {
    Uuid::from_u128(n)
}

/// テスト用の空プロジェクトドキュメントを生成する。
pub fn empty_project(name: &str, grid: ModuleGrid) -> ProjectDocument {
    ProjectDocument {
        schema_version: SCHEMA_VERSION,
        revision: 0,
        id: ProjectId::new_v4(),
        metadata: ProjectMetadata {
            name: name.to_string(),
            created_at_utc: "2026-01-01T00:00:00Z".to_string(),
            updated_at_utc: "2026-01-01T00:00:00Z".to_string(),
            estimate_profile: EstimateProfile::default(),
        },
        site: Site {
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
        },
        building: Building {
            building_footprint_offset: Point2::new(2_000, 2_000),
            construction_method: ConstructionMethod::WoodPostAndBeam,
            module_grid: grid,
            floors: vec![],
            roof: Roof {
                kind: RoofKind::Gable,
                pitch_ratio_tenths: 35,
                eaves_overhang: Mm(600),
                ridge_elevation: Mm(7_500),
                material_ref_id: None,
            },
        },
        locks: LockSet::default(),
        plugin_extensions: BTreeMap::new(),
        ai_chat_history: Vec::new(),
        ai_sessions: Vec::new(),
        design_brief: None,
        circulation_preferences: Default::default(),
        last_compiled_blueprint: None,
        intake: None,
    }
}

/// 完全整合な2階建て標準木造住宅フィクスチャ（910mm 尺モジュール）を生成する。
///
/// 建物範囲（ローカル座標）: X=[0, 9100], Y=[0, 7280]（約 66.248 m2 / 階）
/// 敷地（15000 x 15000）内へオフセット `(2000, 2000)` で配置。
/// 1F: 玄関・ホール・LDK・水回り・階段
/// 2F: 主寝室・洋室・廊下・吹抜（階段上開口）
pub fn sample_two_story_house() -> ProjectDocument {
    let f1_id = FloorId::from_uuid(id_from_u128(101));
    let f2_id = FloorId::from_uuid(id_from_u128(102));

    // 1F 壁
    let w1_south = WallId::from_uuid(id_from_u128(201));
    let w1_east = WallId::from_uuid(id_from_u128(202));
    let w1_north = WallId::from_uuid(id_from_u128(203));
    let w1_west = WallId::from_uuid(id_from_u128(204));
    let w1_mid_x = WallId::from_uuid(id_from_u128(205)); // X=3640, Y=[0, 7280]
    let w1_hall_y = WallId::from_uuid(id_from_u128(206)); // Y=3640, X=[0, 3640]

    // 2F 壁（1F 外壁・主要間仕切と芯揃え）
    let w2_south = WallId::from_uuid(id_from_u128(301));
    let w2_east = WallId::from_uuid(id_from_u128(302));
    let w2_north = WallId::from_uuid(id_from_u128(303));
    let w2_west = WallId::from_uuid(id_from_u128(304));
    let w2_mid_x = WallId::from_uuid(id_from_u128(305));
    let w2_hall_y = WallId::from_uuid(id_from_u128(306));

    let f1 = Floor {
        id: f1_id,
        floor_index: 1,
        name: "1F".to_string(),
        fl_elevation: Mm(450),
        floor_height: Mm(2_900),
        default_ceiling_height: Mm(2_400),
        rooms: vec![
            Room {
                id: RoomId::from_uuid(id_from_u128(1001)),
                name: "玄関・ホール".to_string(),
                kind: RoomKind::Entrance,
                polygon: rect(0, 0, 3_640, 3_640),
                ceiling_height_override: None,
                is_void: false,
                finish_ref_id: None,
                notes: "シューズクローク併設".to_string(),
            },
            Room {
                id: RoomId::from_uuid(id_from_u128(1002)),
                name: "洗面・浴室".to_string(),
                kind: RoomKind::Washroom,
                polygon: rect(0, 3_640, 3_640, 7_280),
                ceiling_height_override: None,
                is_void: false,
                finish_ref_id: None,
                notes: String::new(),
            },
            Room {
                id: RoomId::from_uuid(id_from_u128(1003)),
                name: "LDK".to_string(),
                kind: RoomKind::Living,
                polygon: rect(3_640, 0, 9_100, 7_280),
                ceiling_height_override: Some(Mm(2_600)),
                is_void: false,
                finish_ref_id: None,
                notes: "南向き大開口".to_string(),
            },
        ],
        walls: vec![
            Wall {
                id: w1_south,
                start: Point2::new(0, 0),
                end: Point2::new(9_100, 0),
                thickness: Mm(120),
                height: Mm(2_900),
                role: WallRole::Exterior,
                is_load_bearing: true,
                material_ref_id: None,
            },
            Wall {
                id: w1_east,
                start: Point2::new(9_100, 0),
                end: Point2::new(9_100, 7_280),
                thickness: Mm(120),
                height: Mm(2_900),
                role: WallRole::Exterior,
                is_load_bearing: true,
                material_ref_id: None,
            },
            Wall {
                id: w1_north,
                start: Point2::new(9_100, 7_280),
                end: Point2::new(0, 7_280),
                thickness: Mm(120),
                height: Mm(2_900),
                role: WallRole::Exterior,
                is_load_bearing: true,
                material_ref_id: None,
            },
            Wall {
                id: w1_west,
                start: Point2::new(0, 7_280),
                end: Point2::new(0, 0),
                thickness: Mm(120),
                height: Mm(2_900),
                role: WallRole::Exterior,
                is_load_bearing: true,
                material_ref_id: None,
            },
            Wall {
                id: w1_mid_x,
                start: Point2::new(3_640, 0),
                end: Point2::new(3_640, 7_280),
                thickness: Mm(120),
                height: Mm(2_900),
                role: WallRole::InteriorPartition,
                is_load_bearing: true,
                material_ref_id: None,
            },
            Wall {
                id: w1_hall_y,
                start: Point2::new(0, 3_640),
                end: Point2::new(3_640, 3_640),
                thickness: Mm(120),
                height: Mm(2_900),
                role: WallRole::InteriorPartition,
                is_load_bearing: false,
                material_ref_id: None,
            },
        ],
        columns: vec![
            Column {
                id: ColumnId::from_uuid(id_from_u128(401)),
                position: Point2::new(0, 0),
                width: Mm(120),
                depth: Mm(120),
                kind: ColumnKind::Through,
            },
            Column {
                id: ColumnId::from_uuid(id_from_u128(402)),
                position: Point2::new(9_100, 0),
                width: Mm(120),
                depth: Mm(120),
                kind: ColumnKind::Through,
            },
            Column {
                id: ColumnId::from_uuid(id_from_u128(403)),
                position: Point2::new(9_100, 7_280),
                width: Mm(120),
                depth: Mm(120),
                kind: ColumnKind::Through,
            },
            Column {
                id: ColumnId::from_uuid(id_from_u128(404)),
                position: Point2::new(0, 7_280),
                width: Mm(120),
                depth: Mm(120),
                kind: ColumnKind::Through,
            },
        ],
        openings: vec![
            // 玄関ドア（南壁: 左側(北=玄関内)へ引く、幅 900）
            Opening {
                id: OpeningId::from_uuid(id_from_u128(501)),
                wall_id: w1_south,
                kind: OpeningKind::HingedDoor,
                offset_from_start: Mm(1_000),
                width: Mm(900),
                height: Mm(2_200),
                sill_height: Mm(0),
                swing_side: SwingSide::Left,
                swing_direction: SwingDirection::Pull,
            },
            // LDK 掃き出し窓（南壁）
            Opening {
                id: OpeningId::from_uuid(id_from_u128(502)),
                wall_id: w1_south,
                kind: OpeningKind::Window,
                offset_from_start: Mm(4_550),
                width: Mm(2_560),
                height: Mm(2_000),
                sill_height: Mm(0),
                swing_side: SwingSide::Left,
                swing_direction: SwingDirection::None,
            },
            // ホール→LDK 引き戸（中壁: 階段領域 [1820, 3640]x[1820, 2730] と干渉しない位置）
            Opening {
                id: OpeningId::from_uuid(id_from_u128(503)),
                wall_id: w1_mid_x,
                kind: OpeningKind::SlidingDoor,
                offset_from_start: Mm(4_550),
                width: Mm(850),
                height: Mm(2_000),
                sill_height: Mm(0),
                swing_side: SwingSide::Right,
                swing_direction: SwingDirection::SlidePositive,
            },
        ],
        stairs: vec![Stair {
            id: StairId::from_uuid(id_from_u128(601)),
            kind: StairKind::Straight,
            footprint: rect(1_820, 1_820, 3_640, 2_730),
            width: Mm(910),
            step_count: 14,
            riser_height: Mm(207),
            tread_depth: Mm(210),
            from_floor: f1_id,
            to_floor: f2_id,
            entry_side: None,
            exit_side: None,
            turn_direction: StairTurnDirection::default(),
            corner_style: StairCornerStyle::default(),
        }],
        fixtures: Vec::new(),
    };

    let f2 = Floor {
        id: f2_id,
        floor_index: 2,
        name: "2F".to_string(),
        fl_elevation: Mm(3_350),
        floor_height: Mm(2_700),
        default_ceiling_height: Mm(2_400),
        rooms: vec![
            Room {
                id: RoomId::from_uuid(id_from_u128(2001)),
                name: "階段吹抜".to_string(),
                kind: RoomKind::Void,
                polygon: rect(1_820, 1_820, 3_640, 2_730),
                ceiling_height_override: None,
                is_void: true,
                finish_ref_id: None,
                notes: String::new(),
            },
            Room {
                id: RoomId::from_uuid(id_from_u128(2002)),
                name: "2F 廊下".to_string(),
                kind: RoomKind::Hallway,
                polygon: rect(0, 0, 1_820, 3_640),
                ceiling_height_override: None,
                is_void: false,
                finish_ref_id: None,
                notes: String::new(),
            },
            Room {
                id: RoomId::from_uuid(id_from_u128(2003)),
                name: "洋室".to_string(),
                kind: RoomKind::Bedroom,
                polygon: rect(0, 3_640, 3_640, 7_280),
                ceiling_height_override: None,
                is_void: false,
                finish_ref_id: None,
                notes: String::new(),
            },
            Room {
                id: RoomId::from_uuid(id_from_u128(2004)),
                name: "主寝室".to_string(),
                kind: RoomKind::Bedroom,
                polygon: rect(3_640, 0, 9_100, 7_280),
                ceiling_height_override: None,
                is_void: false,
                finish_ref_id: None,
                notes: String::new(),
            },
        ],
        walls: vec![
            Wall {
                id: w2_south,
                start: Point2::new(0, 0),
                end: Point2::new(9_100, 0),
                thickness: Mm(120),
                height: Mm(2_700),
                role: WallRole::Exterior,
                is_load_bearing: true,
                material_ref_id: None,
            },
            Wall {
                id: w2_east,
                start: Point2::new(9_100, 0),
                end: Point2::new(9_100, 7_280),
                thickness: Mm(120),
                height: Mm(2_700),
                role: WallRole::Exterior,
                is_load_bearing: true,
                material_ref_id: None,
            },
            Wall {
                id: w2_north,
                start: Point2::new(9_100, 7_280),
                end: Point2::new(0, 7_280),
                thickness: Mm(120),
                height: Mm(2_700),
                role: WallRole::Exterior,
                is_load_bearing: true,
                material_ref_id: None,
            },
            Wall {
                id: w2_west,
                start: Point2::new(0, 7_280),
                end: Point2::new(0, 0),
                thickness: Mm(120),
                height: Mm(2_700),
                role: WallRole::Exterior,
                is_load_bearing: true,
                material_ref_id: None,
            },
            Wall {
                id: w2_mid_x,
                start: Point2::new(3_640, 0),
                end: Point2::new(3_640, 7_280),
                thickness: Mm(120),
                height: Mm(2_700),
                role: WallRole::InteriorPartition,
                is_load_bearing: true,
                material_ref_id: None,
            },
            Wall {
                id: w2_hall_y,
                start: Point2::new(0, 3_640),
                end: Point2::new(3_640, 3_640),
                thickness: Mm(120),
                height: Mm(2_700),
                role: WallRole::InteriorPartition,
                is_load_bearing: false,
                material_ref_id: None,
            },
        ],
        columns: vec![
            Column {
                id: ColumnId::from_uuid(id_from_u128(411)),
                position: Point2::new(0, 0),
                width: Mm(120),
                depth: Mm(120),
                kind: ColumnKind::Through,
            },
            Column {
                id: ColumnId::from_uuid(id_from_u128(412)),
                position: Point2::new(9_100, 0),
                width: Mm(120),
                depth: Mm(120),
                kind: ColumnKind::Through,
            },
            Column {
                id: ColumnId::from_uuid(id_from_u128(413)),
                position: Point2::new(9_100, 7_280),
                width: Mm(120),
                depth: Mm(120),
                kind: ColumnKind::Through,
            },
            Column {
                id: ColumnId::from_uuid(id_from_u128(414)),
                position: Point2::new(0, 7_280),
                width: Mm(120),
                depth: Mm(120),
                kind: ColumnKind::Through,
            },
        ],
        openings: vec![Opening {
            id: OpeningId::from_uuid(id_from_u128(511)),
            wall_id: w2_south,
            kind: OpeningKind::Window,
            offset_from_start: Mm(4_550),
            width: Mm(1_820),
            height: Mm(1_200),
            sill_height: Mm(800),
            swing_side: SwingSide::Left,
            swing_direction: SwingDirection::None,
        }],
        stairs: vec![],
        fixtures: Vec::new(),
    };

    ProjectDocument {
        schema_version: SCHEMA_VERSION,
        revision: 1,
        id: ProjectId::from_uuid(id_from_u128(1)),
        metadata: ProjectMetadata {
            name: "標準木造2階建てモデル".to_string(),
            created_at_utc: "2026-01-01T00:00:00Z".to_string(),
            updated_at_utc: "2026-01-01T00:00:00Z".to_string(),
            estimate_profile: EstimateProfile {
                grade: EstimateGrade::Standard,
                unit_price_override_jpy_per_tsubo: None,
                void_area_factor: 0.5,
            },
        },
        site: Site {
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
        },
        building: Building {
            building_footprint_offset: Point2::new(2_000, 2_000),
            construction_method: ConstructionMethod::WoodPostAndBeam,
            module_grid: ModuleGrid::Shaku910 {},
            floors: vec![f1, f2],
            roof: Roof {
                kind: RoofKind::Gable,
                pitch_ratio_tenths: 35,
                eaves_overhang: Mm(600),
                ridge_elevation: Mm(7_800),
                material_ref_id: None,
            },
        },
        locks: LockSet::default(),
        plugin_extensions: BTreeMap::new(),
        ai_chat_history: Vec::new(),
        ai_sessions: Vec::new(),
        design_brief: None,
        circulation_preferences: Default::default(),
        last_compiled_blueprint: None,
        intake: None,
    }
}

/// GUI 起動・新規作成用の標準スタータープロジェクト（初期 1F 付き）を生成する。
pub fn starter_project(name: &str, grid: ModuleGrid) -> ProjectDocument {
    let mut doc = empty_project(name, grid);
    doc.building.floors.push(Floor {
        id: FloorId::new_v4(),
        floor_index: 1,
        name: "1F".to_string(),
        fl_elevation: Mm(450),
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
