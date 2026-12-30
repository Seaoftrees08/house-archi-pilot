use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::{CoreError, RoomKind};

/// 敷地の種別（実敷地／仮敷地）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum IntakeSiteMode {
    #[default]
    Real,
    Provisional,
}

/// 回答の状態（未回答／未定／提案希望／該当なし／回答済）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum IntakeAnswerStatus {
    #[default]
    Unanswered,
    Undecided,
    RequestProposal,
    NotApplicable,
    Answered,
}

/// 回答の出典。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum IntakeSource {
    #[default]
    Client,
    ExistingDrawing,
    AiAssumption,
}

/// 要件の優先度（必須／希望）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum RequirementPriority {
    Must,
    #[default]
    Prefer,
}

/// 要件の極性（肯定／避ける）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum RequirementPolarity {
    #[default]
    Affirm,
    Avoid,
}

/// 面積入力の元単位。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum AreaUnit {
    Mm2,
    M2,
    Jo,
    Tsubo,
}

/// 面積値（換算元と整数 mm² を保持）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AreaValue {
    pub original_value: f64,
    pub original_unit: AreaUnit,
    pub conversion_basis: String,
    pub area_mm2: i64,
}

/// 家具寸法（mm）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FurnitureDimMm {
    pub name: String,
    pub width_mm: i64,
    pub depth_mm: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub height_mm: Option<i64>,
}

/// 室要求の構造化値（室名が同じでも `target_room_id` で別ID管理）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RoomRequestValue {
    pub target_room_id: String,
    pub room_kind: RoomKind,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub floor_index: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_area: Option<AreaValue>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preferred_area: Option<AreaValue>,
    #[serde(default)]
    pub sharable: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub furniture_dims_mm: Vec<FurnitureDimMm>,
}

/// 動線要求の構造化値。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CirculationRequestValue {
    pub label: String,
    pub origin_room_id: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub via_room_ids: Vec<String>,
    pub destination_room_id: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub forbidden_room_ids: Vec<String>,
    #[serde(default = "default_true")]
    pub allow_floor_change: bool,
}

fn default_true() -> bool {
    true
}

/// 事前票回答の値（未定を 0 や空文字に暗黙変換しない）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum IntakeValue {
    #[default]
    None,
    Text {
        value: String,
    },
    LengthMm {
        value_mm: i64,
    },
    Count {
        value: u32,
    },
    Bool {
        value: bool,
    },
    Area {
        value: AreaValue,
    },
    RoomRequest {
        value: RoomRequestValue,
    },
    CirculationRequest {
        value: CirculationRequestValue,
    },
    StringList {
        values: Vec<String>,
    },
}

/// 事前票の個別回答レコード。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct IntakeAnswer {
    /// 安定した回答レコードID（元回答参照用）。
    pub answer_id: String,
    /// 質問ID（`B1`..=`B8` または詳細チェックリストID）。
    pub question_id: String,
    /// 繰返し対象ID（同名別室などを識別する安定ID）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub instance_id: Option<String>,
    #[serde(default)]
    pub status: IntakeAnswerStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub priority: Option<RequirementPriority>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub polarity: Option<RequirementPolarity>,
    #[serde(default)]
    pub value: IntakeValue,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub free_text: Option<String>,
    #[serde(default)]
    pub source: IntakeSource,
    #[serde(default)]
    pub confirmed: bool,
}

/// 施主に返す8項目の評価カテゴリ。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum EvaluationCategory {
    /// コンセプト
    Concept,
    /// 配置計画A　周辺との調和
    SiteHarmonyA,
    /// 配置計画B　敷地と配置
    SiteLayoutB,
    /// 平面計画A　合理性・将来性・構造
    PlanRationalityA,
    /// 平面計画B　収納・動線
    PlanStorageCirculationB,
    /// 明るさ
    DaylightLighting,
    /// 暑さ対策
    SummerHeat,
    /// 寒さ対策
    WinterCold,
}

