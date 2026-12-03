use hap_model::{Mm, Opening, OpeningKind, Point2, SwingDirection, SwingSide, Wall};

/// 2D 整数外積: `(b - a) x (c - a)` を `i128` で算出する。
///
/// 正: 反時計回り（左折）、負: 時計回り（右折）、0: 共線。
pub fn orient2d(a: Point2, b: Point2, c: Point2) -> i128 {
    let abx = b.x.as_i128() - a.x.as_i128();
    let aby = b.y.as_i128() - a.y.as_i128();
    let acx = c.x.as_i128() - a.x.as_i128();
    let acy = c.y.as_i128() - a.y.as_i128();
    abx * acy - aby * acx
}

/// Shoelace 公式による符号付き 2 倍面積（単位: `mm²`）。
pub fn signed_double_area(polygon: &[Point2]) -> i128 {
    if polygon.len() < 3 {
        return 0;
    }
    let mut sum: i128 = 0;
    for i in 0..polygon.len() {
        let p0 = polygon[i];
        let p1 = polygon[(i + 1) % polygon.len()];
        sum += p0.x.as_i128() * p1.y.as_i128() - p1.x.as_i128() * p0.y.as_i128();
    }
    sum
}

/// 符号なし 2 倍面積（単位: `mm²`）。
pub fn abs_double_area(polygon: &[Point2]) -> i128 {
    signed_double_area(polygon).abs()
}

/// ポリゴン面積を `m²` (`f64`) で返す。
pub fn polygon_area_m2(polygon: &[Point2]) -> f64 {
    abs_double_area(polygon) as f64 / 2_000_000.0
}

/// 2 点間の距離の 2 乗を `i128` で算出する。
pub fn distance_sq_i128(a: Point2, b: Point2) -> i128 {
    let dx = b.x.as_i128() - a.x.as_i128();
    let dy = b.y.as_i128() - a.y.as_i128();
    dx * dx + dy * dy
}

/// 点 `p` が線分 `[a, b]` 上（端点含む）にあるか判定する。
pub fn point_on_segment(p: Point2, a: Point2, b: Point2) -> bool {
    if orient2d(a, b, p) != 0 {
        return false;
    }
    let min_x = a.x.as_i128().min(b.x.as_i128());
    let max_x = a.x.as_i128().max(b.x.as_i128());
    let min_y = a.y.as_i128().min(b.y.as_i128());
    let max_y = a.y.as_i128().max(b.y.as_i128());
    let px = p.x.as_i128();
    let py = p.y.as_i128();
    px >= min_x && px <= max_x && py >= min_y && py <= max_y
}

fn aabb_overlaps(a1: Point2, a2: Point2, b1: Point2, b2: Point2) -> bool {
    let a_min_x = a1.x.0.min(a2.x.0);
    let a_max_x = a1.x.0.max(a2.x.0);
    let a_min_y = a1.y.0.min(a2.y.0);
    let a_max_y = a1.y.0.max(a2.y.0);

    let b_min_x = b1.x.0.min(b2.x.0);
    let b_max_x = b1.x.0.max(b2.x.0);
    let b_min_y = b1.y.0.min(b2.y.0);
    let b_max_y = b1.y.0.max(b2.y.0);

    a_max_x >= b_min_x && b_max_x >= a_min_x && a_max_y >= b_min_y && b_max_y >= a_min_y
}

/// 2 線分が厳密に互いに横切るか（端点上の接点を除く）判定する。
pub fn segments_cross_strictly(a1: Point2, a2: Point2, b1: Point2, b2: Point2) -> bool {
    if !aabb_overlaps(a1, a2, b1, b2) {
        return false;
    }
    let o1 = orient2d(a1, a2, b1);
    let o2 = orient2d(a1, a2, b2);
    let o3 = orient2d(b1, b2, a1);
    let o4 = orient2d(b1, b2, a2);
    ((o1 > 0 && o2 < 0) || (o1 < 0 && o2 > 0)) && ((o3 > 0 && o4 < 0) || (o3 < 0 && o4 > 0))
}

