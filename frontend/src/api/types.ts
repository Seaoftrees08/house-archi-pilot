export interface Point2 {
  x: number;
  y: number;
}

export type ModuleGrid =
  | { kind: "shaku910" }
  | { kind: "meter1000" }
  | { kind: "custom"; pitch: number };

export type ConstructionMethod =
  | "wood_post_and_beam"
  | "wood_two_by_four"
  | "light_steel"
  | "rc";

export type RoofKind = "gable" | "hip" | "shed" | "flat";

export type RoomKind =
  | "living"
  | "kitchen"
  | "bedroom"
  | "bathroom"
  | "toilet"
  | "washroom"
  | "entrance"
  | "hallway"
  | "storage"
  | "balcony"
  | "void"
  | "other";

export type WallRole = "exterior" | "interior_partition";
export type ColumnKind = "through" | "post";
export type OpeningKind =
  | "hinged_door"
  | "sliding_door"
  | "double_door"
  | "window"
  | "fixed_window";
export type SwingSide = "left" | "right";
export type SwingDirection =
  | "pull"
  | "push"
  | "slide_positive"
  | "slide_negative"
  | "none";
export type StairKind = "straight" | "l_shaped" | "u_shaped";
export type CardinalSide = "north" | "south" | "east" | "west";
export type StairTurnDirection = "clockwise" | "counter_clockwise";
export type StairCornerStyle =
  | "flat_landing"
  | "split_landing2"
  | "winder2_per90"
  | "winder3_per90"
  | "mid_landing";
export type OpeningSemanticRole =
  | "entrance_door"
  | "service_door"
  | "interior_door"
  | "fixed_window"
  | "sweep_window"
  | "high_side_window"
  | "waist_window";

export interface Segment2ViewDto {
  start: Point2;
  end: Point2;
}

export interface StairTreadLineViewDto {
  segment: Segment2ViewDto;
  is_above_cut: boolean;
  step_index: number;
}

export interface StairGeometryViewDto {
  resolved_entry_side: CardinalSide;
  resolved_exit_side: CardinalSide;
  tread_lines: StairTreadLineViewDto[];
  landing_polygons: Point2[][];
  walk_path: Point2[];
  lower_walk_path: Point2[];
  cut_line: Segment2ViewDto | null;
  up_label_pos: Point2;
  dn_label_pos: Point2;
  entry_opening_edge: Segment2ViewDto;
  exit_opening_edge: Segment2ViewDto;
  upper_guardrail_edges: Segment2ViewDto[];
  center_divider: Segment2ViewDto | null;
  straight_run_mm: number;
  straight_tread_count: number;
  min_winder_tread_at_300mm: number | null;
}

export interface IncomingStairViewDto {
  id: string;
  from_floor_id: string;
  from_floor_name: string;
  kind: StairKind;
  footprint: Point2[];
  step_count: number;
  corner_style: StairCornerStyle;
  turn_direction: StairTurnDirection;
  geometry: StairGeometryViewDto;
  is_locked: boolean;
}

export interface DimensionLineViewDto {
  start: Point2;
  end: Point2;
  length_mm: number;
  side_name: string;
  offset_mm: number;
}

export interface FloorTsuboEntry {
  floor_name: string;
  tsubo: number;
}

export interface SiteRatioSummary {
  building_coverage_percent: number;
  building_coverage_limit_percent: number;
  floor_area_ratio_percent: number;
  floor_area_ratio_limit_percent: number;
  floor_tsubo_breakdown: FloorTsuboEntry[];
}

export interface RoadEdge {
  edge_index: number;
  width: number;
  setback_required: boolean;
}

export interface SlantLimit {
  setback_height: number;
  slope_ratio: number;
}

export interface SiteRegulations {
  building_coverage_limit_percent: number;
  floor_area_ratio_limit_percent: number;
  max_height: number | null;
  north_slant: SlantLimit | null;
}

export interface Site {
  boundary: Point2[];
  north_azimuth_deg: number;
  road_edges: RoadEdge[];
  regulations: SiteRegulations;
}