/// 8項目の全一覧（表示順）。
pub const ALL_EVALUATION_CATEGORIES: [EvaluationCategory; 8] = [
    EvaluationCategory::Concept,
    EvaluationCategory::SiteHarmonyA,
    EvaluationCategory::SiteLayoutB,
    EvaluationCategory::PlanRationalityA,
    EvaluationCategory::PlanStorageCirculationB,
    EvaluationCategory::DaylightLighting,
    EvaluationCategory::SummerHeat,
    EvaluationCategory::WinterCold,
];

impl EvaluationCategory {
    pub fn label_ja(self) -> &'static str {
        match self {
            Self::Concept => "コンセプト",
            Self::SiteHarmonyA => "配置計画A　周辺との調和",
            Self::SiteLayoutB => "配置計画B　敷地と配置",
            Self::PlanRationalityA => "平面計画A　合理性・将来性・構造",
            Self::PlanStorageCirculationB => "平面計画B　収納・動線",
            Self::DaylightLighting => "明るさ",
            Self::SummerHeat => "暑さ対策",
            Self::WinterCold => "寒さ対策",
        }
    }
}

/// 条件の適用時期。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum RequirementTimeScope {
    #[default]
    Current,
    Future,
    Both,
}

/// 構造化された比較述語（自動判定・未判定の区別）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum RequirementPredicate {
    RoomCount {
        room_kind: RoomKind,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        floor_index: Option<i32>,
        min_count: u32,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        max_count: Option<u32>,
    },
    RoomFloor {
        target_room_id: String,
        room_kind: RoomKind,
        floor_index: i32,
    },
    RoomAreaRangeMm2 {
        target_room_id: String,
        room_kind: RoomKind,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        min_area_mm2: Option<i64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        max_area_mm2: Option<i64>,
    },
    Reachability {
        origin_room_id: String,
        origin_kind: RoomKind,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        via_kinds: Vec<RoomKind>,
        destination_room_id: String,
        destination_kind: RoomKind,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        forbidden_kinds: Vec<RoomKind>,
        #[serde(default)]
        disallow_stairs: bool,
        #[serde(default)]
        same_floor_only: bool,
    },
    SiteNoOverlap {
        reserved_label: String,
        /// 建物ローカル座標系上の矩形予約範囲 `[min_x, min_y, max_x, max_y]` (mm)。
        #[serde(default, skip_serializing_if = "Option::is_none")]
        reserved_rect_mm: Option<[i64; 4]>,
    },
    TotalFloorAreaMaxMm2 {
        max_area_mm2: i64,
    },
    SubjectiveOrUnverifiable {
        description: String,
    },
}

/// 安定した条件レコード（承認済み要件の基本単位）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RequirementItem {
    /// 安定した条件ID（例: `REQ-001`）。
    pub id: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub source_answer_ids: Vec<String>,
    pub category: EvaluationCategory,
    /// 希望の目的・理由。
    pub purpose: String,
    /// 代替可能な手段（任意）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub means: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub target_room_ids: Vec<String>,
    #[serde(default)]
    pub phase_scope: RequirementTimeScope,
    #[serde(default)]
    pub priority: RequirementPriority,
    #[serde(default)]
    pub polarity: RequirementPolarity,
    pub predicate: RequirementPredicate,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub confirmed_by: Option<String>,
    #[serde(default)]
    pub rationale: String,
    /// 施主が明示的に「対象外」と決めた場合 true。
    #[serde(default)]
    pub not_applicable: bool,
}

impl RequirementItem {
    /// 機械判定可能な述語を持つかどうか。
    pub fn is_machine_checkable(&self) -> bool {
        !matches!(
            self.predicate,
            RequirementPredicate::SubjectiveOrUnverifiable { .. }
        )
    }
}

/// 担当者別の確認事項・宿題。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum OpenItemOwner {
    Client,
    Builder,
    Architect,
}