/// 2 線分が「端点の接触のみ」を除いて交差（または共線で内部重複）しているか判定する。
pub fn segments_intersect_proper(a1: Point2, a2: Point2, b1: Point2, b2: Point2) -> bool {
    if !aabb_overlaps(a1, a2, b1, b2) {
        return false;
    }
    let o1 = orient2d(a1, a2, b1);
    let o2 = orient2d(a1, a2, b2);
    let o3 = orient2d(b1, b2, a1);
    let o4 = orient2d(b1, b2, a2);

    if ((o1 > 0 && o2 < 0) || (o1 < 0 && o2 > 0)) && ((o3 > 0 && o4 < 0) || (o3 < 0 && o4 > 0)) {
        return true;
    }

    if o1 == 0 && o2 == 0 && o3 == 0 && o4 == 0 {
        return collinear_segments_overlap_positive(a1, a2, b1, b2);
    }

    let strictly_between = |p: Point2, s1: Point2, s2: Point2| -> bool {
        p != s1 && p != s2 && point_on_segment(p, s1, s2)
    };
    strictly_between(b1, a1, a2)
        || strictly_between(b2, a1, a2)
        || strictly_between(a1, b1, b2)
        || strictly_between(a2, b1, b2)
}

/// 2 線分が交差または端点接触しているか判定する。
pub fn segments_intersect_or_touch(a1: Point2, a2: Point2, b1: Point2, b2: Point2) -> bool {
    if !aabb_overlaps(a1, a2, b1, b2) {
        return false;
    }
    let o1 = orient2d(a1, a2, b1);
    let o2 = orient2d(a1, a2, b2);
    let o3 = orient2d(b1, b2, a1);
    let o4 = orient2d(b1, b2, a2);

    if ((o1 > 0 && o2 < 0) || (o1 < 0 && o2 > 0)) && ((o3 > 0 && o4 < 0) || (o3 < 0 && o4 > 0)) {
        return true;
    }
    (o1 == 0 && point_on_segment(b1, a1, a2))
        || (o2 == 0 && point_on_segment(b2, a1, a2))
        || (o3 == 0 && point_on_segment(a1, b1, b2))
        || (o4 == 0 && point_on_segment(a2, b1, b2))
}

fn collinear_segments_overlap_positive(a1: Point2, a2: Point2, b1: Point2, b2: Point2) -> bool {
    let dx = (a2.x.as_i128() - a1.x.as_i128()).abs();
    let dy = (a2.y.as_i128() - a1.y.as_i128()).abs();
    if dx >= dy {
        let (a_lo, a_hi) = (
            a1.x.as_i128().min(a2.x.as_i128()),
            a1.x.as_i128().max(a2.x.as_i128()),
        );
        let (b_lo, b_hi) = (
            b1.x.as_i128().min(b2.x.as_i128()),
            b1.x.as_i128().max(b2.x.as_i128()),
        );
        a_lo.max(b_lo) < a_hi.min(b_hi)
    } else {
        let (a_lo, a_hi) = (
            a1.y.as_i128().min(a2.y.as_i128()),
            a1.y.as_i128().max(a2.y.as_i128()),
        );
        let (b_lo, b_hi) = (
            b1.y.as_i128().min(b2.y.as_i128()),
            b1.y.as_i128().max(b2.y.as_i128()),
        );
        a_lo.max(b_lo) < a_hi.min(b_hi)
    }
}

/// ポリゴンが有効な単純閉多角形（頂点 >= 3、ゼロ辺なし、面積 > 0、自己交差なし）か判定する。
pub fn is_valid_simple_polygon(polygon: &[Point2]) -> bool {
    let n = polygon.len();
    if n < 3 {
        return false;
    }
    if abs_double_area(polygon) == 0 {
        return false;
    }

    for i in 0..n {
        if polygon[i] == polygon[(i + 1) % n] {
            return false;
        }
    }

    for i in 0..n {
        let a1 = polygon[i];
        let a2 = polygon[(i + 1) % n];
        for j in (i + 1)..n {
            let b1 = polygon[j];
            let b2 = polygon[(j + 1) % n];

            let is_adjacent = (i + 1) % n == j || (j + 1) % n == i;
            if is_adjacent {
                if orient2d(a1, a2, b1) == 0
                    && orient2d(a1, a2, b2) == 0
                    && collinear_segments_overlap_positive(a1, a2, b1, b2)
                {
                    return false;
                }
            } else if segments_intersect_or_touch(a1, a2, b1, b2) {
                return false;
            }
        }
    }
    true
}

/// 点がポリゴンの内部または境界上にあるか判定する（`i128` 整数 Ray Casting）。
pub fn point_in_polygon_inclusive(p: Point2, polygon: &[Point2]) -> bool {
    if polygon.len() < 3 {
        return false;
    }
    point_in_polygon_inclusive_scaled(p.x.as_i128(), p.y.as_i128(), polygon, 1)
}

/// 点がポリゴンの厳密な内部（境界上を除く）にあるか判定する。
pub fn point_in_polygon_strict(p: Point2, polygon: &[Point2]) -> bool {
    if polygon.len() < 3 {
        return false;
    }
    point_in_polygon_strict_scaled(p.x.as_i128(), p.y.as_i128(), polygon, 1)
}

