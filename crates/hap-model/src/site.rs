use serde::{Deserialize, Serialize};

use crate::{CoreError, Mm, Point2};

/// 敷地境界に対する接道情報。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RoadEdge {
    pub edge_index: usize,
    pub width: Mm,
    pub setback_required: bool,
}

/// 簡易斜線制限パラメータ（北側斜線・道路斜線基礎）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SlantLimit {
    pub setback_height: Mm,
    pub slope_ratio: f64,
}

/// 敷地にかかる法規制条件。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SiteRegulations {
    pub building_coverage_limit_percent: f64,
    pub floor_area_ratio_limit_percent: f64,
    pub max_height: Option<Mm>,
    pub north_slant: Option<SlantLimit>,
}

/// 敷地・配置・法規制基礎データ。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Site {
    pub boundary: Vec<Point2>,
    pub north_azimuth_deg: f64,
    pub road_edges: Vec<RoadEdge>,
    pub regulations: SiteRegulations,
}

impl Site {
    /// 敷地の基本スカラー制約（真北方位角の範囲、正の制限値、斜線制限、接道インデックスなど）を検証する。
    pub fn validate_scalars(&self) -> Result<(), CoreError> {
        if !self.north_azimuth_deg.is_finite()
            || self.north_azimuth_deg < 0.0
            || self.north_azimuth_deg >= 360.0
        {
            return Err(CoreError::InvariantViolation {
                code: "HAP-SITE-001",
                message: format!(
                    "north_azimuth_deg must be in [0.0, 360.0), got {}",
                    self.north_azimuth_deg
                ),
            });
        }
        if !self.regulations.building_coverage_limit_percent.is_finite()
            || self.regulations.building_coverage_limit_percent <= 0.0
        {
            return Err(CoreError::InvariantViolation {
                code: "HAP-SITE-002",
                message: "building_coverage_limit_percent must be positive and finite".to_string(),
            });
        }
        if !self.regulations.floor_area_ratio_limit_percent.is_finite()
            || self.regulations.floor_area_ratio_limit_percent <= 0.0
        {
            return Err(CoreError::InvariantViolation {
                code: "HAP-SITE-003",
                message: "floor_area_ratio_limit_percent must be positive and finite".to_string(),
            });
        }
        if let Some(max_h) = self.regulations.max_height
            && max_h.0 <= 0
        {
            return Err(CoreError::InvariantViolation {
                code: "HAP-SITE-004",
                message: format!("max_height must be positive, got {}mm", max_h.0),
            });
        }
        if let Some(slant) = &self.regulations.north_slant {
            if slant.setback_height.0 < 0 {
                return Err(CoreError::InvariantViolation {
                    code: "HAP-SITE-006",
                    message: format!(
                        "north_slant.setback_height must be >= 0, got {}mm",
                        slant.setback_height.0
                    ),
                });
            }
            if !slant.slope_ratio.is_finite() || slant.slope_ratio <= 0.0 {
                return Err(CoreError::InvariantViolation {
                    code: "HAP-SITE-007",
                    message: format!(
                        "north_slant.slope_ratio must be positive and finite, got {}",
                        slant.slope_ratio
                    ),
                });
            }
        }
        for road in &self.road_edges {
            if road.width.0 <= 0 {
                return Err(CoreError::InvariantViolation {
                    code: "HAP-SITE-005",
                    message: format!("road width must be positive, got {}mm", road.width.0),
                });
            }
            if !self.boundary.is_empty() && road.edge_index >= self.boundary.len() {
                return Err(CoreError::InvariantViolation {
                    code: "HAP-SITE-008",
                    message: format!(
                        "road edge_index {} is out of bounds for boundary len {}",
                        road.edge_index,
                        self.boundary.len()
                    ),
                });
            }
        }
        Ok(())
    }
}