export interface Roof {
  kind: RoofKind;
  pitch_ratio_tenths: number;
  eaves_overhang: number;
  ridge_elevation: number;
  material_ref_id: string | null;
}

export interface Room {
  id: string;
  name: string;
  kind: RoomKind;
  polygon: Point2[];
  ceiling_height_override: number | null;
  is_void: boolean;
  finish_ref_id: string | null;
  notes: string;
}

export interface Wall {
  id: string;
  start: Point2;
  end: Point2;
  thickness: number;
  height: number;
  role: WallRole;
  is_load_bearing: boolean;
  material_ref_id: string | null;
}

export interface Column {
  id: string;
  position: Point2;
  width: number;
  depth: number;
  kind: ColumnKind;
}

export interface Opening {
  id: string;
  wall_id: string;
  kind: OpeningKind;
  offset_from_start: number;
  width: number;
  height: number;
  sill_height: number;
  swing_side: SwingSide;
  swing_direction: SwingDirection;
}

export interface Stair {
  id: string;
  kind: StairKind;
  footprint: Point2[];
  width: number;
  step_count: number;
  riser_height: number;
  tread_depth: number;
  from_floor: string;
  to_floor: string;
  entry_side?: CardinalSide | null;
  exit_side?: CardinalSide | null;
  turn_direction?: StairTurnDirection;
  corner_style?: StairCornerStyle;
}

export interface Floor {
  id: string;
  floor_index: number;
  name: string;
  fl_elevation: number;
  floor_height: number;
  default_ceiling_height: number;
  rooms: Room[];
  walls: Wall[];
  columns: Column[];
  openings: Opening[];
  stairs: Stair[];
}

export type LockTarget =
  | { kind: "site" }
  | { kind: "roof" }
  | { kind: "floor"; id: string }
  | { kind: "room"; id: string }
  | { kind: "wall"; id: string }
  | { kind: "column"; id: string }
  | { kind: "opening"; id: string }
  | { kind: "stair"; id: string }
  | { kind: "fixture"; id: string };

export type SelectionTarget =
  | { kind: "none" }
  | { kind: "site" }
  | { kind: "roof" }
  | { kind: "floor"; id: string }
  | { kind: "room"; id: string }
  | { kind: "wall"; id: string }
  | { kind: "column"; id: string }
  | { kind: "opening"; id: string }
  | { kind: "stair"; id: string }
  | { kind: "fixture"; id: string };

export type SelectedElementProperties =
  | { kind: "site"; site: Site; is_effectively_locked: boolean }
  | { kind: "roof"; roof: Roof; is_effectively_locked: boolean }
  | {
      kind: "floor";
      floor_id: string;
      floor_index: number;
      name: string;
      fl_elevation_mm: number;
      floor_height_mm: number;
      default_ceiling_height_mm: number;
      is_effectively_locked: boolean;
    }
  | { kind: "room"; floor_id: string; room: Room; is_effectively_locked: boolean }
  | { kind: "wall"; floor_id: string; wall: Wall; is_effectively_locked: boolean }
  | { kind: "column"; floor_id: string; column: Column; is_effectively_locked: boolean }
  | { kind: "opening"; floor_id: string; opening: Opening; is_effectively_locked: boolean }
  | { kind: "stair"; floor_id: string; stair: Stair; is_effectively_locked: boolean }
  | {
      kind: "fixture";
      floor_id: string;
      fixture: FixtureViewDto;
      is_effectively_locked: boolean;
    };

export type ChangeSource = "human" | "ai_proposal";

export type DesignPrincipleAxis =
  | "zoning_acoustics"
  | "daily_circulation"
  | "passive_site"
  | "structure_cost"
  | "spatial_comfort"
  | "storage_first"
  | "future_flexibility";

export const ALL_DESIGN_PRINCIPLE_AXES: DesignPrincipleAxis[] = [
  "zoning_acoustics",
  "daily_circulation",
  "passive_site",
  "structure_cost",
  "spatial_comfort",
  "storage_first",
  "future_flexibility",
];

