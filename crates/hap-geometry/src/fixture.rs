use std::str::FromStr;

use hap_model::{
    CardinalSide, Fixture, FixtureId, FixtureSpec, Floor, KitchenLayout, Mm, Point2, Room,
    RoomKind, SwingSide, ToiletStyle, VanityStyle,
};

use crate::is_valid_simple_polygon;

/// 設備の 2D 外形・副ポリゴン群（II型背面列、カップボード、手洗いカウンター等）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FixtureGeometry {
    pub polygon: Vec<Point2>,
    pub secondary_polygons: Vec<Vec<Point2>>,
}

/// 定番設備プリセット定義（`02` §3.2）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FixturePreset {
    pub id: String,
    pub label: String,
    pub category: String,
    pub spec: FixtureSpec,
    pub width_mm: i64,
    pub depth_mm: i64,
    pub height_mm: i64,
}

/// 設備ローカル座標 `(u, v)` を建物ワールド座標へ変換する。
///
/// - `origin` は背面左端コーナー `(u=0, v=0)`
/// - `+V` は `facing`（正面＝使用者側）単位ベクトル `(vx, vy)`
/// - `+U` は `+V` の右手直交ベクトル `(vy, -vx)`
pub fn fixture_local_to_world(origin: Point2, facing: CardinalSide, u: f64, v: f64) -> Point2 {
    let (vx, vy) = facing.unit_vector();
    let (ux, uy) = (vy, -vx);
    let x = origin.x.0 as f64 + ux * u + vx * v;
    let y = origin.y.0 as f64 + uy * u + vy * v;
    Point2::new(x.round() as i64, y.round() as i64)
}

fn local_rect(
    origin: Point2,
    facing: CardinalSide,
    u0: f64,
    v0: f64,
    u1: f64,
    v1: f64,
) -> Vec<Point2> {
    vec![
        fixture_local_to_world(origin, facing, u0, v0),
        fixture_local_to_world(origin, facing, u1, v0),
        fixture_local_to_world(origin, facing, u1, v1),
        fixture_local_to_world(origin, facing, u0, v1),
    ]
}

/// 永続 `Fixture` から 2D ポリゴンおよび副矩形群を決定論的に復元する。
pub fn compute_fixture_polygons(fixture: &Fixture) -> FixtureGeometry {
    let w = fixture.width.0.max(1) as f64;
    let d = fixture.depth.0.max(1) as f64;
    let origin = fixture.origin;
    let facing = fixture.facing;
    let mut secondary_polygons = Vec::new();

    let polygon = match &fixture.spec {
        FixtureSpec::Kitchen {
            layout,
            secondary_length_mm,
            l_turn_side,
            aisle_width_mm,
            has_cupboard,
        } => {
            let aisle = aisle_width_mm.map(|m| m.0).unwrap_or(950).max(600) as f64;
            let main_poly = match layout {
                KitchenLayout::LStyle => {
                    let sec_len = secondary_length_mm
                        .map(|m| m.0)
                        .unwrap_or(1_800)
                        .max(fixture.depth.0 + 300) as f64;
                    let turn = l_turn_side.unwrap_or(SwingSide::Right);
                    match turn {
                        SwingSide::Right => vec![
                            fixture_local_to_world(origin, facing, 0.0, 0.0),
                            fixture_local_to_world(origin, facing, w, 0.0),
                            fixture_local_to_world(origin, facing, w, sec_len),
                            fixture_local_to_world(origin, facing, (w - d).max(0.0), sec_len),
                            fixture_local_to_world(origin, facing, (w - d).max(0.0), d),
                            fixture_local_to_world(origin, facing, 0.0, d),
                        ],
                        SwingSide::Left => vec![
                            fixture_local_to_world(origin, facing, 0.0, 0.0),
                            fixture_local_to_world(origin, facing, w, 0.0),
                            fixture_local_to_world(origin, facing, w, d),
                            fixture_local_to_world(origin, facing, d.min(w), d),
                            fixture_local_to_world(origin, facing, d.min(w), sec_len),
                            fixture_local_to_world(origin, facing, 0.0, sec_len),
                        ],
                    }
                }
                KitchenLayout::ParallelTwoRow => {
                    secondary_polygons.push(local_rect(origin, facing, 0.0, -aisle - d, w, -aisle));
                    local_rect(origin, facing, 0.0, 0.0, w, d)
                }
                KitchenLayout::IStyle | KitchenLayout::Peninsula | KitchenLayout::Island => {
                    local_rect(origin, facing, 0.0, 0.0, w, d)
                }
            };

            if *has_cupboard && !matches!(layout, KitchenLayout::ParallelTwoRow) {
                let cupboard_d = 450.0;
                secondary_polygons.push(local_rect(
                    origin,
                    facing,
                    0.0,
                    -aisle - cupboard_d,
                    w,
                    -aisle,
                ));
            }
            main_poly
        }
        FixtureSpec::Toilet {
            has_handwash_counter,
            ..
        } => {
            if *has_handwash_counter {
                secondary_polygons.push(local_rect(
                    origin,
                    facing,
                    w + 80.0,
                    0.0,
                    w + 260.0,
                    800.0,
                ));
            }
            local_rect(origin, facing, 0.0, 0.0, w, d)
        }
        FixtureSpec::Vanity { .. }
        | FixtureSpec::WashingMachine { .. }
        | FixtureSpec::Bathtub { .. } => local_rect(origin, facing, 0.0, 0.0, w, d),
    };

    FixtureGeometry {
        polygon,
        secondary_polygons,
    }
}

