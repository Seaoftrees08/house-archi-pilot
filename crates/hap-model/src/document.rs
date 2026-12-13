use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::{
    ColumnId, FloorId, LockSet, MaterialRefId, Mm, ModuleGrid, OpeningId, PluginId, Point2,
    ProjectId, RoomId, Site, StairId, WallId,
};

/// 現行プロジェクトスキーマバージョン。
pub const SCHEMA_VERSION: u32 = 1;

/// 質問カードの選択肢。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct QuestionOption {
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
}

/// AI ヒアリング時のワンクリック質問カード。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct QuestionCard {
    pub id: String,
    pub question: String,
    pub options: Vec<QuestionOption>,
    #[serde(default)]
    pub multi_select: bool,
}

/// `.hap-savefile` に永続化される AI チャット履歴レコード（秘密情報は一切保持しない）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AiChatMessageRecord {
    pub id: String,
    /// `"user"` または `"assistant"`
    pub role: String,
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub run_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outcome: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub diagnostics: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub questions: Vec<QuestionCard>,
    pub timestamp: String,
}

/// LLM 推論の思考深度プリセット（全プロバイダ共通）。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum ThinkingEffort {
    Low,
    #[default]
    Medium,
    High,
    ExtraHigh,
}

/// `.hap-savefile` に永続化される AI チャットセッションレコード（秘密情報は保持しない）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AiSessionRecord {
    pub session_id: String,
    pub title: String,
    pub created_at: String,
    pub updated_at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile_id: Option<String>,
    #[serde(default)]
    pub thinking_effort: ThinkingEffort,
    #[serde(default)]
    pub messages: Vec<AiChatMessageRecord>,
}

/// プロジェクト全体の単一データモデル（Core 正本）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProjectDocument {
    pub schema_version: u32,
    pub revision: u64,
    pub id: ProjectId,
    pub metadata: ProjectMetadata,
    pub site: Site,
    pub building: Building,
    pub locks: LockSet,
    /// プラグインごとの拡張領域（プラグイン ID 名前空間ごとに分離）。
    pub plugin_extensions: BTreeMap<PluginId, serde_json::Value>,
    /// AI チャット会話履歴（旧フォーマット互換・`.hap-savefile` 永続化対象、API キー等の秘密情報は保持しない）。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ai_chat_history: Vec<AiChatMessageRecord>,
    /// マルチセッション AI チャット履歴（`.hap-savefile` 永続化対象、API キー等の秘密情報は保持しない）。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ai_sessions: Vec<AiSessionRecord>,
}

/// プロジェクトメタデータ。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProjectMetadata {
    pub name: String,
    pub created_at_utc: String,
    pub updated_at_utc: String,
    pub estimate_profile: EstimateProfile,
}

/// 簡易概算プロファイル。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EstimateProfile {
    pub grade: EstimateGrade,
    pub unit_price_override_jpy_per_tsubo: Option<u64>,
    pub void_area_factor: f64,
}

impl Default for EstimateProfile {
    fn default() -> Self {
        Self {
            grade: EstimateGrade::Standard,
            unit_price_override_jpy_per_tsubo: None,
            void_area_factor: 0.5,
        }
    }
}

/// 概算グレード。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum EstimateGrade {
    LowCost,
    Standard,
    HighGrade,
}

/// 建物全体モデル。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Building {
    pub building_footprint_offset: Point2,
    pub construction_method: ConstructionMethod,
    pub module_grid: ModuleGrid,
    pub floors: Vec<Floor>,
    pub roof: Roof,
}

/// 工法種別。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum ConstructionMethod {
    WoodPostAndBeam,
    WoodTwoByFour,
    LightSteel,
    Rc,
}

/// 階。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Floor {
    pub id: FloorId,
    pub floor_index: i32,
    pub name: String,
    pub fl_elevation: Mm,
    pub floor_height: Mm,
    pub default_ceiling_height: Mm,
    pub rooms: Vec<Room>,
    pub walls: Vec<Wall>,
    pub columns: Vec<Column>,
    pub openings: Vec<Opening>,
    pub stairs: Vec<Stair>,
}

/// 部屋。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Room {
    pub id: RoomId,
    pub name: String,
    pub kind: RoomKind,
    /// 壁芯基準の部屋境界ポリゴン。
    pub polygon: Vec<Point2>,
    pub ceiling_height_override: Option<Mm>,
    pub is_void: bool,
    pub finish_ref_id: Option<MaterialRefId>,
    /// 施主メモ（AI プロンプト投入時はデータ扱いとし命令解釈しない）。
    pub notes: String,
}

/// 部屋種別。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum RoomKind {
    Living,
    Kitchen,
    Bedroom,
    Bathroom,
    Toilet,
    Washroom,
    Entrance,
    Hallway,
    Storage,
    Balcony,
    Void,
    Other,
}

/// 壁。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Wall {
    pub id: WallId,
    pub start: Point2,
    pub end: Point2,
    pub thickness: Mm,
    pub height: Mm,
    pub role: WallRole,
    pub is_load_bearing: bool,
    pub material_ref_id: Option<MaterialRefId>,
}

/// 壁役割。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum WallRole {
    Exterior,
    InteriorPartition,
}

/// 柱。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Column {
    pub id: ColumnId,
    pub position: Point2,
    pub width: Mm,
    pub depth: Mm,
    pub kind: ColumnKind,
}

/// 柱種別。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum ColumnKind {
    Through,
    Post,
}

/// 建具（ドア・窓）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Opening {
    pub id: OpeningId,
    pub wall_id: WallId,
    pub kind: OpeningKind,
    /// 壁始点から開口始端までの壁方向距離（>= 0）。
    pub offset_from_start: Mm,
    pub width: Mm,
    pub height: Mm,
    pub sill_height: Mm,
    pub swing_side: SwingSide,
    pub swing_direction: SwingDirection,
}

/// 建具種別。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum OpeningKind {
    HingedDoor,
    SlidingDoor,
    DoubleDoor,
    Window,
    FixedWindow,
}

/// 建具の勝手（壁始点→終点方向から見た左右）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum SwingSide {
    Left,
    Right,
}

/// 建具の開閉方向。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum SwingDirection {
    Pull,
    Push,
    SlidePositive,
    SlideNegative,
    None,
}

/// 階段。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Stair {
    pub id: StairId,
    pub kind: StairKind,
    pub footprint: Vec<Point2>,
    pub width: Mm,
    pub step_count: u16,
    pub riser_height: Mm,
    pub tread_depth: Mm,
    pub from_floor: FloorId,
    pub to_floor: FloorId,
}

/// 階段種別。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum StairKind {
    Straight,
    LShaped,
    UShaped,
}

/// 屋根基礎データ。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Roof {
    pub kind: RoofKind,
    /// 寸勾配（例: 35 = 3.5 寸勾配、Flat は 0）。
    pub pitch_ratio_tenths: u32,
    pub eaves_overhang: Mm,
    pub ridge_elevation: Mm,
    pub material_ref_id: Option<MaterialRefId>,
}

/// 屋根形状。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum RoofKind {
    Gable,
    Hip,
    Shed,
    Flat,
}
