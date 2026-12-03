use hap_geometry::{
    abs_double_area, is_valid_simple_polygon, point_in_polygon_inclusive, point_in_polygon_strict,
    polygon_area_m2, polygon_contains_polygon, rotate_90_cw, segments_intersect_proper,
    translate_polygon,
};
use hap_model::{Mm, Point2};

#[test]
fn t_g01_shoelace_rectangle_lshape_trapezoid_and_large_coords() {
    // 9100mm x 5460mm = 49.686 m2 厳密
    let rect = vec![
        Point2::new(0, 0),
        Point2::new(9_100, 0),
        Point2::new(9_100, 5_460),
        Point2::new(0, 5_460),
    ];
    assert!(is_valid_simple_polygon(&rect));
    assert_eq!(abs_double_area(&rect), 9_100 * 5_460 * 2);
    assert!((polygon_area_m2(&rect) - 49.686).abs() < 1e-12);

    // L字ポリゴン（10x10 から右上 4x4 を欠き取り -> 84 m2）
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

    // 台形（上底 4m, 下底 8m, 高さ 5m -> 30 m2）
    let trapezoid = vec![
        Point2::new(0, 0),
        Point2::new(8_000, 0),
        Point2::new(6_000, 5_000),
        Point2::new(2_000, 5_000),
    ];
    assert!(is_valid_simple_polygon(&trapezoid));
    assert!((polygon_area_m2(&trapezoid) - 30.0).abs() < 1e-12);

    // 大規模座標（100_000mm = 100m）でオーバーフローなし
    let large = vec![
        Point2::new(0, 0),
        Point2::new(100_000, 0),
        Point2::new(100_000, 100_000),
        Point2::new(0, 100_000),
    ];
    assert_eq!(abs_double_area(&large), 20_000_000_000_i128);
    assert!((polygon_area_m2(&large) - 10_000.0).abs() < 1e-12);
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
    // 2点以下・自己交差リボン型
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
