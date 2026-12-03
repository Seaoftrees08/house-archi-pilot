use hap_geometry::{
    abs_double_area, checked_abs_double_area, door_sweep_geometry, door_sweep_intersects_segment,
    door_sweeps_interfere, is_valid_simple_polygon, point_in_polygon_inclusive,
    point_in_polygon_strict, polygon_area_m2, polygon_contains_polygon, polygon_covered_by_union,
    polygons_overlap_positive_area, rotate_90_cw, segments_intersect_proper, translate_polygon,
    triangulate_ear_clipping,
};
use hap_model::{
    Mm, Opening, OpeningId, OpeningKind, Point2, SwingDirection, SwingSide, Wall, WallId, WallRole,
};

#[test]
fn t_g01_shoelace_rectangle_lshape_trapezoid_and_large_coords() {
    let rect = vec![
        Point2::new(0, 0),
        Point2::new(9_100, 0),
        Point2::new(9_100, 5_460),
        Point2::new(0, 5_460),
    ];
    assert!(is_valid_simple_polygon(&rect));
    assert_eq!(abs_double_area(&rect), 9_100 * 5_460 * 2);
    assert!((polygon_area_m2(&rect) - 49.686).abs() < 1e-12);

    let l_shape = vec![
        Point2::new(0, 0),
        Point2::new(10_000, 0),
        Point2::new(10_000, 6_000),
        Point2::new(6_000, 6_000),
        Point2::new(6_000, 10_000),
        Point2::new(0, 10_000),
    ];
    assert!(is_valid_simple_polygon(&l_shape));
    assert!((polygon_area_m2(&l_shape) - 84.0).abs() < 1e-12);

    let trapezoid = vec![
        Point2::new(0, 0),
        Point2::new(8_000, 0),
        Point2::new(6_000, 5_000),
        Point2::new(2_000, 5_000),
    ];
    assert!(is_valid_simple_polygon(&trapezoid));
    assert!((polygon_area_m2(&trapezoid) - 30.0).abs() < 1e-12);

    let large = vec![
        Point2::new(0, 0),
        Point2::new(100_000, 0),
        Point2::new(100_000, 100_000),
        Point2::new(0, 100_000),
    ];
    assert_eq!(abs_double_area(&large), 20_000_000_000_i128);
    assert!((polygon_area_m2(&large) - 10_000.0).abs() < 1e-12);

    // 極端座標で checked_abs_double_area がオーバーフロー時に None を返すこと
    let overflow_poly = vec![
        Point2::new(i64::MIN, i64::MIN),
        Point2::new(i64::MAX, i64::MIN),
        Point2::new(i64::MAX, i64::MAX),
        Point2::new(i64::MIN, i64::MAX),
    ];
    assert!(checked_abs_double_area(&overflow_poly).is_none());
}

#[test]
fn polygon_invariance_under_translation_and_90deg_rotation() {
    let base = vec![
        Point2::new(0, 0),
        Point2::new(9_100, 0),
        Point2::new(9_100, 3_640),
        Point2::new(4_550, 3_640),
        Point2::new(4_550, 7_280),
        Point2::new(0, 7_280),
    ];
    let base_area = abs_double_area(&base);

    for (dx, dy) in [(0, 0), (12_345, -67_890), (-100_000, 100_000)] {
        let moved = translate_polygon(&base, Mm(dx), Mm(dy));
        assert_eq!(abs_double_area(&moved), base_area);
        let rotated = rotate_90_cw(&moved);
        assert_eq!(abs_double_area(&rotated), base_area);
    }
}

#[test]
fn polygon_invalid_cases_and_containment() {
    assert!(!is_valid_simple_polygon(&[
        Point2::new(0, 0),
        Point2::new(1000, 0)
    ]));
    let bowtie = vec![
        Point2::new(0, 0),
        Point2::new(10_000, 10_000),
        Point2::new(10_000, 0),
        Point2::new(0, 10_000),
    ];
    assert!(!is_valid_simple_polygon(&bowtie));

    let outer = vec![
        Point2::new(0, 0),
        Point2::new(10_000, 0),
        Point2::new(10_000, 10_000),
        Point2::new(0, 10_000),
    ];
    let inner_fit = vec![
        Point2::new(1_000, 1_000),
        Point2::new(9_000, 1_000),
        Point2::new(9_000, 9_000),
        Point2::new(1_000, 9_000),
    ];
    let inner_1mm_out = vec![
        Point2::new(1_000, 1_000),
        Point2::new(10_001, 1_000),
        Point2::new(10_001, 9_000),
        Point2::new(1_000, 9_000),
    ];
    assert!(polygon_contains_polygon(&outer, &inner_fit));
    assert!(!polygon_contains_polygon(&outer, &inner_1mm_out));
    assert!(point_in_polygon_inclusive(Point2::new(0, 5_000), &outer));
    assert!(!point_in_polygon_strict(Point2::new(0, 5_000), &outer));
    assert!(segments_intersect_proper(
        Point2::new(0, 0),
        Point2::new(10, 10),
        Point2::new(0, 10),
        Point2::new(10, 0)
    ));
}

