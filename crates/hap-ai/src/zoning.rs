use serde::{Deserialize, Serialize};

use crate::budget::{AreaBudgetReport, CardinalSide};

/// 9 分割ゾーン領域。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum ZoneRegion {
    NorthWest,
    North,
    NorthEast,
    West,
    Center,
    East,
    SouthWest,
    South,
    SouthEast,
}

impl ZoneRegion {
    pub fn is_corner(self) -> bool {
        matches!(
            self,
            Self::NorthWest | Self::NorthEast | Self::SouthWest | Self::SouthEast
        )
    }
}

/// 階ごとのボリューム宣言。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FloorVolumePlan {
    pub floor_index: i32,
    pub cols: u16,
    pub rows: u16,
    pub is_partial_upper_floor: bool,
    #[serde(default)]
    pub hallway_hub_connected_rooms: Vec<String>,
}

/// Stage 2 LLM 出力スキーマ（単一案フラット構造）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ZoningPlan {
    pub entrance_side: CardinalSide,
    pub daylight_rooms_side: CardinalSide,
    #[serde(default)]
    pub stair_region: Option<ZoneRegion>,
    pub wet_zone_region: ZoneRegion,
    pub floor_volumes: Vec<FloorVolumePlan>,
    pub acoustic_buffer_strategy: String,
    pub rationale: String,
}

/// 将来の複数案比較用 Rust 側保持ラッパー（LLM 出力型はフラット `ZoningPlan` のまま）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ZoningPlanSet {
    pub plans: Vec<ZoningPlan>,
    pub selected_index: usize,
}

/// Stage 2 検証結果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ZoningValidationResult {
    pub errors: Vec<String>,
    pub warnings: Vec<String>,
    pub rule_ids: Vec<String>,
}

impl ZoningValidationResult {
    pub fn is_ok(&self) -> bool {
        self.errors.is_empty()
    }
}

/// Stage 2 の `ZoningPlan` を Stage 1 算出結果と照合して決定論検証する。
pub fn validate_zoning_plan(
    plan: &ZoningPlan,
    budget: &AreaBudgetReport,
) -> ZoningValidationResult {
    validate_zoning_plan_with_locked_floors(plan, budget, &[])
}

/// ロック済み（変更禁止）の階番号を指定して Stage 2 の `ZoningPlan` を検証する。
/// ロック済み階は既存確定外形として扱い、新規所要室との面積不足（`ZONING-UNDERFLOOR`）のみ対象外とする。
/// 上階のはみ出し（`ZONING-OVERHANG`）および未ロック階の `ZONING-UNDERFLOOR` は引き続き厳格にエラーとする。
pub fn validate_zoning_plan_with_locked_floors(
    plan: &ZoningPlan,
    budget: &AreaBudgetReport,
    locked_floor_indices: &[i32],
) -> ZoningValidationResult {
    let mut errors = Vec::new();
    let mut warnings = Vec::new();
    let mut rule_ids = Vec::new();

    // 1. 接道整合
    if !budget
        .derived_site
        .approach_sides
        .iter()
        .any(|s| s.side == plan.entrance_side)
    {
        let allowed: Vec<&str> = budget
            .derived_site
            .approach_sides
            .iter()
            .map(|s| s.side.as_str())
            .collect();
        rule_ids.push("ZONING-ENTRANCE".to_string());
        errors.push(format!(
            "entrance_side '{}' が敷地接道面 {:?} と一致しません。",
            plan.entrance_side.as_str(),
            allowed
        ));
    }

    // 2. 階段コア位置
    if budget.target_floors >= 2 && plan.stair_region.is_none() {
        rule_ids.push("ZONING-STAIR".to_string());
        errors.push("2階建て以上では stair_region の指定が必須です。".to_string());
    }

    // 3. 各階ボリューム整合
    if plan.floor_volumes.is_empty() {
        rule_ids.push("ZONING-VOLUME".to_string());
        errors.push("floor_volumes が空です。".to_string());
        return ZoningValidationResult {
            errors,
            warnings,
            rule_ids,
        };
    }

    let mut vols = plan.floor_volumes.clone();
    vols.sort_by_key(|v| v.floor_index);

    let (max_c, max_r) = budget.derived_site.max_building_grid;
    for vol in &vols {
        if vol.cols == 0 || vol.rows == 0 {
            rule_ids.push("ZONING-VOLUME".to_string());
            errors.push(format!(
                "{}F のグリッド寸法 ({}x{}) が不正です。",
                vol.floor_index, vol.cols, vol.rows
            ));
            continue;
        }
        if vol.cols > max_c || vol.rows > max_r {
            rule_ids.push("ZONING-SITE-BOUNDS".to_string());
            errors.push(format!(
                "{}F の外形 ({}x{}) が敷地許容最大 ({max_c}x{max_r}) を超過しています。",
                vol.floor_index, vol.cols, vol.rows
            ));
        }

        if let Some(fb) = budget
            .floor_budgets
            .iter()
            .find(|b| b.floor_index == vol.floor_index)
        {
            let cap = vol.cols as usize * vol.rows as usize;
            let core = fb.required_room_cells + fb.stair_cells;
            if !locked_floor_indices.contains(&vol.floor_index) && cap < core {
                rule_ids.push("ZONING-UNDERFLOOR".to_string());
                errors.push(format!(
                    "{}F の外形面積 ({}x{}={cap}マス) が所要室合計 ({core}マス) 未満です。",
                    vol.floor_index, vol.cols, vol.rows
                ));
            }
            if vol.floor_index >= 2 && vol.hallway_hub_connected_rooms.is_empty() {
                warnings.push(format!(
                    "{}F の hallway_hub_connected_rooms が空です。階段ホールから直通する全居室名を列挙してください。",
                    vol.floor_index
                ));
            }
            if vol.floor_index >= 2
                && vol.hallway_hub_connected_rooms.len() >= 3
                && plan.stair_region.is_some_and(|r| r.is_corner())
            {
                warnings.push(
                    "2F居室が3室以上あるため、階段位置は四隅より中央寄り (center/north/east/west) を推奨します。"
                        .to_string(),
                );
            }
            if vol.is_partial_upper_floor && vol.floor_index >= 2 {
                warnings.push(
                    "部分二階では 2F 外壁直下率 >= 50% を満たすよう、1F 外周の 2 辺以上へ寄せて配置してください。"
                        .to_string(),
                );
            }
        }
    }

    for pair in vols.windows(2) {
        let lower = &pair[0];
        let upper = &pair[1];
        if upper.cols > lower.cols || upper.rows > lower.rows {
            rule_ids.push("ZONING-OVERHANG".to_string());
            errors.push(format!(
                "{}F ({}x{}) が下階 {}F ({}x{}) より大きくオーバーハングします。",
                upper.floor_index,
                upper.cols,
                upper.rows,
                lower.floor_index,
                lower.cols,
                lower.rows
            ));
        }
    }

    ZoningValidationResult {
        errors,
        warnings,
        rule_ids,
    }
}
