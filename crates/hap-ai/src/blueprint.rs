use hap_model::{FloorId, Mm, RoofKind, RoomKind, StairCornerStyle, StairKind, StairTurnDirection};
use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::budget::CardinalSide;

fn default_subdivision() -> u8 {
    1
}

fn default_door_pref() -> DoorPreference {
    DoorPreference::Hinged
}

fn default_window_style() -> WindowStyle {
    WindowStyle::StandardWindow
}

/// Blueprint コンパイル対象範囲。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "mode", rename_all = "snake_case", deny_unknown_fields)]
pub enum BlueprintScope {
    FullBuilding,
    FloorOnly { floor_id: FloorId },
}

/// グリッド矩形（左下セル `(x, y)` 0-indexed、幅 `w`、奥行 `h`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GridRect {
    pub x: u16,
    pub y: u16,
    pub w: u16,
    pub h: u16,
}

/// Blueprint 部屋宣言（1〜2 矩形推奨、最大 4 矩形和集合）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BlueprintRoom {
    pub key: String,
    pub name: String,
    pub kind: RoomKind,
    pub rects: Vec<GridRect>,
    #[serde(default)]
    pub ceiling_height_override: Option<Mm>,
}

/// Blueprint 階段宣言（1F では独立セル占有、2F は同矩形に `Void` 自動生成）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BlueprintStair {
    pub rect: GridRect,
    pub kind: StairKind,
    pub from_floor_index: i32,
    pub to_floor_index: i32,
    pub entry_side_1f: CardinalSide,
    pub exit_side_2f: CardinalSide,
    #[serde(default)]
    pub turn_direction: StairTurnDirection,
    #[serde(default)]
    pub corner_style: StairCornerStyle,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum DoorPreference {
    Hinged,
    Sliding,
    Double,
    OpenPassage,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BlueprintDoor {
    pub from: String,
    pub to: String,
    #[serde(default = "default_door_pref")]
    pub prefer: DoorPreference,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum WindowStyle {
    SweepWindow,
    StandardWindow,
    HighSideWindow,
    SmallWindow,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BlueprintWindow {
    pub room: String,
    pub side: CardinalSide,
    #[serde(default = "default_window_style")]
    pub style: WindowStyle,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BlueprintFloor {
    pub floor_index: i32,
    pub name: String,
    pub rooms: Vec<BlueprintRoom>,
    pub doors: Vec<BlueprintDoor>,
    #[serde(default)]
    pub windows: Vec<BlueprintWindow>,
}

/// Stage 3 `compile_floorplan_blueprint` 入力スキーマ。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CompileFloorplanBlueprintArgs {
    pub scope: BlueprintScope,
    #[serde(default = "default_subdivision")]
    pub subdivision: u8,
    pub grid_cols: u16,
    pub grid_rows: u16,
    pub floors: Vec<BlueprintFloor>,
    #[serde(default)]
    pub stairs: Vec<BlueprintStair>,
    #[serde(default)]
    pub roof_kind: Option<RoofKind>,
    pub idempotency_key: String,
    pub rationale: String,
}

/// Stage 3 Blueprint コンパイルエラー。
#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum BlueprintCompileError {
    #[error(
        "document contains locked elements; use floor_only on unlocked floor or propose_layout_patch"
    )]
    DocumentContainsLockedElement,

    #[error("target floor {floor_id} contains locked elements; fall back to propose_layout_patch")]
    FloorContainsLockedElement { floor_id: FloorId },

    #[error("invalid blueprint input: {0}")]
    InvalidInput(String),

    #[error("blueprint compilation/validation failed")]
    ValidationFailed {
        rule_ids: Vec<String>,
        diagnostics: Vec<String>,
        ascii_grid: String,
    },
}
