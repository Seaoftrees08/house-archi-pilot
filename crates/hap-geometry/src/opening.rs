use hap_model::{
    Floor, Opening, OpeningKind, OpeningSemanticRole, Point2, RoomKind, Wall, WallRole,
};

use crate::{is_valid_simple_polygon, point_in_polygon_strict};

fn is_door_kind(kind: OpeningKind) -> bool {
    matches!(
        kind,
        OpeningKind::HingedDoor | OpeningKind::SlidingDoor | OpeningKind::DoubleDoor
    )
}

/// 開口部の壁上区間 `(start, end)` を算出する。
pub fn opening_endpoints(wall: &Wall, opening: &Opening) -> (Point2, Point2) {
    let dx = (wall.end.x.0 - wall.start.x.0) as f64;
    let dy = (wall.end.y.0 - wall.start.y.0) as f64;
    let len = (dx * dx + dy * dy).sqrt().max(1.0);
    let ux = dx / len;
    let uy = dy / len;
    let t0 = opening.offset_from_start.0 as f64;
    let t1 = (opening.offset_from_start.0 + opening.width.0) as f64;
    (
        Point2::new(
            (wall.start.x.0 as f64 + ux * t0).round() as i64,
            (wall.start.y.0 as f64 + uy * t0).round() as i64,
        ),
        Point2::new(
            (wall.start.x.0 as f64 + ux * t1).round() as i64,
            (wall.start.y.0 as f64 + uy * t1).round() as i64,
        ),
    )
}

fn collinear_overlap_len(a0: Point2, a1: Point2, b0: Point2, b1: Point2) -> f64 {
    let ax = a1.x.as_i128() - a0.x.as_i128();
    let ay = a1.y.as_i128() - a0.y.as_i128();
    let bx = b1.x.as_i128() - b0.x.as_i128();
    let by = b1.y.as_i128() - b0.y.as_i128();
    if ax * by - ay * bx != 0 {
        return 0.0;
    }
    let cross = (b0.x.as_i128() - a0.x.as_i128()) * ay - (b0.y.as_i128() - a0.y.as_i128()) * ax;
    if cross != 0 {
        return 0.0;
    }
    if ax.abs() >= ay.abs() {
        let lo_a = a0.x.as_i128().min(a1.x.as_i128());
        let hi_a = a0.x.as_i128().max(a1.x.as_i128());
        let lo_b = b0.x.as_i128().min(b1.x.as_i128());
        let hi_b = b0.x.as_i128().max(b1.x.as_i128());
        let ox = (hi_a.min(hi_b) - lo_a.max(lo_b)).max(0) as f64;
        if ox <= 0.0 || ax == 0 {
            return 0.0;
        }
        let scale = ((ax as f64).powi(2) + (ay as f64).powi(2)).sqrt() / (ax.abs() as f64);
        ox * scale
    } else {
        let lo_a = a0.y.as_i128().min(a1.y.as_i128());
        let hi_a = a0.y.as_i128().max(a1.y.as_i128());
        let lo_b = b0.y.as_i128().min(b1.y.as_i128());
        let hi_b = b0.y.as_i128().max(b1.y.as_i128());
        let oy = (hi_a.min(hi_b) - lo_a.max(lo_b)).max(0) as f64;
        if oy <= 0.0 || ay == 0 {
            return 0.0;
        }
        let scale = ((ax as f64).powi(2) + (ay as f64).powi(2)).sqrt() / (ay.abs() as f64);
        oy * scale
    }
}

/// 開口部の建築的意味役割（`04` §1.2 正本優先順位）を決定論分類する。
pub fn classify_opening_semantic_role(
    floor: &Floor,
    wall: &Wall,
    opening: &Opening,
) -> OpeningSemanticRole {
    if is_door_kind(opening.kind) {
        if wall.role == WallRole::Exterior {
            let (os, oe) = opening_endpoints(wall, opening);
            let touches_entrance = floor.rooms.iter().any(|r| {
                r.kind == RoomKind::Entrance
                    && is_valid_simple_polygon(&r.polygon)
                    && (0..r.polygon.len()).any(|i| {
                        let e0 = r.polygon[i];
                        let e1 = r.polygon[(i + 1) % r.polygon.len()];
                        collinear_overlap_len(e0, e1, os, oe) >= 300.0
                    })
            });
            if touches_entrance {
                OpeningSemanticRole::EntranceDoor
            } else {
                OpeningSemanticRole::ServiceDoor
            }
        } else {
            OpeningSemanticRole::InteriorDoor
        }
    } else if opening.kind == OpeningKind::FixedWindow {
        OpeningSemanticRole::FixedWindow
    } else if opening.sill_height.0 <= 100 && opening.height.0 >= 1_800 {
        OpeningSemanticRole::SweepWindow
    } else if opening.sill_height.0 >= 1_500 {
        OpeningSemanticRole::HighSideWindow
    } else {
        OpeningSemanticRole::WaistWindow
    }
}

/// 外壁開口部の屋外向き単位法線ベクトル（×1000 整数 `Point2`）を返す。
pub fn opening_exterior_normal_x1000(
    floor: &Floor,
    wall: &Wall,
    opening: &Opening,
) -> Option<Point2> {
    if wall.role != WallRole::Exterior {
        return None;
    }
    let dx = (wall.end.x.0 - wall.start.x.0) as f64;
    let dy = (wall.end.y.0 - wall.start.y.0) as f64;
    let len = (dx * dx + dy * dy).sqrt();
    if len <= 1.0 {
        return None;
    }
    let (os, oe) = opening_endpoints(wall, opening);
    let mx = 0.5 * (os.x.0 + oe.x.0) as f64;
    let my = 0.5 * (os.y.0 + oe.y.0) as f64;
    let n1 = (-dy / len, dx / len);
    let n2 = (dy / len, -dx / len);

    let probe_inside = |n: (f64, f64)| -> bool {
        let p = Point2::new(
            (mx + n.0 * 100.0).round() as i64,
            (my + n.1 * 100.0).round() as i64,
        );
        floor.rooms.iter().any(|r| {
            r.kind != RoomKind::Balcony
                && is_valid_simple_polygon(&r.polygon)
                && point_in_polygon_strict(p, &r.polygon)
        }) || floor.stairs.iter().any(|s| {
            is_valid_simple_polygon(&s.footprint) && point_in_polygon_strict(p, &s.footprint)
        })
    };

    let inside1 = probe_inside(n1);
    let inside2 = probe_inside(n2);
    let chosen = if inside1 && !inside2 {
        n2
    } else if inside2 && !inside1 {
        n1
    } else {
        n2
    };
    Some(Point2::new(
        (chosen.0 * 1000.0).round() as i64,
        (chosen.1 * 1000.0).round() as i64,
    ))
}