export const DESIGN_PRINCIPLE_LABELS: Record<DesignPrincipleAxis, string> = {
  zoning_acoustics: "音・役割ゾーン分け",
  daily_circulation: "生活・家事動線",
  passive_site: "日射・風・視線",
  structure_cost: "耐震・費用・合理性",
  spatial_comfort: "広さの感じ方・居心地",
  storage_first: "適所収納先行",
  future_flexibility: "将来1F完結・可変性",
};

export interface DesignBrief {
  priority_ranking: DesignPrincipleAxis[];
  must_haves: string[];
  avoid_list: string[];
  tradeoff_summary: string;
}

export interface PlanQualityDeduction {
  rule_id: string;
  axis?: DesignPrincipleAxis | null;
  points: number;
  reason: string;
}

export interface PlanQualityScore {
  total: number;
  axis_scores?: Partial<Record<DesignPrincipleAxis, number>>;
  deductions: PlanQualityDeduction[];
}

export type PatchOp =
  | { op: "update_site"; site: Site }
  | {
      op: "update_building_meta";
      building_footprint_offset: Point2;
      construction_method: ConstructionMethod;
      module_grid: ModuleGrid;
    }
  | { op: "update_roof"; roof: Roof }
  | { op: "add_floor"; floor: Floor }
  | {
      op: "update_floor";
      floor_id: string;
      name: string | null;
      fl_elevation: number | null;
      floor_height: number | null;
      default_ceiling_height: number | null;
    }
  | { op: "remove_floor"; floor_id: string }
  | { op: "add_room"; floor_id: string; room: Room }
  | { op: "update_room"; floor_id: string; room: Room }
  | { op: "remove_room"; floor_id: string; room_id: string }
  | { op: "add_wall"; floor_id: string; wall: Wall }
  | { op: "update_wall"; floor_id: string; wall: Wall }
  | { op: "remove_wall"; floor_id: string; wall_id: string }
  | { op: "add_column"; floor_id: string; column: Column }
  | { op: "update_column"; floor_id: string; column: Column }
  | { op: "remove_column"; floor_id: string; column_id: string }
  | { op: "add_opening"; floor_id: string; opening: Opening }
  | { op: "update_opening"; floor_id: string; opening: Opening }
  | { op: "remove_opening"; floor_id: string; opening_id: string }
  | { op: "add_stair"; floor_id: string; stair: Stair }
  | { op: "update_stair"; floor_id: string; stair: Stair }
  | { op: "remove_stair"; floor_id: string; stair_id: string }
  | { op: "add_fixture"; floor_id: string; fixture: Fixture }
  | { op: "update_fixture"; floor_id: string; fixture: Fixture }
  | { op: "remove_fixture"; floor_id: string; fixture_id: string }
  | { op: "set_lock"; target: LockTarget; locked: boolean }
  | { op: "update_design_brief"; brief: DesignBrief | null }
  | {
      op: "update_circulation_preferences";
      preferences: CirculationPreferences;
    }
  | {
      op: "update_intake";
      intake: ProjectIntake | null;
    };

export interface PatchBatch {
  idempotency_key: string;
  source: ChangeSource;
  description: string;
  operations: PatchOp[];
}

export type CalculationKind =
  | "wall_quantity_milestone3"
  | "energy_milestone3"
  | "ventilation_milestone3";

export interface SecretRef {
  key_id: string;
}

export type ProviderKind =
  | "open_ai"
  | "anthropic"
  | "gemini"
  | "open_router"
  | "antigravity"
  | "open_code"
  | "local_llm"
  | "cli";

export type VaultStatusMode =
  | "os_master_key"
  | "passphrase_unlocked"
  | "passphrase_locked"
  | "unavailable";

export interface ProviderProfile {
  id: string;
  kind: ProviderKind;
  display_name: string;
  model_name: string;
  endpoint_url: string | null;
  cli_command: string | null;
  cli_args: string[];
  secret_ref: SecretRef | null;
  timeout_secs: number;
}