fn point_in_polygon_ray_cast(px: i128, py: i128, polygon: &[Point2], scale: i128) -> bool {
    let mut inside = false;
    let n = polygon.len();
    for i in 0..n {
        let ax = polygon[i].x.as_i128() * scale;
        let ay = polygon[i].y.as_i128() * scale;
        let bx = polygon[(i + 1) % n].x.as_i128() * scale;
        let by = polygon[(i + 1) % n].y.as_i128() * scale;

        let crosses_y = (ay > py) != (by > py);
        if crosses_y {
            let dy = by - ay;
            let lhs = (px - ax) * dy;
            let rhs = (bx - ax) * (py - ay);
            let ray_crosses_right = if dy > 0 { lhs < rhs } else { lhs > rhs };
            if ray_crosses_right {
                inside = !inside;
            }
        }
    }
    inside
}

fn point_on_polygon_boundary_scaled(px: i128, py: i128, polygon: &[Point2], scale: i128) -> bool {
    let n = polygon.len();
    for i in 0..n {
        let ax = polygon[i].x.as_i128() * scale;
        let ay = polygon[i].y.as_i128() * scale;
        let bx = polygon[(i + 1) % n].x.as_i128() * scale;
        let by = polygon[(i + 1) % n].y.as_i128() * scale;

        let cross = (bx - ax) * (py - ay) - (by - ay) * (px - ax);
        if cross == 0
            && px >= ax.min(bx)
            && px <= ax.max(bx)
            && py >= ay.min(by)
            && py <= ay.max(by)
        {
            return true;
        }
    }
    false
}

fn point_in_polygon_inclusive_scaled(px: i128, py: i128, polygon: &[Point2], scale: i128) -> bool {
    point_on_polygon_boundary_scaled(px, py, polygon, scale)
        || point_in_polygon_ray_cast(px, py, polygon, scale)
}

fn point_in_polygon_strict_scaled(px: i128, py: i128, polygon: &[Point2], scale: i128) -> bool {
    !point_on_polygon_boundary_scaled(px, py, polygon, scale)
        && point_in_polygon_ray_cast(px, py, polygon, scale)
}

/// 単純ポリゴン内の耳三角形の重心（3倍整数座標 `(x3, y3)`）を 1 点返す。
fn interior_sample_point_scaled3(polygon: &[Point2]) -> Option<(i128, i128)> {
    let n = polygon.len();
    if n < 3 {
        return None;
    }
    let ccw = signed_double_area(polygon) > 0;

    for i in 0..n {
        let prev = polygon[(i + n - 1) % n];
        let curr = polygon[i];
        let next = polygon[(i + 1) % n];
        let turn = orient2d(prev, curr, next);
        let is_convex = if ccw { turn > 0 } else { turn < 0 };
        if !is_convex {
            continue;
        }

        // 三角形 (prev, curr, next) の内部に他の頂点が入らないかチェック
        let tri = [prev, curr, next];
        let mut contains_other = false;
        for (k, &v) in polygon.iter().enumerate() {
            if k == (i + n - 1) % n || k == i || k == (i + 1) % n {
                continue;
            }
            if point_in_polygon_inclusive(v, &tri) {
                contains_other = true;
                break;
            }
        }
        if !contains_other {
            let x3 = prev.x.as_i128() + curr.x.as_i128() + next.x.as_i128();
            let y3 = prev.y.as_i128() + curr.y.as_i128() + next.y.as_i128();
            return Some((x3, y3));
        }
    }
    None
}

/// `outer` ポリゴンが `inner` ポリゴン（境界接触許容）を完全に内包しているか判定する。
pub fn polygon_contains_polygon(outer: &[Point2], inner: &[Point2]) -> bool {
    if !is_valid_simple_polygon(outer) || !is_valid_simple_polygon(inner) {
        return false;
    }

    for i in 0..inner.len() {
        let p0 = inner[i];
        let p1 = inner[(i + 1) % inner.len()];
        if !point_in_polygon_inclusive(p0, outer) {
            return false;
        }
        let mx2 = p0.x.as_i128() + p1.x.as_i128();
        let my2 = p0.y.as_i128() + p1.y.as_i128();
        if !point_in_polygon_inclusive_scaled(mx2, my2, outer, 2) {
            return false;
        }
    }

    for i in 0..inner.len() {
        let a1 = inner[i];
        let a2 = inner[(i + 1) % inner.len()];
        for j in 0..outer.len() {
            let b1 = outer[j];
            let b2 = outer[(j + 1) % outer.len()];
            if segments_cross_strictly(a1, a2, b1, b2) {
                return false;
            }
        }
    }

    if let Some((ix3, iy3)) = interior_sample_point_scaled3(inner)
        && !point_in_polygon_inclusive_scaled(ix3, iy3, outer, 3)
    {
        return false;
    }

    true
}