#[test]
fn concave_polygon_containment_and_overlap_counterexamples() {
    // レビュー反例1: コの字敷地（切り欠きを跨ぐ建物を確実に拒否）
    let u_shaped_site = vec![
        Point2::new(0, 0),
        Point2::new(10_000, 0),
        Point2::new(10_000, 10_000),
        Point2::new(4_000, 10_000),
        Point2::new(4_000, 2_000),
        Point2::new(2_000, 2_000),
        Point2::new(2_000, 10_000),
        Point2::new(0, 10_000),
    ];
    let spanning_building = vec![
        Point2::new(0, 2_000),
        Point2::new(10_000, 2_000),
        Point2::new(10_000, 10_000),
        Point2::new(0, 10_000),
    ];
    assert!(!polygon_contains_polygon(
        &u_shaped_site,
        &spanning_building
    ));

    // レビュー反例2: 辺・頂点を共有する2つのL字部屋の正面積重複（40m2）を確実に検知
    let l_room_a = vec![
        Point2::new(4_000, 10_000),
        Point2::new(0, 10_000),
        Point2::new(0, 4_000),
        Point2::new(-6_000, 4_000),
        Point2::new(-6_000, 0),
        Point2::new(4_000, 0),
    ];
    let l_room_b = vec![
        Point2::new(0, -6_000),
        Point2::new(4_000, -6_000),
        Point2::new(4_000, 4_000),
        Point2::new(-6_000, 4_000),
        Point2::new(-6_000, 0),
        Point2::new(0, 0),
    ];
    assert!(polygons_overlap_positive_area(&l_room_a, &l_room_b));

    // 辺共有のみのL字部屋ペアは false
    let adj_a = vec![
        Point2::new(0, 0),
        Point2::new(4_000, 0),
        Point2::new(4_000, 4_000),
        Point2::new(0, 4_000),
    ];
    let adj_b = vec![
        Point2::new(4_000, 0),
        Point2::new(8_000, 0),
        Point2::new(8_000, 4_000),
        Point2::new(4_000, 4_000),
    ];
    assert!(!polygons_overlap_positive_area(&adj_a, &adj_b));
}