export type ThinkingEffort = "low" | "medium" | "high" | "extra_high";

export type WebSearchProviderKind = "none" | "tavily" | "brave";

export interface WebSearchSettings {
  enabled: boolean;
  enable_provider_native_search: boolean;
  search_provider: WebSearchProviderKind;
  tavily_secret_ref: SecretRef | null;
  brave_secret_ref: SecretRef | null;
  max_calls_per_turn: number;
}

export interface WebCitation {
  title: string;
  url: string;
  snippet?: string | null;
}

export interface AiSettings {
  active_profile_id: string | null;
  profiles: ProviderProfile[];
  registered_secret_keys: string[];
  max_retries: number;
  reviewer_enabled?: boolean;
  reviewer_profile_id?: string | null;
  reviewer_max_rounds?: number;
  web_search?: WebSearchSettings;
  max_tool_steps?: number;
  external_mcp_enabled?: boolean;
}

export type UiCommand =
  | { command: "new_project"; name: string; grid: ModuleGrid }
  | { command: "open_project"; path: string }
  | { command: "save_project"; path: string }
  | { command: "apply_human_patch"; batch: PatchBatch }
  | { command: "undo" }
  | { command: "redo" }
  | { command: "set_lock"; target: LockTarget; locked: boolean }
  | { command: "select_element"; target: SelectionTarget }
  | { command: "set_active_floor"; floor_id: string }
  | { command: "update_ai_settings"; settings: AiSettings }
  | { command: "submit_ai_prompt"; prompt: string }
  | {
      command: "approve_ai_proposal";
      run_id: string;
      idempotency_key: string;
      expected_base_revision: number;
    }
  | { command: "reject_ai_proposal"; run_id: string; reason?: string | null }
  | { command: "trigger_heavy_calculation"; kind: CalculationKind }
  | { command: "save_intake_draft"; draft: ProjectIntake }
  | { command: "resume_intake_draft" }
  | { command: "discard_intake_draft" }
  | {
      command: "approve_intake_requirements";
      expected_base_revision: number;
      intake: ProjectIntake;
      site?: Site | null;
      design_brief?: DesignBrief | null;
      circulation_preferences?: CirculationPreferences | null;
    }
  | {
      command: "import_pending_proposal_file";
      path: string;
    };

export interface RoomViewDto {
  id: string;
  name: string;
  kind: RoomKind;
  polygon: Point2[];
  ceiling_height_override_mm: number | null;
  is_void: boolean;
  finish_ref_id: string | null;
  notes: string;
  is_locked: boolean;
}

export interface WallViewDto {
  id: string;
  start: Point2;
  end: Point2;
  thickness_mm: number;
  height_mm: number;
  role: WallRole;
  is_load_bearing: boolean;
  material_ref_id: string | null;
  is_locked: boolean;
}

export interface ColumnViewDto {
  id: string;
  position: Point2;
  width_mm: number;
  depth_mm: number;
  kind: ColumnKind;
  is_locked: boolean;
}

export interface OpeningViewDto {
  id: string;
  wall_id: string;
  kind: OpeningKind;
  offset_from_start_mm: number;
  width_mm: number;
  height_mm: number;
  sill_height_mm: number;
  swing_side: SwingSide;
  swing_direction: SwingDirection;
  start: Point2;
  end: Point2;
  wall_role?: WallRole;
  wall_thickness_mm?: number;
  semantic_role?: OpeningSemanticRole;
  exterior_normal_x1000?: Point2 | null;
  is_locked: boolean;
}

export interface StairViewDto {
  id: string;
  kind: StairKind;
  footprint: Point2[];
  width_mm: number;
  step_count: number;
  riser_height_mm: number;
  tread_depth_mm: number;
  from_floor: string;
  to_floor: string;
  entry_side?: CardinalSide | null;
  exit_side?: CardinalSide | null;
  turn_direction?: StairTurnDirection;
  corner_style?: StairCornerStyle;
  geometry?: StairGeometryViewDto;
  is_locked: boolean;
}

