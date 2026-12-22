pub mod diagnostic;
pub mod document;
pub mod plan_quality;
pub mod site;

pub use diagnostic::{Diagnostic, Severity, ValidationReport};
pub use document::{ValidationConfig, ValidationProfile, validate_document};
pub use plan_quality::{
    FloorPlanMetrics, PlanMetrics, PlanQualityDeduction, PlanQualityScore, analyze_plan_metrics,
    score_floorplan_quality,
};
pub use site::{SiteValidationInput, validate_site_constraints};