/// 2 つの単純ポリゴンが辺共有・点接触のみを除いて正の共通面積で重複しているか判定する。
pub fn polygons_overlap_positive_area(a: &[Point2], b: &[Point2]) -> bool {
    if !is_valid_simple_polygon(a) || !is_valid_simple_polygon(b) {
        return false;
    }

    // 1. 辺同士が厳密に交差していれば共通面積 > 0
    for i in 0..a.len() {
        let a1 = a[i];
        let a2 = a[(i + 1) % a.len()];
        for j in 0..b.len() {
            let b1 = b[j];
            let b2 = b[(j + 1) % b.len()];
            if segments_cross_strictly(a1, a2, b1, b2) {
                return true;
            }
        }
    }

    // 2. いずれかの頂点または辺中点が相手ポリゴンの厳密内部にあれば共通面積 > 0
    for i in 0..a.len() {
        let p0 = a[i];
        let p1 = a[(i + 1) % a.len()];
        if point_in_polygon_strict(p0, b)
            || point_in_polygon_strict_scaled(
                p0.x.as_i128() + p1.x.as_i128(),
                p0.y.as_i128() + p1.y.as_i128(),
                b,
                2,
            )
        {
            return true;
        }
    }
    for i in 0..b.len() {
        let p0 = b[i];
        let p1 = b[(i + 1) % b.len()];
        if point_in_polygon_strict(p0, a)
            || point_in_polygon_strict_scaled(
                p0.x.as_i128() + p1.x.as_i128(),
                p0.y.as_i128() + p1.y.as_i128(),
                a,
                2,
            )
        {
            return true;
        }
    }

    // 3. 完全一致・内部包含（全辺共有含む）のケースを耳重心で判定
    if let Some((ax3, ay3)) = interior_sample_point_scaled3(a)
        && point_in_polygon_strict_scaled(ax3, ay3, b, 3)
    {
        return true;
    }
    if let Some((bx3, by3)) = interior_sample_point_scaled3(b)
        && point_in_polygon_strict_scaled(bx3, by3, a, 3)
    {
        return true;
    }

    false
}

/// 点 `p` から線分 `[a, b]` までの最短距離が `tolerance` 以下か判定する（完全 `i128` 判定）。
pub fn point_within_segment_tolerance(p: Point2, a: Point2, b: Point2, tolerance: Mm) -> bool {
    if tolerance.0 < 0 {
        return false;
    }
    let tol_sq = tolerance.as_i128() * tolerance.as_i128();
    let abx = b.x.as_i128() - a.x.as_i128();
    let aby = b.y.as_i128() - a.y.as_i128();
    let ab_len_sq = abx * abx + aby * aby;
    if ab_len_sq == 0 {
        return distance_sq_i128(p, a) <= tol_sq;
    }

    let apx = p.x.as_i128() - a.x.as_i128();
    let apy = p.y.as_i128() - a.y.as_i128();
    let dot = apx * abx + apy * aby;
    if dot <= 0 {
        return distance_sq_i128(p, a) <= tol_sq;
    }
    if dot >= ab_len_sq {
        return distance_sq_i128(p, b) <= tol_sq;
    }
    let cross = abx * apy - aby * apx;
    // 最短距離^2 = cross^2 / ab_len_sq <= tol_sq
    cross.saturating_mul(cross) <= tol_sq.saturating_mul(ab_len_sq)
}

/// 2 つの壁線分が許容誤差 `tolerance` 以内で位置整合（一方が他方の線分上に載る等）しているか判定する。
pub fn wall_segments_aligned_within_tolerance(
    a1: Point2,
    a2: Point2,
    b1: Point2,
    b2: Point2,
    tolerance: Mm,
) -> bool {
    // 2x 座標の中点も併用して、端点が多少長くても直下に壁があるか、あるいは完全に線分上に載るか確認
    point_within_segment_tolerance(a1, b1, b2, tolerance)
        && point_within_segment_tolerance(a2, b1, b2, tolerance)
}

/// ポリゴンを指定ベクトル `(dx, dy)` だけ平行移動する。
pub fn translate_polygon(polygon: &[Point2], dx: Mm, dy: Mm) -> Vec<Point2> {
    polygon
        .iter()
        .map(|p| Point2 {
            x: p.x + dx,
            y: p.y + dy,
        })
        .collect()
}