export interface SiteViewDto {
  boundary: Point2[];
  north_azimuth_deg: number;
  road_edges: RoadEdge[];
  regulations: SiteRegulations;
  is_locked: boolean;
}

export interface RoofViewDto {
  kind: RoofKind;
  pitch_ratio_tenths: number;
  eaves_overhang_mm: number;
  ridge_elevation_mm: number;
  material_ref_id: string | null;
  is_locked: boolean;
}

export type KitchenLayout =
  | "i_style"
  | "l_style"
  | "peninsula"
  | "island"
  | "parallel_two_row";

export type ToiletStyle = "tanked" | "tankless";

export type VanityStyle = "single_bowl" | "wide_counter" | "double_bowl";

export type FixtureSpec =
  | {
      kind: "kitchen";
      layout: KitchenLayout;
      secondary_length_mm?: number | null;
      l_turn_side?: SwingSide | null;
      aisle_width_mm?: number | null;
      has_cupboard?: boolean;
    }
  | {
      kind: "toilet";
      style: ToiletStyle;
      has_handwash_counter?: boolean;
    }
  | {
      kind: "vanity";
      style: VanityStyle;
    }
  | {
      kind: "washing_machine";
      is_drum_type?: boolean;
    }
  | {
      kind: "bathtub";
      unit_size_code: string;
    };

export interface Fixture {
  id: string;
  room_id?: string | null;
  name: string;
  spec: FixtureSpec;
  origin: Point2;
  facing: CardinalSide;
  width: number;
  depth: number;
  height: number;
  elevation?: number;
  preset_id?: string | null;
}

export interface FixtureViewDto {
  id: string;
  room_id: string | null;
  name: string;
  spec: FixtureSpec;
  origin: Point2;
  polygon: Point2[];
  secondary_polygons?: Point2[][];
  facing: CardinalSide;
  width_mm: number;
  depth_mm: number;
  height_mm: number;
  elevation_mm: number;
  preset_id: string | null;
  is_auto_placed: boolean;
  is_locked: boolean;
}

export type FurnitureGuideKind =
  | "dining_set"
  | "sofa"
  | "low_table"
  | "double_bed"
  | "single_bed"
  | "study_desk";

export interface FurnitureGuideViewDto {
  room_id: string;
  kind: FurnitureGuideKind;
  polygon: Point2[];
  facing: CardinalSide;
  width_mm: number;
  depth_mm: number;
  label: string;
}

export interface FloorViewDto {
  id: string;
  floor_index: number;
  name: string;
  fl_elevation_mm: number;
  floor_height_mm: number;
  default_ceiling_height_mm: number;
  rooms: RoomViewDto[];
  walls: WallViewDto[];
  columns: ColumnViewDto[];
  openings: OpeningViewDto[];
  stairs: StairViewDto[];
  incoming_stairs?: IncomingStairViewDto[];
  outer_dimensions?: DimensionLineViewDto[];
  fixtures?: FixtureViewDto[];
  furniture_guides?: FurnitureGuideViewDto[];
  is_locked: boolean;
}

export type CirculationTemplateId =
  | "return_handwash"
  | "toilet_to_washroom"
  | "grocery_to_pantry"
  | "laundry_flow"
  | "guest_separation"
  | "one_floor_aging";

export type CirculationGoalPriority = "must" | "prefer";

export interface LifestyleCirculationGoal {
  id: string;
  template_id: CirculationTemplateId;
  name: string;
  max_intermediate_rooms: number;
  max_distance_mm?: number | null;
  priority: CirculationGoalPriority;
  rationale: string;
}

export interface CirculationPreferences {
  allow_separate_bath_and_washroom: boolean;
  strict_toilet_isolation: boolean;
  lifestyle_goals: LifestyleCirculationGoal[];
}

export type CirculationEdgeKind =
  | "exterior_door"
  | "exterior_sweep_window"
  | "door"
  | "open_passage"
  | "stair_entry"
  | "stair_exit";

export interface CirculationOverlayEdge {
  floor_id: string;
  from: Point2;
  to: Point2;
  kind: CirculationEdgeKind;
}

