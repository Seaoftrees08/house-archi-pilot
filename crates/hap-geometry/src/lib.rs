use hap_model::{Mm, Point2};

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

/// 2 線分が「端点の接触のみ」を除いて交差（または共線で内部重複）しているか判定する。
pub fn segments_intersect_proper(a1: Point2, a2: Point2, b1: Point2, b2: Point2) -> bool {
    if !aabb_overlaps(a1, a2, b1, b2) {
        return false;
    }
    let o1 = orient2d(a1, a2, b1);
    let o2 = orient2d(a1, a2, b2);
    let o3 = orient2d(b1, b2, a1);
    let o4 = orient2d(b1, b2, a2);

    // 厳密交差（両線分が互いの直線の両側を横切る）
    if ((o1 > 0 && o2 < 0) || (o1 < 0 && o2 > 0)) && ((o3 > 0 && o4 < 0) || (o3 < 0 && o4 > 0)) {
        return true;
    }

    // 共線上で長さが正の区間重複がある場合（端点のみの接触は false）
    if o1 == 0 && o2 == 0 && o3 == 0 && o4 == 0 {
        return collinear_segments_overlap_positive(a1, a2, b1, b2);
    }

    // 一方の端点が他方の線分の厳密内部（端点以外）に刺さるケース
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

    // ゼロ長辺の禁止
    for i in 0..n {
        if polygon[i] == polygon[(i + 1) % n] {
            return false;
        }
    }

    // 隣接辺同士の折り返し重複チェック・非隣接辺同士の交差/接触チェック
    for i in 0..n {
        let a1 = polygon[i];
        let a2 = polygon[(i + 1) % n];
        for j in (i + 1)..n {
            let b1 = polygon[j];
            let b2 = polygon[(j + 1) % n];

            let is_adjacent = (i + 1) % n == j || (j + 1) % n == i;
            if is_adjacent {
                // 隣接辺は共有頂点のみで接するべきで、共線折り返し重なりを禁止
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
    // 境界上判定を先に行う
    for i in 0..polygon.len() {
        let a = polygon[i];
        let b = polygon[(i + 1) % polygon.len()];
        if point_on_segment(p, a, b) {
            return true;
        }
    }
    point_in_polygon_ray_cast(p.x.as_i128(), p.y.as_i128(), polygon, 1)
}

/// 点がポリゴンの厳密な内部（境界上を除く）にあるか判定する。
pub fn point_in_polygon_strict(p: Point2, polygon: &[Point2]) -> bool {
    if polygon.len() < 3 {
        return false;
    }
    for i in 0..polygon.len() {
        let a = polygon[i];
        let b = polygon[(i + 1) % polygon.len()];
        if point_on_segment(p, a, b) {
            return false;
        }
    }
    point_in_polygon_ray_cast(p.x.as_i128(), p.y.as_i128(), polygon, 1)
}

/// スケール係数 `scale`（1 または 2）で座標を整数倍した上で点 `(px, py)` の Ray Casting 内包判定を行う。
fn point_in_polygon_ray_cast(px: i128, py: i128, polygon: &[Point2], scale: i128) -> bool {
    let mut inside = false;
    let n = polygon.len();
    for i in 0..n {
        let ax = polygon[i].x.as_i128() * scale;
        let ay = polygon[i].y.as_i128() * scale;
        let bx = polygon[(i + 1) % n].x.as_i128() * scale;
        let by = polygon[(i + 1) % n].y.as_i128() * scale;

        // 半開区間 [min_y, max_y) による +X 方向レイ交差判定（除算なしの i128 比較）
        let crosses_y = (ay > py) != (by > py);
        if crosses_y {
            let dy = by - ay;
            let lhs = (px - ax) * dy;
            let rhs = (bx - ax) * (py - ay);
            // dy > 0 なら x_intersect > px <=> lhs < rhs、dy < 0 なら逆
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

/// `outer` ポリゴンが `inner` ポリゴン（境界接触許容）を完全に内包しているか判定する。
pub fn polygon_contains_polygon(outer: &[Point2], inner: &[Point2]) -> bool {
    if !is_valid_simple_polygon(outer) || !is_valid_simple_polygon(inner) {
        return false;
    }

    // 1. inner の全頂点および全辺の中点（2倍整数座標）が outer の境界含む内部にあること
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

    // 2. inner の辺と outer の辺が厳密交差しないこと（辺の中途で外へ出るのを防ぐ）
    for i in 0..inner.len() {
        let a1 = inner[i];
        let a2 = inner[(i + 1) % inner.len()];
        for j in 0..outer.len() {
            let b1 = outer[j];
            let b2 = outer[(j + 1) % outer.len()];

            let o1 = orient2d(a1, a2, b1);
            let o2 = orient2d(a1, a2, b2);
            let o3 = orient2d(b1, b2, a1);
            let o4 = orient2d(b1, b2, a2);

            if ((o1 > 0 && o2 < 0) || (o1 < 0 && o2 > 0))
                && ((o3 > 0 && o4 < 0) || (o3 < 0 && o4 > 0))
            {
                return false;
            }
        }
    }

    true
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