impl OpenItemOwner {
    pub fn label_ja(self) -> &'static str {
        match self {
            Self::Client => "施主",
            Self::Builder => "工務店",
            Self::Architect => "設計士",
        }
    }
}

/// 引渡し・工務店確認メモに載せる未確認事項。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HandoverOpenItem {
    pub id: String,
    pub owner: OpenItemOwner,
    pub topic: String,
    pub detail: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub source_requirement_ids: Vec<String>,
}

/// 生成時に固定する承認済みスナップショット。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct IntakeGenerationSnapshot {
    pub requirements_version: u64,
    pub document_revision: u64,
    pub site_mode: IntakeSiteMode,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub assumptions: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unconfirmed_items: Vec<String>,
    /// 候補室ID -> `(floor_index, room_key)` の対応表。
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub room_key_mapping: BTreeMap<String, (i32, String)>,
}

/// `ProjectDocument` に保持する承認済み家づくり条件（`intake`）。
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProjectIntake {
    /// 承認済み条件版（未承認は 0、承認時に適用後 `ProjectDocument.revision` を設定）。
    #[serde(default)]
    pub requirements_version: u64,
    #[serde(default)]
    pub site_mode: IntakeSiteMode,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub answers: Vec<IntakeAnswer>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub requirements: Vec<RequirementItem>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub assumptions: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub open_items: Vec<HandoverOpenItem>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub snapshot: Option<IntakeGenerationSnapshot>,
    /// 前回承認から再確認が必要な条件ID一覧。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub needs_reconfirm_ids: Vec<String>,
}

impl ProjectIntake {
    /// `intake` の基本不変条件（ID一意性・空ID禁止・非負面積）を検証する。
    pub fn validate_invariants(&self) -> Result<(), CoreError> {
        let mut seen_answers = BTreeSet::new();
        for ans in &self.answers {
            if ans.answer_id.trim().is_empty() || ans.question_id.trim().is_empty() {
                return Err(CoreError::InvariantViolation {
                    code: "HAP-MODEL-130",
                    message: "intake answer_id and question_id must not be empty".to_string(),
                });
            }
            if !seen_answers.insert(ans.answer_id.as_str()) {
                return Err(CoreError::InvariantViolation {
                    code: "HAP-MODEL-131",
                    message: format!("duplicate intake answer_id '{}'", ans.answer_id),
                });
            }
            if let IntakeValue::Area { value } = &ans.value
                && (!value.original_value.is_finite()
                    || value.original_value < 0.0
                    || value.area_mm2 < 0)
            {
                return Err(CoreError::InvariantViolation {
                    code: "HAP-MODEL-132",
                    message: format!(
                        "intake answer '{}' has invalid negative area",
                        ans.answer_id
                    ),
                });
            }
            if let IntakeValue::RoomRequest { value } = &ans.value {
                if value.target_room_id.trim().is_empty() {
                    return Err(CoreError::InvariantViolation {
                        code: "HAP-MODEL-133",
                        message: format!(
                            "intake room request '{}' target_room_id must not be empty",
                            ans.answer_id
                        ),
                    });
                }
                if let Some(min) = &value.min_area
                    && min.area_mm2 < 0
                {
                    return Err(CoreError::InvariantViolation {
                        code: "HAP-MODEL-132",
                        message: format!(
                            "intake room request '{}' min_area must be >= 0",
                            ans.answer_id
                        ),
                    });
                }
            }
        }

        let mut seen_reqs = BTreeSet::new();
        for req in &self.requirements {
            if req.id.trim().is_empty() {
                return Err(CoreError::InvariantViolation {
                    code: "HAP-MODEL-134",
                    message: "requirement id must not be empty".to_string(),
                });
            }
            if !seen_reqs.insert(req.id.as_str()) {
                return Err(CoreError::InvariantViolation {
                    code: "HAP-MODEL-135",
                    message: format!("duplicate requirement id '{}'", req.id),
                });
            }
        }

        Ok(())
    }
}