export type LifestyleGoalStatus = "passed" | "failed" | "not_applicable";

export interface LifestyleGoalResult {
  goal_id: string;
  template_id: CirculationTemplateId;
  name: string;
  priority: CirculationGoalPriority;
  status: LifestyleGoalStatus;
  intermediate_rooms?: number | null;
  max_intermediate_rooms: number;
  distance_mm?: number | null;
  detail: string;
}

export interface CirculationBlockedPoint {
  floor_id: string;
  point: Point2;
}

export interface BuildingCirculationAnalysis {
  edges: CirculationOverlayEdge[];
  blocked_points: CirculationBlockedPoint[];
  unreachable_room_ids: string[];
  lifestyle_goal_results: LifestyleGoalResult[];
}

export interface FloorplanViewModel {
  floors: FloorViewDto[];
  site: SiteViewDto;
  roof: RoofViewDto;
  building_footprint_offset: Point2;
  circulation?: BuildingCirculationAnalysis | null;
}

export interface PropertiesViewModel {
  project_name: string;
  revision: number;
  module_grid: ModuleGrid;
  construction_method: ConstructionMethod;
  site_locked: boolOrNever;
  roof_locked: boolean;
  can_undo: boolean;
  can_redo: boolean;
  is_dirty: boolean;
  current_file_path: string | null;
  active_floor_id: string | null;
  selection: SelectionTarget;
  selected_properties: SelectedElementProperties | null;
  circulation_preferences?: CirculationPreferences;
}

type boolOrNever = boolean;

export type DiagnosticSeverity = "error" | "warning";

export interface Diagnostic {
  rule_id: string;
  severity: DiagnosticSeverity;
  floor_id: string | null;
  target_ids: string[];
  location: Point2 | null;
  message: string;
  expected: string | null;
  actual: string | null;
}

export interface ValidationReport {
  diagnostics: Diagnostic[];
}

export interface DiagnosticsViewModel {
  report: ValidationReport;
  explanations?: Record<string, string>;
}

export interface RoomEstimate {
  room_id: string;
  room_name: string;
  is_void: boolean;
  area_m2: number;
}

export interface FloorEstimate {
  floor_id: string;
  floor_index: number;
  floor_name: string;
  floor_area_m2: number;
  void_area_m2: number;
  construction_area_m2: number;
  rooms: RoomEstimate[];
}

export interface EstimateSummary {
  total_floor_area_m2: number;
  total_void_area_m2: number;
  construction_area_m2: number;
  tsubo: number;
  unit_price_jpy_per_tsubo: number;
  method_factor: number;
  estimated_price_jpy: number;
  floor_breakdown: FloorEstimate[];
}

export interface EstimateViewModel {
  summary: EstimateSummary | null;
  site_ratios?: SiteRatioSummary | null;
}

export interface RoomAreaDeltaDto {
  floor_name: string;
  room_name: string;
  before_tatami: number | null;
  after_tatami: number | null;
  delta_tatami: number;
}

export interface RequirementCheckItem {
  requirement: string;
  verified_by_rust: boolean;
  satisfied: boolean | null;
  evidence: string;
}

export interface DiffSummaryDto {
  room_area_changes: RoomAreaDeltaDto[];
  total_tsubo_before: number;
  total_tsubo_after: number;
  score_before: number | null;
  score_after: number | null;
  resolved_diagnostics_count: number;
  new_diagnostics_count: number;
  must_have_checks: RequirementCheckItem[];
}

export interface PendingAiDiffViewModel {
  run_id: string;
  base_revision: number;
  idempotency_key: string;
  rationale: string;
  operations: PatchOp[];
  designer_profile_id?: string | null;
  summary?: DiffSummaryDto | null;
  preview_only?: boolean;
  requirements_version?: number;
  evaluation_report?: FloorplanEvaluationReport | null;
}

export type RequirementEvaluationStatus =
  | "satisfied"
  | "unsatisfied"
  | "undetermined"
  | "not_applicable";

