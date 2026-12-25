use hap_model::{CardinalSide, Floor, FurnitureGuideKind, Point2, RoomId, RoomKind};

use crate::{abs_double_area, is_valid_simple_polygon};

/// 家具スケール視覚ガイド DTO（診断・スコア非連動の人間確認用ガイド）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FurnitureGuide {
    pub room_id: RoomId,
    pub kind: FurnitureGuideKind,
    pub polygon: Vec<Point2>,
    pub facing: CardinalSide,
    pub width_mm: i64,
    pub depth_mm: i64,
    pub label: String,
}

fn rect_poly(x0: i64, y0: i64, x1: i64, y1: i64) -> Vec<Point2> {
    vec![
        Point2::new(x0, y0),
        Point2::new(x1, y0),
        Point2::new(x1, y1),
        Point2::new(x0, y1),
    ]
}

fn room_bbox_if_inscribed(poly: &[Point2]) -> Option<(i64, i64, i64, i64)> {
    if !is_valid_simple_polygon(poly) {
        return None;
    }
    let min_x = poly.iter().map(|p| p.x.0).min()?;
    let min_y = poly.iter().map(|p| p.y.0).min()?;
    let max_x = poly.iter().map(|p| p.x.0).max()?;
    let max_y = poly.iter().map(|p| p.y.0).max()?;
    Some((min_x, min_y, max_x, max_y))
}

/// 階内の居室に対し、診断・スコア非連動の家具スケール視覚ガイドを算出する。
pub fn compute_floor_furniture_guides(floor: &Floor) -> Vec<FurnitureGuide> {
    let mut guides = Vec::new();
    for room in &floor.rooms {
        if room.is_void {
            continue;
        }
        let Some((min_x, min_y, max_x, max_y)) = room_bbox_if_inscribed(&room.polygon) else {
            continue;
        };
        let rw = max_x - min_x;
        let rh = max_y - min_y;
        let area_tatami = (abs_double_area(&room.polygon) as f64 / 2_000_000.0) / 1.6562;

        match room.kind {
            RoomKind::Living => {
                // 4人掛けダイニング 1500x850
                if rw >= 2_400 && rh >= 2_000 {
                    let x0 = min_x + 350;
                    let y0 = max_y - 1_750;
                    guides.push(FurnitureGuide {
                        room_id: room.id,
                        kind: FurnitureGuideKind::DiningSet,
                        polygon: rect_poly(x0, y0, x0 + 1_500, y0 + 850),
                        facing: CardinalSide::South,
                        width_mm: 1_500,
                        depth_mm: 850,
                        label: "ダイニング".to_string(),
                    });
                }
                // 3人掛けソファ 2000x900 + ローテーブル 1000x500
                if rw >= 2_600 && rh >= 2_600 {
                    let sx = min_x + (rw - 2_000) / 2;
                    let sy = min_y + 300;
                    guides.push(FurnitureGuide {
                        room_id: room.id,
                        kind: FurnitureGuideKind::Sofa,
                        polygon: rect_poly(sx, sy, sx + 2_000, sy + 900),
                        facing: CardinalSide::North,
                        width_mm: 2_000,
                        depth_mm: 900,
                        label: "ソファ".to_string(),
                    });
                    let tx = min_x + (rw - 1_000) / 2;
                    let ty = sy + 1_150;
                    guides.push(FurnitureGuide {
                        room_id: room.id,
                        kind: FurnitureGuideKind::LowTable,
                        polygon: rect_poly(tx, ty, tx + 1_000, ty + 500),
                        facing: CardinalSide::North,
                        width_mm: 1_000,
                        depth_mm: 500,
                        label: "テーブル".to_string(),
                    });
                }
            }
            RoomKind::Bedroom => {
                let is_master = area_tatami >= 7.5 || room.name.contains("主寝室");
                if is_master {
                    if rw >= 2_000 && rh >= 2_400 {
                        let x0 = min_x + (rw - 1_400) / 2;
                        let y0 = max_y - 2_100;
                        guides.push(FurnitureGuide {
                            room_id: room.id,
                            kind: FurnitureGuideKind::DoubleBed,
                            polygon: rect_poly(x0, y0, x0 + 1_400, y0 + 2_000),
                            facing: CardinalSide::South,
                            width_mm: 1_400,
                            depth_mm: 2_000,
                            label: "Dベッド".to_string(),
                        });
                    }
                } else {
                    if rw >= 1_400 && rh >= 2_200 {
                        let x0 = min_x + 150;
                        let y0 = max_y - 2_100;
                        guides.push(FurnitureGuide {
                            room_id: room.id,
                            kind: FurnitureGuideKind::SingleBed,
                            polygon: rect_poly(x0, y0, x0 + 1_000, y0 + 2_000),
                            facing: CardinalSide::South,
                            width_mm: 1_000,
                            depth_mm: 2_000,
                            label: "Sベッド".to_string(),
                        });
                    }
                    if rw >= 2_400 && rh >= 1_200 {
                        let dx = max_x - 1_150;
                        let dy = min_y + 150;
                        guides.push(FurnitureGuide {
                            room_id: room.id,
                            kind: FurnitureGuideKind::StudyDesk,
                            polygon: rect_poly(dx, dy, dx + 1_000, dy + 600),
                            facing: CardinalSide::North,
                            width_mm: 1_000,
                            depth_mm: 600,
                            label: "学習机".to_string(),
                        });
                    }
                }
            }
            _ => {}
        }
    }
    guides
}