/// ポリゴンを原点中心に時計回り 90° 回転する (`(x, y) -> (y, -x)`)。
pub fn rotate_90_cw(polygon: &[Point2]) -> Vec<Point2> {
    polygon.iter().map(|p| Point2 { x: p.y, y: -p.x }).collect()
}

/// 開口部の開閉軌跡表現（2D 平面）。
#[derive(Debug, Clone)]
pub enum DoorSweepGeometry {
    /// 開き戸の 90° 扇形（蝶番点、閉時先端、開時先端、半径）
    Sector {
        hinge: (f64, f64),
        closed_tip: (f64, f64),
        open_tip: (f64, f64),
        radius_mm: f64,
    },
    /// 両開き戸（2 枚の 90° 扇形）
    DoubleSector {
        left: Box<DoorSweepGeometry>,
        right: Box<DoorSweepGeometry>,
    },
    /// 引き戸のスライド帯矩形（4 頂点）
    SlideBand { rect: [(f64, f64); 4] },
}

fn wall_unit_vectors(wall: &Wall) -> Option<((f64, f64), f64)> {
    let dx = (wall.end.x.0 - wall.start.x.0) as f64;
    let dy = (wall.end.y.0 - wall.start.y.0) as f64;
    let len = (dx * dx + dy * dy).sqrt();
    if len <= 0.0 {
        return None;
    }
    Some(((dx / len, dy / len), len))
}

/// 建具から平面上の開閉軌跡ジオメトリを生成する（窓は `None`）。
pub fn door_sweep_geometry(wall: &Wall, opening: &Opening) -> Option<DoorSweepGeometry> {
    let ((ux, uy), _) = wall_unit_vectors(wall)?;
    let sx = wall.start.x.0 as f64;
    let sy = wall.start.y.0 as f64;
    let off = opening.offset_from_start.0 as f64;
    let w = opening.width.0 as f64;

    // 左法線 (-uy, ux), 右法線 (uy, -ux)
    let side_sign = match opening.swing_side {
        SwingSide::Left => 1.0,
        SwingSide::Right => -1.0,
    };
    let dir_sign = match opening.swing_direction {
        SwingDirection::Push => -1.0,
        SwingDirection::Pull | SwingDirection::SlidePositive | SwingDirection::SlideNegative => 1.0,
        SwingDirection::None => 1.0,
    };
    let normal_sign = side_sign * dir_sign;
    let nx = -uy * normal_sign;
    let ny = ux * normal_sign;

    match opening.kind {
        OpeningKind::Window | OpeningKind::FixedWindow => None,
        OpeningKind::HingedDoor => {
            let hx = sx + ux * off;
            let hy = sy + uy * off;
            Some(DoorSweepGeometry::Sector {
                hinge: (hx, hy),
                closed_tip: (hx + ux * w, hy + uy * w),
                open_tip: (hx + nx * w, hy + ny * w),
                radius_mm: w,
            })
        }
        OpeningKind::DoubleDoor => {
            let half = w / 2.0;
            let h1x = sx + ux * off;
            let h1y = sy + uy * off;
            let h2x = sx + ux * (off + w);
            let h2y = sy + uy * (off + w);
            Some(DoorSweepGeometry::DoubleSector {
                left: Box::new(DoorSweepGeometry::Sector {
                    hinge: (h1x, h1y),
                    closed_tip: (h1x + ux * half, h1y + uy * half),
                    open_tip: (h1x + nx * half, h1y + ny * half),
                    radius_mm: half,
                }),
                right: Box::new(DoorSweepGeometry::Sector {
                    hinge: (h2x, h2y),
                    closed_tip: (h2x - ux * half, h2y - uy * half),
                    open_tip: (h2x + nx * half, h2y + ny * half),
                    radius_mm: half,
                }),
            })
        }
        OpeningKind::SlidingDoor => {
            let slide_start = match opening.swing_direction {
                SwingDirection::SlideNegative => off - w,
                _ => off + w,
            };
            let p0 = (sx + ux * slide_start, sy + uy * slide_start);
            let p1 = (sx + ux * (slide_start + w), sy + uy * (slide_start + w));
            let clearance = (wall.thickness.0 as f64) * 0.5 + 30.0;
            let p2 = (p1.0 + nx * clearance, p1.1 + ny * clearance);
            let p3 = (p0.0 + nx * clearance, p0.1 + ny * clearance);
            Some(DoorSweepGeometry::SlideBand {
                rect: [p0, p1, p2, p3],
            })
        }
    }
}