/// 初期定番設備プリセットカタログ（`02` §3.2）。
pub fn standard_fixture_presets() -> Vec<FixturePreset> {
    vec![
        // キッチン
        FixturePreset {
            id: "kitchen_i_2100".to_string(),
            label: "I型キッチン 2100×650".to_string(),
            category: "kitchen".to_string(),
            spec: FixtureSpec::Kitchen {
                layout: KitchenLayout::IStyle,
                secondary_length_mm: None,
                l_turn_side: None,
                aisle_width_mm: Some(Mm(950)),
                has_cupboard: false,
            },
            width_mm: 2_100,
            depth_mm: 650,
            height_mm: 850,
        },
        FixturePreset {
            id: "kitchen_i_2550".to_string(),
            label: "I型キッチン 2550×650 (標準)".to_string(),
            category: "kitchen".to_string(),
            spec: FixtureSpec::Kitchen {
                layout: KitchenLayout::IStyle,
                secondary_length_mm: None,
                l_turn_side: None,
                aisle_width_mm: Some(Mm(950)),
                has_cupboard: false,
            },
            width_mm: 2_550,
            depth_mm: 650,
            height_mm: 850,
        },
        FixturePreset {
            id: "kitchen_i_2700".to_string(),
            label: "I型キッチン 2700×650".to_string(),
            category: "kitchen".to_string(),
            spec: FixtureSpec::Kitchen {
                layout: KitchenLayout::IStyle,
                secondary_length_mm: None,
                l_turn_side: None,
                aisle_width_mm: Some(Mm(950)),
                has_cupboard: false,
            },
            width_mm: 2_700,
            depth_mm: 650,
            height_mm: 850,
        },
        FixturePreset {
            id: "kitchen_peninsula_2550".to_string(),
            label: "ペニンシュラ 2550×970".to_string(),
            category: "kitchen".to_string(),
            spec: FixtureSpec::Kitchen {
                layout: KitchenLayout::Peninsula,
                secondary_length_mm: None,
                l_turn_side: None,
                aisle_width_mm: Some(Mm(950)),
                has_cupboard: true,
            },
            width_mm: 2_550,
            depth_mm: 970,
            height_mm: 850,
        },
        FixturePreset {
            id: "kitchen_island_2550".to_string(),
            label: "アイランド 2550×970".to_string(),
            category: "kitchen".to_string(),
            spec: FixtureSpec::Kitchen {
                layout: KitchenLayout::Island,
                secondary_length_mm: None,
                l_turn_side: None,
                aisle_width_mm: Some(Mm(950)),
                has_cupboard: true,
            },
            width_mm: 2_550,
            depth_mm: 970,
            height_mm: 850,
        },
        FixturePreset {
            id: "kitchen_l_2550".to_string(),
            label: "L型キッチン 2550×1800".to_string(),
            category: "kitchen".to_string(),
            spec: FixtureSpec::Kitchen {
                layout: KitchenLayout::LStyle,
                secondary_length_mm: Some(Mm(1_800)),
                l_turn_side: Some(SwingSide::Right),
                aisle_width_mm: Some(Mm(950)),
                has_cupboard: false,
            },
            width_mm: 2_550,
            depth_mm: 650,
            height_mm: 850,
        },
        FixturePreset {
            id: "kitchen_parallel_1800".to_string(),
            label: "II型キッチン 1800×650×2列".to_string(),
            category: "kitchen".to_string(),
            spec: FixtureSpec::Kitchen {
                layout: KitchenLayout::ParallelTwoRow,
                secondary_length_mm: None,
                l_turn_side: None,
                aisle_width_mm: Some(Mm(950)),
                has_cupboard: false,
            },
            width_mm: 1_800,
            depth_mm: 650,
            height_mm: 850,
        },
        // 洗面化粧台
        FixturePreset {
            id: "vanity_600".to_string(),
            label: "洗面化粧台 600×500".to_string(),
            category: "vanity".to_string(),
            spec: FixtureSpec::Vanity {
                style: VanityStyle::SingleBowl,
            },
            width_mm: 600,
            depth_mm: 500,
            height_mm: 800,
        },
        FixturePreset {
            id: "vanity_750".to_string(),
            label: "洗面化粧台 750×500 (標準)".to_string(),
            category: "vanity".to_string(),
            spec: FixtureSpec::Vanity {
                style: VanityStyle::SingleBowl,
            },
            width_mm: 750,
            depth_mm: 500,
            height_mm: 800,
        },
        FixturePreset {
            id: "vanity_900".to_string(),
            label: "洗面化粧台 900×550".to_string(),
            category: "vanity".to_string(),
            spec: FixtureSpec::Vanity {
                style: VanityStyle::WideCounter,
            },
            width_mm: 900,
            depth_mm: 550,
            height_mm: 800,
        },
        FixturePreset {
            id: "vanity_1200".to_string(),
            label: "洗面化粧台 1200×550 (ワイド)".to_string(),
            category: "vanity".to_string(),
            spec: FixtureSpec::Vanity {
                style: VanityStyle::DoubleBowl,
            },
            width_mm: 1_200,
            depth_mm: 550,
            height_mm: 800,
        },
        // 洗濯機パン
        FixturePreset {
            id: "washer_640".to_string(),
            label: "洗濯機パン 640×640 (標準)".to_string(),
            category: "washer".to_string(),
            spec: FixtureSpec::WashingMachine {
                is_drum_type: false,
            },
            width_mm: 640,
            depth_mm: 640,
            height_mm: 900,
        },
        FixturePreset {
            id: "washer_drum_740".to_string(),
            label: "洗濯機パン 740×640 (ドラム式)".to_string(),
            category: "washer".to_string(),
            spec: FixtureSpec::WashingMachine { is_drum_type: true },
            width_mm: 740,
            depth_mm: 640,
            height_mm: 1_050,
        },
        // トイレ
        FixturePreset {
            id: "toilet_tanked".to_string(),
            label: "トイレ タンクあり 400×760".to_string(),
            category: "toilet".to_string(),
            spec: FixtureSpec::Toilet {
                style: ToiletStyle::Tanked,
                has_handwash_counter: false,
            },
            width_mm: 400,
            depth_mm: 760,
            height_mm: 900,
        },
        FixturePreset {
            id: "toilet_tankless".to_string(),
            label: "トイレ タンクレス 380×670".to_string(),
            category: "toilet".to_string(),
            spec: FixtureSpec::Toilet {
                style: ToiletStyle::Tankless,
                has_handwash_counter: false,
            },
            width_mm: 380,
            depth_mm: 670,
            height_mm: 550,
        },
        // 浴室
        FixturePreset {
            id: "bath_1616".to_string(),
            label: "ユニットバス浴槽 1616 (1600×800)".to_string(),
            category: "bathtub".to_string(),
            spec: FixtureSpec::Bathtub {
                unit_size_code: "1616".to_string(),
            },
            width_mm: 1_600,
            depth_mm: 800,
            height_mm: 550,
        },
        FixturePreset {
            id: "bath_1620".to_string(),
            label: "ユニットバス浴槽 1620 (1600×850)".to_string(),
            category: "bathtub".to_string(),
            spec: FixtureSpec::Bathtub {
                unit_size_code: "1620".to_string(),
            },
            width_mm: 1_600,
            depth_mm: 850,
            height_mm: 550,
        },
    ]
}

