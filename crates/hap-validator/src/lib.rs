pub mod diagnostic;
pub mod document;
pub mod plan_quality;
pub mod site;

pub use diagnostic::{Diagnostic, Severity, ValidationReport};
pub use document::{ValidationConfig, ValidationProfile, validate_document};
pub use plan_quality::{
    CirculationHopsSummary, FloorPlanMetrics, PlanMetrics, PlanQualityDeduction, PlanQualityScore,
    analyze_plan_metrics, compute_circulation_hops, compute_exterior_wall_support_ratio_percent,
    compute_exterior_wall_support_ratio_percent_with_tolerance, effective_config_for_brief,
    score_floorplan_quality,
};
pub use site::{
    FloorTsuboEntry, SiteRatioSummary, SiteValidationInput, compute_site_ratio_summary,
    validate_site_constraints,
};

/// 既存クレート DAG 境界（`hap-ai` -> `hap-validator`）を維持するための幾何ヘルパ再エクスポート。
pub mod geometry {
    pub use hap_geometry::{
        BalconyLegalInfo, BuildingLegalAreaSummary, FloorLegalAreaBreakdown, OuterDimensionLine,
        STAIR_HALF_DIVIDER_MM, Segment2, StairGeometry2D, StairTreadLine, abs_double_area,
        analyze_balcony_legal, classify_opening_semantic_role, compute_building_legal_areas,
        compute_floor_legal_areas, compute_floor_outer_dimensions, compute_stair_geometry,
        door_sweep_geometry, door_sweep_intersects_polygon, door_sweep_intersects_segment,
        door_sweeps_interfere, is_valid_simple_polygon, opening_endpoints,
        opening_exterior_normal_x1000, recommended_stair_dimensions, resolve_stair_sides,
        signed_double_area, stair_corner_consumed_treads, wall_segments_covered_within_tolerance,
    };
}