/// 線分が 90° 扇形の「厳密内部」（境界接触のみ除く、1mm 以上の侵入）に干渉するか判定する。
fn segment_intersects_sector(
    seg_a: (f64, f64),
    seg_b: (f64, f64),
    hinge: (f64, f64),
    closed_tip: (f64, f64),
    open_tip: (f64, f64),
    radius: f64,
) -> bool {
    let u = (
        (closed_tip.0 - hinge.0) / radius,
        (closed_tip.1 - hinge.1) / radius,
    );
    let v = (
        (open_tip.0 - hinge.0) / radius,
        (open_tip.1 - hinge.1) / radius,
    );

    // 1. 扇形内のサンプル点群への線分近接、および線分サンプル点が扇形厳密内部にあるか
    //    さらに幾何学的厳密判定として、線分を扇形の 2 本の半直線 (u>=0, v>=0) でクリッピングし、
    //    残った線分部分上の hinge への最短距離 < radius - 0.5mm をチェックする！
    let a = (seg_a.0 - hinge.0, seg_a.1 - hinge.1);
    let b = (seg_b.0 - hinge.0, seg_b.1 - hinge.1);
    let d = (b.0 - a.0, b.1 - a.1);

    // パラメータ t in [0, 1] に対して:
    // (a + t*d) . u > 0  かつ  (a + t*d) . v > 0
    let mut t_min = 0.0_f64;
    let mut t_max = 1.0_f64;

    for axis in [u, v] {
        let val_a = a.0 * axis.0 + a.1 * axis.1;
        let slope = d.0 * axis.0 + d.1 * axis.1;
        // val_a + t * slope > 0
        if slope.abs() < 1e-12 {
            if val_a <= 1e-6 {
                return false;
            }
        } else if slope > 0.0 {
            t_min = t_min.max(-val_a / slope);
        } else {
            t_max = t_max.min(-val_a / slope);
        }
    }

    if t_min >= t_max - 1e-9 {
        return false;
    }

    // 厳密に象限内部に入る区間 [t_min, t_max] の中で原点 (hinge) への最短距離の 2 乗を求める
    let dd = d.0 * d.0 + d.1 * d.1;
    let t_star = if dd > 1e-12 {
        (-(a.0 * d.0 + a.1 * d.1) / dd).clamp(t_min, t_max)
    } else {
        t_min
    };

    // 境界接触（ちょうど距離 == radius や象限境界上）を許容するため 0.5mm の内側に余裕を持たせる
    let px = a.0 + t_star * d.0;
    let py = a.1 + t_star * d.1;
    let dist_sq = px * px + py * py;
    let effective_r = (radius - 0.5).max(0.0);
    if dist_sq < effective_r * effective_r {
        // ただし t_star が端点 t_min / t_max ちょうどのときは象限境界上にいるだけなので、
        // 中間点 (t_min + t_max)/2 も見て区間内に厳密内部点があることを保証する
        let t_mid = 0.5 * (t_min + t_max);
        let mx = a.0 + t_mid * d.0;
        let my = a.1 + t_mid * d.1;
        let m_u = mx * u.0 + my * u.1;
        let m_v = mx * v.0 + my * v.1;
        if m_u > 0.5 && m_v > 0.5 {
            return true;
        }
        // t_star 自体が厳密に u > 0.5, v > 0.5 にいる場合も true
        let p_u = px * u.0 + py * u.1;
        let p_v = px * v.0 + py * v.1;
        return p_u > 0.5 && p_v > 0.5;
    }

    false
}

fn seg_crosses_f64(a1: (f64, f64), a2: (f64, f64), b1: (f64, f64), b2: (f64, f64)) -> bool {
    let cross = |p: (f64, f64), q: (f64, f64), r: (f64, f64)| -> f64 {
        (q.0 - p.0) * (r.1 - p.1) - (q.1 - p.1) * (r.0 - p.0)
    };
    let o1 = cross(a1, a2, b1);
    let o2 = cross(a1, a2, b2);
    let o3 = cross(b1, b2, a1);
    let o4 = cross(b1, b2, a2);
    ((o1 > 1e-6 && o2 < -1e-6) || (o1 < -1e-6 && o2 > 1e-6))
        && ((o3 > 1e-6 && o4 < -1e-6) || (o3 < -1e-6 && o4 > 1e-6))
}

fn point_in_poly_f64_strict(p: (f64, f64), poly: &[(f64, f64)]) -> bool {
    let mut inside = false;
    for i in 0..poly.len() {
        let a = poly[i];
        let b = poly[(i + 1) % poly.len()];
        if ((a.1 > p.1) != (b.1 > p.1)) && (p.0 < (b.0 - a.0) * (p.1 - a.1) / (b.1 - a.1) + a.0) {
            inside = !inside;
        }
    }
    inside
}