export interface RequirementEvaluationItem {
  requirement_id: string;
  category: string;
  priority: RequirementPriority;
  polarity: RequirementPolarity;
  status: RequirementEvaluationStatus;
  requirements_version: number;
  document_revision: number;
  target_ids: string[];
  expected: string;
  observed: string;
  method: string;
  confirmation_owner: "client" | "builder" | "architect";
}

export interface EvaluationCategoryRow {
  category: string;
  label_ja: string;
  items: RequirementEvaluationItem[];
  satisfied_count: number;
  unsatisfied_count: number;
  undetermined_count: number;
  not_applicable_count: number;
}

export interface FloorplanEvaluationReport {
  requirements_version: number;
  document_revision: number;
  must_total: number;
  must_satisfied: number;
  must_unsatisfied: number;
  must_undetermined: number;
  must_not_applicable: number;
  categories: EvaluationCategoryRow[];
  summary_line: string;
}

export interface TokenUsage {
  input_tokens: number;
  output_tokens: number;
}

export interface PendingProposal {
  run_id: string;
  base_revision: number;
  batch: PatchBatch;
  rationale: string;
  report: ValidationReport;
}

export type AiWorkflowState =
  | { state: "idle" }
  | { state: "collecting_context" }
  | { state: "generating_patch" }
  | { state: "validating" }
  | ({ state: "waiting_for_approval" } & PendingProposal)
  | { state: "applied"; run_id: string; revision: number }
  | { state: "rejected"; run_id: string }
  | { state: "escalated"; run_id: string; reason: string; diagnostics: string[] };

export interface AiRunTrace {
  run_id: string;
  provider_id: string;
  model_name: string;
  prompt_version: string;
  tool_calls: string[];
  retry_count: number;
  validation_reports: ValidationReport[];
  token_usage: TokenUsage;
  stop_reason: string;
  latency_ms: number;
}

export interface QuestionOption {
  label: string;
  description?: string | null;
}

export interface QuestionCard {
  id: string;
  question: string;
  options: QuestionOption[];
  multi_select?: boolean;
}

export type AiActivityKind =
  | "thinking"
  | "tool_call"
  | "validation"
  | "retry"
  | "compile"
  | "review";

export type AiActivityStatus = "running" | "completed" | "failed";

export interface AiActivityItem {
  id: string;
  kind: AiActivityKind;
  status: AiActivityStatus;
  summary: string;
  detail?: string | null;
  duration_ms?: number | null;
  badge?: string | null;
}

export interface AiChatMessageRecord {
  id: string;
  role: "user" | "assistant" | string;
  text: string;
  run_id?: string | null;
  outcome?: string | null;
  diagnostics?: string[];
  questions?: QuestionCard[];
  activities?: AiActivityItem[];
  citations?: WebCitation[];
  timestamp: string;
}

export interface AiSessionSummaryDto {
  session_id: string;
  title: string;
  created_at: string;
  updated_at: string;
  profile_id: string | null;
  thinking_effort: ThinkingEffort;
  state_name: string;
  message_count: number;
  has_pending_diff: boolean;
  is_running: boolean;
  messages: AiChatMessageRecord[];
  pending_ai_diff: PendingAiDiffViewModel | null;
  ai_state: AiWorkflowState;
  last_ai_trace: AiRunTrace | null;
}

export interface ViewModel {
  floorplan: FloorplanViewModel;
  properties: PropertiesViewModel;
  diagnostics: DiagnosticsViewModel;
  estimate: EstimateViewModel;
  pending_ai_diff: PendingAiDiffViewModel | null;
  ai_state: AiWorkflowState;
  ai_settings: AiSettings;
  configured_secret_keys: string[];
  last_ai_trace: AiRunTrace | null;
  ai_chat_history: AiChatMessageRecord[];
  active_session_id: string;
  ai_sessions: AiSessionSummaryDto[];
  vault_status: VaultStatusMode;
  design_brief?: DesignBrief | null;
  quality_score?: PlanQualityScore | null;
  intake?: ProjectIntake | null;
  intake_draft?: ProjectIntake | null;
  intake_draft_revision_diverged?: boolean;
  outbound_ai_preview?: OutboundAiContextPreview | null;
  evaluation_report?: FloorplanEvaluationReport | null;
  handover_memo_markdown?: string | null;
}

