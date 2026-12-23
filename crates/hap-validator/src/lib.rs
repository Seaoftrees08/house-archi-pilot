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
pub use site::{SiteValidationInput, validate_site_constraints};

/// 既存クレート DAG 境界（`hap-ai` -> `hap-validator`）を維持するための幾何ヘルパ再エクスポート。
pub mod geometry {
    pub use hap_geometry::{
        abs_double_area, door_sweep_geometry, door_sweep_intersects_polygon,
        door_sweep_intersects_segment, door_sweeps_interfere, is_valid_simple_polygon,
        signed_double_area, wall_segments_covered_within_tolerance,
    };
}