fn point_in_sector_strict(
    p: (f64, f64),
    hinge: (f64, f64),
    closed_tip: (f64, f64),
    open_tip: (f64, f64),
    radius: f64,
) -> bool {
    let u = (
        (closed_tip.0 - hinge.0) / radius,
        (closed_tip.1 - hinge.1) / radius,
    );
    let v = (
        (open_tip.0 - hinge.0) / radius,
        (open_tip.1 - hinge.1) / radius,
    );
    let rel = (p.0 - hinge.0, p.1 - hinge.1);
    let du = rel.0 * u.0 + rel.1 * u.1;
    let dv = rel.0 * v.0 + rel.1 * v.1;
    let eff_r = (radius - 0.5).max(0.0);
    du > 0.5 && dv > 0.5 && (rel.0 * rel.0 + rel.1 * rel.1) < eff_r * eff_r
}

struct SectorArgs {
    hinge: (f64, f64),
    closed_tip: (f64, f64),
    open_tip: (f64, f64),
    radius: f64,
}

/// 扇形同士（あるいは開き戸と他の扇形）の干渉を判定する。
fn sectors_interfere(s1: SectorArgs, s2: SectorArgs) -> bool {
    let edges1 = [(s1.hinge, s1.closed_tip), (s1.hinge, s1.open_tip)];
    for &(ea, eb) in &edges1 {
        if segment_intersects_sector(ea, eb, s2.hinge, s2.closed_tip, s2.open_tip, s2.radius) {
            return true;
        }
    }
    let edges2 = [(s2.hinge, s2.closed_tip), (s2.hinge, s2.open_tip)];
    for &(ea, eb) in &edges2 {
        if segment_intersects_sector(ea, eb, s1.hinge, s1.closed_tip, s1.open_tip, s1.radius) {
            return true;
        }
    }

    let arc_pts = |s: &SectorArgs| -> Vec<(f64, f64)> {
        let ux = s.closed_tip.0 - s.hinge.0;
        let uy = s.closed_tip.1 - s.hinge.1;
        let vx = s.open_tip.0 - s.hinge.0;
        let vy = s.open_tip.1 - s.hinge.1;
        let mut pts = Vec::with_capacity(18);
        pts.push(s.hinge);
        for k in 0..=16 {
            let theta = (k as f64 / 16.0) * std::f64::consts::FRAC_PI_2;
            let ct = theta.cos();
            let st = theta.sin();
            let px = ux * ct + vx * st;
            let py = uy * ct + vy * st;
            let norm = (px * px + py * py).sqrt().max(1e-9);
            pts.push((
                s.hinge.0 + px / norm * s.radius,
                s.hinge.1 + py / norm * s.radius,
            ));
        }
        pts
    };

    let p1 = arc_pts(&s1);
    let p2 = arc_pts(&s2);
    for i in 0..p1.len() {
        let a1 = p1[i];
        let a2 = p1[(i + 1) % p1.len()];
        for j in 0..p2.len() {
            let b1 = p2[j];
            let b2 = p2[(j + 1) % p2.len()];
            if seg_crosses_f64(a1, a2, b1, b2) {
                return true;
            }
        }
    }
    p1.iter()
        .skip(1)
        .any(|&pt| point_in_sector_strict(pt, s2.hinge, s2.closed_tip, s2.open_tip, s2.radius))
        || p2
            .iter()
            .skip(1)
            .any(|&pt| point_in_sector_strict(pt, s1.hinge, s1.closed_tip, s1.open_tip, s1.radius))
}

/// ドア開閉軌跡が線分（他壁）と干渉するか判定する。
pub fn door_sweep_intersects_segment(sweep: &DoorSweepGeometry, a: Point2, b: Point2) -> bool {
    let fa = (a.x.0 as f64, a.y.0 as f64);
    let fb = (b.x.0 as f64, b.y.0 as f64);
    match sweep {
        DoorSweepGeometry::Sector {
            hinge,
            closed_tip,
            open_tip,
            radius_mm,
        } => segment_intersects_sector(fa, fb, *hinge, *closed_tip, *open_tip, *radius_mm),
        DoorSweepGeometry::DoubleSector { left, right } => {
            door_sweep_intersects_segment(left, a, b) || door_sweep_intersects_segment(right, a, b)
        }
        DoorSweepGeometry::SlideBand { rect } => {
            for i in 0..4 {
                if seg_crosses_f64(fa, fb, rect[i], rect[(i + 1) % 4]) {
                    return true;
                }
            }
            let mid = (0.5 * (fa.0 + fb.0), 0.5 * (fa.1 + fb.1));
            point_in_poly_f64_strict(fa, rect)
                || point_in_poly_f64_strict(fb, rect)
                || point_in_poly_f64_strict(mid, rect)
        }
    }
}