/// 部屋 ID とインデックスから決定論的な `FixtureId` を導出する（自動配置 ID 安定化）。
pub fn deterministic_auto_fixture_id(room_id: hap_model::RoomId, index: u8) -> FixtureId {
    let s = room_id.to_string();
    let hex: String = s.chars().filter(|c| *c != '-').collect();
    let mut b = [0u8; 16];
    for (i, byte) in b.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16).unwrap_or(0);
    }
    b[15] = b[15].wrapping_add(index).wrapping_add(0xA5);
    b[14] ^= 0x5A ^ index;
    let formatted = format!(
        "{:02x}{:02x}{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
        b[0],
        b[1],
        b[2],
        b[3],
        b[4],
        b[5],
        b[6],
        b[7],
        b[8],
        b[9],
        b[10],
        b[11],
        b[12],
        b[13],
        b[14],
        b[15]
    );
    FixtureId::from_str(&formatted).unwrap_or_default()
}

fn room_bbox(poly: &[Point2]) -> (i64, i64, i64, i64) {
    let min_x = poly.iter().map(|p| p.x.0).min().unwrap_or(0);
    let min_y = poly.iter().map(|p| p.y.0).min().unwrap_or(0);
    let max_x = poly.iter().map(|p| p.x.0).max().unwrap_or(0);
    let max_y = poly.iter().map(|p| p.y.0).max().unwrap_or(0);
    (min_x, min_y, max_x, max_y)
}