#[test]
fn door_sweep_edge_cases_slide_band_and_analytic_circle_intersection() {
    let wall = Wall {
        id: WallId::new_v4(),
        start: Point2::new(0, 0),
        end: Point2::new(4_000, 0),
        thickness: Mm(120),
        height: Mm(2_900),
        role: WallRole::InteriorPartition,
        is_load_bearing: false,
        material_ref_id: None,
    };

    // width <= 0 は None（NaN 回避）
    let zero_door = Opening {
        id: OpeningId::new_v4(),
        wall_id: wall.id,
        kind: OpeningKind::HingedDoor,
        offset_from_start: Mm(500),
        width: Mm(0),
        height: Mm(2_000),
        sill_height: Mm(0),
        swing_side: SwingSide::Left,
        swing_direction: SwingDirection::Pull,
    };
    assert!(door_sweep_geometry(&wall, &zero_door).is_none());

    // 引き戸 SlideBand: 境界に接するだけの壁は非干渉、斜め貫通壁は干渉
    let sliding = Opening {
        id: OpeningId::new_v4(),
        wall_id: wall.id,
        kind: OpeningKind::SlidingDoor,
        offset_from_start: Mm(500),
        width: Mm(900),
        height: Mm(2_000),
        sill_height: Mm(0),
        swing_side: SwingSide::Left,
        swing_direction: SwingDirection::SlidePositive,
    };
    let sweep = door_sweep_geometry(&wall, &sliding).unwrap();
    // SlideBand: x in [1400, 2300], y in [0, 90]
    assert!(!door_sweep_intersects_segment(
        &sweep,
        Point2::new(1_400, 0),
        Point2::new(1_400, 200)
    ));
    assert!(door_sweep_intersects_segment(
        &sweep,
        Point2::new(1_300, 45),
        Point2::new(2_400, 45)
    ));

    // 解析的2円交点: 向き合う2ドアが 1mm 離隔なら false、1mm 重複なら true
    let w_left = Wall {
        id: WallId::new_v4(),
        start: Point2::new(0, 0),
        end: Point2::new(0, 2_000),
        thickness: Mm(120),
        height: Mm(2_900),
        role: WallRole::InteriorPartition,
        is_load_bearing: false,
        material_ref_id: None,
    };
    let w_right = Wall {
        id: WallId::new_v4(),
        start: Point2::new(1_801, 0),
        end: Point2::new(1_801, 2_000),
        thickness: Mm(120),
        height: Mm(2_900),
        role: WallRole::InteriorPartition,
        is_load_bearing: false,
        material_ref_id: None,
    };
    let d1 = Opening {
        id: OpeningId::new_v4(),
        wall_id: w_left.id,
        kind: OpeningKind::HingedDoor,
        offset_from_start: Mm(500),
        width: Mm(900),
        height: Mm(2_000),
        sill_height: Mm(0),
        swing_side: SwingSide::Right, // +X 方向へ半径 900
        swing_direction: SwingDirection::Pull,
    };
    let d2 = Opening {
        id: OpeningId::new_v4(),
        wall_id: w_right.id,
        kind: OpeningKind::HingedDoor,
        offset_from_start: Mm(500),
        width: Mm(900),
        height: Mm(2_000),
        sill_height: Mm(0),
        swing_side: SwingSide::Left, // -X 方向へ半径 900
        swing_direction: SwingDirection::Pull,
    };
    let s1 = door_sweep_geometry(&w_left, &d1).unwrap();
    let s2_clear = door_sweep_geometry(&w_right, &d2).unwrap();
    assert!(!door_sweeps_interfere(&s1, &s2_clear));

    let mut w_right_overlap = w_right;
    w_right_overlap.start.x = Mm(1_799);
    w_right_overlap.end.x = Mm(1_799);
    let s2_overlap = door_sweep_geometry(&w_right_overlap, &d2).unwrap();
    assert!(door_sweeps_interfere(&s1, &s2_overlap));

    // レビュー反例: 扇形境界での丸め誤差による偽陰性が起きないこと
    let origin_wall = Wall {
        id: WallId::new_v4(),
        start: Point2::new(0, 0),
        end: Point2::new(900, 0),
        thickness: Mm(120),
        height: Mm(2_900),
        role: WallRole::InteriorPartition,
        is_load_bearing: false,
        material_ref_id: None,
    };
    let origin_door = Opening {
        id: OpeningId::new_v4(),
        wall_id: origin_wall.id,
        kind: OpeningKind::HingedDoor,
        offset_from_start: Mm(0),
        width: Mm(900),
        height: Mm(2_000),
        sill_height: Mm(0),
        swing_side: SwingSide::Left,
        swing_direction: SwingDirection::Pull,
    };
    let origin_sweep = door_sweep_geometry(&origin_wall, &origin_door).unwrap();
    assert!(door_sweep_intersects_segment(
        &origin_sweep,
        Point2::new(-100, 100),
        Point2::new(100, 100)
    ));
}

#[test]
fn triangulate_large_polygon_and_union_cover_gap_detection() {
    // 頂点数 32 の単純凸多角形が 30 三角形へ完全分割されること
    let poly32: Vec<Point2> = (0..32)
        .map(|i| {
            let angle = (i as f64) * std::f64::consts::TAU / 32.0;
            Point2::new(
                (10_000.0 * angle.cos()).round() as i64,
                (10_000.0 * angle.sin()).round() as i64,
            )
        })
        .collect();
    assert_eq!(triangulate_ear_clipping(&poly32).len(), 30);

    // レビュー反例: 500mm 隙間がある 2 矩形カバーは false、隙間なく連結する 2 矩形は true
    let target = vec![
        Point2::new(0, 0),
        Point2::new(4_000, 0),
        Point2::new(4_000, 4_000),
        Point2::new(0, 4_000),
    ];
    let cover1 = vec![
        Point2::new(-1_000, -1_000),
        Point2::new(500, -1_000),
        Point2::new(500, 5_000),
        Point2::new(-1_000, 5_000),
    ];
    let cover2_gap = vec![
        Point2::new(1_000, -1_000),
        Point2::new(5_000, -1_000),
        Point2::new(5_000, 5_000),
        Point2::new(1_000, 5_000),
    ];
    assert!(!polygon_covered_by_union(&target, &[&cover1, &cover2_gap]));

    let cover2_touch = vec![
        Point2::new(500, -1_000),
        Point2::new(5_000, -1_000),
        Point2::new(5_000, 5_000),
        Point2::new(500, 5_000),
    ];
    assert!(polygon_covered_by_union(&target, &[&cover1, &cover2_touch]));
}
