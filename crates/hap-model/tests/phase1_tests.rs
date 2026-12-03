use hap_model::{Mm, Point2, RoadEdge, Site, SiteRegulations, SlantLimit};

fn sample_site(north_azimuth_deg: f64) -> Site {
    Site {
        boundary: vec![
            Point2::new(0, 0),
            Point2::new(10_000, 0),
            Point2::new(10_000, 10_000),
            Point2::new(0, 10_000),
        ],
        north_azimuth_deg,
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
    }
}

#[test]
fn t_m03_north_azimuth_boundary_validation() {
    assert!(sample_site(0.0).validate_scalars().is_ok());
    assert!(sample_site(359.9).validate_scalars().is_ok());
    assert!(sample_site(360.0).validate_scalars().is_err());
    assert!(sample_site(-0.1).validate_scalars().is_err());
    assert!(sample_site(f64::NAN).validate_scalars().is_err());
}

#[test]
fn site_rejects_unknown_fields() {
    let raw = r#"{
        "boundary": [{"x":0,"y":0},{"x":1000,"y":0},{"x":1000,"y":1000}],
        "north_azimuth_deg": 0.0,
        "road_edges": [],
        "regulations": {
            "building_coverage_limit_percent": 60.0,
            "floor_area_ratio_limit_percent": 200.0,
            "max_height": null,
            "north_slant": null
        },
        "extra_field": 1
    }"#;
    assert!(serde_json::from_str::<Site>(raw).is_err());
}

#[test]
fn site_rejects_invalid_north_slant_and_out_of_range_road_edge() {
    let mut s1 = sample_site(0.0);
    s1.regulations.north_slant = Some(SlantLimit {
        setback_height: Mm(-1),
        slope_ratio: 1.25,
    });
    assert!(s1.validate_scalars().is_err());

    for bad_slope in [0.0, -1.25, f64::NAN, f64::INFINITY] {
        let mut s2 = sample_site(0.0);
        s2.regulations.north_slant = Some(SlantLimit {
            setback_height: Mm(5_000),
            slope_ratio: bad_slope,
        });
        assert!(s2.validate_scalars().is_err());
    }

    let mut s3 = sample_site(0.0);
    s3.road_edges[0].edge_index = 4; // boundary.len() == 4
    assert!(s3.validate_scalars().is_err());

    let mut s4 = sample_site(0.0);
    s4.boundary.clear();
    assert!(s4.validate_scalars().is_err());
}