/// 設備未配置の部屋に対し、標準プリセットの自動プレビュー設備を算出する（永続化なし・`is_auto_placed = true`）。
pub fn compute_default_room_fixtures(floor: &Floor, room: &Room) -> Vec<Fixture> {
    if room.is_void || !is_valid_simple_polygon(&room.polygon) {
        return Vec::new();
    }
    let (min_x, min_y, max_x, max_y) = room_bbox(&room.polygon);
    let rw = (max_x - min_x).max(0);
    let rh = (max_y - min_y).max(0);
    let mut out = Vec::new();

    match room.kind {
        RoomKind::Kitchen | RoomKind::Living => {
            let has_separate_kitchen_or_fixture = room.kind == RoomKind::Living
                && (floor
                    .rooms
                    .iter()
                    .any(|r| r.kind == RoomKind::Kitchen && !r.is_void)
                    || floor
                        .fixtures
                        .iter()
                        .any(|fx| matches!(fx.spec, FixtureSpec::Kitchen { .. })));
            if !has_separate_kitchen_or_fixture && rw >= 2_550 && rh >= 2_000 {
                // facing = South (+V = (0,-1), +U = (-1,0)): origin は北東隅（背面左端）
                let w = 2_550.min(rw - 200).max(1_800);
                let d = 650;
                out.push(Fixture {
                    id: deterministic_auto_fixture_id(room.id, 0),
                    room_id: Some(room.id),
                    name: "システムキッチン".to_string(),
                    spec: FixtureSpec::Kitchen {
                        layout: KitchenLayout::IStyle,
                        secondary_length_mm: None,
                        l_turn_side: None,
                        aisle_width_mm: Some(Mm(950)),
                        has_cupboard: false,
                    },
                    origin: Point2::new(max_x - 100, max_y - 100),
                    facing: CardinalSide::South,
                    width: Mm(w),
                    depth: Mm(d),
                    height: Mm(850),
                    elevation: Mm(0),
                    preset_id: Some("kitchen_i_2550".to_string()),
                });
            }
        }
        RoomKind::Toilet => {
            if rw >= 600 && rh >= 900 {
                let cx = (min_x + max_x) / 2;
                out.push(Fixture {
                    id: deterministic_auto_fixture_id(room.id, 0),
                    room_id: Some(room.id),
                    name: "トイレ".to_string(),
                    spec: FixtureSpec::Toilet {
                        style: ToiletStyle::Tanked,
                        has_handwash_counter: false,
                    },
                    origin: Point2::new(cx + 200, max_y - 60),
                    facing: CardinalSide::South,
                    width: Mm(400),
                    depth: Mm(760),
                    height: Mm(900),
                    elevation: Mm(0),
                    preset_id: Some("toilet_tanked".to_string()),
                });
            }
        }
        RoomKind::Washroom => {
            if rw >= 900 && rh >= 900 {
                out.push(Fixture {
                    id: deterministic_auto_fixture_id(room.id, 0),
                    room_id: Some(room.id),
                    name: "洗面化粧台".to_string(),
                    spec: FixtureSpec::Vanity {
                        style: VanityStyle::SingleBowl,
                    },
                    origin: Point2::new(min_x + 850, max_y - 60),
                    facing: CardinalSide::South,
                    width: Mm(750),
                    depth: Mm(500),
                    height: Mm(800),
                    elevation: Mm(0),
                    preset_id: Some("vanity_750".to_string()),
                });
            }
            if rw >= 1_600 && rh >= 900 {
                out.push(Fixture {
                    id: deterministic_auto_fixture_id(room.id, 1),
                    room_id: Some(room.id),
                    name: "洗濯機パン".to_string(),
                    spec: FixtureSpec::WashingMachine {
                        is_drum_type: false,
                    },
                    origin: Point2::new((min_x + 1_600).min(max_x - 60), max_y - 60),
                    facing: CardinalSide::South,
                    width: Mm(640),
                    depth: Mm(640),
                    height: Mm(900),
                    elevation: Mm(0),
                    preset_id: Some("washer_640".to_string()),
                });
            }
        }
        RoomKind::Bathroom if rw >= 1_600 && rh >= 1_200 => {
            let w = 1_600.min(rw - 80).max(1_200);
            out.push(Fixture {
                id: deterministic_auto_fixture_id(room.id, 0),
                room_id: Some(room.id),
                name: "浴槽".to_string(),
                spec: FixtureSpec::Bathtub {
                    unit_size_code: "1616".to_string(),
                },
                origin: Point2::new(min_x + 40 + w, max_y - 40),
                facing: CardinalSide::South,
                width: Mm(w),
                depth: Mm(800),
                height: Mm(550),
                elevation: Mm(0),
                preset_id: Some("bath_1616".to_string()),
            });
        }
        _ => {}
    }

    out
}