/// ドア開閉軌跡がポリゴン領域（階段占有領域など）と干渉するか判定する。
pub fn door_sweep_intersects_polygon(sweep: &DoorSweepGeometry, polygon: &[Point2]) -> bool {
    if polygon.len() < 3 {
        return false;
    }
    for i in 0..polygon.len() {
        let a = polygon[i];
        let b = polygon[(i + 1) % polygon.len()];
        if door_sweep_intersects_segment(sweep, a, b) {
            return true;
        }
    }
    let fpoly: Vec<(f64, f64)> = polygon
        .iter()
        .map(|p| (p.x.0 as f64, p.y.0 as f64))
        .collect();
    match sweep {
        DoorSweepGeometry::Sector {
            hinge,
            closed_tip,
            open_tip,
            ..
        } => {
            let center = (
                (hinge.0 + closed_tip.0 + open_tip.0) / 3.0,
                (hinge.1 + closed_tip.1 + open_tip.1) / 3.0,
            );
            point_in_poly_f64_strict(center, &fpoly)
        }
        DoorSweepGeometry::DoubleSector { left, right } => {
            door_sweep_intersects_polygon(left, polygon)
                || door_sweep_intersects_polygon(right, polygon)
        }
        DoorSweepGeometry::SlideBand { rect } => {
            let center = ((rect[0].0 + rect[2].0) * 0.5, (rect[0].1 + rect[2].1) * 0.5);
            point_in_poly_f64_strict(center, &fpoly)
        }
    }
}

/// 2 つのドア開閉軌跡が互いに干渉するか判定する。
pub fn door_sweeps_interfere(a: &DoorSweepGeometry, b: &DoorSweepGeometry) -> bool {
    match (a, b) {
        (DoorSweepGeometry::DoubleSector { left, right }, other)
        | (other, DoorSweepGeometry::DoubleSector { left, right }) => {
            door_sweeps_interfere(left, other) || door_sweeps_interfere(right, other)
        }
        (
            DoorSweepGeometry::Sector {
                hinge: h1,
                closed_tip: c1,
                open_tip: o1,
                radius_mm: r1,
            },
            DoorSweepGeometry::Sector {
                hinge: h2,
                closed_tip: c2,
                open_tip: o2,
                radius_mm: r2,
            },
        ) => sectors_interfere(
            SectorArgs {
                hinge: *h1,
                closed_tip: *c1,
                open_tip: *o1,
                radius: *r1,
            },
            SectorArgs {
                hinge: *h2,
                closed_tip: *c2,
                open_tip: *o2,
                radius: *r2,
            },
        ),
        (
            DoorSweepGeometry::SlideBand { rect },
            DoorSweepGeometry::Sector {
                hinge,
                closed_tip,
                open_tip,
                radius_mm,
            },
        )
        | (
            DoorSweepGeometry::Sector {
                hinge,
                closed_tip,
                open_tip,
                radius_mm,
            },
            DoorSweepGeometry::SlideBand { rect },
        ) => {
            for i in 0..4 {
                if segment_intersects_sector(
                    rect[i],
                    rect[(i + 1) % 4],
                    *hinge,
                    *closed_tip,
                    *open_tip,
                    *radius_mm,
                ) {
                    return true;
                }
            }
            let center = (
                (hinge.0 + closed_tip.0 + open_tip.0) / 3.0,
                (hinge.1 + closed_tip.1 + open_tip.1) / 3.0,
            );
            point_in_poly_f64_strict(center, rect)
        }
        (DoorSweepGeometry::SlideBand { rect: r1 }, DoorSweepGeometry::SlideBand { rect: r2 }) => {
            for i in 0..4 {
                for j in 0..4 {
                    if seg_crosses_f64(r1[i], r1[(i + 1) % 4], r2[j], r2[(j + 1) % 4]) {
                        return true;
                    }
                }
            }
            let c1 = ((r1[0].0 + r1[2].0) * 0.5, (r1[0].1 + r1[2].1) * 0.5);
            let c2 = ((r2[0].0 + r2[2].0) * 0.5, (r2[0].1 + r2[2].1) * 0.5);
            point_in_poly_f64_strict(c1, r2) || point_in_poly_f64_strict(c2, r1)
        }
    }
}