export type IntakeSiteMode = "real" | "provisional";
export type IntakeAnswerStatus =
  | "unanswered"
  | "undecided"
  | "request_proposal"
  | "not_applicable"
  | "answered";
export type RequirementPriority = "must" | "prefer";
export type RequirementPolarity = "affirm" | "avoid";
export type IntakeSource = "client" | "existing_drawing" | "ai_assumption";
export type AreaUnit = "mm2" | "m2" | "jo" | "tsubo";

export interface AreaValue {
  original_value: number;
  original_unit: AreaUnit;
  conversion_basis: string;
  area_mm2: number;
}

export interface RoomRequestValue {
  target_room_id: string;
  room_kind: RoomKind;
  name: string;
  floor_index?: number | null;
  min_area?: AreaValue | null;
  preferred_area?: AreaValue | null;
  sharable?: boolean;
  furniture_dims_mm?: Array<{
    name: string;
    width_mm: number;
    depth_mm: number;
    height_mm?: number | null;
  }>;
}

export type IntakeValue =
  | { kind: "none" }
  | { kind: "text"; value: string }
  | { kind: "length_mm"; value_mm: number }
  | { kind: "count"; value: number }
  | { kind: "bool"; value: boolean }
  | { kind: "area"; value: AreaValue }
  | { kind: "room_request"; value: RoomRequestValue }
  | { kind: "string_list"; values: string[] };

export interface IntakeAnswer {
  answer_id: string;
  question_id: string;
  instance_id?: string | null;
  status: IntakeAnswerStatus;
  priority?: RequirementPriority | null;
  polarity?: RequirementPolarity | null;
  value: IntakeValue;
  free_text?: string | null;
  source: IntakeSource;
  confirmed: boolean;
}

export interface ProjectIntake {
  requirements_version: number;
  site_mode: IntakeSiteMode;
  answers: IntakeAnswer[];
  requirements: Array<{
    id: string;
    source_answer_ids?: string[];
    category: string;
    purpose: string;
    means?: string | null;
    target_room_ids?: string[];
    phase_scope?: "current" | "future" | "both";
    priority: RequirementPriority;
    polarity: RequirementPolarity;
    predicate: Record<string, unknown>;
    confirmed_by?: string | null;
    rationale: string;
    not_applicable?: boolean;
  }>;
  assumptions: string[];
  open_items: Array<{
    id: string;
    owner: "client" | "builder" | "architect";
    topic: string;
    detail: string;
    source_requirement_ids?: string[];
  }>;
  needs_reconfirm_ids?: string[];
}

export interface OutboundAiContextPreview {
  requirements_version: number;
  site_mode: IntakeSiteMode;
  included_requirement_ids: string[];
  included_cost_summary: boolean;
  excluded_fields: string[];
}

export type DomainEvent =
  | { event: "document_updated"; revision: number }
  | { event: "ai_state_changed"; session_id?: string | null; state_name: string }
  | {
      event: "ai_activity_updated";
      session_id: string;
      run_id: string;
      item: AiActivityItem;
    }
  | { event: "ai_sessions_updated" }
  | { event: "vault_status_changed"; status: VaultStatusMode }
  | { event: "saved"; path: string }
  | { event: "live_scene_synced"; path: string; revision: number }
  | { event: "selection_changed"; target: SelectionTarget }
  | { event: "ai_settings_updated" }
  | { event: "heavy_calculation_queued"; kind: CalculationKind }
  | { event: "error_occurred"; message: string };

export interface TauriDispatchResponse {
  events: DomainEvent[];
  view_model: ViewModel;
}

export interface AiSettingsViewDto {
  settings: AiSettings;
  configured_secret_keys: string[];
  vault_status?: VaultStatusMode;
}
