pub mod area;
pub mod fixture;
pub mod furniture;
pub mod opening;
pub mod stair;

pub use area::{
    BalconyLegalInfo, BuildingLegalAreaSummary, FloorLegalAreaBreakdown, OuterDimensionLine,
    analyze_balcony_legal, compute_building_legal_areas, compute_floor_legal_areas,
    compute_floor_outer_dimensions, polygon_overlap_area_m2,
};
pub use fixture::{
    FixtureGeometry, FixturePreset, compute_default_room_fixtures, compute_fixture_polygons,
    deterministic_auto_fixture_id, fixture_local_to_world, standard_fixture_presets,
};
pub use furniture::{FurnitureGuide, compute_floor_furniture_guides};
pub use opening::{
    classify_opening_semantic_role, opening_endpoints, opening_exterior_normal_x1000,
};
pub use stair::{
    STAIR_HALF_DIVIDER_MM, Segment2, StairGeometry2D, StairTreadLine, compute_stair_geometry,
    recommended_stair_dimensions, resolve_stair_sides, stair_corner_consumed_treads,
};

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

/// オーバーフロー安全に符号なし 2 倍面積（単位: `mm²`）を算出する。
pub fn checked_abs_double_area(polygon: &[Point2]) -> Option<i128> {
    if polygon.len() < 3 {
        return Some(0);
    }
    let mut sum: i128 = 0;
    for i in 0..polygon.len() {
        let p0 = polygon[i];
        let p1 = polygon[(i + 1) % polygon.len()];
        let term1 = p0.x.as_i128().checked_mul(p1.y.as_i128())?;
        let term2 = p1.x.as_i128().checked_mul(p0.y.as_i128())?;
        let diff = term1.checked_sub(term2)?;
        sum = sum.checked_add(diff)?;
    }
    sum.checked_abs()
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
    let min_x = a.x.as_i128().min(b.x.as_i128());
    let max_x = a.x.as_i128().max(b.x.as_i128());
    let min_y = a.y.as_i128().min(b.y.as_i128());
    let max_y = a.y.as_i128().max(b.y.as_i128());
    let px = p.x.as_i128();
    let py = p.y.as_i128();
    if px < min_x || px > max_x || py < min_y || py > max_y {
        return false;
    }
    orient2d(a, b, p) == 0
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

/// 単純ポリゴンを耳切り法で完全三角分割し、すべての三角形を返す。
pub fn triangulate_ear_clipping(polygon: &[Point2]) -> Vec<[Point2; 3]> {
    let n = polygon.len();
    if n < 3 {
        return Vec::new();
    }
    let ccw = signed_double_area(polygon) > 0;
    let mut verts: Vec<Point2> = polygon.to_vec();
    if !ccw {
        verts.reverse();
    }
    let mut tris = Vec::with_capacity(n - 2);
    let mut guard = 0;

    while verts.len() > 3 && guard < n {
        guard += 1;
        let m = verts.len();
        let mut clipped = false;
        for i in 0..m {
            let prev = verts[(i + m - 1) % m];
            let curr = verts[i];
            let next = verts[(i + 1) % m];
            if orient2d(prev, curr, next) <= 0 {
                continue;
            }
            let tri = [prev, curr, next];
            let mut has_inside = false;
            for (k, &v) in verts.iter().enumerate() {
                if k == (i + m - 1) % m || k == i || k == (i + 1) % m {
                    continue;
                }
                if point_in_polygon_inclusive(v, &tri) {
                    has_inside = true;
                    break;
                }
            }
            if !has_inside {
                tris.push(tri);
                verts.remove(i);
                clipped = true;
                break;
            }
        }
        if !clipped {
            break;
        }
    }
    if verts.len() == 3 {
        tris.push([verts[0], verts[1], verts[2]]);
    }
    tris
}

/// 辺 `(a1, a2)` 上に載る点列 `split_candidates`（端点除く）を `a1` からの投影順に並べて分割点列を返す。
fn subdivide_edge_by_points(a1: Point2, a2: Point2, split_candidates: &[Point2]) -> Vec<Point2> {
    let dx = a2.x.as_i128() - a1.x.as_i128();
    let dy = a2.y.as_i128() - a1.y.as_i128();
    let mut inner_pts: Vec<(i128, Point2)> = Vec::new();
    for &p in split_candidates {
        if p != a1 && p != a2 && point_on_segment(p, a1, a2) {
            let proj =
                (p.x.as_i128() - a1.x.as_i128()) * dx + (p.y.as_i128() - a1.y.as_i128()) * dy;
            inner_pts.push((proj, p));
        }
    }
    inner_pts.sort_by_key(|(proj, _)| *proj);
    inner_pts.dedup_by_key(|(_, p)| *p);

    let mut pts = Vec::with_capacity(inner_pts.len() + 2);
    pts.push(a1);
    for (_, p) in inner_pts {
        pts.push(p);
    }
    pts.push(a2);
    pts
}

/// `outer` ポリゴンが `inner` ポリゴン（境界接触許容）を完全に内包しているか判定する。
pub fn polygon_contains_polygon(outer: &[Point2], inner: &[Point2]) -> bool {
    if !is_valid_simple_polygon(outer) || !is_valid_simple_polygon(inner) {
        return false;
    }

    // 1. outer の頂点が inner の厳密内部にあれば、outer の穴/切り欠きが inner 内部に入っているため不可
    for &ov in outer {
        if point_in_polygon_strict(ov, inner) {
            return false;
        }
    }

    // 2. inner の各辺を outer の辺上頂点で分割し、すべての端点・部分線分中点が outer 内にあること
    for i in 0..inner.len() {
        let a1 = inner[i];
        let a2 = inner[(i + 1) % inner.len()];
        if !point_in_polygon_inclusive(a1, outer) {
            return false;
        }
        let sub_pts = subdivide_edge_by_points(a1, a2, outer);
        for seg in sub_pts.windows(2) {
            let mx2 = seg[0].x.as_i128() + seg[1].x.as_i128();
            let my2 = seg[0].y.as_i128() + seg[1].y.as_i128();
            if !point_in_polygon_inclusive_scaled(mx2, my2, outer, 2) {
                return false;
            }
        }
    }

    // 3. inner の辺と outer の辺が厳密交差しないこと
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

    // 4. inner のすべての耳三角形の重心（3倍整数座標）が outer の inclusive 内部にあること
    for [t0, t1, t2] in triangulate_ear_clipping(inner) {
        let gx3 = t0.x.as_i128() + t1.x.as_i128() + t2.x.as_i128();
        let gy3 = t0.y.as_i128() + t1.y.as_i128() + t2.y.as_i128();
        if !point_in_polygon_inclusive_scaled(gx3, gy3, outer, 3) {
            return false;
        }
    }

    true
}

pub(crate) fn convex_area_f64(poly: &[(f64, f64)]) -> f64 {
    if poly.len() < 3 {
        return 0.0;
    }
    let mut sum = 0.0_f64;
    for i in 0..poly.len() {
        let a = poly[i];
        let b = poly[(i + 1) % poly.len()];
        sum += a.0 * b.1 - b.0 * a.1;
    }
    0.5 * sum.abs()
}

pub(crate) fn clip_convex_by_halfplane(
    poly: &[(f64, f64)],
    a: (f64, f64),
    b: (f64, f64),
    keep_left: bool,
) -> Vec<(f64, f64)> {
    if poly.len() < 3 {
        return Vec::new();
    }
    let side = |p: (f64, f64)| -> f64 { (b.0 - a.0) * (p.1 - a.1) - (b.1 - a.1) * (p.0 - a.0) };
    let is_in = |s: f64| -> bool { if keep_left { s >= -1e-9 } else { s <= 1e-9 } };

    let mut out = Vec::with_capacity(poly.len() + 1);
    for i in 0..poly.len() {
        let p1 = poly[i];
        let p2 = poly[(i + 1) % poly.len()];
        let s1 = side(p1);
        let s2 = side(p2);
        let in1 = is_in(s1);
        let in2 = is_in(s2);

        if in1 && in2 {
            out.push(p2);
        } else if in1 && !in2 {
            let denom = s1 - s2;
            if denom.abs() > 1e-12 {
                let t = (s1 / denom).clamp(0.0, 1.0);
                out.push((p1.0 + t * (p2.0 - p1.0), p1.1 + t * (p2.1 - p1.1)));
            }
        } else if !in1 && in2 {
            let denom = s1 - s2;
            if denom.abs() > 1e-12 {
                let t = (s1 / denom).clamp(0.0, 1.0);
                out.push((p1.0 + t * (p2.0 - p1.0), p1.1 + t * (p2.1 - p1.1)));
            }
            out.push(p2);
        }
    }

    if convex_area_f64(&out) <= 1e-3 {
        Vec::new()
    } else {
        out
    }
}

/// 凸多角形 `poly` から CCW 三角形 `tri` を減算し、残余の凸多角形群を返す。
pub(crate) fn subtract_ccw_triangle(
    poly: Vec<(f64, f64)>,
    tri: [(f64, f64); 3],
) -> Vec<Vec<(f64, f64)>> {
    let mut remnants = Vec::new();
    let mut current = poly;
    for i in 0..3 {
        if current.is_empty() {
            break;
        }
        let a = tri[i];
        let b = tri[(i + 1) % 3];
        let outside = clip_convex_by_halfplane(&current, a, b, false);
        if !outside.is_empty() {
            remnants.push(outside);
        }
        current = clip_convex_by_halfplane(&current, a, b, true);
    }
    remnants
}

/// 対象ポリゴン `target` が複数ポリゴンの和集合 `covers` に完全に被覆されているか判定する。
pub fn polygon_covered_by_union(target: &[Point2], covers: &[&[Point2]]) -> bool {
    if !is_valid_simple_polygon(target) {
        return false;
    }
    let valid_covers: Vec<&[Point2]> = covers
        .iter()
        .copied()
        .filter(|c| is_valid_simple_polygon(c))
        .collect();
    if valid_covers.is_empty() {
        return false;
    }
    if valid_covers
        .iter()
        .any(|c| polygon_contains_polygon(c, target))
    {
        return true;
    }

    let mut remaining: Vec<Vec<(f64, f64)>> = triangulate_ear_clipping(target)
        .into_iter()
        .map(|[t0, t1, t2]| {
            vec![
                (t0.x.0 as f64, t0.y.0 as f64),
                (t1.x.0 as f64, t1.y.0 as f64),
                (t2.x.0 as f64, t2.y.0 as f64),
            ]
        })
        .collect();

    for cover in valid_covers {
        for [c0, c1, c2] in triangulate_ear_clipping(cover) {
            let tri = [
                (c0.x.0 as f64, c0.y.0 as f64),
                (c1.x.0 as f64, c1.y.0 as f64),
                (c2.x.0 as f64, c2.y.0 as f64),
            ];
            let mut next_remaining = Vec::with_capacity(remaining.len());
            for piece in remaining {
                next_remaining.extend(subtract_ccw_triangle(piece, tri));
            }
            remaining = next_remaining;
            if remaining.is_empty() {
                return true;
            }
        }
    }

    let uncovered_area: f64 = remaining.iter().map(|p| convex_area_f64(p)).sum();
    uncovered_area <= 1e-3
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

    // 2. 各辺を相手頂点で細分化したすべての端点・部分線分中点が相手の厳密内部にあるか
    for i in 0..a.len() {
        let a1 = a[i];
        let a2 = a[(i + 1) % a.len()];
        if point_in_polygon_strict(a1, b) {
            return true;
        }
        let sub = subdivide_edge_by_points(a1, a2, b);
        for seg in sub.windows(2) {
            let mx2 = seg[0].x.as_i128() + seg[1].x.as_i128();
            let my2 = seg[0].y.as_i128() + seg[1].y.as_i128();
            if point_in_polygon_strict_scaled(mx2, my2, b, 2) {
                return true;
            }
        }
    }
    for i in 0..b.len() {
        let b1 = b[i];
        let b2 = b[(i + 1) % b.len()];
        if point_in_polygon_strict(b1, a) {
            return true;
        }
        let sub = subdivide_edge_by_points(b1, b2, a);
        for seg in sub.windows(2) {
            let mx2 = seg[0].x.as_i128() + seg[1].x.as_i128();
            let my2 = seg[0].y.as_i128() + seg[1].y.as_i128();
            if point_in_polygon_strict_scaled(mx2, my2, a, 2) {
                return true;
            }
        }
    }

    // 3. すべての耳三角形の重心（3倍整数座標）のいずれかが相手ポリゴンの厳密内部にあれば重複
    for [t0, t1, t2] in triangulate_ear_clipping(a) {
        let gx3 = t0.x.as_i128() + t1.x.as_i128() + t2.x.as_i128();
        let gy3 = t0.y.as_i128() + t1.y.as_i128() + t2.y.as_i128();
        if point_in_polygon_strict_scaled(gx3, gy3, b, 3) {
            return true;
        }
    }
    for [t0, t1, t2] in triangulate_ear_clipping(b) {
        let gx3 = t0.x.as_i128() + t1.x.as_i128() + t2.x.as_i128();
        let gy3 = t0.y.as_i128() + t1.y.as_i128() + t2.y.as_i128();
        if point_in_polygon_strict_scaled(gx3, gy3, a, 3) {
            return true;
        }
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
    cross.saturating_mul(cross) <= tol_sq.saturating_mul(ab_len_sq)
}

/// 2 つの壁線分が許容誤差 `tolerance` 以内で単一壁同士として位置整合しているか判定する。
pub fn wall_segments_aligned_within_tolerance(
    a1: Point2,
    a2: Point2,
    b1: Point2,
    b2: Point2,
    tolerance: Mm,
) -> bool {
    point_within_segment_tolerance(a1, b1, b2, tolerance)
        && point_within_segment_tolerance(a2, b1, b2, tolerance)
}

/// 上階壁 `(u1, u2)` が、許容誤差 `tolerance` 以内に位置する下階壁群 `lower_walls` の射影区間和集合で完全に被覆されるか判定する。
pub fn wall_segments_covered_within_tolerance(
    u1: Point2,
    u2: Point2,
    lower_walls: &[(Point2, Point2)],
    tolerance: Mm,
) -> bool {
    if tolerance.0 < 0 {
        return false;
    }
    let ux = (u2.x.0 - u1.x.0) as f64;
    let uy = (u2.y.0 - u1.y.0) as f64;
    let u_len = (ux * ux + uy * uy).sqrt();
    if u_len <= 0.0 {
        return false;
    }
    let dir = (ux / u_len, uy / u_len);
    let tol = tolerance.0 as f64;

    let mut intervals: Vec<(f64, f64)> = Vec::new();
    for &(w1, w2) in lower_walls {
        let wx = (w2.x.0 - w1.x.0) as f64;
        let wy = (w2.y.0 - w1.y.0) as f64;
        let w_len = (wx * wx + wy * wy).sqrt();
        if w_len <= 0.0 {
            continue;
        }
        // 下階壁が上階壁と平行か（直交成分が微小、sin(theta) <= 1e-4）
        let cross_unit = ((dir.0 * wy - dir.1 * wx) / w_len).abs();
        if cross_unit > 1e-4 {
            continue;
        }
        // W の端点の U 直線への垂直距離が tol 以下であること
        let rel1 = ((w1.x.0 - u1.x.0) as f64, (w1.y.0 - u1.y.0) as f64);
        let rel2 = ((w2.x.0 - u1.x.0) as f64, (w2.y.0 - u1.y.0) as f64);
        let perp1 = (dir.0 * rel1.1 - dir.1 * rel1.0).abs();
        let perp2 = (dir.0 * rel2.1 - dir.1 * rel2.0).abs();
        if perp1 > tol + 1e-6 || perp2 > tol + 1e-6 {
            continue;
        }

        let s1 = rel1.0 * dir.0 + rel1.1 * dir.1;
        let s2 = rel2.0 * dir.0 + rel2.1 * dir.1;
        let lo = s1.min(s2).max(0.0);
        let hi = s1.max(s2).min(u_len);
        if hi > lo + 1e-6 {
            intervals.push((lo, hi));
        }
    }

    if intervals.is_empty() {
        return false;
    }
    intervals.sort_by(|a, b| a.0.total_cmp(&b.0));

    let mut covered_end = 0.0_f64;
    for (lo, hi) in intervals {
        if lo > covered_end + 1e-4 {
            return false;
        }
        if hi > covered_end {
            covered_end = hi;
        }
    }
    covered_end >= u_len - 1e-4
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
    /// 引き戸のスライド帯矩形（4 頂点: 原点 p0, 幅方向 p1, 対角 p2, 奥行き方向 p3）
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

/// 建具から平面上の開閉軌跡ジオメトリを生成する（窓または `width <= 0` は `None`）。
pub fn door_sweep_geometry(wall: &Wall, opening: &Opening) -> Option<DoorSweepGeometry> {
    if opening.width.0 <= 0 {
        return None;
    }
    let ((ux, uy), _) = wall_unit_vectors(wall)?;
    let sx = wall.start.x.0 as f64;
    let sy = wall.start.y.0 as f64;
    let off = opening.offset_from_start.0 as f64;
    let w = opening.width.0 as f64;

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
            let clearance = (wall.thickness.0.max(0) as f64) * 0.5 + 30.0;
            let p2 = (p1.0 + nx * clearance, p1.1 + ny * clearance);
            let p3 = (p0.0 + nx * clearance, p0.1 + ny * clearance);
            Some(DoorSweepGeometry::SlideBand {
                rect: [p0, p1, p2, p3],
            })
        }
    }
}

/// 線分が 90° 扇形の「厳密内部」（境界接触除く）と交差するか単一点 `t_star` で厳密判定する。
fn segment_intersects_sector(
    seg_a: (f64, f64),
    seg_b: (f64, f64),
    hinge: (f64, f64),
    closed_tip: (f64, f64),
    open_tip: (f64, f64),
    radius: f64,
) -> bool {
    if radius <= 0.0 {
        return false;
    }
    const EPS: f64 = 1e-6;
    let u = (
        (closed_tip.0 - hinge.0) / radius,
        (closed_tip.1 - hinge.1) / radius,
    );
    let v = (
        (open_tip.0 - hinge.0) / radius,
        (open_tip.1 - hinge.1) / radius,
    );

    let a = (seg_a.0 - hinge.0, seg_a.1 - hinge.1);
    let b = (seg_b.0 - hinge.0, seg_b.1 - hinge.1);
    let d = (b.0 - a.0, b.1 - a.1);

    let mut t_min = 0.0_f64;
    let mut t_max = 1.0_f64;

    // 象限の厳密内部 (dot(p, u) >= EPS && dot(p, v) >= EPS) で線分をクリッピング
    for axis in [u, v] {
        let val_a = a.0 * axis.0 + a.1 * axis.1;
        let slope = d.0 * axis.0 + d.1 * axis.1;
        // val_a + t * slope >= EPS
        if slope.abs() < 1e-12 {
            if val_a < EPS {
                return false;
            }
        } else if slope > 0.0 {
            t_min = t_min.max((EPS - val_a) / slope);
        } else {
            t_max = t_max.min((EPS - val_a) / slope);
        }
    }

    if t_min > t_max {
        return false;
    }

    let dd = d.0 * d.0 + d.1 * d.1;
    let t_star = if dd > 1e-12 {
        (-(a.0 * d.0 + a.1 * d.1) / dd).clamp(t_min, t_max)
    } else {
        t_min
    };

    let px = a.0 + t_star * d.0;
    let py = a.1 + t_star * d.1;
    let p_u = px * u.0 + py * u.1;
    let p_v = px * v.0 + py * v.1;
    let effective_r = (radius - EPS).max(0.0);

    p_u >= 0.5 * EPS && p_v >= 0.5 * EPS && (px * px + py * py) < effective_r * effective_r
}

/// 矩形 `rect = [p0, p1, p2, p3]` の開矩形内部と線分 `(seg_a, seg_b)` が交差するか Liang-Barsky 法で厳密判定する。
fn segment_intersects_rect_open(
    seg_a: (f64, f64),
    seg_b: (f64, f64),
    rect: &[(f64, f64); 4],
) -> bool {
    let p0 = rect[0];
    let e1 = (rect[1].0 - p0.0, rect[1].1 - p0.1);
    let e2 = (rect[3].0 - p0.0, rect[3].1 - p0.1);
    let w = (e1.0 * e1.0 + e1.1 * e1.1).sqrt();
    let h = (e2.0 * e2.0 + e2.1 * e2.1).sqrt();
    if w <= 1e-9 || h <= 1e-9 {
        return false;
    }
    let ux = (e1.0 / w, e1.1 / w);
    let uy = (e2.0 / h, e2.1 / h);

    let to_local = |p: (f64, f64)| -> (f64, f64) {
        let rx = p.0 - p0.0;
        let ry = p.1 - p0.1;
        (rx * ux.0 + ry * ux.1, rx * uy.0 + ry * uy.1)
    };
    let la = to_local(seg_a);
    let lb = to_local(seg_b);
    let dx = lb.0 - la.0;
    let dy = lb.1 - la.1;

    const EPS: f64 = 1e-6;
    let mut t_min = 0.0_f64;
    let mut t_max = 1.0_f64;

    // 開矩形 [EPS, w - EPS] x [EPS, h - EPS] との Liang-Barsky クリッピング
    let constraints = [
        (-dx, la.0 - EPS),
        (dx, (w - EPS) - la.0),
        (-dy, la.1 - EPS),
        (dy, (h - EPS) - la.1),
    ];
    for (p, q) in constraints {
        if p.abs() < 1e-12 {
            if q < 0.0 {
                return false;
            }
        } else {
            let r = q / p;
            if p < 0.0 {
                if r > t_max {
                    return false;
                }
                if r > t_min {
                    t_min = r;
                }
            } else {
                if r < t_min {
                    return false;
                }
                if r < t_max {
                    t_max = r;
                }
            }
        }
    }

    t_min <= t_max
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

fn point_on_seg_f64(p: (f64, f64), a: (f64, f64), b: (f64, f64)) -> bool {
    let abx = b.0 - a.0;
    let aby = b.1 - a.1;
    let apx = p.0 - a.0;
    let apy = p.1 - a.1;
    let len = (abx * abx + aby * aby).sqrt();
    if len <= 1e-9 {
        return (apx * apx + apy * apy).sqrt() <= 1e-6;
    }
    let perp = (abx * apy - aby * apx).abs() / len;
    if perp > 1e-6 {
        return false;
    }
    let dot = abx * apx + aby * apy;
    dot >= -1e-6 * len && dot <= len * len + 1e-6 * len
}

fn point_in_poly_f64_strict(p: (f64, f64), poly: &[(f64, f64)]) -> bool {
    for i in 0..poly.len() {
        if point_on_seg_f64(p, poly[i], poly[(i + 1) % poly.len()]) {
            return false;
        }
    }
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
    if radius <= 0.0 {
        return false;
    }
    const EPS: f64 = 1e-6;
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
    let eff_r = (radius - EPS).max(0.0);
    du > EPS && dv > EPS && (rel.0 * rel.0 + rel.1 * rel.1) < eff_r * eff_r
}

struct SectorArgs {
    hinge: (f64, f64),
    closed_tip: (f64, f64),
    open_tip: (f64, f64),
    radius: f64,
}

/// 扇形同士の干渉を 2 円の解析的交点および境界線分クリッピングにより厳密判定する。
fn sectors_interfere(s1: SectorArgs, s2: SectorArgs) -> bool {
    if s1.radius <= 0.0 || s2.radius <= 0.0 {
        return false;
    }

    // 1. 扇形の直線境界（hinge->closed_tip, hinge->open_tip）が相手扇形と交差するか
    for &(ea, eb) in &[(s1.hinge, s1.closed_tip), (s1.hinge, s1.open_tip)] {
        if segment_intersects_sector(ea, eb, s2.hinge, s2.closed_tip, s2.open_tip, s2.radius) {
            return true;
        }
    }
    for &(ea, eb) in &[(s2.hinge, s2.closed_tip), (s2.hinge, s2.open_tip)] {
        if segment_intersects_sector(ea, eb, s1.hinge, s1.closed_tip, s1.open_tip, s1.radius) {
            return true;
        }
    }

    // 2. 各扇形の円弧上代表点（閉先端・中央45度点・開先端）が相手扇形の厳密内部にあるか
    let arc_mid = |s: &SectorArgs| -> (f64, f64) {
        let u = (
            (s.closed_tip.0 - s.hinge.0) / s.radius,
            (s.closed_tip.1 - s.hinge.1) / s.radius,
        );
        let v = (
            (s.open_tip.0 - s.hinge.0) / s.radius,
            (s.open_tip.1 - s.hinge.1) / s.radius,
        );
        let diag = (u.0 + v.0, u.1 + v.1);
        let norm = (diag.0 * diag.0 + diag.1 * diag.1).sqrt().max(1e-12);
        (
            s.hinge.0 + diag.0 / norm * s.radius,
            s.hinge.1 + diag.1 / norm * s.radius,
        )
    };
    let mid1 = arc_mid(&s1);
    let mid2 = arc_mid(&s2);
    if point_in_sector_strict(mid1, s2.hinge, s2.closed_tip, s2.open_tip, s2.radius)
        || point_in_sector_strict(mid2, s1.hinge, s1.closed_tip, s1.open_tip, s1.radius)
    {
        return true;
    }

    // 3. 2 円の解析的交点を求め、両扇形の象限厳密内部にあれば円弧同士の重複あり
    let dx = s2.hinge.0 - s1.hinge.0;
    let dy = s2.hinge.1 - s1.hinge.1;
    let d_sq = dx * dx + dy * dy;
    let d = d_sq.sqrt();
    if d >= s1.radius + s2.radius - 1e-6 || d <= (s1.radius - s2.radius).abs() + 1e-6 || d <= 1e-9 {
        // 同心または外接・内包のケース: 重心点で内包を確認
        let c1 = (
            (s1.hinge.0 + s1.closed_tip.0 + s1.open_tip.0) / 3.0,
            (s1.hinge.1 + s1.closed_tip.1 + s1.open_tip.1) / 3.0,
        );
        let c2 = (
            (s2.hinge.0 + s2.closed_tip.0 + s2.open_tip.0) / 3.0,
            (s2.hinge.1 + s2.closed_tip.1 + s2.open_tip.1) / 3.0,
        );
        return point_in_sector_strict(c1, s2.hinge, s2.closed_tip, s2.open_tip, s2.radius)
            || point_in_sector_strict(c2, s1.hinge, s1.closed_tip, s1.open_tip, s1.radius);
    }

    let a = (s1.radius * s1.radius - s2.radius * s2.radius + d_sq) / (2.0 * d);
    let h_sq = (s1.radius * s1.radius - a * a).max(0.0);
    let h = h_sq.sqrt();
    let px = s1.hinge.0 + a * dx / d;
    let py = s1.hinge.1 + a * dy / d;
    let rx = -dy * (h / d);
    let ry = dx * (h / d);

    let p_plus = (px + rx, py + ry);
    let p_minus = (px - rx, py - ry);

    let in_quadrant_strict = |p: (f64, f64), s: &SectorArgs| -> bool {
        let u = (
            (s.closed_tip.0 - s.hinge.0) / s.radius,
            (s.closed_tip.1 - s.hinge.1) / s.radius,
        );
        let v = (
            (s.open_tip.0 - s.hinge.0) / s.radius,
            (s.open_tip.1 - s.hinge.1) / s.radius,
        );
        let rel = (p.0 - s.hinge.0, p.1 - s.hinge.1);
        (rel.0 * u.0 + rel.1 * u.1) > 1e-6 && (rel.0 * v.0 + rel.1 * v.1) > 1e-6
    };

    // 2交点 p_plus, p_minus のうち、両方の扇形の象限内にあるものがあれば円弧が交差
    // （厳密接点は d >= r1+r2-1e-6 で既に除外済みなので、交差時は必ず有限面積で重なる）
    if (in_quadrant_strict(p_plus, &s1) && in_quadrant_strict(p_plus, &s2))
        || (in_quadrant_strict(p_minus, &s1) && in_quadrant_strict(p_minus, &s2))
    {
        return true;
    }

    // 円弧交点間の微小弧が象限内に含まれる場合も考慮し、2交点の中点方向も確認
    let arc_mid_between = (0.5 * (p_plus.0 + p_minus.0), 0.5 * (p_plus.1 + p_minus.1));
    point_in_sector_strict(
        arc_mid_between,
        s1.hinge,
        s1.closed_tip,
        s1.open_tip,
        s1.radius,
    ) && point_in_sector_strict(
        arc_mid_between,
        s2.hinge,
        s2.closed_tip,
        s2.open_tip,
        s2.radius,
    )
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
        DoorSweepGeometry::SlideBand { rect } => segment_intersects_rect_open(fa, fb, rect),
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
                if segment_intersects_rect_open(r1[i], r1[(i + 1) % 4], r2) {
                    return true;
                }
                if segment_intersects_rect_open(r2[i], r2[(i + 1) % 4], r1) {
                    return true;
                }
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
