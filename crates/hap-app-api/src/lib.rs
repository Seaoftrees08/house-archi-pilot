pub mod ipc_server;
pub use ipc_server::{
    ExternalProposalPayload, IPC_PROTOCOL_VERSION, IpcServerState, IpcSessionInfo,
    IpcValidationOutcome, LoopbackIpcHandle, MAX_IPC_BODY_BYTES, constant_time_eq,
    generate_bearer_token, load_and_validate_pending_proposal_file, remove_ipc_session_file,
    revalidate_external_proposal, start_loopback_ipc_server, validate_ipc_http_headers,
    write_ipc_session_file,
};

use std::collections::{BTreeMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::Arc;

pub use hap_ai::{
    AiActivityEvent, AiProviderError, AiRunTrace, AiSettings, AiSettingsError, AiWorkflowError,
    AiWorkflowState, ChatTurn, CredentialError, CredentialStore, DEFAULT_BRAVE_KEY_ID,
    DEFAULT_MAX_RETRIES, DEFAULT_MAX_TOOL_STEPS, DEFAULT_PROVIDER_TIMEOUT_SECS,
    DEFAULT_REVIEWER_MAX_ROUNDS, DEFAULT_TAVILY_KEY_ID, DEFAULT_WEB_SEARCH_MAX_CALLS_PER_TURN,
    DetachedAiInput, DetachedAiOutcome, DetachedReviewInput, DetachedReviewOutcome,
    EncryptedVaultCredentialStore, FloorplanReviewReport, InMemoryCredentialStore,
    InMemoryVaultBackend, LegacyCredentialMigrator, LlmProvider, MAX_MAX_TOOL_STEPS,
    MAX_REVIEWER_MAX_ROUNDS, MAX_WEB_SEARCH_CALLS_PER_TURN, MIN_MAX_TOOL_STEPS,
    MIN_REVIEWER_MAX_ROUNDS, MIN_WEB_SEARCH_CALLS_PER_TURN, ManagedCredentialStore,
    MasterKeyBackend, OsKeyringCredentialStore, OsKeyringMasterKeyBackend,
    OutboundAiContextPreview, PendingProposal, ProviderFactory, ProviderKind, ProviderProfile,
    RequirementCheckItem, ReviewIssue, ReviewIssueSeverity, ReviewVerdict, ReviewerConfig,
    SanitizedIntakeContext, SecretRef, ThinkingEffort, UnavailableVaultCredentialStore,
    VaultKdfMode, VaultStatusMode, WebSearchProviderKind, WebSearchSettings,
    build_outbound_ai_context_preview, build_sanitized_intake_context, evaluate_must_have_checks,
    fetch_provider_models, load_ai_settings, sanitize_secrets, save_ai_settings,
    validate_cli_command, validate_local_endpoint,
};
use hap_ai::{
    AiOrchestrator, HttpWebResearchBackend, WebResearchConfig, execute_detached_ai,
    execute_detached_ai_with_activities, execute_detached_review_with_activities,
};
use hap_engine::{ChangeSource, EngineError, PatchBatch, PatchEngine, PatchOp};
use hap_estimator::{EstimateSummary, EstimatorError, estimate_project};
use hap_model::fixtures::starter_project;
pub use hap_model::{
    ALL_DESIGN_PRINCIPLE_AXES, ALL_EVALUATION_CATEGORIES, AiActivityItem, AiActivityKind,
    AiActivityStatus, AiChatMessageRecord, AiSessionRecord, AreaUnit, AreaValue, CardinalSide,
    CirculationGoalPriority, CirculationPreferences, CirculationRequestValue,
    CirculationTemplateId, Column, ColumnId, ColumnKind, ConstructionMethod, DesignBrief,
    DesignPrincipleAxis, EvaluationCategory, Fixture, FixtureId, FixtureSpec, Floor, FloorId,
    FurnitureDimMm, FurnitureGuideKind, HandoverOpenItem, IntakeAnswer, IntakeAnswerStatus,
    IntakeGenerationSnapshot, IntakeSiteMode, IntakeSource, IntakeValue, KitchenLayout,
    LifestyleCirculationGoal, LockTarget, MaterialRefId, Mm, ModuleGrid, OpenItemOwner, Opening,
    OpeningId, OpeningKind, OpeningSemanticRole, PluginId, Point2, ProjectDocument, ProjectIntake,
    RequirementItem, RequirementPolarity, RequirementPredicate, RequirementPriority,
    RequirementTimeScope, RoadEdge, Roof, RoofKind, Room, RoomId, RoomKind, RoomRequestValue, Site,
    SiteRegulations, Stair, StairCornerStyle, StairId, StairKind, StairTurnDirection,
    StoredBlueprintSnapshot, SwingDirection, SwingSide, ToiletStyle, VanityStyle, Wall, WallId,
    WallRole, WebCitation, clamp_web_citations,
};
use hap_plugin_api::{PluginError, PluginExtensionPatch, PluginHost};
use hap_storage::{
    AssetPayload, StorageError, delete_intake_draft, load_intake_draft, load_project,
    save_intake_draft, save_project, write_live_scene_snapshot,
};
pub use hap_validator::{
    BuildingCirculationAnalysis, CirculationEdgeKind, CirculationOverlayEdge,
    EvaluationCategoryRow, EvaluationDiffEntry, FloorTsuboEntry, FloorplanEvaluationReport,
    LifestyleGoalResult, LifestyleGoalStatus, PlanQualityDeduction, PlanQualityScore,
    RequirementEvaluationItem, RequirementEvaluationStatus, SiteRatioSummary, ValidationConfig,
    ValidationProfile, ValidationReport, analyze_building_circulation,
    build_handover_memo_markdown, compute_site_ratio_summary, diff_evaluation_reports,
    evaluate_floorplan_against_intake, geometry, plain_explanation_for_rule,
    score_floorplan_quality, validate_document,
};
use serde::{Deserialize, Serialize};
use thiserror::Error;
use tokio::sync::watch;

fn room_polygon_area_m2(poly: &[Point2]) -> f64 {
    if poly.len() < 3 {
        return 0.0;
    }
    let mut sum: i128 = 0;
    for i in 0..poly.len() {
        let a = poly[i];
        let b = poly[(i + 1) % poly.len()];
        sum += a.x.0 as i128 * b.y.0 as i128 - b.x.0 as i128 * a.y.0 as i128;
    }
    sum.unsigned_abs() as f64 / 2_000_000.0
}

/// Milestone 3 向け重量計算種別（予約枠）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum CalculationKind {
    WallQuantityMilestone3,
    EnergyMilestone3,
    VentilationMilestone3,
}

/// UI 上の現在選択対象。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum SelectionTarget {
    #[default]
    None,
    Site,
    Roof,
    Floor {
        id: FloorId,
    },
    Room {
        id: RoomId,
    },
    Wall {
        id: WallId,
    },
    Column {
        id: ColumnId,
    },
    Opening {
        id: OpeningId,
    },
    Stair {
        id: StairId,
    },
    Fixture {
        id: FixtureId,
    },
}

/// 選択中要素の現在パラメータと有効ロック状態（Properties パネル表示用）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum SelectedElementProperties {
    Site {
        site: Site,
        is_effectively_locked: bool,
    },
    Roof {
        roof: Roof,
        is_effectively_locked: bool,
    },
    Floor {
        floor_id: FloorId,
        floor_index: i32,
        name: String,
        fl_elevation_mm: i64,
        floor_height_mm: i64,
        default_ceiling_height_mm: i64,
        is_effectively_locked: bool,
    },
    Room {
        floor_id: FloorId,
        room: Room,
        is_effectively_locked: bool,
    },
    Wall {
        floor_id: FloorId,
        wall: Wall,
        is_effectively_locked: bool,
    },
    Column {
        floor_id: FloorId,
        column: Column,
        is_effectively_locked: bool,
    },
    Opening {
        floor_id: FloorId,
        opening: Opening,
        is_effectively_locked: bool,
    },
    Stair {
        floor_id: FloorId,
        stair: Stair,
        is_effectively_locked: bool,
    },
    Fixture {
        floor_id: FloorId,
        fixture: FixtureViewDto,
        is_effectively_locked: bool,
    },
}

/// 薄い UI 層から Core へ送信する単一コマンド列挙型。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "command", rename_all = "snake_case", deny_unknown_fields)]
pub enum UiCommand {
    NewProject {
        name: String,
        grid: ModuleGrid,
    },
    OpenProject {
        path: PathBuf,
    },
    SaveProject {
        path: PathBuf,
    },
    ApplyHumanPatch {
        batch: PatchBatch,
    },
    Undo,
    Redo,
    SetLock {
        target: LockTarget,
        locked: bool,
    },
    SelectElement {
        target: SelectionTarget,
    },
    SetActiveFloor {
        floor_id: FloorId,
    },
    UpdateAiSettings {
        settings: AiSettings,
    },
    SubmitAiPrompt {
        prompt: String,
    },
    ApproveAiProposal {
        run_id: String,
        idempotency_key: String,
        expected_base_revision: u64,
    },
    RejectAiProposal {
        run_id: String,
        #[serde(default)]
        reason: Option<String>,
    },
    TriggerHeavyCalculation {
        kind: CalculationKind,
    },
    SaveIntakeDraft {
        draft: ProjectIntake,
    },
    ResumeIntakeDraft,
    DiscardIntakeDraft,
    ApproveIntakeRequirements {
        expected_base_revision: u64,
        intake: Box<ProjectIntake>,
        #[serde(default)]
        site: Option<Site>,
        #[serde(default)]
        design_brief: Option<DesignBrief>,
        #[serde(default)]
        circulation_preferences: Option<CirculationPreferences>,
    },
    ImportPendingProposalFile {
        path: PathBuf,
    },
}

/// 座標点を指定された `ModuleGrid` の最近接グリッド座標へスナップする純粋関数。
pub fn snap_point_to_grid(point: Point2, grid: ModuleGrid) -> Point2 {
    let pitch = grid.pitch_mm().0;
    if pitch <= 0 {
        return point;
    }
    Point2 {
        x: Mm(snap_scalar_to_pitch(point.x.0, pitch)),
        y: Mm(snap_scalar_to_pitch(point.y.0, pitch)),
    }
}

fn snap_scalar_to_pitch(value: i64, pitch: i64) -> i64 {
    let v = value as i128;
    let p = pitch as i128;
    let snapped = if v >= 0 {
        ((v + p / 2) / p) * p
    } else {
        ((v - p / 2) / p) * p
    };
    snapped.clamp(i64::MIN as i128, i64::MAX as i128) as i64
}

/// 描画用の部屋 DTO（Read-Only）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RoomViewDto {
    pub id: String,
    pub name: String,
    pub kind: RoomKind,
    pub polygon: Vec<Point2>,
    pub ceiling_height_override_mm: Option<i64>,
    pub is_void: bool,
    pub finish_ref_id: Option<MaterialRefId>,
    pub notes: String,
    pub is_locked: bool,
}

/// 描画用の壁 DTO（Read-Only）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WallViewDto {
    pub id: String,
    pub start: Point2,
    pub end: Point2,
    pub thickness_mm: i64,
    pub height_mm: i64,
    pub role: WallRole,
    pub is_load_bearing: bool,
    pub material_ref_id: Option<MaterialRefId>,
    pub is_locked: bool,
}

/// 描画用の柱 DTO（Read-Only）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ColumnViewDto {
    pub id: String,
    pub position: Point2,
    pub width_mm: i64,
    pub depth_mm: i64,
    pub kind: ColumnKind,
    pub is_locked: bool,
}

/// 2D 整数線分 DTO。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Segment2ViewDto {
    pub start: Point2,
    pub end: Point2,
}

/// 階段踏面線 DTO。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StairTreadLineViewDto {
    pub segment: Segment2ViewDto,
    pub is_above_cut: bool,
    pub step_index: u16,
}

/// 階段 2D 建築ジオメトリ DTO（Read-Only）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StairGeometryViewDto {
    pub resolved_entry_side: CardinalSide,
    pub resolved_exit_side: CardinalSide,
    pub tread_lines: Vec<StairTreadLineViewDto>,
    pub landing_polygons: Vec<Vec<Point2>>,
    pub walk_path: Vec<Point2>,
    pub lower_walk_path: Vec<Point2>,
    pub cut_line: Option<Segment2ViewDto>,
    pub up_label_pos: Point2,
    pub dn_label_pos: Point2,
    pub entry_opening_edge: Segment2ViewDto,
    pub exit_opening_edge: Segment2ViewDto,
    pub upper_guardrail_edges: Vec<Segment2ViewDto>,
    pub center_divider: Option<Segment2ViewDto>,
    pub straight_run_mm: i64,
    pub straight_tread_count: u16,
    pub min_winder_tread_at_300mm: Option<i64>,
}

/// 到達階（2F/3F）に投影される下階階段 DTO（Read-Only）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct IncomingStairViewDto {
    pub id: String,
    pub from_floor_id: String,
    pub from_floor_name: String,
    pub kind: StairKind,
    pub footprint: Vec<Point2>,
    pub step_count: u16,
    pub corner_style: StairCornerStyle,
    pub turn_direction: StairTurnDirection,
    pub geometry: StairGeometryViewDto,
    pub is_locked: bool,
}

/// 外周寸法線 DTO（Read-Only）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DimensionLineViewDto {
    pub start: Point2,
    pub end: Point2,
    pub length_mm: i64,
    pub side_name: String,
    pub offset_mm: i64,
}

/// 描画用の建具 DTO（Read-Only、壁上の開始/終了座標および意味役割を解決済み）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OpeningViewDto {
    pub id: String,
    pub wall_id: String,
    pub kind: OpeningKind,
    pub offset_from_start_mm: i64,
    pub width_mm: i64,
    pub height_mm: i64,
    pub sill_height_mm: i64,
    pub swing_side: SwingSide,
    pub swing_direction: SwingDirection,
    pub start: Point2,
    pub end: Point2,
    pub wall_role: WallRole,
    pub wall_thickness_mm: i64,
    pub semantic_role: OpeningSemanticRole,
    pub exterior_normal_x1000: Option<Point2>,
    pub is_locked: bool,
}

/// 描画用の階段 DTO（Read-Only）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StairViewDto {
    pub id: String,
    pub kind: StairKind,
    pub footprint: Vec<Point2>,
    pub width_mm: i64,
    pub step_count: u16,
    pub riser_height_mm: i64,
    pub tread_depth_mm: i64,
    pub from_floor: String,
    pub to_floor: String,
    pub entry_side: Option<CardinalSide>,
    pub exit_side: Option<CardinalSide>,
    pub turn_direction: StairTurnDirection,
    pub corner_style: StairCornerStyle,
    pub geometry: StairGeometryViewDto,
    pub is_locked: bool,
}

/// 描画用の敷地 DTO（Read-Only）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SiteViewDto {
    pub boundary: Vec<Point2>,
    pub north_azimuth_deg: f64,
    pub road_edges: Vec<RoadEdge>,
    pub regulations: SiteRegulations,
    pub is_locked: bool,
}

/// 描画用の屋根 DTO（Read-Only）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RoofViewDto {
    pub kind: RoofKind,
    pub pitch_ratio_tenths: u32,
    pub eaves_overhang_mm: i64,
    pub ridge_elevation_mm: i64,
    pub material_ref_id: Option<MaterialRefId>,
    pub is_locked: bool,
}

