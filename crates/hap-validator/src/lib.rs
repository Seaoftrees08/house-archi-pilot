pub mod circulation;
pub mod diagnostic;
pub mod document;
pub mod evaluation;
pub mod laws;
pub mod plan_quality;
pub mod site;

pub use circulation::{
    BuildingCirculationAnalysis, BuildingCirculationGraph, CirculationBlockedPoint,
    CirculationEdge, CirculationEdgeKind, CirculationNode, CirculationOverlayEdge,
    LifestyleGoalResult, LifestyleGoalStatus, analyze_building_circulation,
    validate_building_circulation,
};
pub use diagnostic::{Diagnostic, Severity, ValidationReport, plain_explanation_for_rule};
pub use document::{ValidationConfig, ValidationProfile, validate_document};
pub use evaluation::{
    EvaluationCategoryRow, EvaluationDiffEntry, FloorplanEvaluationReport,
    RequirementEvaluationItem, RequirementEvaluationStatus, build_handover_memo_markdown,
    diff_evaluation_reports, evaluate_floorplan_against_intake,
};
pub use laws::{room_largest_inscribed_rect_mm, validate_laws_and_balance};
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
        BalconyLegalInfo, BuildingLegalAreaSummary, FixtureGeometry, FixturePreset,
        FloorLegalAreaBreakdown, FurnitureGuide, OuterDimensionLine, STAIR_HALF_DIVIDER_MM,
        Segment2, StairGeometry2D, StairTreadLine, abs_double_area, analyze_balcony_legal,
        classify_opening_semantic_role, compute_building_legal_areas,
        compute_default_room_fixtures, compute_fixture_polygons, compute_floor_furniture_guides,
        compute_floor_legal_areas, compute_floor_outer_dimensions, compute_stair_geometry,
        deterministic_auto_fixture_id, door_sweep_geometry, door_sweep_intersects_polygon,
        door_sweep_intersects_segment, door_sweeps_interfere, fixture_local_to_world,
        is_valid_simple_polygon, opening_endpoints, opening_exterior_normal_x1000,
        polygon_overlap_area_m2, recommended_stair_dimensions, resolve_stair_sides,
        signed_double_area, stair_corner_consumed_treads, standard_fixture_presets,
        wall_segments_covered_within_tolerance,
    };
}
