use hap_geometry::{checked_abs_double_area, compute_floor_legal_areas};
use hap_model::{
    ConstructionMethod, EstimateGrade, FloorId, ProjectDocument, RoomId, RoomKind, SQM_PER_TSUBO,
};
use serde::{Deserialize, Serialize};
use thiserror::Error;

/// 部屋別の床面積内訳。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RoomEstimate {
    pub room_id: RoomId,
    pub room_name: String,
    pub is_void: bool,
    pub area_m2: f64,
}

/// 階別の概算面積内訳。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FloorEstimate {
    pub floor_id: FloorId,
    pub floor_index: i32,
    pub floor_name: String,
    pub floor_area_m2: f64,
    pub void_area_m2: f64,
    pub construction_area_m2: f64,
    #[serde(default)]
    pub stair_area_m2: f64,
    #[serde(default)]
    pub balcony_floor_taxable_m2: f64,
    #[serde(default)]
    pub balcony_building_taxable_m2: f64,
    pub rooms: Vec<RoomEstimate>,
}

/// プロジェクト全体の簡易概算サマリ。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EstimateSummary {
    pub total_floor_area_m2: f64,
    pub total_void_area_m2: f64,
    pub construction_area_m2: f64,
    pub tsubo: f64,
    pub unit_price_jpy_per_tsubo: u64,
    pub method_factor: f64,
    pub estimated_price_jpy: u64,
    pub floor_breakdown: Vec<FloorEstimate>,
}

/// 概算エンジンエラー。
#[derive(Debug, Error, Clone, PartialEq)]
pub enum EstimatorError {
    #[error("invalid void_area_factor: {0} (must be finite and in 0.0..=1.0)")]
    InvalidVoidFactor(f64),

    #[error("numeric overflow or non-finite value during estimation")]
    NumericOverflow,
}

/// グレードごとの基準坪単価（円/坪）。
pub const fn default_unit_price_jpy_per_tsubo(grade: EstimateGrade) -> u64 {
    match grade {
        EstimateGrade::LowCost => 550_000,
        EstimateGrade::Standard => 750_000,
        EstimateGrade::HighGrade => 1_000_000,
    }
}

/// 工法係数。
pub const fn construction_method_factor(method: ConstructionMethod) -> f64 {
    match method {
        ConstructionMethod::WoodPostAndBeam => 1.0,
        ConstructionMethod::WoodTwoByFour => 1.02,
        ConstructionMethod::LightSteel => 1.15,
        ConstructionMethod::Rc => 1.35,
    }
}

/// `ProjectDocument` から決定論的に簡易リアルタイム概算を算出する。
pub fn estimate_project(doc: &ProjectDocument) -> Result<EstimateSummary, EstimatorError> {
    let profile = &doc.metadata.estimate_profile;
    let factor = profile.void_area_factor;
    if !factor.is_finite() || !(0.0..=1.0).contains(&factor) {
        return Err(EstimatorError::InvalidVoidFactor(factor));
    }

    let unit_price = profile
        .unit_price_override_jpy_per_tsubo
        .unwrap_or_else(|| default_unit_price_jpy_per_tsubo(profile.grade));
    let method_factor = construction_method_factor(doc.building.construction_method);

    let mut total_floor_area_m2: f64 = 0.0;
    let mut total_void_area_m2: f64 = 0.0;
    let mut total_balcony_exempt_m2: f64 = 0.0;
    let mut floor_breakdown = Vec::with_capacity(doc.building.floors.len());

    let mut floors_sorted: Vec<_> = doc.building.floors.iter().collect();
    floors_sorted.sort_by_key(|f| f.floor_index);

    for floor in floors_sorted {
        let mut room_estimates = Vec::with_capacity(floor.rooms.len());
        for room in &floor.rooms {
            let area2 =
                checked_abs_double_area(&room.polygon).ok_or(EstimatorError::NumericOverflow)?;
            let is_void = room.is_void || room.kind == RoomKind::Void;
            room_estimates.push(RoomEstimate {
                room_id: room.id,
                room_name: room.name.clone(),
                is_void,
                area_m2: area2 as f64 / 2_000_000.0,
            });
        }

        let legal = compute_floor_legal_areas(floor);
        let floor_area_m2 = legal.legal_floor_area_m2;
        let void_area_m2 = legal.void_area_m2;
        let construction_area_m2 =
            floor_area_m2 + (void_area_m2 + legal.balcony_floor_exempt_m2) * factor;

        if !floor_area_m2.is_finite()
            || !void_area_m2.is_finite()
            || !construction_area_m2.is_finite()
        {
            return Err(EstimatorError::NumericOverflow);
        }

        total_floor_area_m2 += floor_area_m2;
        total_void_area_m2 += void_area_m2;
        total_balcony_exempt_m2 += legal.balcony_floor_exempt_m2;

        floor_breakdown.push(FloorEstimate {
            floor_id: floor.id,
            floor_index: floor.floor_index,
            floor_name: floor.name.clone(),
            floor_area_m2,
            void_area_m2,
            construction_area_m2,
            stair_area_m2: legal.stair_area_m2,
            balcony_floor_taxable_m2: legal.balcony_floor_taxable_m2,
            balcony_building_taxable_m2: legal.balcony_building_taxable_m2,
            rooms: room_estimates,
        });
    }

    let construction_area_m2 =
        total_floor_area_m2 + (total_void_area_m2 + total_balcony_exempt_m2) * factor;
    let tsubo = construction_area_m2 / SQM_PER_TSUBO;

    let price_f64 = tsubo * (unit_price as f64) * method_factor;
    let rounded = price_f64.round();
    if !rounded.is_finite() || rounded < 0.0 || rounded >= (u64::MAX as f64) {
        return Err(EstimatorError::NumericOverflow);
    }
    let estimated_price_jpy = rounded as u64;

    Ok(EstimateSummary {
        total_floor_area_m2,
        total_void_area_m2,
        construction_area_m2,
        tsubo,
        unit_price_jpy_per_tsubo: unit_price,
        method_factor,
        estimated_price_jpy,
        floor_breakdown,
    })
}