/// 描画用の階 DTO（Read-Only）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FixtureViewDto {
    pub id: String,
    pub room_id: Option<String>,
    pub name: String,
    pub spec: FixtureSpec,
    pub origin: Point2,
    pub polygon: Vec<Point2>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub secondary_polygons: Vec<Vec<Point2>>,
    pub facing: CardinalSide,
    pub width_mm: i64,
    pub depth_mm: i64,
    pub height_mm: i64,
    pub elevation_mm: i64,
    pub preset_id: Option<String>,
    pub is_auto_placed: bool,
    pub is_locked: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FurnitureGuideViewDto {
    pub room_id: String,
    pub kind: FurnitureGuideKind,
    pub polygon: Vec<Point2>,
    pub facing: CardinalSide,
    pub width_mm: i64,
    pub depth_mm: i64,
    pub label: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FloorViewDto {
    pub id: String,
    pub floor_index: i32,
    pub name: String,
    pub fl_elevation_mm: i64,
    pub floor_height_mm: i64,
    pub default_ceiling_height_mm: i64,
    pub rooms: Vec<RoomViewDto>,
    pub walls: Vec<WallViewDto>,
    pub columns: Vec<ColumnViewDto>,
    pub openings: Vec<OpeningViewDto>,
    pub stairs: Vec<StairViewDto>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub incoming_stairs: Vec<IncomingStairViewDto>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub outer_dimensions: Vec<DimensionLineViewDto>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fixtures: Vec<FixtureViewDto>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub furniture_guides: Vec<FurnitureGuideViewDto>,
    pub is_locked: bool,
}

fn fixture_to_dto(
    doc: &ProjectDocument,
    floor: &Floor,
    fx: &Fixture,
    is_auto_placed: bool,
) -> FixtureViewDto {
    let geom = geometry::compute_fixture_polygons(fx);
    let is_locked = if is_auto_placed {
        doc.locks
            .is_effectively_locked(doc, &LockTarget::Floor(floor.id))
    } else {
        doc.locks
            .is_effectively_locked(doc, &LockTarget::Fixture(fx.id))
    };
    FixtureViewDto {
        id: fx.id.to_string(),
        room_id: fx.room_id.map(|r| r.to_string()),
        name: fx.name.clone(),
        spec: fx.spec.clone(),
        origin: fx.origin,
        polygon: geom.polygon,
        secondary_polygons: geom.secondary_polygons,
        facing: fx.facing,
        width_mm: fx.width.0,
        depth_mm: fx.depth.0,
        height_mm: fx.height.0,
        elevation_mm: fx.elevation.0,
        preset_id: fx.preset_id.clone(),
        is_auto_placed,
        is_locked,
    }
}

fn build_floor_fixture_dtos(doc: &ProjectDocument, floor: &Floor) -> Vec<FixtureViewDto> {
    let mut out: Vec<FixtureViewDto> = floor
        .fixtures
        .iter()
        .map(|fx| fixture_to_dto(doc, floor, fx, false))
        .collect();
    let explicit_rooms: std::collections::BTreeSet<RoomId> =
        floor.fixtures.iter().filter_map(|fx| fx.room_id).collect();
    for room in &floor.rooms {
        if explicit_rooms.contains(&room.id) {
            continue;
        }
        for fx in geometry::compute_default_room_fixtures(floor, room) {
            out.push(fixture_to_dto(doc, floor, &fx, true));
        }
    }
    out
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FloorplanViewModel {
    pub floors: Vec<FloorViewDto>,
    pub site: SiteViewDto,
    pub roof: RoofViewDto,
    pub building_footprint_offset: Point2,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub circulation: Option<BuildingCirculationAnalysis>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PropertiesViewModel {
    pub project_name: String,
    pub revision: u64,
    pub module_grid: ModuleGrid,
    pub construction_method: ConstructionMethod,
    pub site_locked: bool,
    pub roof_locked: bool,
    pub can_undo: bool,
    pub can_redo: bool,
    pub is_dirty: bool,
    pub current_file_path: Option<String>,
    pub active_floor_id: Option<FloorId>,
    pub selection: SelectionTarget,
    pub selected_properties: Option<SelectedElementProperties>,
    #[serde(default)]
    pub circulation_preferences: CirculationPreferences,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DiagnosticsViewModel {
    pub report: ValidationReport,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub explanations: BTreeMap<String, String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EstimateViewModel {
    pub summary: Option<EstimateSummary>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub site_ratios: Option<SiteRatioSummary>,
}

/// 提案前後での各室面積変化 DTO。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RoomAreaDeltaDto {
    pub floor_name: String,
    pub room_name: String,
    pub before_tatami: Option<f64>,
    pub after_tatami: Option<f64>,
    pub delta_tatami: f64,
}

/// 承認待ち AI 提案の意味のある差分要約 DTO（Slice A）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DiffSummaryDto {
    pub room_area_changes: Vec<RoomAreaDeltaDto>,
    pub total_tsubo_before: f64,
    pub total_tsubo_after: f64,
    pub score_before: Option<u8>,
    pub score_after: Option<u8>,
    pub resolved_diagnostics_count: usize,
    pub new_diagnostics_count: usize,
    pub must_have_checks: Vec<RequirementCheckItem>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PendingAiDiffViewModel {
    pub run_id: String,
    pub base_revision: u64,
    pub idempotency_key: String,
    pub rationale: String,
    pub operations: Vec<PatchOp>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub designer_profile_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary: Option<DiffSummaryDto>,
    #[serde(default)]
    pub preview_only: bool,
    #[serde(default)]
    pub requirements_version: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub evaluation_report: Option<FloorplanEvaluationReport>,
}

/// 個別 AI チャットセッションの ViewModel サマリ（Read-Only）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AiSessionSummaryDto {
    pub session_id: String,
    pub title: String,
    pub created_at: String,
    pub updated_at: String,
    pub profile_id: Option<String>,
    pub thinking_effort: ThinkingEffort,
    pub state_name: String,
    pub message_count: usize,
    pub has_pending_diff: bool,
    pub is_running: bool,
    pub messages: Vec<AiChatMessageRecord>,
    pub pending_ai_diff: Option<PendingAiDiffViewModel>,
    pub ai_state: AiWorkflowState,
    pub last_ai_trace: Option<AiRunTrace>,
}

/// UI 層へ返す Read-Only スナップショット。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ViewModel {
    pub floorplan: FloorplanViewModel,
    pub properties: PropertiesViewModel,
    pub diagnostics: DiagnosticsViewModel,
    pub estimate: EstimateViewModel,
    pub pending_ai_diff: Option<PendingAiDiffViewModel>,
    pub ai_state: AiWorkflowState,
    pub ai_settings: AiSettings,
    pub configured_secret_keys: Vec<String>,
    pub last_ai_trace: Option<AiRunTrace>,
    pub ai_chat_history: Vec<AiChatMessageRecord>,
    pub active_session_id: String,
    pub ai_sessions: Vec<AiSessionSummaryDto>,
    pub vault_status: VaultStatusMode,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub design_brief: Option<DesignBrief>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quality_score: Option<PlanQualityScore>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub intake: Option<ProjectIntake>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub intake_draft: Option<ProjectIntake>,
    #[serde(default)]
    pub intake_draft_revision_diverged: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outbound_ai_preview: Option<OutboundAiContextPreview>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub evaluation_report: Option<FloorplanEvaluationReport>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub handover_memo_markdown: Option<String>,
}

/// Core からの通知イベント。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "event", rename_all = "snake_case", deny_unknown_fields)]
pub enum DomainEvent {
    DocumentUpdated {
        revision: u64,
    },
    AiStateChanged {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        session_id: Option<String>,
        state_name: String,
    },
    AiActivityUpdated {
        session_id: String,
        run_id: String,
        item: AiActivityItem,
    },
    AiSessionsUpdated,
    VaultStatusChanged {
        status: VaultStatusMode,
    },
    Saved {
        path: String,
    },
    LiveSceneSynced {
        path: String,
        revision: u64,
    },
    SelectionChanged {
        target: SelectionTarget,
    },
    AiSettingsUpdated,
    HeavyCalculationQueued {
        kind: CalculationKind,
    },
    ErrorOccurred {
        message: String,
    },
}

#[derive(Debug, Error)]
pub enum AppError {
    #[error("engine error: {0}")]
    Engine(#[from] EngineError),

    #[error("storage error: {0}")]
    Storage(#[from] StorageError),

    #[error("estimator error: {0}")]
    Estimator(#[from] EstimatorError),

    #[error("ai workflow error: {0}")]
    Ai(#[from] AiWorkflowError),

    #[error("ai provider error: {0}")]
    AiProvider(#[from] AiProviderError),

    #[error("ai settings error: {0}")]
    AiSettings(#[from] AiSettingsError),

    #[error("credential store error: {0}")]
    Credential(#[from] CredentialError),

    #[error("plugin error: {0}")]
    Plugin(#[from] PluginError),

    #[error("element not found: {0}")]
    NotFound(String),

    #[error("ai request is already running")]
    AiBusy,

    #[error("no active AI provider profile is configured")]
    NoActiveAiProfile,

    #[error("review precondition failed: {0}")]
    ReviewPrecondition(String),

    #[error("managed credential store is not configured")]
    CredentialStoreNotManaged,

    #[error("command '{0}' requires async dispatch")]
    RequiresAsyncDispatch(String),

    #[error("diagnostic export error: {0}")]
    DiagnosticExport(String),
}

/// 診断レポート JSON スキーマバージョン。
pub const DIAGNOSTIC_REPORT_SCHEMA_VERSION: u32 = 1;
/// メモリ上に保持する直近 AI 実行診断レコード上限件数。
pub const MAX_RECENT_DIAGNOSTIC_RUNS: usize = 20;

/// バグ報告・デバッグ用の 1 回分の AI 実行診断レコード（秘密情報サニタイズ済み）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AiDiagnosticRunRecord {
    pub recorded_at: String,
    pub session_id: String,
    pub outcome_state: String,
    pub trace: AiRunTrace,
    #[serde(default)]
    pub activities: Vec<AiActivityItem>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub escalation_reason: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub escalation_diagnostics: Vec<String>,
}

/// 診断レポートに含める AI プロファイル要約（API キーや資格情報値は一切含めない）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AiProfileDiagnosticSummary {
    pub id: String,
    pub kind: ProviderKind,
    pub display_name: String,
    pub model_name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cli_command: Option<String>,
    pub timeout_secs: u64,
    pub has_secret_ref: bool,
    pub is_active: bool,
}

/// 診断レポートに含めるプロジェクト状態要約。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DiagnosticProjectSummary {
    pub project_name: String,
    pub revision: u64,
    pub floor_count: usize,
    pub room_count: usize,
    pub wall_count: usize,
    pub opening_count: usize,
    pub stair_count: usize,
}

/// バグ報告用サニタイズ済み診断レポートバンドル。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DiagnosticReportBundle {
    pub report_schema_version: u32,
    pub exported_at: String,
    pub app_version: String,
    pub os: String,
    pub arch: String,
    pub project_summary: DiagnosticProjectSummary,
    pub active_session_id: String,
    pub ai_state: String,
    pub ai_profiles_summary: Vec<AiProfileDiagnosticSummary>,
    pub validation_report: ValidationReport,
    pub active_session_messages: Vec<AiChatMessageRecord>,
    pub recent_ai_runs: Vec<AiDiagnosticRunRecord>,
}

/// 実行中 AI リクエストのキャンセルハンドル（ロック保持不要）。
#[derive(Clone)]
pub struct AiCancelHandle {
    tx: watch::Sender<bool>,
}

impl AiCancelHandle {
    pub fn cancel(&self) -> bool {
        self.tx.send(true).is_ok()
    }
}

/// ロック外で非同期実行するための準備済みコンテキスト。
pub struct PreparedAiExecution {
    session_id: String,
    input: DetachedAiInput,
    provider: Arc<dyn LlmProvider>,
    cancel_rx: watch::Receiver<bool>,
}

impl PreparedAiExecution {
    pub fn session_id(&self) -> &str {
        &self.session_id
    }

    pub fn run_id(&self) -> &str {
        &self.input.run_id
    }

    pub fn selected_element_context(&self) -> Option<&serde_json::Value> {
        self.input.selected_element_context.as_ref()
    }

    pub fn last_rejection_feedback(&self) -> Option<&str> {
        self.input.last_rejection_feedback.as_deref()
    }
}

/// ロック外で別 AI レビューを実行するための準備済みコンテキスト。
pub struct PreparedAiReviewExecution {
    session_id: String,
    input: DetachedReviewInput,
    designer_provider: Arc<dyn LlmProvider>,
    reviewer_provider: Arc<dyn LlmProvider>,
    cancel_rx: watch::Receiver<bool>,
}

impl PreparedAiReviewExecution {
    pub fn session_id(&self) -> &str {
        &self.session_id
    }

    pub fn run_id(&self) -> &str {
        &self.input.pending_proposal.run_id
    }
}

struct AiSessionRuntime {
    record: AiSessionRecord,
    ai: AiOrchestrator,
    review_in_flight: bool,
    last_rejection_reason: Option<String>,
}

const DEFAULT_SESSION_ID: &str = "default";
const DEFAULT_SESSION_TITLE: &str = "新しいチャット";

fn make_default_session_record(messages: Vec<AiChatMessageRecord>) -> AiSessionRecord {
    let now = now_timestamp_string();
    AiSessionRecord {
        session_id: DEFAULT_SESSION_ID.to_string(),
        title: DEFAULT_SESSION_TITLE.to_string(),
        created_at: now.clone(),
        updated_at: now,
        profile_id: None,
        thinking_effort: ThinkingEffort::Medium,
        messages,
    }
}

fn build_session_pool_from_doc(
    doc: &ProjectDocument,
    credential_store: &Arc<dyn CredentialStore>,
    max_retries: u8,
) -> (BTreeMap<String, AiSessionRuntime>, Vec<String>, String) {
    let mut sessions = BTreeMap::new();
    let mut order = Vec::new();
    if doc.ai_sessions.is_empty() {
        let rec = make_default_session_record(doc.ai_chat_history.clone());
        let mut ai = AiOrchestrator::new(credential_store.clone());
        let _ = ai.set_max_retries(max_retries);
        let id = rec.session_id.clone();
        sessions.insert(
            id.clone(),
            AiSessionRuntime {
                record: rec,
                ai,
                review_in_flight: false,
                last_rejection_reason: None,
            },
        );
        order.push(id.clone());
        return (sessions, order, id);
    }

    for rec in &doc.ai_sessions {
        if sessions.contains_key(&rec.session_id) {
            continue;
        }
        let mut ai = AiOrchestrator::new(credential_store.clone());
        let _ = ai.set_max_retries(max_retries);
        let id = rec.session_id.clone();
        sessions.insert(
            id.clone(),
            AiSessionRuntime {
                record: rec.clone(),
                ai,
                review_in_flight: false,
                last_rejection_reason: None,
            },
        );
        order.push(id);
    }
    let active_id = order
        .first()
        .cloned()
        .unwrap_or_else(|| DEFAULT_SESSION_ID.to_string());
    (sessions, order, active_id)
}

fn is_session_running(ai: &AiOrchestrator) -> bool {
    matches!(
        ai.state(),
        AiWorkflowState::CollectingContext
            | AiWorkflowState::GeneratingPatch
            | AiWorkflowState::Validating
    )
}

fn derive_session_title_from_prompt(prompt: &str) -> String {
    let first_line = prompt.lines().next().unwrap_or("").trim();
    if first_line.is_empty() {
        return DEFAULT_SESSION_TITLE.to_string();
    }
    let mut chars = first_line.chars();
    let preview: String = chars.by_ref().take(24).collect();
    if chars.next().is_some() {
        format!("{preview}…")
    } else {
        preview
    }
}

/// 単一 `ProjectDocument` を保持し、全 Core クレートを調停する薄い UI 向けファサード。
pub struct AppController {
    engine: PatchEngine,
    sessions: BTreeMap<String, AiSessionRuntime>,
    session_order: Vec<String>,
    active_session_id: String,
    credential_store: Arc<dyn CredentialStore>,
    managed_store: Option<Arc<dyn ManagedCredentialStore>>,
    ai_settings: AiSettings,
    ai_settings_path: Option<PathBuf>,
    plugin_host: PluginHost,
    live_scene_dir: Option<PathBuf>,
    assets: Vec<AssetPayload>,
    last_report: ValidationReport,
    last_estimate: Option<EstimateSummary>,
    last_quality_score: Option<PlanQualityScore>,
    lock_op_seq: u64,
    saved_revision: Option<u64>,
    plugin_dirty: bool,
    current_file_path: Option<String>,
    active_floor_id: Option<FloorId>,
    selection: SelectionTarget,
    recent_ai_runs: VecDeque<AiDiagnosticRunRecord>,
    intake_draft_dir: Option<PathBuf>,
    intake_draft: Option<ProjectIntake>,
    intake_draft_revision_diverged: bool,
}

impl AppController {
    pub fn new(
        doc: ProjectDocument,
        live_scene_dir: Option<PathBuf>,
        credential_store: Arc<dyn CredentialStore>,
    ) -> Self {
        Self::build_internal(doc, live_scene_dir, credential_store, None, None)
    }

    pub fn with_managed_store(
        doc: ProjectDocument,
        live_scene_dir: Option<PathBuf>,
        managed_store: Arc<dyn ManagedCredentialStore>,
        ai_settings_path: Option<PathBuf>,
    ) -> Self {
        let cred: Arc<dyn CredentialStore> = managed_store.clone();
        Self::build_internal(
            doc,
            live_scene_dir,
            cred,
            Some(managed_store),
            ai_settings_path,
        )
    }

    pub fn with_default_store(doc: ProjectDocument, live_scene_dir: Option<PathBuf>) -> Self {
        let mem = Arc::new(InMemoryCredentialStore::default());
        Self::with_managed_store(doc, live_scene_dir, mem, None)
    }

    pub fn new_empty(name: &str, grid: ModuleGrid, live_scene_dir: Option<PathBuf>) -> Self {
        Self::with_default_store(starter_project(name, grid), live_scene_dir)
    }

    pub fn with_validation_profile(mut self, profile: ValidationProfile) -> Self {
        self.set_validation_profile(profile);
        self
    }

    pub fn set_validation_profile(&mut self, profile: ValidationProfile) {
        let mut cfg = self.engine.validation_config().clone();
        cfg.profile = profile;
        self.engine.set_validation_config(cfg);
        self.recompute_derived();
    }

    fn build_internal(
        doc: ProjectDocument,
        live_scene_dir: Option<PathBuf>,
        credential_store: Arc<dyn CredentialStore>,
        managed_store: Option<Arc<dyn ManagedCredentialStore>>,
        ai_settings_path: Option<PathBuf>,
    ) -> Self {
        let initial_rev = doc.revision;
        let initial_floor_id = doc.building.floors.first().map(|f| f.id);
        let (sessions, session_order, active_session_id) =
            build_session_pool_from_doc(&doc, &credential_store, DEFAULT_MAX_RETRIES);
        let intake_draft_dir = ai_settings_path
            .as_deref()
            .and_then(Path::parent)
            .map(Path::to_path_buf);
        let engine = PatchEngine::new(doc);
        let mut controller = Self {
            engine,
            sessions,
            session_order,
            active_session_id,
            credential_store,
            managed_store,
            ai_settings: AiSettings::default(),
            ai_settings_path,
            plugin_host: PluginHost::new(),
            live_scene_dir,
            assets: Vec::new(),
            last_report: ValidationReport::default(),
            last_estimate: None,
            last_quality_score: None,
            lock_op_seq: 0,
            saved_revision: Some(initial_rev),
            plugin_dirty: false,
            current_file_path: None,
            active_floor_id: initial_floor_id,
            selection: SelectionTarget::None,
            recent_ai_runs: VecDeque::new(),
            intake_draft_dir,
            intake_draft: None,
            intake_draft_revision_diverged: false,
        };
        controller.recompute_derived();
        controller
    }

    fn active_session(&self) -> &AiSessionRuntime {
        self.sessions
            .get(&self.active_session_id)
            .or_else(|| self.sessions.values().next())
            .expect("at least one AI session must exist")
    }

    fn invalidate_pending_proposals_if_stale(&mut self) {
        let current_rev = self.engine.document().revision;
        for sess in self.sessions.values_mut() {
            let stale_run_id = match sess.ai.state() {
                AiWorkflowState::WaitingForApproval(p) if p.base_revision != current_rev => {
                    Some(p.run_id.clone())
                }
                _ => None,
            };
            if let Some(rid) = stale_run_id {
                let _ = sess.ai.reject_proposal(&rid);
            }
        }
    }

    /// 提案 `p.batch` を複製 `PatchEngine` に適用した**提案後の仮ドキュメント**を構築する。
    fn simulate_proposal_doc(&self, p: &PendingProposal) -> Option<ProjectDocument> {
        let mut probe = PatchEngine::new(self.engine.document().clone());
        let mut batch = p.batch.clone();
        batch.source = ChangeSource::Human;
        probe.apply(&batch).ok()?;
        Some(probe.document().clone())
    }

    /// 現在の検証設定を参照する（IPC サーバー同期用）。
    pub fn validation_config(&self) -> &ValidationConfig {
        self.engine.validation_config()
    }

    /// いずれかのセッションに承認待ち提案が存在するかを返す。
    pub fn has_pending_proposal(&self) -> bool {
        self.sessions
            .values()
            .any(|s| matches!(s.ai.state(), AiWorkflowState::WaitingForApproval(_)))
    }

    /// 現在開いている保存ファイルのパス（未保存の新規プロジェクトは `None`）。
    pub fn current_file_path(&self) -> Option<&str> {
        self.current_file_path.as_deref()
    }

    /// 外部 IPC / `.pending-proposal.json` からの提案を再検証し、`WAITING_FOR_APPROVAL` へ登録する。
    pub fn ingest_external_proposal(
        &mut self,
        payload: ExternalProposalPayload,
    ) -> (IpcValidationOutcome, Vec<DomainEvent>) {
        let has_pending = self.has_pending_proposal();
        let outcome = revalidate_external_proposal(
            self.engine.document(),
            self.engine.validation_config(),
            has_pending,
            &payload,
        );
        if outcome.status_code != 200 {
            return (outcome, Vec::new());
        }
        let mut batch = payload.batch;
        batch.source = ChangeSource::AiProposal;
        let report = {
            let mut probe = PatchEngine::new(self.engine.document().clone());
            probe.set_validation_config(self.engine.validation_config().clone());
            match probe.apply_with_profile(&batch, ValidationProfile::BlueprintFull) {
                Ok(res) => res.report,
                Err(_) => {
                    validate_document(self.engine.document(), self.engine.validation_config())
                }
            }
        };
        let run_id = format!("ext-mcp-{}", uuid::Uuid::new_v4());
        let pending = PendingProposal {
            run_id,
            base_revision: payload.base_revision,
            batch,
            rationale: payload.rationale,
            report,
            designer_profile_id: Some("external-mcp".to_string()),
            baseline_score_total: None,
            source_blueprint: None,
            source_budget: None,
            source_zoning: None,
            preview_only: payload.preview_only,
            requirements_version: payload.requirements_version,
        };
        let active_sid = self.active_session_id.clone();
        if let Some(sess) = self.sessions.get_mut(&active_sid) {
            sess.ai.set_external_pending_proposal(pending);
        }
        let events = vec![
            DomainEvent::AiStateChanged {
                session_id: Some(active_sid),
                state_name: "waiting_for_approval".to_string(),
            },
            DomainEvent::AiSessionsUpdated,
        ];
        (outcome, events)
    }

    fn find_session_id_by_run_id(&self, run_id: &str) -> Option<String> {
        for sid in &self.session_order {
            if let Some(sess) = self.sessions.get(sid) {
                let matches_pending = matches!(
                    sess.ai.state(),
                    AiWorkflowState::WaitingForApproval(p) if p.run_id == run_id
                );
                let matches_running = sess.ai.active_run_id() == Some(run_id);
                if matches_pending || matches_running {
                    return Some(sid.clone());
                }
            }
        }
        None
    }

    pub fn vault_status(&self) -> VaultStatusMode {
        self.managed_store
            .as_ref()
            .map(|s| s.vault_status())
            .unwrap_or(VaultStatusMode::OsMasterKey)
    }

    pub fn unlock_secret_vault(&mut self, passphrase: &str) -> Result<Vec<DomainEvent>, AppError> {
        let store = self
            .managed_store
            .as_ref()
            .ok_or(AppError::CredentialStoreNotManaged)?;
        store.unlock_with_passphrase(passphrase)?;
        let candidates = self.ai_settings.collect_all_secret_key_ids();
        store.hydrate_known_key_ids(&candidates);
        Ok(vec![
            DomainEvent::VaultStatusChanged {
                status: store.vault_status(),
            },
            DomainEvent::AiSettingsUpdated,
        ])
    }

    pub fn set_vault_passphrase(
        &mut self,
        passphrase: Option<&str>,
    ) -> Result<Vec<DomainEvent>, AppError> {
        let store = self
            .managed_store
            .as_ref()
            .ok_or(AppError::CredentialStoreNotManaged)?;
        let normalized = passphrase.map(str::trim).filter(|s| !s.is_empty());
        if passphrase.is_some() && normalized.is_none() {
            return Err(CredentialError::InvalidPassphrase.into());
        }
        store.set_passphrase(normalized)?;
        Ok(vec![
            DomainEvent::VaultStatusChanged {
                status: store.vault_status(),
            },
            DomainEvent::AiSettingsUpdated,
        ])
    }

    pub fn resolve_api_key_for_model_fetch(
        &self,
        profile_id: Option<&str>,
        inline_api_key: Option<String>,
    ) -> Option<String> {
        if let Some(inline) = inline_api_key.filter(|s| !s.trim().is_empty()) {
            return Some(inline);
        }
        let pid = profile_id?;
        let profile = self.ai_settings.profiles.iter().find(|p| p.id == pid)?;
        let secret_ref = profile.secret_ref.as_ref()?;
        self.credential_store.resolve_secret(secret_ref)
    }

    pub fn active_session_id(&self) -> &str {
        &self.active_session_id
    }

    pub fn create_ai_session(
        &mut self,
        title: Option<String>,
        profile_id: Option<String>,
    ) -> Result<(String, Vec<DomainEvent>), AppError> {
        let session_id = format!("session-{}", uuid::Uuid::new_v4());
        let now = now_timestamp_string();
        let resolved_title = title
            .map(|t| t.trim().to_string())
            .filter(|t| !t.is_empty())
            .unwrap_or_else(|| format!("チャット {}", self.sessions.len() + 1));
        let resolved_profile =
            profile_id.filter(|id| self.ai_settings.profiles.iter().any(|p| &p.id == id));
        let mut ai = AiOrchestrator::new(self.credential_store.clone());
        ai.set_max_retries(self.ai_settings.max_retries)?;
        self.sessions.insert(
            session_id.clone(),
            AiSessionRuntime {
                record: AiSessionRecord {
                    session_id: session_id.clone(),
                    title: resolved_title,
                    created_at: now.clone(),
                    updated_at: now,
                    profile_id: resolved_profile,
                    thinking_effort: ThinkingEffort::Medium,
                    messages: Vec::new(),
                },
                ai,
                review_in_flight: false,
                last_rejection_reason: None,
            },
        );
        self.session_order.push(session_id.clone());
        self.active_session_id = session_id.clone();
        Ok((
            session_id.clone(),
            vec![
                DomainEvent::AiSessionsUpdated,
                DomainEvent::AiStateChanged {
                    session_id: Some(session_id),
                    state_name: "idle".to_string(),
                },
            ],
        ))
    }

    pub fn switch_ai_session(&mut self, session_id: &str) -> Result<Vec<DomainEvent>, AppError> {
        let sess = self
            .sessions
            .get(session_id)
            .ok_or_else(|| AppError::NotFound(format!("ai session {session_id}")))?;
        let state_name = ai_state_label(sess.ai.state()).to_string();
        self.active_session_id = session_id.to_string();
        Ok(vec![
            DomainEvent::AiSessionsUpdated,
            DomainEvent::AiStateChanged {
                session_id: Some(session_id.to_string()),
                state_name,
            },
        ])
    }

    pub fn delete_ai_session(&mut self, session_id: &str) -> Result<Vec<DomainEvent>, AppError> {
        let sess = self
            .sessions
            .get(session_id)
            .ok_or_else(|| AppError::NotFound(format!("ai session {session_id}")))?;
        if is_session_running(&sess.ai) || sess.review_in_flight {
            return Err(AppError::AiBusy);
        }
        self.sessions.remove(session_id);
        self.session_order.retain(|id| id != session_id);
        if self.sessions.is_empty() {
            let mut ai = AiOrchestrator::new(self.credential_store.clone());
            ai.set_max_retries(self.ai_settings.max_retries)?;
            let rec = make_default_session_record(Vec::new());
            self.session_order.push(rec.session_id.clone());
            self.active_session_id = rec.session_id.clone();
            self.sessions.insert(
                rec.session_id.clone(),
                AiSessionRuntime {
                    record: rec,
                    ai,
                    review_in_flight: false,
                    last_rejection_reason: None,
                },
            );
        } else if self.active_session_id == session_id {
            self.active_session_id = self
                .session_order
                .first()
                .cloned()
                .unwrap_or_else(|| DEFAULT_SESSION_ID.to_string());
        }
        let active_state = ai_state_label(self.active_session().ai.state()).to_string();
        Ok(vec![
            DomainEvent::AiSessionsUpdated,
            DomainEvent::AiStateChanged {
                session_id: Some(self.active_session_id.clone()),
                state_name: active_state,
            },
        ])
    }

    pub fn update_ai_session_config(
        &mut self,
        session_id: &str,
        profile_id: Option<String>,
        thinking_effort: Option<ThinkingEffort>,
    ) -> Result<Vec<DomainEvent>, AppError> {
        if let Some(ref pid) = profile_id
            && !self.ai_settings.profiles.iter().any(|p| &p.id == pid)
        {
            return Err(AppError::NotFound(format!("provider profile {pid}")));
        }
        let sess = self
            .sessions
            .get_mut(session_id)
            .ok_or_else(|| AppError::NotFound(format!("ai session {session_id}")))?;
        if profile_id.is_some() {
            sess.record.profile_id = profile_id;
        }
        if let Some(effort) = thinking_effort {
            sess.record.thinking_effort = effort;
        }
        sess.record.updated_at = now_timestamp_string();
        Ok(vec![DomainEvent::AiSessionsUpdated])
    }

    pub fn document(&self) -> &ProjectDocument {
        self.engine.document()
    }

    pub fn ai_settings(&self) -> &AiSettings {
        &self.ai_settings
    }

    pub fn configured_secret_keys(&self) -> Vec<String> {
        if let Some(store) = &self.managed_store {
            store.list_known_key_ids()
        } else {
            self.ai_settings.registered_secret_keys.clone()
        }
    }

    /// 起動時初期化：`ai-settings.json` 読込と OS 資格情報ストア `known_key_ids` の復元を行う。
    pub fn hydrate_credentials(&mut self) -> Result<(), AppError> {
        if let Some(path) = &self.ai_settings_path
            && path.exists()
        {
            let loaded = load_ai_settings(path)?;
            for sess in self.sessions.values_mut() {
                sess.ai.set_max_retries(loaded.max_retries)?;
            }
            self.ai_settings = loaded;
        }
        if let Some(store) = &self.managed_store {
            let candidates = self.ai_settings.collect_all_secret_key_ids();
            store.hydrate_known_key_ids(&candidates);
        }
        Ok(())
    }

    pub fn store_api_key(&mut self, key_id: &str, api_key: &str) -> Result<SecretRef, AppError> {
        let store = self
            .managed_store
            .as_ref()
            .ok_or(AppError::CredentialStoreNotManaged)?;
        let secret_ref = store.store_secret(key_id, api_key)?;
        self.ai_settings.register_secret_key(key_id);
        if let Some(path) = &self.ai_settings_path {
            save_ai_settings(path, &self.ai_settings)?;
        }
        Ok(secret_ref)
    }

    pub fn delete_api_key(&mut self, key_id: &str) -> Result<(), AppError> {
        let store = self
            .managed_store
            .as_ref()
            .ok_or(AppError::CredentialStoreNotManaged)?;
        store.delete_secret(&SecretRef {
            key_id: key_id.to_string(),
        })?;
        self.ai_settings.unregister_secret_key(key_id);
        if let Some(path) = &self.ai_settings_path {
            save_ai_settings(path, &self.ai_settings)?;
        }
        Ok(())
    }

    pub fn update_ai_settings(
        &mut self,
        settings: AiSettings,
    ) -> Result<Vec<DomainEvent>, AppError> {
        settings.validate()?;
        for sess in self.sessions.values_mut() {
            sess.ai.set_max_retries(settings.max_retries)?;
        }
        if let Some(path) = &self.ai_settings_path {
            save_ai_settings(path, &settings)?;
        }
        self.ai_settings = settings;
        for sess in self.sessions.values_mut() {
            if let Some(ref pid) = sess.record.profile_id
                && !self.ai_settings.profiles.iter().any(|p| &p.id == pid)
            {
                sess.record.profile_id = None;
            }
        }
        if let Some(store) = &self.managed_store {
            let candidates = self.ai_settings.collect_all_secret_key_ids();
            store.hydrate_known_key_ids(&candidates);
        }
        Ok(vec![DomainEvent::AiSettingsUpdated])
    }

    pub fn plugin_host_mut(&mut self) -> &mut PluginHost {
        &mut self.plugin_host
    }

    pub fn apply_plugin_extension(
        &mut self,
        actor: &PluginId,
        patch: PluginExtensionPatch,
    ) -> Result<(), AppError> {
        self.plugin_host.authorize_extension_patch(actor, &patch)?;
        self.engine
            .update_plugin_extension(patch.target_namespace, patch.payload);
        self.plugin_dirty = true;
        Ok(())
    }

    /// 同期コマンド（編集・Undo/Redo・保存/読込・ロック切替・選択・設定・承認/却下・重量計算枠）を処理する。
    pub fn dispatch_sync(&mut self, cmd: UiCommand) -> Result<Vec<DomainEvent>, AppError> {
        let mut events = Vec::new();
        match cmd {
            UiCommand::NewProject { name, grid } => {
                let doc = starter_project(&name, grid);
                self.engine.replace_document(doc);
                self.assets.clear();
                let had_non_idle = self
                    .sessions
                    .values()
                    .any(|s| !matches!(s.ai.state(), AiWorkflowState::Idle));
                let (sessions, order, active_id) = build_session_pool_from_doc(
                    self.engine.document(),
                    &self.credential_store,
                    self.ai_settings.max_retries,
                );
                self.sessions = sessions;
                self.session_order = order;
                self.active_session_id = active_id;
                self.saved_revision = Some(self.engine.document().revision);
                self.plugin_dirty = false;
                self.current_file_path = None;
                self.selection = SelectionTarget::None;
                self.normalize_active_floor_and_selection();
                self.recompute_derived();
                if had_non_idle {
                    events.push(DomainEvent::AiStateChanged {
                        session_id: Some(self.active_session_id.clone()),
                        state_name: "idle".to_string(),
                    });
                }
                events.push(DomainEvent::AiSessionsUpdated);
                events.push(DomainEvent::DocumentUpdated {
                    revision: self.engine.document().revision,
                });
                self.sync_live_scene_if_configured(&mut events)?;
            }
            UiCommand::OpenProject { path } => {
                let loaded = load_project(&path)?;
                let had_non_idle = self
                    .sessions
                    .values()
                    .any(|s| !matches!(s.ai.state(), AiWorkflowState::Idle));
                let (sessions, order, active_id) = build_session_pool_from_doc(
                    &loaded.document,
                    &self.credential_store,
                    self.ai_settings.max_retries,
                );
                self.sessions = sessions;
                self.session_order = order;
                self.active_session_id = active_id;
                self.engine.replace_document(loaded.document);
                self.assets = loaded.assets;
                self.saved_revision = Some(self.engine.document().revision);
                self.plugin_dirty = false;
                self.current_file_path = Some(path.to_string_lossy().into_owned());
                self.selection = SelectionTarget::None;
                self.normalize_active_floor_and_selection();
                self.recompute_derived();
                if had_non_idle {
                    events.push(DomainEvent::AiStateChanged {
                        session_id: Some(self.active_session_id.clone()),
                        state_name: "idle".to_string(),
                    });
                }
                events.push(DomainEvent::AiSessionsUpdated);
                events.push(DomainEvent::DocumentUpdated {
                    revision: self.engine.document().revision,
                });
                self.sync_live_scene_if_configured(&mut events)?;
            }
            UiCommand::SaveProject { path } => {
                let mut doc_to_save = self.engine.document().clone();
                doc_to_save.ai_sessions = self
                    .session_order
                    .iter()
                    .filter_map(|sid| self.sessions.get(sid).map(|s| s.record.clone()))
                    .collect();
                doc_to_save.ai_chat_history = self.active_session().record.messages.clone();
                save_project(&path, &doc_to_save, &self.assets)?;
                self.saved_revision = Some(self.engine.document().revision);
                self.plugin_dirty = false;
                let path_str = path.to_string_lossy().into_owned();
                self.current_file_path = Some(path_str.clone());
                events.push(DomainEvent::Saved { path: path_str });
                self.sync_live_scene_if_configured(&mut events)?;
            }
            UiCommand::ApplyHumanPatch { mut batch } => {
                batch.source = ChangeSource::Human;
                let res = self.engine.apply(&batch)?;
                self.last_report = res.report;
                self.last_estimate = estimate_project(self.engine.document()).ok();
                self.recompute_quality_score();
                self.normalize_active_floor_and_selection();
                events.push(DomainEvent::DocumentUpdated {
                    revision: res.revision,
                });
                self.sync_live_scene_if_configured(&mut events)?;
            }
            UiCommand::Undo => {
                self.engine.undo()?;
                self.invalidate_pending_proposals_if_stale();
                self.normalize_active_floor_and_selection();
                self.recompute_derived();
                events.push(DomainEvent::DocumentUpdated {
                    revision: self.engine.document().revision,
                });
                self.sync_live_scene_if_configured(&mut events)?;
            }
            UiCommand::Redo => {
                self.engine.redo()?;
                self.invalidate_pending_proposals_if_stale();
                self.normalize_active_floor_and_selection();
                self.recompute_derived();
                events.push(DomainEvent::DocumentUpdated {
                    revision: self.engine.document().revision,
                });
                self.sync_live_scene_if_configured(&mut events)?;
            }
            UiCommand::SetLock { target, locked } => {
                self.lock_op_seq += 1;
                let batch = PatchBatch {
                    idempotency_key: format!("set-lock-seq-{}", self.lock_op_seq),
                    source: ChangeSource::Human,
                    description: "toggle element lock".to_string(),
                    operations: vec![PatchOp::SetLock { target, locked }],
                };
                let res = self.engine.apply(&batch)?;
                self.last_report = res.report;
                events.push(DomainEvent::DocumentUpdated {
                    revision: res.revision,
                });
            }
            UiCommand::SelectElement { target } => {
                self.selection = target.clone();
                events.push(DomainEvent::SelectionChanged { target });
            }
            UiCommand::SetActiveFloor { floor_id } => {
                if !self
                    .engine
                    .document()
                    .building
                    .floors
                    .iter()
                    .any(|f| f.id == floor_id)
                {
                    return Err(AppError::NotFound(format!("floor {floor_id}")));
                }
                self.active_floor_id = Some(floor_id);
                events.push(DomainEvent::DocumentUpdated {
                    revision: self.engine.document().revision,
                });
            }
            UiCommand::UpdateAiSettings { settings } => {
                let mut evs = self.update_ai_settings(settings)?;
                events.append(&mut evs);
            }
            UiCommand::ApproveAiProposal {
                run_id,
                idempotency_key,
                expected_base_revision,
            } => {
                let target_sid = self
                    .find_session_id_by_run_id(&run_id)
                    .unwrap_or_else(|| self.active_session_id.clone());
                let (res, approved_bp_json) = {
                    let sess = self
                        .sessions
                        .get_mut(&target_sid)
                        .ok_or_else(|| AppError::NotFound(format!("ai session {target_sid}")))?;
                    if sess.review_in_flight {
                        return Err(AppError::AiBusy);
                    }
                    let bp_json = match sess.ai.state() {
                        AiWorkflowState::WaitingForApproval(p) if p.run_id == run_id => p
                            .source_blueprint
                            .as_ref()
                            .and_then(|bp| serde_json::to_value(bp).ok()),
                        _ => None,
                    };
                    let res = sess.ai.approve_proposal(
                        &mut self.engine,
                        &run_id,
                        &idempotency_key,
                        expected_base_revision,
                    )?;
                    (res, bp_json)
                };
                if let Some(blueprint_json) = approved_bp_json {
                    self.engine
                        .set_last_compiled_blueprint(Some(StoredBlueprintSnapshot {
                            applied_revision: res.revision,
                            blueprint_json,
                        }));
                }
                self.last_report = res.report;
                self.last_estimate = estimate_project(self.engine.document()).ok();
                self.recompute_quality_score();
                self.normalize_active_floor_and_selection();
                self.record_ai_outcome_update_in_session(&target_sid, &run_id, "applied");
                events.push(DomainEvent::AiStateChanged {
                    session_id: Some(target_sid),
                    state_name: "applied".to_string(),
                });
                events.push(DomainEvent::AiSessionsUpdated);
                events.push(DomainEvent::DocumentUpdated {
                    revision: res.revision,
                });
                self.sync_live_scene_if_configured(&mut events)?;
            }
            UiCommand::RejectAiProposal { run_id, reason } => {
                let target_sid = self
                    .find_session_id_by_run_id(&run_id)
                    .unwrap_or_else(|| self.active_session_id.clone());
                let trimmed_reason = reason
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(ToString::to_string);
                {
                    let sess = self
                        .sessions
                        .get_mut(&target_sid)
                        .ok_or_else(|| AppError::NotFound(format!("ai session {target_sid}")))?;
                    if sess.review_in_flight {
                        return Err(AppError::AiBusy);
                    }
                    sess.ai.reject_proposal(&run_id)?;
                    sess.last_rejection_reason = trimmed_reason.clone();
                }
                self.record_ai_outcome_update_in_session(&target_sid, &run_id, "rejected");
                if let Some(ref r) = trimmed_reason
                    && let Some(sess) = self.sessions.get_mut(&target_sid)
                {
                    sess.record.messages.push(AiChatMessageRecord {
                        id: FloorId::new_v4().to_string(),
                        role: "user".to_string(),
                        text: format!("（提案却下理由: {r}）"),
                        run_id: Some(run_id),
                        outcome: None,
                        diagnostics: Vec::new(),
                        questions: Vec::new(),
                        activities: Vec::new(),
                        citations: Vec::new(),
                        timestamp: now_timestamp_string(),
                    });
                    sess.record.updated_at = now_timestamp_string();
                }
                events.push(DomainEvent::AiStateChanged {
                    session_id: Some(target_sid),
                    state_name: "rejected".to_string(),
                });
                events.push(DomainEvent::AiSessionsUpdated);
            }
            UiCommand::TriggerHeavyCalculation { kind } => {
                // Milestone 3 向け非同期ジョブ予約枠
                events.push(DomainEvent::HeavyCalculationQueued { kind });
            }
            UiCommand::SaveIntakeDraft { draft } => {
                draft
                    .validate_invariants()
                    .map_err(|e| AppError::Engine(EngineError::Invariant(e)))?;
                if let Some(dir) = self.intake_draft_dir.as_deref() {
                    let doc = self.engine.document();
                    save_intake_draft(dir, doc.id, doc.revision, &now_timestamp_string(), &draft)?;
                }
                self.intake_draft = Some(draft);
                self.intake_draft_revision_diverged = false;
            }
            UiCommand::ResumeIntakeDraft => {
                if let Some(dir) = self.intake_draft_dir.as_deref() {
                    let doc = self.engine.document();
                    if let Some(status) = load_intake_draft(dir, doc.id, doc.revision)? {
                        self.intake_draft = Some(status.file.draft);
                        self.intake_draft_revision_diverged = status.revision_diverged;
                    }
                }
            }
            UiCommand::DiscardIntakeDraft => {
                if let Some(dir) = self.intake_draft_dir.as_deref() {
                    let doc = self.engine.document();
                    delete_intake_draft(dir, doc.id)?;
                }
                self.intake_draft = None;
                self.intake_draft_revision_diverged = false;
            }
            UiCommand::ApproveIntakeRequirements {
                expected_base_revision,
                intake,
                site,
                design_brief,
                circulation_preferences,
            } => {
                let current_rev = self.engine.document().revision;
                if current_rev != expected_base_revision {
                    return Err(AppError::Ai(AiWorkflowError::RevisionConflict {
                        base_revision: expected_base_revision,
                        current_revision: current_rev,
                    }));
                }
                intake
                    .validate_invariants()
                    .map_err(|e| AppError::Engine(EngineError::Invariant(e)))?;
                let conflicts =
                    hap_ai::detect_requirement_conflicts(self.engine.document(), &intake);
                if !conflicts.is_empty() {
                    return Err(AppError::ReviewPrecondition(format!(
                        "条件矛盾が解消されていません: {}",
                        conflicts.join(" / ")
                    )));
                }
                let mut ops = Vec::new();
                if let Some(s) = site {
                    ops.push(PatchOp::UpdateSite { site: s });
                }
                if let Some(b) = design_brief {
                    ops.push(PatchOp::UpdateDesignBrief { brief: Some(b) });
                }
                if let Some(p) = circulation_preferences {
                    ops.push(PatchOp::UpdateCirculationPreferences { preferences: p });
                }
                ops.push(PatchOp::UpdateIntake {
                    intake: Some(*intake),
                });
                let batch = PatchBatch {
                    idempotency_key: format!("approve-intake-{}", uuid::Uuid::new_v4()),
                    source: ChangeSource::Human,
                    description: "家づくりの条件を一括承認".to_string(),
                    operations: ops,
                };
                let res = self.engine.apply(&batch)?;
                if let Some(dir) = self.intake_draft_dir.as_deref() {
                    let _ = delete_intake_draft(dir, self.engine.document().id);
                }
                self.intake_draft = None;
                self.intake_draft_revision_diverged = false;
                self.invalidate_pending_proposals_if_stale();
                self.last_report = res.report;
                self.last_estimate = estimate_project(self.engine.document()).ok();
                self.recompute_quality_score();
                events.push(DomainEvent::DocumentUpdated {
                    revision: res.revision,
                });
                events.push(DomainEvent::AiSessionsUpdated);
                self.sync_live_scene_if_configured(&mut events)?;
            }
            UiCommand::ImportPendingProposalFile { path } => {
                let has_pending = self
                    .sessions
                    .values()
                    .any(|s| matches!(s.ai.state(), AiWorkflowState::WaitingForApproval(_)));
                let (payload, outcome) = load_and_validate_pending_proposal_file(
                    &path,
                    self.engine.document(),
                    self.engine.validation_config(),
                    has_pending,
                )
                .map_err(AppError::ReviewPrecondition)?;
                if outcome.status_code != 200 {
                    return Err(AppError::ReviewPrecondition(format!(
                        "外部提案を拒否しました (HTTP {}): {} {:?}",
                        outcome.status_code, outcome.reason, outcome.violation_ids
                    )));
                }
                let (_, mut evs) = self.ingest_external_proposal(payload);
                events.append(&mut evs);
            }
            UiCommand::SubmitAiPrompt { .. } => {
                return Err(AppError::RequiresAsyncDispatch(
                    "SubmitAiPrompt".to_string(),
                ));
            }
        }
        Ok(events)
    }

    /// 3 段階ロック分離の Stage 1: 短時間ロック内でアクティブ設定からプロバイダを構築し実行コンテキストを準備する。
    pub fn begin_ai_prompt(
        &mut self,
        prompt: String,
    ) -> Result<(PreparedAiExecution, AiCancelHandle), AppError> {
        self.begin_ai_prompt_with_effort(prompt, ThinkingEffort::Medium)
    }

    pub fn begin_ai_prompt_with_effort(
        &mut self,
        prompt: String,
        thinking_effort: ThinkingEffort,
    ) -> Result<(PreparedAiExecution, AiCancelHandle), AppError> {
        let active_sid = self.active_session_id.clone();
        self.begin_ai_prompt_for_session(&active_sid, prompt, None, Some(thinking_effort))
    }

    pub fn begin_ai_prompt_for_session(
        &mut self,
        session_id: &str,
        prompt: String,
        profile_id: Option<String>,
        thinking_effort: Option<ThinkingEffort>,
    ) -> Result<(PreparedAiExecution, AiCancelHandle), AppError> {
        self.begin_ai_prompt_for_session_with_options(
            session_id,
            prompt,
            profile_id,
            thinking_effort,
            true,
        )
    }

    pub fn begin_ai_prompt_for_session_with_options(
        &mut self,
        session_id: &str,
        prompt: String,
        profile_id: Option<String>,
        thinking_effort: Option<ThinkingEffort>,
        include_selection: bool,
    ) -> Result<(PreparedAiExecution, AiCancelHandle), AppError> {
        let sess_profile = self
            .sessions
            .get(session_id)
            .ok_or_else(|| AppError::NotFound(format!("ai session {session_id}")))?
            .record
            .profile_id
            .clone();
        let sess_effort = self
            .sessions
            .get(session_id)
            .map(|s| s.record.thinking_effort)
            .unwrap_or_default();

        let explicit_profile_id = profile_id.filter(|id| !id.trim().is_empty());
        let effective_profile_id = explicit_profile_id
            .clone()
            .or(sess_profile)
            .or_else(|| self.ai_settings.active_profile_id.clone())
            .ok_or(AppError::NoActiveAiProfile)?;

        let profile = self
            .ai_settings
            .profiles
            .iter()
            .find(|p| p.id == effective_profile_id)
            .cloned()
            .ok_or(AppError::NoActiveAiProfile)?;

        let effort = thinking_effort.unwrap_or(sess_effort);
        if let Some(sess) = self.sessions.get_mut(session_id) {
            if explicit_profile_id.is_some() {
                sess.record.profile_id = explicit_profile_id;
            }
            sess.record.thinking_effort = effort;
        }
        let provider = ProviderFactory::build(&profile, self.credential_store.clone())?;
        let (mut prepared, handle) = self.begin_ai_prompt_for_session_with_provider(
            session_id,
            prompt,
            provider,
            profile.model_name,
            effort,
        )?;
        prepared.input.designer_profile_id = Some(effective_profile_id);
        if include_selection {
            prepared.input.selected_element_context = self.build_selected_element_context();
        }
        Ok((prepared, handle))
    }

    /// テストおよび明示プロバイダ指定用の Stage 1 準備メソッド。
    pub fn begin_ai_prompt_with_provider(
        &mut self,
        prompt: String,
        provider: Arc<dyn LlmProvider>,
        model_name: String,
    ) -> Result<(PreparedAiExecution, AiCancelHandle), AppError> {
        self.begin_ai_prompt_with_provider_and_effort(
            prompt,
            provider,
            model_name,
            ThinkingEffort::Medium,
        )
    }

    /// テストおよび明示プロバイダ指定・思考深度指定用の Stage 1 準備メソッド。
    pub fn begin_ai_prompt_with_provider_and_effort(
        &mut self,
        prompt: String,
        provider: Arc<dyn LlmProvider>,
        model_name: String,
        thinking_effort: ThinkingEffort,
    ) -> Result<(PreparedAiExecution, AiCancelHandle), AppError> {
        let active_sid = self.active_session_id.clone();
        self.begin_ai_prompt_for_session_with_provider(
            &active_sid,
            prompt,
            provider,
            model_name,
            thinking_effort,
        )
    }

    pub fn begin_ai_prompt_for_session_with_provider(
        &mut self,
        session_id: &str,
        prompt: String,
        provider: Arc<dyn LlmProvider>,
        model_name: String,
        thinking_effort: ThinkingEffort,
    ) -> Result<(PreparedAiExecution, AiCancelHandle), AppError> {
        let auto_reviewer = if self.ai_settings.reviewer_enabled
            && let Some(ref rev_pid) = self.ai_settings.reviewer_profile_id
            && let Some(rev_profile) = self
                .ai_settings
                .profiles
                .iter()
                .find(|p| &p.id == rev_pid)
                .cloned()
        {
            ProviderFactory::build(&rev_profile, self.credential_store.clone())
                .ok()
                .map(|rev_provider| ReviewerConfig {
                    provider: rev_provider,
                    model_name: rev_profile.model_name,
                    max_rounds: self.ai_settings.reviewer_max_rounds,
                    secrets: self.credential_store.all_secret_values(),
                })
        } else {
            None
        };
        let engine_ref = &self.engine;
        let sess = self
            .sessions
            .get_mut(session_id)
            .ok_or_else(|| AppError::NotFound(format!("ai session {session_id}")))?;
        if is_session_running(&sess.ai) || sess.review_in_flight {
            return Err(AppError::AiBusy);
        }
        let history: Vec<ChatTurn> = sess
            .record
            .messages
            .iter()
            .map(|m| ChatTurn {
                role: m.role.clone(),
                content: m.text.clone(),
            })
            .collect();
        let mut input = sess.ai.prepare_detached_run_with_history_and_effort(
            engine_ref,
            model_name,
            &prompt,
            history,
            thinking_effort,
        );
        let web_research_cfg = if self.ai_settings.web_search.enabled {
            let backend = Arc::new(HttpWebResearchBackend::new(
                self.ai_settings.web_search.clone(),
                self.credential_store.clone(),
            ));
            Some(WebResearchConfig {
                enabled: true,
                enable_provider_native_search: self
                    .ai_settings
                    .web_search
                    .enable_provider_native_search
                    && !provider.is_local(),
                max_calls_per_turn: self.ai_settings.web_search.max_calls_per_turn,
                backend,
            })
        } else {
            None
        };
        input.max_tool_steps = self
            .ai_settings
            .max_tool_steps
            .clamp(MIN_MAX_TOOL_STEPS, MAX_MAX_TOOL_STEPS);
        input.reviewer = auto_reviewer;
        input.web_research = web_research_cfg;
        input.designer_profile_id = sess
            .record
            .profile_id
            .clone()
            .or_else(|| self.ai_settings.active_profile_id.clone());
        input.last_rejection_feedback = sess.last_rejection_reason.take();
        if sess.record.messages.is_empty()
            && (sess.record.title == DEFAULT_SESSION_TITLE
                || sess.record.title.starts_with("チャット "))
        {
            sess.record.title = derive_session_title_from_prompt(&input.safe_prompt);
        }
        sess.record.thinking_effort = thinking_effort;
        sess.record.updated_at = now_timestamp_string();
        sess.record.messages.push(AiChatMessageRecord {
            id: FloorId::new_v4().to_string(),
            role: "user".to_string(),
            text: input.safe_prompt.clone(),
            run_id: Some(input.run_id.clone()),
            outcome: None,
            diagnostics: Vec::new(),
            questions: Vec::new(),
            activities: Vec::new(),
            citations: Vec::new(),
            timestamp: now_timestamp_string(),
        });
        let (tx, cancel_rx) = watch::channel(false);
        Ok((
            PreparedAiExecution {
                session_id: session_id.to_string(),
                input,
                provider,
                cancel_rx,
            },
            AiCancelHandle { tx },
        ))
    }

    /// 3 段階ロック分離の Stage 2: ロックを一切保持せず非同期通信と検証リトライを実行する。
    pub async fn execute_ai_prompt_detached(prepared: PreparedAiExecution) -> DetachedAiOutcome {
        execute_detached_ai(
            &prepared.input,
            prepared.provider.as_ref(),
            prepared.cancel_rx,
        )
        .await
    }

    /// リアルタイム構造化アクティビティ通知付きで Stage 2 を実行する。
    pub async fn execute_ai_prompt_detached_with_activities(
        prepared: PreparedAiExecution,
        activity_tx: tokio::sync::mpsc::UnboundedSender<AiActivityEvent>,
    ) -> DetachedAiOutcome {
        execute_detached_ai_with_activities(
            &prepared.input,
            prepared.provider.as_ref(),
            prepared.cancel_rx,
            activity_tx,
        )
        .await
    }

    /// Stage 1〜2 の異常終了・Future 中断時に `GeneratingPatch` 固着を解除する。
    pub fn abort_ai_prompt(&mut self, run_id: &str) -> Vec<DomainEvent> {
        let Some(sid) = self.find_session_id_by_run_id(run_id) else {
            return Vec::new();
        };
        self.abort_ai_prompt_in_session(&sid, run_id)
    }

    pub fn abort_ai_prompt_in_session(
        &mut self,
        session_id: &str,
        run_id: &str,
    ) -> Vec<DomainEvent> {
        let Some(sess) = self.sessions.get_mut(session_id) else {
            return Vec::new();
        };
        if sess.ai.abort_detached_run(run_id) {
            vec![
                DomainEvent::AiStateChanged {
                    session_id: Some(session_id.to_string()),
                    state_name: "idle".to_string(),
                },
                DomainEvent::AiSessionsUpdated,
            ]
        } else {
            Vec::new()
        }
    }

    /// 3 段階ロック分離の Stage 3: 短時間ロック内で AI 実行結果を反映し、イベントを返す。
    pub fn finish_ai_prompt(
        &mut self,
        outcome: DetachedAiOutcome,
    ) -> Result<Vec<DomainEvent>, AppError> {
        let sid = self
            .find_session_id_by_run_id(&outcome.run_id)
            .unwrap_or_else(|| self.active_session_id.clone());
        self.finish_ai_prompt_for_session(&sid, outcome)
    }

    pub fn finish_ai_prompt_for_session(
        &mut self,
        session_id: &str,
        outcome: DetachedAiOutcome,
    ) -> Result<Vec<DomainEvent>, AppError> {
        let current_rev = self.engine.document().revision;
        let outcome_for_log = outcome.clone();
        let next_state_label = {
            let Some(sess) = self.sessions.get_mut(session_id) else {
                return Ok(Vec::new());
            };
            if !sess.ai.finish_detached_run_if_active(current_rev, outcome) {
                return Ok(Vec::new());
            }
            ai_state_label(sess.ai.state()).to_string()
        };
        self.record_detached_outcome_in_session(session_id, &outcome_for_log);
        Ok(vec![
            DomainEvent::AiStateChanged {
                session_id: Some(session_id.to_string()),
                state_name: next_state_label,
            },
            DomainEvent::AiSessionsUpdated,
        ])
    }

    /// 手動トリガーの別 AI レビュー Stage 1 準備（任意モデル指定対応・後方互換）。
    pub fn begin_ai_review(
        &mut self,
        session_id: &str,
    ) -> Result<(PreparedAiReviewExecution, AiCancelHandle), AppError> {
        self.prepare_detached_ai_review(session_id, None)
    }

    /// 手動トリガーの別 AI レビュー Stage 1 準備（`reviewer_profile_id` 任意上書き対応）。
    pub fn prepare_detached_ai_review(
        &mut self,
        session_id: &str,
        reviewer_profile_id: Option<&str>,
    ) -> Result<(PreparedAiReviewExecution, AiCancelHandle), AppError> {
        let override_id = reviewer_profile_id
            .map(str::trim)
            .filter(|id| !id.is_empty());
        let rev_profile_id = override_id
            .map(ToString::to_string)
            .or_else(|| {
                self.ai_settings
                    .reviewer_profile_id
                    .clone()
                    .filter(|id| !id.trim().is_empty())
            })
            .ok_or_else(|| {
                AppError::ReviewPrecondition(
                    "レビュー AI プロファイルが設定されていません。".to_string(),
                )
            })?;
        let rev_profile = self
            .ai_settings
            .profiles
            .iter()
            .find(|p| p.id == rev_profile_id)
            .cloned()
            .ok_or_else(|| {
                AppError::ReviewPrecondition(format!(
                    "指定されたレビュー AI プロファイル '{rev_profile_id}' が見つかりません。"
                ))
            })?;
        let (sess_profile, pending_designer_profile) = {
            let sess = self
                .sessions
                .get(session_id)
                .ok_or_else(|| AppError::NotFound(format!("ai session {session_id}")))?;
            let pd = match sess.ai.state() {
                AiWorkflowState::WaitingForApproval(p) => p.designer_profile_id.clone(),
                _ => None,
            };
            (sess.record.profile_id.clone(), pd)
        };
        let designer_profile_id = pending_designer_profile
            .or(sess_profile)
            .or_else(|| self.ai_settings.active_profile_id.clone())
            .ok_or(AppError::NoActiveAiProfile)?;
        let designer_profile = self
            .ai_settings
            .profiles
            .iter()
            .find(|p| p.id == designer_profile_id)
            .cloned()
            .ok_or(AppError::NoActiveAiProfile)?;
        let designer_provider =
            ProviderFactory::build(&designer_profile, self.credential_store.clone())?;
        let reviewer_provider =
            ProviderFactory::build(&rev_profile, self.credential_store.clone())?;
        self.prepare_detached_ai_review_with_providers(
            session_id,
            designer_provider,
            designer_profile.model_name,
            reviewer_provider,
            rev_profile.model_name,
            Some(&rev_profile_id),
        )
    }

    /// テストおよび明示プロバイダ指定用の手動レビュー Stage 1 準備メソッド（既存互換 5 引数）。
    pub fn begin_ai_review_with_providers(
        &mut self,
        session_id: &str,
        designer_provider: Arc<dyn LlmProvider>,
        designer_model_name: String,
        reviewer_provider: Arc<dyn LlmProvider>,
        reviewer_model_name: String,
    ) -> Result<(PreparedAiReviewExecution, AiCancelHandle), AppError> {
        self.prepare_detached_ai_review_with_providers(
            session_id,
            designer_provider,
            designer_model_name,
            reviewer_provider,
            reviewer_model_name,
            None,
        )
    }

    fn prepare_detached_ai_review_with_providers(
        &mut self,
        session_id: &str,
        designer_provider: Arc<dyn LlmProvider>,
        designer_model_name: String,
        reviewer_provider: Arc<dyn LlmProvider>,
        reviewer_model_name: String,
        override_reviewer_profile_id: Option<&str>,
    ) -> Result<(PreparedAiReviewExecution, AiCancelHandle), AppError> {
        let rev_pid = override_reviewer_profile_id
            .map(str::trim)
            .filter(|id| !id.is_empty())
            .or_else(|| {
                self.ai_settings
                    .reviewer_profile_id
                    .as_deref()
                    .filter(|id| !id.trim().is_empty())
            })
            .ok_or_else(|| {
                AppError::ReviewPrecondition(
                    "レビュー AI プロファイルが設定されていません。".to_string(),
                )
            })?;
        if !self.ai_settings.profiles.iter().any(|p| p.id == rev_pid) {
            return Err(AppError::ReviewPrecondition(format!(
                "指定されたレビュー AI プロファイル '{rev_pid}' が見つかりません。"
            )));
        }

        let current_rev = self.engine.document().revision;
        let engine_snapshot = self.engine.clone();
        let secrets = self.credential_store.all_secret_values();
        let sess = self
            .sessions
            .get_mut(session_id)
            .ok_or_else(|| AppError::NotFound(format!("ai session {session_id}")))?;
        if is_session_running(&sess.ai) || sess.review_in_flight {
            return Err(AppError::AiBusy);
        }
        let pending = match sess.ai.state() {
            AiWorkflowState::WaitingForApproval(p) => p.clone(),
            _ => {
                return Err(AppError::ReviewPrecondition(
                    "承認待ちの提案がないためレビューを開始できません。".to_string(),
                ));
            }
        };
        if pending.base_revision != current_rev {
            return Err(AppError::ReviewPrecondition(format!(
                "提案の基準リビジョン (rev.{}) が現在の図面 (rev.{current_rev}) と一致しません。",
                pending.base_revision
            )));
        }
        let has_floorplan_ops = pending
            .batch
            .operations
            .iter()
            .any(|op| !matches!(op, PatchOp::UpdateDesignBrief { .. }));
        if !has_floorplan_ops {
            return Err(AppError::ReviewPrecondition(
                "設計方針（DesignBrief）単独の更新提案は別 AI レビューの対象外です。".to_string(),
            ));
        }

        sess.review_in_flight = true;
        let thinking_effort = sess.record.thinking_effort;
        let (tx, cancel_rx) = watch::channel(false);
        Ok((
            PreparedAiReviewExecution {
                session_id: session_id.to_string(),
                input: DetachedReviewInput {
                    session_id: session_id.to_string(),
                    engine_snapshot,
                    pending_proposal: pending,
                    designer_model_name,
                    reviewer_model_name,
                    thinking_effort,
                    secrets,
                },
                designer_provider,
                reviewer_provider,
                cancel_rx,
            },
            AiCancelHandle { tx },
        ))
    }

    /// ロック外で手動レビュー（1 ラウンド）を実行する。
    pub async fn execute_ai_review_detached_with_activities(
        prepared: PreparedAiReviewExecution,
        activity_tx: tokio::sync::mpsc::UnboundedSender<AiActivityEvent>,
    ) -> DetachedReviewOutcome {
        execute_detached_review_with_activities(
            &prepared.input,
            prepared.designer_provider.as_ref(),
            prepared.reviewer_provider.as_ref(),
            prepared.cancel_rx,
            Some(activity_tx),
        )
        .await
    }

    /// 手動レビュー中断時に直前の承認待ち提案を破壊せず復帰させる。
    pub fn abort_ai_review_in_session(&mut self, session_id: &str) -> Vec<DomainEvent> {
        let Some(sess) = self.sessions.get_mut(session_id) else {
            return Vec::new();
        };
        if !sess.review_in_flight {
            return Vec::new();
        }
        sess.review_in_flight = false;
        vec![
            DomainEvent::AiStateChanged {
                session_id: Some(session_id.to_string()),
                state_name: ai_state_label(sess.ai.state()).to_string(),
            },
            DomainEvent::AiSessionsUpdated,
        ]
    }

    /// 手動レビュー結果を短時間ロック内でセッションへ反映する。
    pub fn finish_ai_review_for_session(
        &mut self,
        session_id: &str,
        outcome: DetachedReviewOutcome,
    ) -> Result<Vec<DomainEvent>, AppError> {
        let current_rev = self.engine.document().revision;
        let Some(sess) = self.sessions.get_mut(session_id) else {
            return Ok(Vec::new());
        };
        sess.review_in_flight = false;
        let actually_replaced = if outcome.replaced
            && !outcome.cancelled
            && outcome.final_proposal.base_revision == current_rev
        {
            sess.ai
                .replace_pending_proposal(&outcome.original_run_id, outcome.final_proposal.clone())
        } else {
            false
        };
        let mut activities = outcome.activities;
        hap_model::clamp_ai_activities(&mut activities);
        sess.record.updated_at = now_timestamp_string();
        let (outcome_label, message_text) = if outcome.cancelled {
            ("review_cancelled", outcome.summary_message)
        } else if actually_replaced {
            ("review_revised", outcome.summary_message)
        } else if outcome.replaced {
            (
                "review_kept",
                "図面リビジョンまたは状態が変更されたためレビュー改善案を適用せず最良案を維持しました。"
                    .to_string(),
            )
        } else {
            ("review_kept", outcome.summary_message)
        };
        let run_id_for_record = if actually_replaced {
            outcome.final_proposal.run_id.clone()
        } else {
            outcome.original_run_id.clone()
        };
        let latency_ms: u64 = activities.iter().filter_map(|a| a.duration_ms).sum();
        let validation_report = outcome.final_proposal.report.clone();
        let token_usage = outcome.token_usage.clone();
        sess.record.messages.push(AiChatMessageRecord {
            id: FloorId::new_v4().to_string(),
            role: "assistant".to_string(),
            text: message_text,
            run_id: Some(run_id_for_record.clone()),
            outcome: Some(outcome_label.to_string()),
            diagnostics: Vec::new(),
            questions: Vec::new(),
            activities: activities.clone(),
            citations: Vec::new(),
            timestamp: now_timestamp_string(),
        });
        let state_name = ai_state_label(sess.ai.state()).to_string();
        let reviewer_profile = self
            .ai_settings
            .reviewer_profile_id
            .as_deref()
            .and_then(|pid| self.ai_settings.profiles.iter().find(|p| p.id == pid));
        let (provider_id, model_name) = match reviewer_profile {
            Some(p) => (p.id.clone(), p.model_name.clone()),
            None => ("reviewer".to_string(), "reviewer".to_string()),
        };
        self.push_diagnostic_run(AiDiagnosticRunRecord {
            recorded_at: now_timestamp_string(),
            session_id: session_id.to_string(),
            outcome_state: outcome_label.to_string(),
            trace: AiRunTrace {
                run_id: run_id_for_record,
                provider_id,
                model_name,
                prompt_version: "reviewer-v1".to_string(),
                tool_calls: vec!["review_floorplan".to_string()],
                retry_count: 0,
                validation_reports: vec![validation_report],
                token_usage,
                stop_reason: outcome_label.to_string(),
                latency_ms,
            },
            activities,
            escalation_reason: None,
            escalation_diagnostics: Vec::new(),
        });
        Ok(vec![
            DomainEvent::AiStateChanged {
                session_id: Some(session_id.to_string()),
                state_name,
            },
            DomainEvent::AiSessionsUpdated,
        ])
    }

    /// AI プロンプト送信を含む非同期コマンドを単一呼び出しで処理する（Headless/テスト向け互換 API）。
    pub async fn dispatch_ai_prompt(
        &mut self,
        provider: &dyn LlmProvider,
        model_name: &str,
        secret_ref: Option<&SecretRef>,
        prompt: &str,
    ) -> Vec<DomainEvent> {
        let sid = self.active_session_id.clone();
        let engine_ref = &self.engine;
        let sess = self
            .sessions
            .get_mut(&sid)
            .expect("at least one AI session must exist");
        let state = sess
            .ai
            .submit_prompt(engine_ref, provider, model_name, secret_ref, prompt)
            .await;
        vec![DomainEvent::AiStateChanged {
            session_id: Some(sid),
            state_name: ai_state_label(state).to_string(),
        }]
    }

    /// Read-Only `ViewModel` スナップショットを構築して返す。
    pub fn view_model(&self) -> ViewModel {
        let doc = self.engine.document();
        let floors = doc
            .building
            .floors
            .iter()
            .map(|f| {
                let openings = f
                    .openings
                    .iter()
                    .map(|o| {
                        let (start, end) = resolve_opening_endpoints(f, o);
                        let wall_opt = f.walls.iter().find(|w| w.id == o.wall_id);
                        let (wall_role, wall_thickness_mm, semantic_role, exterior_normal_x1000) =
                            if let Some(w) = wall_opt {
                                (
                                    w.role,
                                    w.thickness.0,
                                    geometry::classify_opening_semantic_role(f, w, o),
                                    geometry::opening_exterior_normal_x1000(f, w, o),
                                )
                            } else {
                                (
                                    WallRole::InteriorPartition,
                                    120,
                                    OpeningSemanticRole::InteriorDoor,
                                    None,
                                )
                            };
                        OpeningViewDto {
                            id: o.id.to_string(),
                            wall_id: o.wall_id.to_string(),
                            kind: o.kind,
                            offset_from_start_mm: o.offset_from_start.0,
                            width_mm: o.width.0,
                            height_mm: o.height.0,
                            sill_height_mm: o.sill_height.0,
                            swing_side: o.swing_side,
                            swing_direction: o.swing_direction,
                            start,
                            end,
                            wall_role,
                            wall_thickness_mm,
                            semantic_role,
                            exterior_normal_x1000,
                            is_locked: doc
                                .locks
                                .is_effectively_locked(doc, &LockTarget::Opening(o.id)),
                        }
                    })
                    .collect();
                let columns = f
                    .columns
                    .iter()
                    .map(|c| ColumnViewDto {
                        id: c.id.to_string(),
                        position: c.position,
                        width_mm: c.width.0,
                        depth_mm: c.depth.0,
                        kind: c.kind,
                        is_locked: doc
                            .locks
                            .is_effectively_locked(doc, &LockTarget::Column(c.id)),
                    })
                    .collect();
                let stairs = f
                    .stairs
                    .iter()
                    .map(|s| {
                        let geom = geometry::compute_stair_geometry(s);
                        StairViewDto {
                            id: s.id.to_string(),
                            kind: s.kind,
                            footprint: s.footprint.clone(),
                            width_mm: s.width.0,
                            step_count: s.step_count,
                            riser_height_mm: s.riser_height.0,
                            tread_depth_mm: s.tread_depth.0,
                            from_floor: s.from_floor.to_string(),
                            to_floor: s.to_floor.to_string(),
                            entry_side: s.entry_side,
                            exit_side: s.exit_side,
                            turn_direction: s.turn_direction,
                            corner_style: s.corner_style,
                            geometry: stair_geom_to_dto(&geom),
                            is_locked: doc
                                .locks
                                .is_effectively_locked(doc, &LockTarget::Stair(s.id)),
                        }
                    })
                    .collect();
                let incoming_stairs: Vec<IncomingStairViewDto> = doc
                    .building
                    .floors
                    .iter()
                    .flat_map(|other| {
                        other
                            .stairs
                            .iter()
                            .filter(|s| s.to_floor == f.id)
                            .map(move |s| {
                                let geom = geometry::compute_stair_geometry(s);
                                IncomingStairViewDto {
                                    id: s.id.to_string(),
                                    from_floor_id: other.id.to_string(),
                                    from_floor_name: other.name.clone(),
                                    kind: s.kind,
                                    footprint: s.footprint.clone(),
                                    step_count: s.step_count,
                                    corner_style: s.corner_style,
                                    turn_direction: s.turn_direction,
                                    geometry: stair_geom_to_dto(&geom),
                                    is_locked: doc
                                        .locks
                                        .is_effectively_locked(doc, &LockTarget::Stair(s.id)),
                                }
                            })
                    })
                    .collect();
                let outer_dimensions: Vec<DimensionLineViewDto> =
                    geometry::compute_floor_outer_dimensions(f)
                        .into_iter()
                        .map(|d| DimensionLineViewDto {
                            start: d.start,
                            end: d.end,
                            length_mm: d.length_mm,
                            side_name: d.side_name.to_string(),
                            offset_mm: d.offset_mm,
                        })
                        .collect();

                FloorViewDto {
                    id: f.id.to_string(),
                    floor_index: f.floor_index,
                    name: f.name.clone(),
                    fl_elevation_mm: f.fl_elevation.0,
                    floor_height_mm: f.floor_height.0,
                    default_ceiling_height_mm: f.default_ceiling_height.0,
                    is_locked: doc
                        .locks
                        .is_effectively_locked(doc, &LockTarget::Floor(f.id)),
                    rooms: f
                        .rooms
                        .iter()
                        .map(|r| RoomViewDto {
                            id: r.id.to_string(),
                            name: r.name.clone(),
                            kind: r.kind,
                            polygon: r.polygon.clone(),
                            ceiling_height_override_mm: r.ceiling_height_override.map(|m| m.0),
                            is_void: r.is_void,
                            finish_ref_id: r.finish_ref_id,
                            notes: r.notes.clone(),
                            is_locked: doc
                                .locks
                                .is_effectively_locked(doc, &LockTarget::Room(r.id)),
                        })
                        .collect(),
                    walls: f
                        .walls
                        .iter()
                        .map(|w| WallViewDto {
                            id: w.id.to_string(),
                            start: w.start,
                            end: w.end,
                            thickness_mm: w.thickness.0,
                            height_mm: w.height.0,
                            role: w.role,
                            is_load_bearing: w.is_load_bearing,
                            material_ref_id: w.material_ref_id,
                            is_locked: doc
                                .locks
                                .is_effectively_locked(doc, &LockTarget::Wall(w.id)),
                        })
                        .collect(),
                    columns,
                    openings,
                    stairs,
                    incoming_stairs,
                    outer_dimensions,
                    fixtures: build_floor_fixture_dtos(doc, f),
                    furniture_guides: geometry::compute_floor_furniture_guides(f)
                        .into_iter()
                        .map(|g| FurnitureGuideViewDto {
                            room_id: g.room_id.to_string(),
                            kind: g.kind,
                            polygon: g.polygon,
                            facing: g.facing,
                            width_mm: g.width_mm,
                            depth_mm: g.depth_mm,
                            label: g.label,
                        })
                        .collect(),
                }
            })
            .collect();

        let site = SiteViewDto {
            boundary: doc.site.boundary.clone(),
            north_azimuth_deg: doc.site.north_azimuth_deg,
            road_edges: doc.site.road_edges.clone(),
            regulations: doc.site.regulations.clone(),
            is_locked: doc.locks.is_effectively_locked(doc, &LockTarget::Site),
        };
        let roof = RoofViewDto {
            kind: doc.building.roof.kind,
            pitch_ratio_tenths: doc.building.roof.pitch_ratio_tenths,
            eaves_overhang_mm: doc.building.roof.eaves_overhang.0,
            ridge_elevation_mm: doc.building.roof.ridge_elevation.0,
            material_ref_id: doc.building.roof.material_ref_id,
            is_locked: doc.locks.is_effectively_locked(doc, &LockTarget::Roof),
        };

        let active = self.active_session();
        let pending_ai_diff = match active.ai.state() {
            AiWorkflowState::WaitingForApproval(p) => {
                // #2: 提案適用前の現在 doc ではなく、p.batch を dry_run 適用した staged_doc を評価
                let eval_rep = if doc.intake.is_some() {
                    let staged = self.simulate_proposal_doc(p);
                    staged.as_ref().map(evaluate_floorplan_against_intake)
                } else {
                    None
                };
                Some(PendingAiDiffViewModel {
                    run_id: p.run_id.clone(),
                    base_revision: p.base_revision,
                    idempotency_key: p.batch.idempotency_key.clone(),
                    rationale: p.rationale.clone(),
                    operations: p.batch.operations.clone(),
                    designer_profile_id: p.designer_profile_id.clone(),
                    summary: self.build_diff_summary(p),
                    preview_only: p.preview_only,
                    requirements_version: p.requirements_version,
                    evaluation_report: eval_rep,
                })
            }
            _ => None,
        };

        let ai_sessions: Vec<AiSessionSummaryDto> = self
            .session_order
            .iter()
            .filter_map(|sid| self.sessions.get(sid))
            .map(|sess| {
                let s_pending = match sess.ai.state() {
                    AiWorkflowState::WaitingForApproval(p) => {
                        let eval_rep = if doc.intake.is_some() {
                            let staged = self.simulate_proposal_doc(p);
                            staged.as_ref().map(evaluate_floorplan_against_intake)
                        } else {
                            None
                        };
                        Some(PendingAiDiffViewModel {
                            run_id: p.run_id.clone(),
                            base_revision: p.base_revision,
                            idempotency_key: p.batch.idempotency_key.clone(),
                            rationale: p.rationale.clone(),
                            operations: p.batch.operations.clone(),
                            designer_profile_id: p.designer_profile_id.clone(),
                            summary: self.build_diff_summary(p),
                            preview_only: p.preview_only,
                            requirements_version: p.requirements_version,
                            evaluation_report: eval_rep,
                        })
                    }
                    _ => None,
                };
                AiSessionSummaryDto {
                    session_id: sess.record.session_id.clone(),
                    title: sess.record.title.clone(),
                    created_at: sess.record.created_at.clone(),
                    updated_at: sess.record.updated_at.clone(),
                    profile_id: sess.record.profile_id.clone(),
                    thinking_effort: sess.record.thinking_effort,
                    state_name: ai_state_label(sess.ai.state()).to_string(),
                    message_count: sess.record.messages.len(),
                    has_pending_diff: s_pending.is_some(),
                    is_running: is_session_running(&sess.ai),
                    messages: sess.record.messages.clone(),
                    pending_ai_diff: s_pending,
                    ai_state: sess.ai.state().clone(),
                    last_ai_trace: sess.ai.last_trace().cloned(),
                }
            })
            .collect();

        let is_dirty = self.plugin_dirty || self.saved_revision != Some(doc.revision);
        let selected_properties = self.resolve_selected_properties(doc);

        let mut explanations: BTreeMap<String, String> = BTreeMap::new();
        for d in &self.last_report.diagnostics {
            explanations
                .entry(d.rule_id.clone())
                .or_insert_with(|| plain_explanation_for_rule(&d.rule_id).to_string());
        }
        let circulation = analyze_building_circulation(doc);

        ViewModel {
            floorplan: FloorplanViewModel {
                floors,
                site,
                roof,
                building_footprint_offset: doc.building.building_footprint_offset,
                circulation: Some(circulation),
            },
            properties: PropertiesViewModel {
                project_name: doc.metadata.name.clone(),
                revision: doc.revision,
                module_grid: doc.building.module_grid,
                construction_method: doc.building.construction_method,
                site_locked: doc.locks.site_locked,
                roof_locked: doc.locks.roof_locked,
                can_undo: self.engine.can_undo(),
                can_redo: self.engine.can_redo(),
                is_dirty,
                current_file_path: self.current_file_path.clone(),
                active_floor_id: self.active_floor_id,
                selection: self.selection.clone(),
                selected_properties,
                circulation_preferences: doc.circulation_preferences.clone(),
            },
            diagnostics: DiagnosticsViewModel {
                report: self.last_report.clone(),
                explanations,
            },
            estimate: EstimateViewModel {
                summary: self.last_estimate.clone(),
                site_ratios: Some(compute_site_ratio_summary(doc)),
            },
            pending_ai_diff,
            ai_state: active.ai.state().clone(),
            ai_settings: self.ai_settings.clone(),
            configured_secret_keys: self.configured_secret_keys(),
            last_ai_trace: active.ai.last_trace().cloned(),
            ai_chat_history: active.record.messages.clone(),
            active_session_id: self.active_session_id.clone(),
            ai_sessions,
            vault_status: self.vault_status(),
            design_brief: doc.design_brief.clone(),
            quality_score: self.last_quality_score.clone(),
            intake: doc.intake.clone(),
            intake_draft: self.intake_draft.clone(),
            intake_draft_revision_diverged: self.intake_draft_revision_diverged,
            outbound_ai_preview: Some(build_outbound_ai_context_preview(doc, false)),
            evaluation_report: doc
                .intake
                .as_ref()
                .map(|_| evaluate_floorplan_against_intake(doc)),
            handover_memo_markdown: doc.intake.as_ref().map(|_| {
                let ev = evaluate_floorplan_against_intake(doc);
                build_handover_memo_markdown(doc, &ev, "現在承認中の図面", &[])
            }),
        }
    }

    fn push_diagnostic_run(&mut self, record: AiDiagnosticRunRecord) {
        if self.recent_ai_runs.len() >= MAX_RECENT_DIAGNOSTIC_RUNS {
            self.recent_ai_runs.pop_front();
        }
        self.recent_ai_runs.push_back(record);
    }

    /// バグ報告・デバッグ用のサニタイズ済み診断レポートバンドルを構築する。
    pub fn build_diagnostic_report(&self) -> DiagnosticReportBundle {
        let doc = self.engine.document();
        let room_count = doc.building.floors.iter().map(|f| f.rooms.len()).sum();
        let wall_count = doc.building.floors.iter().map(|f| f.walls.len()).sum();
        let opening_count = doc.building.floors.iter().map(|f| f.openings.len()).sum();
        let stair_count = doc.building.floors.iter().map(|f| f.stairs.len()).sum();
        let active_profile_id = self.ai_settings.active_profile_id.as_deref();
        let ai_profiles_summary = self
            .ai_settings
            .profiles
            .iter()
            .map(|p| AiProfileDiagnosticSummary {
                id: p.id.clone(),
                kind: p.kind,
                display_name: p.display_name.clone(),
                model_name: p.model_name.clone(),
                cli_command: p.cli_command.clone(),
                timeout_secs: p.timeout_secs,
                has_secret_ref: p.secret_ref.is_some(),
                is_active: active_profile_id == Some(p.id.as_str()),
            })
            .collect();
        let active_sess = self.active_session();
        DiagnosticReportBundle {
            report_schema_version: DIAGNOSTIC_REPORT_SCHEMA_VERSION,
            exported_at: now_timestamp_string(),
            app_version: env!("CARGO_PKG_VERSION").to_string(),
            os: std::env::consts::OS.to_string(),
            arch: std::env::consts::ARCH.to_string(),
            project_summary: DiagnosticProjectSummary {
                project_name: doc.metadata.name.clone(),
                revision: doc.revision,
                floor_count: doc.building.floors.len(),
                room_count,
                wall_count,
                opening_count,
                stair_count,
            },
            active_session_id: self.active_session_id.clone(),
            ai_state: ai_state_label(active_sess.ai.state()).to_string(),
            ai_profiles_summary,
            validation_report: self.last_report.clone(),
            active_session_messages: active_sess.record.messages.clone(),
            recent_ai_runs: self.recent_ai_runs.iter().cloned().collect(),
        }
    }

    /// 秘密情報を二段防御で除外した診断レポート JSON 文字列を生成する。
    pub fn build_diagnostic_report_json(&self) -> Result<String, AppError> {
        let bundle = self.build_diagnostic_report();
        let raw_json = serde_json::to_string_pretty(&bundle)
            .map_err(|e| AppError::DiagnosticExport(format!("failed to serialize report: {e}")))?;
        let mut secrets = self.credential_store.all_secret_values();
        let json_escaped: Vec<String> = secrets
            .iter()
            .filter_map(|s| {
                let encoded = serde_json::to_string(s).ok()?;
                let inner = encoded.strip_prefix('"')?.strip_suffix('"')?;
                (inner != s.as_str()).then(|| inner.to_string())
            })
            .collect();
        secrets.extend(json_escaped);
        Ok(sanitize_secrets(&raw_json, &secrets))
    }

    /// 秘密情報を自動除外した診断レポートを UTF-8（BOM なし）の `.json` ファイルとして保存する。
    pub fn export_diagnostic_report(&self, path: &Path) -> Result<PathBuf, AppError> {
        let resolved = if path
            .extension()
            .and_then(|s| s.to_str())
            .is_some_and(|ext| ext.eq_ignore_ascii_case("json"))
        {
            path.to_path_buf()
        } else {
            let mut s = path.as_os_str().to_os_string();
            s.push(".json");
            PathBuf::from(s)
        };
        if let Some(parent) = resolved.parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent).map_err(|e| {
                AppError::DiagnosticExport(format!("failed to create directory: {e}"))
            })?;
        }
        let safe_json = self.build_diagnostic_report_json()?;
        std::fs::write(&resolved, safe_json.as_bytes()).map_err(|e| {
            AppError::DiagnosticExport(format!("failed to write diagnostic report: {e}"))
        })?;
        Ok(resolved)
    }

    fn record_detached_outcome_in_session(
        &mut self,
        session_id: &str,
        outcome: &DetachedAiOutcome,
    ) {
        let mut activities = outcome.activities.clone();
        hap_model::clamp_ai_activities(&mut activities);
        let outcome_state = if outcome.cancelled {
            "cancelled".to_string()
        } else {
            ai_state_label(&outcome.next_state).to_string()
        };
        let (escalation_reason, escalation_diagnostics) = match &outcome.next_state {
            AiWorkflowState::Escalated {
                reason,
                diagnostics,
                ..
            } => (Some(reason.clone()), diagnostics.clone()),
            _ => (None, Vec::new()),
        };
        self.push_diagnostic_run(AiDiagnosticRunRecord {
            recorded_at: now_timestamp_string(),
            session_id: session_id.to_string(),
            outcome_state,
            trace: outcome.trace.clone(),
            activities: activities.clone(),
            escalation_reason,
            escalation_diagnostics,
        });
        let Some(sess) = self.sessions.get_mut(session_id) else {
            return;
        };
        let mut citations = outcome.citations.clone();
        clamp_web_citations(&mut citations);
        sess.record.updated_at = now_timestamp_string();
        if outcome.cancelled {
            sess.record.messages.push(AiChatMessageRecord {
                id: FloorId::new_v4().to_string(),
                role: "assistant".to_string(),
                text: "AI実行がキャンセルされました。".to_string(),
                run_id: Some(outcome.run_id.clone()),
                outcome: Some("cancelled".to_string()),
                diagnostics: Vec::new(),
                questions: Vec::new(),
                activities,
                citations: Vec::new(),
                timestamp: now_timestamp_string(),
            });
            return;
        }
        if let Some(msg) = &outcome.assistant_message {
            sess.record.messages.push(AiChatMessageRecord {
                id: FloorId::new_v4().to_string(),
                role: "assistant".to_string(),
                text: msg.clone(),
                run_id: Some(outcome.run_id.clone()),
                outcome: None,
                diagnostics: Vec::new(),
                questions: outcome.questions.clone(),
                activities,
                citations,
                timestamp: now_timestamp_string(),
            });
            return;
        }
        match &outcome.next_state {
            AiWorkflowState::WaitingForApproval(p) => {
                sess.record.messages.push(AiChatMessageRecord {
                    id: FloorId::new_v4().to_string(),
                    role: "assistant".to_string(),
                    text: p.rationale.clone(),
                    run_id: Some(p.run_id.clone()),
                    outcome: Some("waiting_for_approval".to_string()),
                    diagnostics: Vec::new(),
                    questions: Vec::new(),
                    activities,
                    citations,
                    timestamp: now_timestamp_string(),
                });
            }
            AiWorkflowState::Escalated {
                run_id,
                reason,
                diagnostics,
            } => {
                sess.record.messages.push(AiChatMessageRecord {
                    id: FloorId::new_v4().to_string(),
                    role: "assistant".to_string(),
                    text: reason.clone(),
                    run_id: Some(run_id.clone()),
                    outcome: Some("escalated".to_string()),
                    diagnostics: diagnostics.clone(),
                    questions: Vec::new(),
                    activities,
                    citations,
                    timestamp: now_timestamp_string(),
                });
            }
            _ => {}
        }
    }

    fn record_ai_outcome_update_in_session(
        &mut self,
        session_id: &str,
        run_id: &str,
        new_outcome: &str,
    ) {
        let Some(sess) = self.sessions.get_mut(session_id) else {
            return;
        };
        sess.record.updated_at = now_timestamp_string();
        if let Some(last) = sess
            .record
            .messages
            .iter_mut()
            .rev()
            .find(|m| m.role == "assistant" && m.run_id.as_deref() == Some(run_id))
        {
            last.outcome = Some(new_outcome.to_string());
        } else {
            sess.record.messages.push(AiChatMessageRecord {
                id: FloorId::new_v4().to_string(),
                role: "assistant".to_string(),
                text: if new_outcome == "applied" {
                    "提案を承認して適用しました。".to_string()
                } else {
                    "提案を却下しました。".to_string()
                },
                run_id: Some(run_id.to_string()),
                outcome: Some(new_outcome.to_string()),
                diagnostics: Vec::new(),
                questions: Vec::new(),
                activities: Vec::new(),
                citations: Vec::new(),
                timestamp: now_timestamp_string(),
            });
        }
    }

    fn resolve_selected_properties(
        &self,
        doc: &ProjectDocument,
    ) -> Option<SelectedElementProperties> {
        match &self.selection {
            SelectionTarget::None => None,
            SelectionTarget::Site => Some(SelectedElementProperties::Site {
                site: doc.site.clone(),
                is_effectively_locked: doc.locks.is_effectively_locked(doc, &LockTarget::Site),
            }),
            SelectionTarget::Roof => Some(SelectedElementProperties::Roof {
                roof: doc.building.roof.clone(),
                is_effectively_locked: doc.locks.is_effectively_locked(doc, &LockTarget::Roof),
            }),
            SelectionTarget::Floor { id } => {
                doc.building.floors.iter().find(|f| f.id == *id).map(|f| {
                    SelectedElementProperties::Floor {
                        floor_id: f.id,
                        floor_index: f.floor_index,
                        name: f.name.clone(),
                        fl_elevation_mm: f.fl_elevation.0,
                        floor_height_mm: f.floor_height.0,
                        default_ceiling_height_mm: f.default_ceiling_height.0,
                        is_effectively_locked: doc
                            .locks
                            .is_effectively_locked(doc, &LockTarget::Floor(f.id)),
                    }
                })
            }
            SelectionTarget::Room { id } => doc.building.floors.iter().find_map(|f| {
                f.rooms
                    .iter()
                    .find(|r| r.id == *id)
                    .map(|r| SelectedElementProperties::Room {
                        floor_id: f.id,
                        room: r.clone(),
                        is_effectively_locked: doc
                            .locks
                            .is_effectively_locked(doc, &LockTarget::Room(r.id)),
                    })
            }),
            SelectionTarget::Wall { id } => doc.building.floors.iter().find_map(|f| {
                f.walls
                    .iter()
                    .find(|w| w.id == *id)
                    .map(|w| SelectedElementProperties::Wall {
                        floor_id: f.id,
                        wall: w.clone(),
                        is_effectively_locked: doc
                            .locks
                            .is_effectively_locked(doc, &LockTarget::Wall(w.id)),
                    })
            }),
            SelectionTarget::Column { id } => doc.building.floors.iter().find_map(|f| {
                f.columns
                    .iter()
                    .find(|c| c.id == *id)
                    .map(|c| SelectedElementProperties::Column {
                        floor_id: f.id,
                        column: c.clone(),
                        is_effectively_locked: doc
                            .locks
                            .is_effectively_locked(doc, &LockTarget::Column(c.id)),
                    })
            }),
            SelectionTarget::Opening { id } => doc.building.floors.iter().find_map(|f| {
                f.openings.iter().find(|o| o.id == *id).map(|o| {
                    SelectedElementProperties::Opening {
                        floor_id: f.id,
                        opening: o.clone(),
                        is_effectively_locked: doc
                            .locks
                            .is_effectively_locked(doc, &LockTarget::Opening(o.id)),
                    }
                })
            }),
            SelectionTarget::Stair { id } => doc.building.floors.iter().find_map(|f| {
                f.stairs
                    .iter()
                    .find(|s| s.id == *id)
                    .map(|s| SelectedElementProperties::Stair {
                        floor_id: f.id,
                        stair: s.clone(),
                        is_effectively_locked: doc
                            .locks
                            .is_effectively_locked(doc, &LockTarget::Stair(s.id)),
                    })
            }),
            SelectionTarget::Fixture { id } => {
                let id_str = id.to_string();
                doc.building.floors.iter().find_map(|f| {
                    build_floor_fixture_dtos(doc, f)
                        .into_iter()
                        .find(|fx| fx.id == id_str)
                        .map(|fixture| SelectedElementProperties::Fixture {
                            floor_id: f.id,
                            is_effectively_locked: fixture.is_locked,
                            fixture,
                        })
                })
            }
        }
    }

    fn build_selected_element_context(&self) -> Option<serde_json::Value> {
        let doc = self.engine.document();
        let sel = self.resolve_selected_properties(doc)?;
        match sel {
            SelectedElementProperties::Room { floor_id, room, .. } => {
                let floor_name = doc
                    .building
                    .floors
                    .iter()
                    .find(|f| f.id == floor_id)
                    .map(|f| f.name.as_str())
                    .unwrap_or("?");
                let area_m2 = room_polygon_area_m2(&room.polygon);
                let tatami = area_m2 / 1.6562;
                Some(serde_json::json!({
                    "kind": "room",
                    "id": room.id,
                    "floor_id": floor_id,
                    "floor_name": floor_name,
                    "name": room.name,
                    "room_kind": room.kind,
                    "tatami": ((tatami * 10.0).round() / 10.0),
                }))
            }
            SelectedElementProperties::Wall { floor_id, wall, .. } => {
                let floor_name = doc
                    .building
                    .floors
                    .iter()
                    .find(|f| f.id == floor_id)
                    .map(|f| f.name.as_str())
                    .unwrap_or("?");
                let len_mm = (((wall.end.x.0 - wall.start.x.0) as f64)
                    .hypot((wall.end.y.0 - wall.start.y.0) as f64))
                .round() as i64;
                Some(serde_json::json!({
                    "kind": "wall",
                    "id": wall.id,
                    "floor_id": floor_id,
                    "floor_name": floor_name,
                    "length_mm": len_mm,
                    "is_load_bearing": wall.is_load_bearing,
                }))
            }
            SelectedElementProperties::Opening {
                floor_id, opening, ..
            } => {
                let floor_name = doc
                    .building
                    .floors
                    .iter()
                    .find(|f| f.id == floor_id)
                    .map(|f| f.name.as_str())
                    .unwrap_or("?");
                Some(serde_json::json!({
                    "kind": "opening",
                    "id": opening.id,
                    "floor_id": floor_id,
                    "floor_name": floor_name,
                    "opening_kind": opening.kind,
                    "width_mm": opening.width.0,
                }))
            }
            SelectedElementProperties::Stair {
                floor_id, stair, ..
            } => {
                let floor_name = doc
                    .building
                    .floors
                    .iter()
                    .find(|f| f.id == floor_id)
                    .map(|f| f.name.as_str())
                    .unwrap_or("?");
                Some(serde_json::json!({
                    "kind": "stair",
                    "id": stair.id,
                    "floor_id": floor_id,
                    "floor_name": floor_name,
                    "stair_kind": stair.kind,
                }))
            }
            SelectedElementProperties::Fixture {
                floor_id, fixture, ..
            } => {
                let floor_name = doc
                    .building
                    .floors
                    .iter()
                    .find(|f| f.id == floor_id)
                    .map(|f| f.name.as_str())
                    .unwrap_or("?");
                Some(serde_json::json!({
                    "kind": "fixture",
                    "id": fixture.id,
                    "floor_id": floor_id,
                    "floor_name": floor_name,
                    "name": fixture.name,
                    "width_mm": fixture.width_mm,
                    "depth_mm": fixture.depth_mm,
                }))
            }
            SelectedElementProperties::Column {
                floor_id, column, ..
            } => {
                let floor_name = doc
                    .building
                    .floors
                    .iter()
                    .find(|f| f.id == floor_id)
                    .map(|f| f.name.as_str())
                    .unwrap_or("?");
                Some(serde_json::json!({
                    "kind": "column",
                    "id": column.id,
                    "floor_id": floor_id,
                    "floor_name": floor_name,
                    "column_kind": column.kind,
                }))
            }
            SelectedElementProperties::Floor {
                floor_id,
                floor_index,
                name,
                ..
            } => Some(serde_json::json!({
                "kind": "floor",
                "id": floor_id,
                "floor_index": floor_index,
                "name": name,
            })),
            SelectedElementProperties::Site { .. } => Some(serde_json::json!({ "kind": "site" })),
            SelectedElementProperties::Roof { .. } => Some(serde_json::json!({ "kind": "roof" })),
        }
    }

    fn build_diff_summary(&self, pending: &PendingProposal) -> Option<DiffSummaryDto> {
        let is_brief_only = pending.batch.operations.is_empty()
            || pending
                .batch
                .operations
                .iter()
                .all(|op| matches!(op, PatchOp::UpdateDesignBrief { .. }));
        if is_brief_only {
            return None;
        }
        let before_doc = self.engine.document();
        let mut staged = self.engine.clone();
        let mut apply_res_opt = None;
        for profile in [
            ValidationProfile::BlueprintFull,
            ValidationProfile::IncrementalPatch,
            ValidationProfile::CoreGeometryOnly,
        ] {
            let mut candidate = self.engine.clone();
            if let Ok(res) = candidate.apply_with_profile(&pending.batch, profile) {
                staged = candidate;
                apply_res_opt = Some((profile, res));
                break;
            }
        }
        let (used_profile, apply_res) = apply_res_opt?;
        let after_doc = staged.document();

        #[derive(Clone)]
        struct RoomAreaEntry {
            id: RoomId,
            floor_name: String,
            room_name: String,
            kind: RoomKind,
            tatami: f64,
        }

        let collect_entries = |doc: &ProjectDocument| -> Vec<RoomAreaEntry> {
            let mut entries = Vec::new();
            for f in &doc.building.floors {
                for r in &f.rooms {
                    entries.push(RoomAreaEntry {
                        id: r.id,
                        floor_name: f.name.clone(),
                        room_name: r.name.clone(),
                        kind: r.kind,
                        tatami: room_polygon_area_m2(&r.polygon) / 1.6562,
                    });
                }
            }
            entries
        };

        let before_entries = collect_entries(before_doc);
        let after_entries = collect_entries(after_doc);
        let mut before_used = vec![false; before_entries.len()];
        let mut after_used = vec![false; after_entries.len()];

        let round1 = |v: f64| (v * 10.0).round() / 10.0;
        let mut room_area_changes = Vec::new();

        // 第1段階: RoomId 一致でペアリング
        for (ai, a) in after_entries.iter().enumerate() {
            if let Some((bi, b)) = before_entries
                .iter()
                .enumerate()
                .find(|(bi, b)| !before_used[*bi] && b.id == a.id)
            {
                before_used[bi] = true;
                after_used[ai] = true;
                let delta = a.tatami - b.tatami;
                if delta.abs() >= 0.05 {
                    room_area_changes.push(RoomAreaDeltaDto {
                        floor_name: a.floor_name.clone(),
                        room_name: a.room_name.clone(),
                        before_tatami: Some(round1(b.tatami)),
                        after_tatami: Some(round1(a.tatami)),
                        delta_tatami: round1(delta),
                    });
                }
            }
        }

        // 第2段階(a): Blueprint再コンパイル相当の UUID 採番し直し向けに (floor_name, room_name, kind) で 1対1 照合
        for (ai, a) in after_entries.iter().enumerate() {
            if after_used[ai] {
                continue;
            }
            if let Some((bi, b)) = before_entries.iter().enumerate().find(|(bi, b)| {
                !before_used[*bi]
                    && b.floor_name == a.floor_name
                    && b.room_name == a.room_name
                    && b.kind == a.kind
            }) {
                before_used[bi] = true;
                after_used[ai] = true;
                let delta = a.tatami - b.tatami;
                if delta.abs() >= 0.05 {
                    room_area_changes.push(RoomAreaDeltaDto {
                        floor_name: a.floor_name.clone(),
                        room_name: a.room_name.clone(),
                        before_tatami: Some(round1(b.tatami)),
                        after_tatami: Some(round1(a.tatami)),
                        delta_tatami: round1(delta),
                    });
                }
            }
        }

        // 第2段階(b): 残った未マッチ同士を (floor_name, room_name) で 1対1 照合
        for (ai, a) in after_entries.iter().enumerate() {
            if after_used[ai] {
                continue;
            }
            if let Some((bi, b)) = before_entries.iter().enumerate().find(|(bi, b)| {
                !before_used[*bi] && b.floor_name == a.floor_name && b.room_name == a.room_name
            }) {
                before_used[bi] = true;
                after_used[ai] = true;
                let delta = a.tatami - b.tatami;
                if delta.abs() >= 0.05 {
                    room_area_changes.push(RoomAreaDeltaDto {
                        floor_name: a.floor_name.clone(),
                        room_name: a.room_name.clone(),
                        before_tatami: Some(round1(b.tatami)),
                        after_tatami: Some(round1(a.tatami)),
                        delta_tatami: round1(delta),
                    });
                }
            }
        }

        // 未マッチの after は新規、before は削除
        for (ai, a) in after_entries.iter().enumerate() {
            if !after_used[ai] {
                room_area_changes.push(RoomAreaDeltaDto {
                    floor_name: a.floor_name.clone(),
                    room_name: a.room_name.clone(),
                    before_tatami: None,
                    after_tatami: Some(round1(a.tatami)),
                    delta_tatami: round1(a.tatami),
                });
            }
        }
        for (bi, b) in before_entries.iter().enumerate() {
            if !before_used[bi] {
                room_area_changes.push(RoomAreaDeltaDto {
                    floor_name: b.floor_name.clone(),
                    room_name: b.room_name.clone(),
                    before_tatami: Some(round1(b.tatami)),
                    after_tatami: None,
                    delta_tatami: round1(-b.tatami),
                });
            }
        }

        let total_tsubo_before = self
            .last_estimate
            .as_ref()
            .map(|e| e.tsubo)
            .or_else(|| estimate_project(before_doc).ok().map(|e| e.tsubo))
            .unwrap_or(0.0);
        let total_tsubo_after = estimate_project(after_doc)
            .ok()
            .map(|e| e.tsubo)
            .unwrap_or(total_tsubo_before);

        // 変更前も同一 ValidationProfile で検証し、スコア・診断増減のプロファイル不一致を防ぐ
        let same_cfg = ValidationConfig {
            profile: used_profile,
            ..self.engine.validation_config().clone()
        };
        let before_same_report = validate_document(before_doc, &same_cfg);
        let score_before = Some(score_floorplan_quality(before_doc, &before_same_report).total);
        let score_after = Some(score_floorplan_quality(after_doc, &apply_res.report).total);

        let before_diag_keys: std::collections::BTreeSet<(String, String)> = before_same_report
            .diagnostics
            .iter()
            .map(|d| (d.rule_id.clone(), d.message.clone()))
            .collect();
        let after_diag_keys: std::collections::BTreeSet<(String, String)> = apply_res
            .report
            .diagnostics
            .iter()
            .map(|d| (d.rule_id.clone(), d.message.clone()))
            .collect();
        let resolved_diagnostics_count = before_diag_keys.difference(&after_diag_keys).count();
        let new_diagnostics_count = after_diag_keys.difference(&before_diag_keys).count();

        let must_have_checks = evaluate_must_have_checks(after_doc);

        Some(DiffSummaryDto {
            room_area_changes,
            total_tsubo_before: round1(total_tsubo_before),
            total_tsubo_after: round1(total_tsubo_after),
            score_before,
            score_after,
            resolved_diagnostics_count,
            new_diagnostics_count,
            must_have_checks,
        })
    }

    fn normalize_active_floor_and_selection(&mut self) {
        let doc = self.engine.document();
        let active_valid = self
            .active_floor_id
            .is_some_and(|fid| doc.building.floors.iter().any(|f| f.id == fid));
        if !active_valid {
            self.active_floor_id = doc.building.floors.first().map(|f| f.id);
        }
        if self.resolve_selected_properties(doc).is_none() {
            self.selection = SelectionTarget::None;
        }
    }

    fn recompute_quality_score(&mut self) {
        let doc = self.engine.document();
        let has_rooms = doc.building.floors.iter().any(|f| !f.rooms.is_empty());
        self.last_quality_score = if has_rooms {
            let human_cfg = ValidationConfig {
                profile: ValidationProfile::HumanDraft,
                ..self.engine.validation_config().clone()
            };
            let human_rep = validate_document(doc, &human_cfg);
            Some(score_floorplan_quality(doc, &human_rep))
        } else {
            None
        };
    }

    fn recompute_derived(&mut self) {
        let doc = self.engine.document();
        self.last_report = validate_document(doc, self.engine.validation_config());
        self.last_estimate = estimate_project(doc).ok();
        self.recompute_quality_score();
    }

    fn sync_live_scene_if_configured(&self, events: &mut Vec<DomainEvent>) -> Result<(), AppError> {
        if let Some(dir) = &self.live_scene_dir {
            let doc = self.engine.document();
            let path = write_live_scene_snapshot(dir, doc, None)?;
            events.push(DomainEvent::LiveSceneSynced {
                path: path.to_string_lossy().into_owned(),
                revision: doc.revision,
            });
        }
        Ok(())
    }
}

fn now_timestamp_string() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    format!("unix:{secs}")
}

fn ai_state_label(state: &AiWorkflowState) -> &'static str {
    match state {
        AiWorkflowState::Idle => "idle",
        AiWorkflowState::CollectingContext => "collecting_context",
        AiWorkflowState::GeneratingPatch => "generating_patch",
        AiWorkflowState::Validating => "validating",
        AiWorkflowState::WaitingForApproval(_) => "waiting_for_approval",
        AiWorkflowState::Applied { .. } => "applied",
        AiWorkflowState::Rejected { .. } => "rejected",
        AiWorkflowState::Escalated { .. } => "escalated",
    }
}

fn stair_geom_to_dto(g: &geometry::StairGeometry2D) -> StairGeometryViewDto {
    let seg = |s: geometry::Segment2| Segment2ViewDto {
        start: s.start,
        end: s.end,
    };
    StairGeometryViewDto {
        resolved_entry_side: g.resolved_entry_side,
        resolved_exit_side: g.resolved_exit_side,
        tread_lines: g
            .tread_lines
            .iter()
            .map(|t| StairTreadLineViewDto {
                segment: seg(t.segment),
                is_above_cut: t.is_above_cut,
                step_index: t.step_index,
            })
            .collect(),
        landing_polygons: g.landing_polygons.clone(),
        walk_path: g.walk_path.clone(),
        lower_walk_path: g.lower_walk_path.clone(),
        cut_line: g.cut_line.map(seg),
        up_label_pos: g.up_label_pos,
        dn_label_pos: g.dn_label_pos,
        entry_opening_edge: seg(g.entry_opening_edge),
        exit_opening_edge: seg(g.exit_opening_edge),
        upper_guardrail_edges: g.upper_guardrail_edges.iter().copied().map(seg).collect(),
        center_divider: g.center_divider.map(seg),
        straight_run_mm: g.straight_run_mm,
        straight_tread_count: g.straight_tread_count,
        min_winder_tread_at_300mm: g.min_winder_tread_at_300mm,
    }
}

fn resolve_opening_endpoints(floor: &Floor, opening: &Opening) -> (Point2, Point2) {
    let Some(wall) = floor.walls.iter().find(|w| w.id == opening.wall_id) else {
        return (Point2::new(0, 0), Point2::new(0, 0));
    };
    let dx = (wall.end.x.0 - wall.start.x.0) as f64;
    let dy = (wall.end.y.0 - wall.start.y.0) as f64;
    let len = dx.hypot(dy);
    if len <= f64::EPSILON {
        return (wall.start, wall.start);
    }
    let ux = dx / len;
    let uy = dy / len;
    let off0 = opening.offset_from_start.0 as f64;
    let off1 = (opening.offset_from_start.0 + opening.width.0) as f64;
    let p0 = Point2::new(
        wall.start.x.0 + (ux * off0).round() as i64,
        wall.start.y.0 + (uy * off0).round() as i64,
    );
    let p1 = Point2::new(
        wall.start.x.0 + (ux * off1).round() as i64,
        wall.start.y.0 + (uy * off1).round() as i64,
    );
    (p0, p1)
}

#[cfg(test)]
mod phase1_6b_tests {
    use super::*;
    use hap_model::fixtures::sample_two_story_house;

    #[test]
    fn approve_intake_requirements_updates_site_and_version_atomically_with_undo_redo() {
        let doc = sample_two_story_house();
        let initial_rev = doc.revision;
        let mut ctrl = AppController::with_default_store(doc.clone(), None);

        let mut provisional_site = doc.site.clone();
        provisional_site.north_azimuth_deg = 15.0;

        let intake = ProjectIntake {
            requirements_version: 0,
            site_mode: IntakeSiteMode::Provisional,
            answers: vec![IntakeAnswer {
                answer_id: "ans-b6-1".to_string(),
                question_id: "B6".to_string(),
                instance_id: None,
                status: IntakeAnswerStatus::Answered,
                priority: Some(RequirementPriority::Must),
                polarity: Some(RequirementPolarity::Affirm),
                value: IntakeValue::Text {
                    value: "1FにLDK".to_string(),
                },
                free_text: None,
                source: IntakeSource::Client,
                confirmed: true,
            }],
            assumptions: vec!["仮敷地・北振れ15度".to_string()],
            ..Default::default()
        };

        // 版不一致は拒否
        let conflict = ctrl.dispatch_sync(UiCommand::ApproveIntakeRequirements {
            expected_base_revision: initial_rev + 99,
            intake: Box::new(intake.clone()),
            site: Some(provisional_site.clone()),
            design_brief: None,
            circulation_preferences: None,
        });
        assert!(matches!(
            conflict,
            Err(AppError::Ai(AiWorkflowError::RevisionConflict { .. }))
        ));

        // 正常承認: 単一 PatchBatch で revision が1回進み requirements_version == revision
        ctrl.dispatch_sync(UiCommand::ApproveIntakeRequirements {
            expected_base_revision: initial_rev,
            intake: Box::new(intake),
            site: Some(provisional_site),
            design_brief: None,
            circulation_preferences: None,
        })
        .unwrap();

        let after_rev = ctrl.engine.document().revision;
        assert_eq!(after_rev, initial_rev + 1);
        let saved_intake = ctrl.engine.document().intake.as_ref().unwrap();
        assert_eq!(saved_intake.requirements_version, after_rev);
        assert_eq!(saved_intake.site_mode, IntakeSiteMode::Provisional);
        assert!((ctrl.engine.document().site.north_azimuth_deg - 15.0).abs() < 1e-6);

        // Undo で site と intake が一括で戻る
        ctrl.dispatch_sync(UiCommand::Undo).unwrap();
        assert!(ctrl.engine.document().intake.is_none());
        assert!((ctrl.engine.document().site.north_azimuth_deg - 0.0).abs() < 1e-6);

        // Redo で一括再適用
        ctrl.dispatch_sync(UiCommand::Redo).unwrap();
        assert_eq!(
            ctrl.engine
                .document()
                .intake
                .as_ref()
                .unwrap()
                .requirements_version,
            after_rev
        );
        assert!((ctrl.engine.document().site.north_azimuth_deg - 15.0).abs() < 1e-6);
    }

    #[test]
    fn approve_intake_requirements_rejects_conflict_and_locked_room_avoid() {
        let mut doc = sample_two_story_house();
        let locked_room_id = doc.building.floors[0].rooms[0].id;
        doc.locks
            .set_locked(&LockTarget::Room(locked_room_id), true);
        let rev = doc.revision;
        let mut ctrl = AppController::with_default_store(doc, None);

        let intake = ProjectIntake {
            requirements: vec![RequirementItem {
                id: "REQ-LOCK-CONFLICT".to_string(),
                source_answer_ids: vec![],
                category: EvaluationCategory::Concept,
                purpose: "ロック済み居室を避ける".to_string(),
                means: None,
                target_room_ids: vec![locked_room_id.to_string()],
                phase_scope: RequirementTimeScope::Current,
                priority: RequirementPriority::Must,
                polarity: RequirementPolarity::Avoid,
                predicate: RequirementPredicate::SubjectiveOrUnverifiable {
                    description: "avoid".to_string(),
                },
                confirmed_by: None,
                rationale: String::new(),
                not_applicable: false,
            }],
            ..Default::default()
        };

        let res = ctrl.dispatch_sync(UiCommand::ApproveIntakeRequirements {
            expected_base_revision: rev,
            intake: Box::new(intake),
            site: None,
            design_brief: None,
            circulation_preferences: None,
        });
        assert!(matches!(res, Err(AppError::ReviewPrecondition(_))));
    }
}
