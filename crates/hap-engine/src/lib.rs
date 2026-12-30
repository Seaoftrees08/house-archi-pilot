use std::collections::{HashMap, HashSet, VecDeque};

use hap_model::{
    CirculationPreferences, Column, ColumnId, ConstructionMethod, CoreError, DesignBrief, Fixture,
    FixtureId, Floor, FloorId, LockSet, LockTarget, Mm, ModuleGrid, Opening, OpeningId, PluginId,
    Point2, ProjectDocument, ProjectIntake, Roof, Room, RoomId, RoomKind, Site, Stair, StairId,
    Wall, WallId, point_on_polygon_boundary, wall_touches_room_boundary,
};
use hap_validator::{
    FloorPlanMetrics, Severity, ValidationConfig, ValidationProfile, ValidationReport,
    analyze_plan_metrics, effective_config_for_brief, validate_document,
};
use serde::{Deserialize, Serialize};
use thiserror::Error;

pub const MAX_HISTORY_LEN: usize = 256;
pub const MAX_IDEMPOTENCY_CACHE: usize = 1024;

/// 変更の発生元。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum ChangeSource {
    Human,
    AiProposal,
}

/// 整合性検証モード。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum ValidationMode {
    /// 幾何・寸法・構造を含む全 Error を拒否（AI 提案は常に Strict）。
    Strict,
    /// 参照整合と基本不変条件のみ必須とし、幾何 Error はレポートへ記録して編集許容。
    Draft,
}

/// 単一モデルへ適用する構造化パッチバッチ。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PatchBatch {
    pub idempotency_key: String,
    pub source: ChangeSource,
    pub description: String,
    pub operations: Vec<PatchOp>,
}

/// 個別パッチ操作。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum PatchOp {
    UpdateSite {
        site: Site,
    },
    UpdateBuildingMeta {
        building_footprint_offset: Point2,
        construction_method: ConstructionMethod,
        module_grid: ModuleGrid,
    },
    UpdateRoof {
        roof: Roof,
    },
    AddFloor {
        floor: Floor,
    },
    UpdateFloor {
        floor_id: FloorId,
        name: Option<String>,
        fl_elevation: Option<Mm>,
        floor_height: Option<Mm>,
        default_ceiling_height: Option<Mm>,
    },
    RemoveFloor {
        floor_id: FloorId,
    },
    AddRoom {
        floor_id: FloorId,
        room: Room,
    },
    UpdateRoom {
        floor_id: FloorId,
        room: Room,
    },
    RemoveRoom {
        floor_id: FloorId,
        room_id: RoomId,
    },
    AddWall {
        floor_id: FloorId,
        wall: Wall,
    },
    UpdateWall {
        floor_id: FloorId,
        wall: Wall,
    },
    RemoveWall {
        floor_id: FloorId,
        wall_id: WallId,
    },
    AddColumn {
        floor_id: FloorId,
        column: Column,
    },
    UpdateColumn {
        floor_id: FloorId,
        column: Column,
    },
    RemoveColumn {
        floor_id: FloorId,
        column_id: ColumnId,
    },
    AddOpening {
        floor_id: FloorId,
        opening: Opening,
    },
    UpdateOpening {
        floor_id: FloorId,
        opening: Opening,
    },
    RemoveOpening {
        floor_id: FloorId,
        opening_id: OpeningId,
    },
    AddStair {
        floor_id: FloorId,
        stair: Stair,
    },
    UpdateStair {
        floor_id: FloorId,
        stair: Stair,
    },
    RemoveStair {
        floor_id: FloorId,
        stair_id: StairId,
    },
    AddFixture {
        floor_id: FloorId,
        fixture: Fixture,
    },
    UpdateFixture {
        floor_id: FloorId,
        fixture: Fixture,
    },
    RemoveFixture {
        floor_id: FloorId,
        fixture_id: FixtureId,
    },
    SetLock {
        target: LockTarget,
        locked: bool,
    },
    UpdateDesignBrief {
        brief: Option<DesignBrief>,
    },
    UpdateCirculationPreferences {
        preferences: CirculationPreferences,
    },
    UpdateIntake {
        intake: Option<ProjectIntake>,
    },
}

/// パッチ適用結果。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ApplyResult {
    pub revision: u64,
    pub already_applied: bool,
    pub report: ValidationReport,
}

/// パッチエンジンエラー。
#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum EngineError {
    #[error("empty patch batch is not allowed")]
    EmptyPatchBatch,

    #[error("invalid idempotency_key: must not be empty")]
    EmptyIdempotencyKey,

    #[error("idempotency_key '{0}' has already been applied")]
    DuplicateIdempotencyKey(String),

    #[error("LOCK-001 locked element violation: {target_ids:?}")]
    LockedElementViolation { target_ids: Vec<String> },

    #[error("validation failed with {} errors", .0.error_count())]
    ValidationFailed(ValidationReport),

    #[error("entity not found: {0}")]
    EntityNotFound(String),

    #[error("duplicate entity id: {0}")]
    DuplicateEntityId(String),

    #[error("reference integrity error: {0}")]
    ReferenceIntegrityError(String),

    #[error("invariant violation: {0}")]
    Invariant(#[from] CoreError),

    #[error("nothing to undo")]
    NothingToUndo,

    #[error("nothing to redo")]
    NothingToRedo,
}

/// 単一 `ProjectDocument` の原子的パッチ適用・ロック強制・Undo/Redo を司るエンジン。
#[derive(Debug, Clone)]
pub struct PatchEngine {
    document: ProjectDocument,
    max_seen_revision: u64,
    validation_config: ValidationConfig,
    human_validation_mode: ValidationMode,
    undo_stack: VecDeque<ProjectDocument>,
    redo_stack: VecDeque<ProjectDocument>,
    applied_results: HashMap<String, ApplyResult>,
    applied_order: VecDeque<String>,
}

impl PatchEngine {
    pub fn new(document: ProjectDocument) -> Self {
        let rev = document.revision;
        Self {
            document,
            max_seen_revision: rev,
            validation_config: ValidationConfig::default(),
            human_validation_mode: ValidationMode::Draft,
            undo_stack: VecDeque::new(),
            redo_stack: VecDeque::new(),
            applied_results: HashMap::new(),
            applied_order: VecDeque::new(),
        }
    }

    pub fn with_config(
        document: ProjectDocument,
        validation_config: ValidationConfig,
        human_validation_mode: ValidationMode,
    ) -> Self {
        let rev = document.revision;
        Self {
            document,
            max_seen_revision: rev,
            validation_config,
            human_validation_mode,
            undo_stack: VecDeque::new(),
            redo_stack: VecDeque::new(),
            applied_results: HashMap::new(),
            applied_order: VecDeque::new(),
        }
    }

    pub fn document(&self) -> &ProjectDocument {
        &self.document
    }

    pub fn validation_config(&self) -> &ValidationConfig {
        &self.validation_config
    }

    pub fn set_validation_config(&mut self, config: ValidationConfig) {
        self.validation_config = config;
    }

    pub fn can_undo(&self) -> bool {
        !self.undo_stack.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo_stack.is_empty()
    }

    pub fn is_idempotency_key_used(&self, key: &str) -> bool {
        self.applied_results.contains_key(key)
    }

    /// 外部読込等でドキュメントを差し替える（履歴は初期化）。
    pub fn replace_document(&mut self, document: ProjectDocument) {
        self.max_seen_revision = document.revision;
        self.document = document;
        self.undo_stack.clear();
        self.redo_stack.clear();
        self.applied_results.clear();
        self.applied_order.clear();
    }

    /// プラグイン拡張名前空間のみを Undo/Redo 履歴や冪等性キャッシュを保持したまま更新する。
    pub fn update_plugin_extension(&mut self, plugin_id: PluginId, payload: serde_json::Value) {
        self.document.plugin_extensions.insert(plugin_id, payload);
    }

    /// 承認済み Blueprint スナップショットを Undo/Redo 履歴を壊さず保存する（Slice B-2）。
    pub fn set_last_compiled_blueprint(
        &mut self,
        snapshot: Option<hap_model::StoredBlueprintSnapshot>,
    ) {
        self.document.last_compiled_blueprint = snapshot;
    }

    /// パッチを事前にステージング検証する（モデル状態は一切変更しない）。
    pub fn dry_run(&self, batch: &PatchBatch) -> Result<ValidationReport, EngineError> {
        self.dry_run_with_profile(batch, self.validation_config.profile)
    }

    /// 指定した `ValidationProfile` でパッチを事前にステージング検証する（モデル状態は一切変更しない）。
    pub fn dry_run_with_profile(
        &self,
        batch: &PatchBatch,
        profile: ValidationProfile,
    ) -> Result<ValidationReport, EngineError> {
        if batch.operations.is_empty() {
            return Err(EngineError::EmptyPatchBatch);
        }
        if batch.idempotency_key.trim().is_empty() {
            return Err(EngineError::EmptyIdempotencyKey);
        }
        if self.applied_results.contains_key(&batch.idempotency_key) {
            return Err(EngineError::DuplicateIdempotencyKey(
                batch.idempotency_key.clone(),
            ));
        }
        if batch.source == ChangeSource::AiProposal {
            self.check_ai_locks(batch)?;
        }

        let mut staged = self.document.clone();
        for op in &batch.operations {
            apply_single_op(&mut staged, op)?;
        }
        staged.validate_invariants()?;
        check_reference_integrity(&staged)?;

        let report = self.validate_with_profile(&staged, batch.source, profile);
        let is_meta_only = batch.operations.iter().all(|op| {
            matches!(
                op,
                PatchOp::UpdateDesignBrief { .. }
                    | PatchOp::UpdateCirculationPreferences { .. }
                    | PatchOp::UpdateIntake { .. }
            )
        });
        let mode = match batch.source {
            ChangeSource::AiProposal => ValidationMode::Strict,
            ChangeSource::Human => self.human_validation_mode,
        };
        if !is_meta_only && mode == ValidationMode::Strict && report.has_errors() {
            return Err(EngineError::ValidationFailed(report));
        }

        Ok(report)
    }

    /// パッチバッチを原子的に適用する。失敗時は元モデルを一切変更しない。
    pub fn apply(&mut self, batch: &PatchBatch) -> Result<ApplyResult, EngineError> {
        self.apply_with_profile(batch, self.validation_config.profile)
    }

    /// 指定した `ValidationProfile` でパッチバッチを原子的に適用する。失敗時は元モデルを一切変更しない。
    pub fn apply_with_profile(
        &mut self,
        batch: &PatchBatch,
        profile: ValidationProfile,
    ) -> Result<ApplyResult, EngineError> {
        if batch.operations.is_empty() {
            return Err(EngineError::EmptyPatchBatch);
        }
        if batch.idempotency_key.trim().is_empty() {
            return Err(EngineError::EmptyIdempotencyKey);
        }

        if let Some(prev) = self.applied_results.get(&batch.idempotency_key) {
            let mut res = prev.clone();
            res.already_applied = true;
            return Ok(res);
        }

        if batch.source == ChangeSource::AiProposal {
            self.check_ai_locks(batch)?;
        }

        let mut staged = self.document.clone();
        for op in &batch.operations {
            apply_single_op(&mut staged, op)?;
        }

        staged.validate_invariants()?;
        check_reference_integrity(&staged)?;

        let report = self.validate_with_profile(&staged, batch.source, profile);
        let is_meta_only = batch.operations.iter().all(|op| {
            matches!(
                op,
                PatchOp::UpdateDesignBrief { .. }
                    | PatchOp::UpdateCirculationPreferences { .. }
                    | PatchOp::UpdateIntake { .. }
            )
        });
        let mode = match batch.source {
            ChangeSource::AiProposal => ValidationMode::Strict,
            ChangeSource::Human => self.human_validation_mode,
        };
        if !is_meta_only && mode == ValidationMode::Strict && report.has_errors() {
            return Err(EngineError::ValidationFailed(report));
        }

        // Undo 後でもリビジョンが再利用・衝突しないよう単調増加カウンタで採番
        self.max_seen_revision += 1;
        staged.revision = self.max_seen_revision;
        let updates_intake = batch
            .operations
            .iter()
            .any(|op| matches!(op, PatchOp::UpdateIntake { .. }));
        if updates_intake && let Some(intake) = staged.intake.as_mut() {
            intake.requirements_version = staged.revision;
        }

        let prev = std::mem::replace(&mut self.document, staged);
        if self.undo_stack.len() >= MAX_HISTORY_LEN {
            self.undo_stack.pop_front();
        }
        self.undo_stack.push_back(prev);
        self.redo_stack.clear();

        let result = ApplyResult {
            revision: self.document.revision,
            already_applied: false,
            report,
        };
        if self.applied_order.len() >= MAX_IDEMPOTENCY_CACHE
            && let Some(oldest_key) = self.applied_order.pop_front()
        {
            self.applied_results.remove(&oldest_key);
        }
        self.applied_order.push_back(batch.idempotency_key.clone());
        self.applied_results
            .insert(batch.idempotency_key.clone(), result.clone());
        Ok(result)
    }

    fn validate_with_profile(
        &self,
        staged: &ProjectDocument,
        source: ChangeSource,
        profile: ValidationProfile,
    ) -> ValidationReport {
        if source == ChangeSource::AiProposal && profile == ValidationProfile::IncrementalPatch {
            let full_cfg = ValidationConfig {
                profile: ValidationProfile::BlueprintFull,
                ..self.validation_config.clone()
            };
            let before = analyze_plan_metrics(&self.document, &full_cfg);
            let after = analyze_plan_metrics(staged, &full_cfg);
            let before_report = validate_document(&self.document, &full_cfg);
            let mut report = validate_document(staged, &full_cfg);
            let mut before_rule_counts: std::collections::BTreeMap<
                (String, Option<FloorId>),
                usize,
            > = std::collections::BTreeMap::new();
            for d in &before_report.diagnostics {
                if d.severity == Severity::Error
                    && (d.rule_id.starts_with("STAIR-") || d.rule_id.starts_with("CIRC-"))
                {
                    *before_rule_counts
                        .entry((d.rule_id.clone(), d.floor_id))
                        .or_insert(0) += 1;
                }
            }
            let mut after_rule_counts: std::collections::BTreeMap<
                (String, Option<FloorId>),
                usize,
            > = std::collections::BTreeMap::new();
            for d in &report.diagnostics {
                if d.severity == Severity::Error
                    && (d.rule_id.starts_with("STAIR-") || d.rule_id.starts_with("CIRC-"))
                {
                    *after_rule_counts
                        .entry((d.rule_id.clone(), d.floor_id))
                        .or_insert(0) += 1;
                }
            }
            let eff_cfg = effective_config_for_brief(staged, &full_cfg);
            let max_hallway_x100 = eff_cfg.max_hallway_ratio_percent as u32 * 100;

            for diag in &mut report.diagnostics {
                if diag.severity != Severity::Error {
                    continue;
                }
                if diag.rule_id.starts_with("STAIR-") || diag.rule_id.starts_with("CIRC-") {
                    let key = (diag.rule_id.clone(), diag.floor_id);
                    let b_cnt = before_rule_counts.get(&key).copied().unwrap_or(0);
                    let a_cnt = after_rule_counts.get(&key).copied().unwrap_or(0);
                    if a_cnt <= b_cnt {
                        diag.severity = Severity::Warning;
                    }
                    continue;
                }
                if !diag.rule_id.starts_with("PLAN-") {
                    continue;
                }
                let Some(fid) = diag.floor_id else {
                    continue;
                };
                let b_owned;
                let b = match before.floors.get(&fid) {
                    Some(m) => m,
                    None => {
                        b_owned = FloorPlanMetrics::empty(fid);
                        &b_owned
                    }
                };
                let a_owned;
                let a = match after.floors.get(&fid) {
                    Some(m) => m,
                    None => {
                        a_owned = FloorPlanMetrics::empty(fid);
                        &a_owned
                    }
                };
                let regressed = match diag.rule_id.as_str() {
                    "PLAN-001" => a.internal_void_area_mm2 > b.internal_void_area_mm2,
                    "PLAN-002" => {
                        (a.hallway_ratio_pct_x100 > max_hallway_x100
                            && a.hallway_ratio_pct_x100 > b.hallway_ratio_pct_x100)
                            || (a.hallway_exceeds_max_habitable && !b.hallway_exceeds_max_habitable)
                    }
                    "PLAN-003" => !a.unreachable_room_ids.is_subset(&b.unreachable_room_ids),
                    "PLAN-004" => !a.disconnected_room_ids.is_subset(&b.disconnected_room_ids),
                    "PLAN-005A" => {
                        !a.hard_equipment_violations
                            .is_subset(&b.hard_equipment_violations)
                            || !a.hard_stair_violations.is_subset(&b.hard_stair_violations)
                    }
                    "PLAN-005B" => !a
                        .narrow_habitable_violations
                        .is_subset(&b.narrow_habitable_violations),
                    _ => false,
                };
                if !regressed {
                    diag.severity = Severity::Warning;
                }
            }
            report
        } else {
            let cfg = ValidationConfig {
                profile,
                ..self.validation_config.clone()
            };
            validate_document(staged, &cfg)
        }
    }

    pub fn undo(&mut self) -> Result<&ProjectDocument, EngineError> {
        let prev = self
            .undo_stack
            .pop_back()
            .ok_or(EngineError::NothingToUndo)?;
        let current = std::mem::replace(&mut self.document, prev);
        if self.redo_stack.len() >= MAX_HISTORY_LEN {
            self.redo_stack.pop_front();
        }
        self.redo_stack.push_back(current);
        Ok(&self.document)
    }

    pub fn redo(&mut self) -> Result<&ProjectDocument, EngineError> {
        let next = self
            .redo_stack
            .pop_back()
            .ok_or(EngineError::NothingToRedo)?;
        let current = std::mem::replace(&mut self.document, next);
        if self.undo_stack.len() >= MAX_HISTORY_LEN {
            self.undo_stack.pop_front();
        }
        self.undo_stack.push_back(current);
        Ok(&self.document)
    }

    fn check_ai_locks(&self, batch: &PatchBatch) -> Result<(), EngineError> {
        let doc = &self.document;
        let locks = &doc.locks;
        let mut violations = Vec::new();

        let has_any_lock = locks.site_locked
            || locks.roof_locked
            || !locks.locked_floors.is_empty()
            || !locks.locked_rooms.is_empty()
            || !locks.locked_walls.is_empty()
            || !locks.locked_columns.is_empty()
            || !locks.locked_openings.is_empty()
            || !locks.locked_stairs.is_empty();

        for op in &batch.operations {
            match op {
                PatchOp::SetLock { target, .. } => {
                    violations.push(format!("set_lock:{target:?}"));
                }
                PatchOp::UpdateSite { .. } => {
                    if locks.is_effectively_locked(doc, &LockTarget::Site) {
                        violations.push("site".to_string());
                    }
                }
                PatchOp::UpdateBuildingMeta { .. } => {
                    if has_any_lock {
                        violations.push("building_meta".to_string());
                    }
                }
                PatchOp::UpdateRoof { .. } => {
                    if locks.is_effectively_locked(doc, &LockTarget::Roof) {
                        violations.push("roof".to_string());
                    }
                }
                PatchOp::AddFloor { floor } => {
                    if locks.locked_floors.contains(&floor.id) {
                        violations.push(floor.id.to_string());
                    }
                }
                PatchOp::UpdateFloor { floor_id, .. } | PatchOp::RemoveFloor { floor_id } => {
                    if locks.is_effectively_locked(doc, &LockTarget::Floor(*floor_id)) {
                        violations.push(floor_id.to_string());
                    }
                    if let Some(floor) = doc.building.floors.iter().find(|f| f.id == *floor_id) {
                        for r in &floor.rooms {
                            if locks.is_effectively_locked(doc, &LockTarget::Room(r.id)) {
                                violations.push(r.id.to_string());
                            }
                        }
                        for w in &floor.walls {
                            if locks.is_effectively_locked(doc, &LockTarget::Wall(w.id)) {
                                violations.push(w.id.to_string());
                            }
                        }
                        for c in &floor.columns {
                            if locks.is_effectively_locked(doc, &LockTarget::Column(c.id)) {
                                violations.push(c.id.to_string());
                            }
                        }
                        for o in &floor.openings {
                            if locks.is_effectively_locked(doc, &LockTarget::Opening(o.id)) {
                                violations.push(o.id.to_string());
                            }
                        }
                        for s in &floor.stairs {
                            if locks.is_effectively_locked(doc, &LockTarget::Stair(s.id)) {
                                violations.push(s.id.to_string());
                            }
                        }
                    }
                    // 他階にあるロック済み階段が対象階を参照している場合も拒否
                    for f in &doc.building.floors {
                        for s in &f.stairs {
                            if (s.from_floor == *floor_id || s.to_floor == *floor_id)
                                && locks.is_effectively_locked(doc, &LockTarget::Stair(s.id))
                            {
                                violations.push(s.id.to_string());
                            }
                        }
                    }
                    if let Some(floor) = doc.building.floors.iter().find(|f| f.id == *floor_id) {
                        for fx in &floor.fixtures {
                            if locks.is_effectively_locked(doc, &LockTarget::Fixture(fx.id)) {
                                violations.push(fx.id.to_string());
                            }
                        }
                    }
                }
                PatchOp::AddRoom { floor_id, room } => {
                    if locks.is_effectively_locked(doc, &LockTarget::Floor(*floor_id))
                        || locks.locked_rooms.contains(&room.id)
                    {
                        violations.push(room.id.to_string());
                    }
                }
                PatchOp::UpdateRoom { floor_id, room } => {
                    if locks.is_effectively_locked(doc, &LockTarget::Floor(*floor_id))
                        || locks.is_effectively_locked(doc, &LockTarget::Room(room.id))
                    {
                        violations.push(room.id.to_string());
                    }
                }
                PatchOp::RemoveRoom { floor_id, room_id } => {
                    if locks.is_effectively_locked(doc, &LockTarget::Floor(*floor_id))
                        || locks.is_effectively_locked(doc, &LockTarget::Room(*room_id))
                    {
                        violations.push(room_id.to_string());
                    }
                }
                PatchOp::AddWall { floor_id, wall } => {
                    if locks.is_effectively_locked(doc, &LockTarget::Floor(*floor_id)) {
                        violations.push(floor_id.to_string());
                    } else if let Some(floor) =
                        doc.building.floors.iter().find(|f| f.id == *floor_id)
                    {
                        for r in &floor.rooms {
                            if locks.locked_rooms.contains(&r.id)
                                && wall_touches_room_boundary(wall, &r.polygon)
                            {
                                violations.push(wall.id.to_string());
                                break;
                            }
                        }
                    }
                }
                PatchOp::UpdateWall { floor_id, wall } => {
                    if locks.is_effectively_locked(doc, &LockTarget::Floor(*floor_id))
                        || locks.is_effectively_locked(doc, &LockTarget::Wall(wall.id))
                    {
                        violations.push(wall.id.to_string());
                    } else if let Some(floor) =
                        doc.building.floors.iter().find(|f| f.id == *floor_id)
                    {
                        // 更新後の壁がロック済み部屋の境界に接する場合を拒否
                        for r in &floor.rooms {
                            if locks.locked_rooms.contains(&r.id)
                                && wall_touches_room_boundary(wall, &r.polygon)
                            {
                                violations.push(wall.id.to_string());
                                break;
                            }
                        }
                        // 壁上の個別ロック済み建具も保護
                        for o in &floor.openings {
                            if o.wall_id == wall.id
                                && locks.is_effectively_locked(doc, &LockTarget::Opening(o.id))
                            {
                                violations.push(o.id.to_string());
                            }
                        }
                    }
                }
                PatchOp::RemoveWall { floor_id, wall_id } => {
                    if locks.is_effectively_locked(doc, &LockTarget::Floor(*floor_id))
                        || locks.is_effectively_locked(doc, &LockTarget::Wall(*wall_id))
                    {
                        violations.push(wall_id.to_string());
                    } else if let Some(floor) =
                        doc.building.floors.iter().find(|f| f.id == *floor_id)
                    {
                        for o in &floor.openings {
                            if o.wall_id == *wall_id
                                && locks.is_effectively_locked(doc, &LockTarget::Opening(o.id))
                            {
                                violations.push(o.id.to_string());
                            }
                        }
                    }
                }
                PatchOp::AddColumn { floor_id, column } => {
                    if locks.is_effectively_locked(doc, &LockTarget::Floor(*floor_id))
                        || locks.locked_columns.contains(&column.id)
                    {
                        violations.push(column.id.to_string());
                    } else if let Some(floor) =
                        doc.building.floors.iter().find(|f| f.id == *floor_id)
                    {
                        for r in &floor.rooms {
                            if locks.locked_rooms.contains(&r.id)
                                && point_on_polygon_boundary(column.position, &r.polygon)
                            {
                                violations.push(column.id.to_string());
                                break;
                            }
                        }
                    }
                }
                PatchOp::UpdateColumn { floor_id, column } => {
                    if locks.is_effectively_locked(doc, &LockTarget::Floor(*floor_id))
                        || locks.is_effectively_locked(doc, &LockTarget::Column(column.id))
                    {
                        violations.push(column.id.to_string());
                    } else if let Some(floor) =
                        doc.building.floors.iter().find(|f| f.id == *floor_id)
                    {
                        for r in &floor.rooms {
                            if locks.locked_rooms.contains(&r.id)
                                && point_on_polygon_boundary(column.position, &r.polygon)
                            {
                                violations.push(column.id.to_string());
                                break;
                            }
                        }
                    }
                }
                PatchOp::RemoveColumn {
                    floor_id,
                    column_id,
                } => {
                    if locks.is_effectively_locked(doc, &LockTarget::Floor(*floor_id))
                        || locks.is_effectively_locked(doc, &LockTarget::Column(*column_id))
                    {
                        violations.push(column_id.to_string());
                    }
                }
                PatchOp::AddOpening { floor_id, opening } => {
                    if locks.is_effectively_locked(doc, &LockTarget::Floor(*floor_id))
                        || locks.is_effectively_locked(doc, &LockTarget::Wall(opening.wall_id))
                    {
                        violations.push(opening.wall_id.to_string());
                    }
                }
                PatchOp::UpdateOpening { floor_id, opening } => {
                    if locks.is_effectively_locked(doc, &LockTarget::Floor(*floor_id))
                        || locks.is_effectively_locked(doc, &LockTarget::Opening(opening.id))
                        || locks.is_effectively_locked(doc, &LockTarget::Wall(opening.wall_id))
                    {
                        violations.push(opening.id.to_string());
                    }
                }
                PatchOp::RemoveOpening {
                    floor_id,
                    opening_id,
                } => {
                    if locks.is_effectively_locked(doc, &LockTarget::Floor(*floor_id))
                        || locks.is_effectively_locked(doc, &LockTarget::Opening(*opening_id))
                    {
                        violations.push(opening_id.to_string());
                    }
                }
                PatchOp::AddStair { floor_id, stair } => {
                    if locks.is_effectively_locked(doc, &LockTarget::Floor(*floor_id))
                        || locks.is_effectively_locked(doc, &LockTarget::Floor(stair.from_floor))
                        || locks.is_effectively_locked(doc, &LockTarget::Floor(stair.to_floor))
                    {
                        violations.push(stair.id.to_string());
                    }
                }
                PatchOp::UpdateStair { floor_id, stair } => {
                    let old_stair = doc
                        .building
                        .floors
                        .iter()
                        .find(|f| f.id == *floor_id)
                        .and_then(|f| f.stairs.iter().find(|s| s.id == stair.id));
                    let old_blocked = old_stair.is_some_and(|os| {
                        locks.is_effectively_locked(doc, &LockTarget::Floor(os.to_floor))
                            || has_locked_matching_void(doc, locks, os.to_floor, &os.footprint)
                    });
                    if locks.is_effectively_locked(doc, &LockTarget::Floor(*floor_id))
                        || locks.is_effectively_locked(doc, &LockTarget::Stair(stair.id))
                        || locks.is_effectively_locked(doc, &LockTarget::Floor(stair.from_floor))
                        || locks.is_effectively_locked(doc, &LockTarget::Floor(stair.to_floor))
                        || old_blocked
                        || has_locked_matching_void(doc, locks, stair.to_floor, &stair.footprint)
                    {
                        violations.push(stair.id.to_string());
                    }
                }
                PatchOp::RemoveStair { floor_id, stair_id } => {
                    let old_stair = doc
                        .building
                        .floors
                        .iter()
                        .find(|f| f.id == *floor_id)
                        .and_then(|f| f.stairs.iter().find(|s| s.id == *stair_id));
                    let old_void_locked = old_stair.is_some_and(|os| {
                        has_locked_matching_void(doc, locks, os.to_floor, &os.footprint)
                    });
                    if locks.is_effectively_locked(doc, &LockTarget::Floor(*floor_id))
                        || locks.is_effectively_locked(doc, &LockTarget::Stair(*stair_id))
                        || old_void_locked
                    {
                        violations.push(stair_id.to_string());
                    }
                }
                PatchOp::AddFixture { floor_id, fixture } => {
                    if locks.is_effectively_locked(doc, &LockTarget::Floor(*floor_id))
                        || locks.is_effectively_locked(doc, &LockTarget::Fixture(fixture.id))
                        || fixture.room_id.is_some_and(|rid| {
                            locks.is_effectively_locked(doc, &LockTarget::Room(rid))
                        })
                    {
                        violations.push(fixture.id.to_string());
                    }
                }
                PatchOp::UpdateFixture { floor_id, fixture } => {
                    if locks.is_effectively_locked(doc, &LockTarget::Floor(*floor_id))
                        || locks.is_effectively_locked(doc, &LockTarget::Fixture(fixture.id))
                        || fixture.room_id.is_some_and(|rid| {
                            locks.is_effectively_locked(doc, &LockTarget::Room(rid))
                        })
                    {
                        violations.push(fixture.id.to_string());
                    }
                }
                PatchOp::RemoveFixture {
                    floor_id,
                    fixture_id,
                } => {
                    if locks.is_effectively_locked(doc, &LockTarget::Floor(*floor_id))
                        || locks.is_effectively_locked(doc, &LockTarget::Fixture(*fixture_id))
                    {
                        violations.push(fixture_id.to_string());
                    }
                }
                PatchOp::UpdateDesignBrief { .. }
                | PatchOp::UpdateCirculationPreferences { .. }
                | PatchOp::UpdateIntake { .. } => {
                    // DesignBrief / CirculationPreferences は部材ロック（LockSet）対象外（AI変更は承認制のみで保護）。
                }
            }
        }

        if violations.is_empty() {
            Ok(())
        } else {
            Err(EngineError::LockedElementViolation {
                target_ids: violations,
            })
        }
    }
}

fn find_floor_mut(doc: &mut ProjectDocument, floor_id: FloorId) -> Result<&mut Floor, EngineError> {
    doc.building
        .floors
        .iter_mut()
        .find(|f| f.id == floor_id)
        .ok_or_else(|| EngineError::EntityNotFound(format!("floor {floor_id}")))
}

fn apply_single_op(doc: &mut ProjectDocument, op: &PatchOp) -> Result<(), EngineError> {
    match op {
        PatchOp::UpdateSite { site } => {
            doc.site = site.clone();
        }
        PatchOp::UpdateBuildingMeta {
            building_footprint_offset,
            construction_method,
            module_grid,
        } => {
            doc.building.building_footprint_offset = *building_footprint_offset;
            doc.building.construction_method = *construction_method;
            doc.building.module_grid = *module_grid;
        }
        PatchOp::UpdateRoof { roof } => {
            doc.building.roof = roof.clone();
        }
        PatchOp::AddFloor { floor } => {
            if doc.building.floors.iter().any(|f| f.id == floor.id) {
                return Err(EngineError::DuplicateEntityId(format!(
                    "floor {}",
                    floor.id
                )));
            }
            doc.building.floors.push(floor.clone());
            doc.building.floors.sort_by_key(|f| f.floor_index);
        }
        PatchOp::UpdateFloor {
            floor_id,
            name,
            fl_elevation,
            floor_height,
            default_ceiling_height,
        } => {
            let floor = find_floor_mut(doc, *floor_id)?;
            if let Some(n) = name {
                floor.name = n.clone();
            }
            if let Some(fl) = fl_elevation {
                floor.fl_elevation = *fl;
            }
            if let Some(fh) = floor_height {
                floor.floor_height = *fh;
            }
            if let Some(ch) = default_ceiling_height {
                floor.default_ceiling_height = *ch;
            }
        }
        PatchOp::RemoveFloor { floor_id } => {
            let pos = doc
                .building
                .floors
                .iter()
                .position(|f| f.id == *floor_id)
                .ok_or_else(|| EngineError::EntityNotFound(format!("floor {floor_id}")))?;
            let removed = doc.building.floors.remove(pos);
            doc.locks.locked_floors.remove(floor_id);
            for r in &removed.rooms {
                doc.locks.locked_rooms.remove(&r.id);
            }
            for w in &removed.walls {
                doc.locks.locked_walls.remove(&w.id);
            }
            for c in &removed.columns {
                doc.locks.locked_columns.remove(&c.id);
            }
            for o in &removed.openings {
                doc.locks.locked_openings.remove(&o.id);
            }
            for s in &removed.stairs {
                doc.locks.locked_stairs.remove(&s.id);
            }
            for fx in &removed.fixtures {
                doc.locks.locked_fixtures.remove(&fx.id);
            }
        }
        PatchOp::AddRoom { floor_id, room } => {
            if doc
                .building
                .floors
                .iter()
                .any(|f| f.rooms.iter().any(|r| r.id == room.id))
            {
                return Err(EngineError::DuplicateEntityId(format!("room {}", room.id)));
            }
            let floor = find_floor_mut(doc, *floor_id)?;
            floor.rooms.push(room.clone());
        }
        PatchOp::UpdateRoom { floor_id, room } => {
            let floor = find_floor_mut(doc, *floor_id)?;
            let target = floor
                .rooms
                .iter_mut()
                .find(|r| r.id == room.id)
                .ok_or_else(|| EngineError::EntityNotFound(format!("room {}", room.id)))?;
            *target = room.clone();
        }
        PatchOp::RemoveRoom { floor_id, room_id } => {
            let floor = find_floor_mut(doc, *floor_id)?;
            let before = floor.rooms.len();
            floor.rooms.retain(|r| r.id != *room_id);
            if floor.rooms.len() == before {
                return Err(EngineError::EntityNotFound(format!("room {room_id}")));
            }
            doc.locks.locked_rooms.remove(room_id);
        }
        PatchOp::AddWall { floor_id, wall } => {
            if doc
                .building
                .floors
                .iter()
                .any(|f| f.walls.iter().any(|w| w.id == wall.id))
            {
                return Err(EngineError::DuplicateEntityId(format!("wall {}", wall.id)));
            }
            let floor = find_floor_mut(doc, *floor_id)?;
            floor.walls.push(wall.clone());
        }
        PatchOp::UpdateWall { floor_id, wall } => {
            let floor = find_floor_mut(doc, *floor_id)?;
            let target = floor
                .walls
                .iter_mut()
                .find(|w| w.id == wall.id)
                .ok_or_else(|| EngineError::EntityNotFound(format!("wall {}", wall.id)))?;
            *target = wall.clone();
        }
        PatchOp::RemoveWall { floor_id, wall_id } => {
            let floor = find_floor_mut(doc, *floor_id)?;
            let before = floor.walls.len();
            floor.walls.retain(|w| w.id != *wall_id);
            if floor.walls.len() == before {
                return Err(EngineError::EntityNotFound(format!("wall {wall_id}")));
            }
            doc.locks.locked_walls.remove(wall_id);
        }
        PatchOp::AddColumn { floor_id, column } => {
            if doc
                .building
                .floors
                .iter()
                .any(|f| f.columns.iter().any(|c| c.id == column.id))
            {
                return Err(EngineError::DuplicateEntityId(format!(
                    "column {}",
                    column.id
                )));
            }
            let floor = find_floor_mut(doc, *floor_id)?;
            floor.columns.push(column.clone());
        }
        PatchOp::UpdateColumn { floor_id, column } => {
            let floor = find_floor_mut(doc, *floor_id)?;
            let target = floor
                .columns
                .iter_mut()
                .find(|c| c.id == column.id)
                .ok_or_else(|| EngineError::EntityNotFound(format!("column {}", column.id)))?;
            *target = column.clone();
        }
        PatchOp::RemoveColumn {
            floor_id,
            column_id,
        } => {
            let floor = find_floor_mut(doc, *floor_id)?;
            let before = floor.columns.len();
            floor.columns.retain(|c| c.id != *column_id);
            if floor.columns.len() == before {
                return Err(EngineError::EntityNotFound(format!("column {column_id}")));
            }
            doc.locks.locked_columns.remove(column_id);
        }
        PatchOp::AddOpening { floor_id, opening } => {
            if doc
                .building
                .floors
                .iter()
                .any(|f| f.openings.iter().any(|o| o.id == opening.id))
            {
                return Err(EngineError::DuplicateEntityId(format!(
                    "opening {}",
                    opening.id
                )));
            }
            let floor = find_floor_mut(doc, *floor_id)?;
            floor.openings.push(opening.clone());
        }
        PatchOp::UpdateOpening { floor_id, opening } => {
            let floor = find_floor_mut(doc, *floor_id)?;
            let target = floor
                .openings
                .iter_mut()
                .find(|o| o.id == opening.id)
                .ok_or_else(|| EngineError::EntityNotFound(format!("opening {}", opening.id)))?;
            *target = opening.clone();
        }
        PatchOp::RemoveOpening {
            floor_id,
            opening_id,
        } => {
            let floor = find_floor_mut(doc, *floor_id)?;
            let before = floor.openings.len();
            floor.openings.retain(|o| o.id != *opening_id);
            if floor.openings.len() == before {
                return Err(EngineError::EntityNotFound(format!("opening {opening_id}")));
            }
            doc.locks.locked_openings.remove(opening_id);
        }
        PatchOp::AddStair { floor_id, stair } => {
            if doc
                .building
                .floors
                .iter()
                .any(|f| f.stairs.iter().any(|s| s.id == stair.id))
            {
                return Err(EngineError::DuplicateEntityId(format!(
                    "stair {}",
                    stair.id
                )));
            }
            let floor = find_floor_mut(doc, *floor_id)?;
            floor.stairs.push(stair.clone());
        }
        PatchOp::UpdateStair { floor_id, stair } => {
            let floor = find_floor_mut(doc, *floor_id)?;
            let target = floor
                .stairs
                .iter_mut()
                .find(|s| s.id == stair.id)
                .ok_or_else(|| EngineError::EntityNotFound(format!("stair {}", stair.id)))?;
            *target = stair.clone();
        }
        PatchOp::RemoveStair { floor_id, stair_id } => {
            let floor = find_floor_mut(doc, *floor_id)?;
            let before = floor.stairs.len();
            floor.stairs.retain(|s| s.id != *stair_id);
            if floor.stairs.len() == before {
                return Err(EngineError::EntityNotFound(format!("stair {stair_id}")));
            }
            doc.locks.locked_stairs.remove(stair_id);
        }
        PatchOp::AddFixture { floor_id, fixture } => {
            if doc
                .building
                .floors
                .iter()
                .any(|f| f.fixtures.iter().any(|fx| fx.id == fixture.id))
            {
                return Err(EngineError::DuplicateEntityId(format!(
                    "fixture {}",
                    fixture.id
                )));
            }
            let floor = find_floor_mut(doc, *floor_id)?;
            floor.fixtures.push(fixture.clone());
        }
        PatchOp::UpdateFixture { floor_id, fixture } => {
            let floor = find_floor_mut(doc, *floor_id)?;
            let target = floor
                .fixtures
                .iter_mut()
                .find(|fx| fx.id == fixture.id)
                .ok_or_else(|| EngineError::EntityNotFound(format!("fixture {}", fixture.id)))?;
            *target = fixture.clone();
        }
        PatchOp::RemoveFixture {
            floor_id,
            fixture_id,
        } => {
            let floor = find_floor_mut(doc, *floor_id)?;
            let before = floor.fixtures.len();
            floor.fixtures.retain(|fx| fx.id != *fixture_id);
            if floor.fixtures.len() == before {
                return Err(EngineError::EntityNotFound(format!("fixture {fixture_id}")));
            }
            doc.locks.locked_fixtures.remove(fixture_id);
        }
        PatchOp::SetLock { target, locked } => {
            doc.locks.set_locked(target, *locked);
        }
        PatchOp::UpdateDesignBrief { brief } => {
            doc.design_brief = brief.clone();
        }
        PatchOp::UpdateCirculationPreferences { preferences } => {
            doc.circulation_preferences = preferences.clone();
        }
        PatchOp::UpdateIntake { intake } => {
            doc.intake = intake.clone();
        }
    }
    Ok(())
}

fn polygon_bbox(poly: &[Point2]) -> Option<(i64, i64, i64, i64)> {
    if poly.is_empty() {
        return None;
    }
    let mut min_x = i64::MAX;
    let mut min_y = i64::MAX;
    let mut max_x = i64::MIN;
    let mut max_y = i64::MIN;
    for p in poly {
        min_x = min_x.min(p.x.0);
        min_y = min_y.min(p.y.0);
        max_x = max_x.max(p.x.0);
        max_y = max_y.max(p.y.0);
    }
    Some((min_x, min_y, max_x, max_y))
}

fn has_locked_matching_void(
    doc: &ProjectDocument,
    locks: &LockSet,
    to_floor: FloorId,
    footprint: &[Point2],
) -> bool {
    let Some(target_bbox) = polygon_bbox(footprint) else {
        return false;
    };
    let Some(floor) = doc.building.floors.iter().find(|f| f.id == to_floor) else {
        return false;
    };
    floor.rooms.iter().any(|r| {
        (r.is_void || r.kind == RoomKind::Void)
            && polygon_bbox(&r.polygon) == Some(target_bbox)
            && locks.is_effectively_locked(doc, &LockTarget::Room(r.id))
    })
}

fn check_reference_integrity(doc: &ProjectDocument) -> Result<(), EngineError> {
    let floor_ids: HashSet<FloorId> = doc.building.floors.iter().map(|f| f.id).collect();
    for floor in &doc.building.floors {
        let wall_ids: HashSet<WallId> = floor.walls.iter().map(|w| w.id).collect();
        for opening in &floor.openings {
            if !wall_ids.contains(&opening.wall_id) {
                return Err(EngineError::ReferenceIntegrityError(format!(
                    "opening {} references missing wall {} on floor {}",
                    opening.id, opening.wall_id, floor.id
                )));
            }
        }
        for stair in &floor.stairs {
            if !floor_ids.contains(&stair.from_floor) || !floor_ids.contains(&stair.to_floor) {
                return Err(EngineError::ReferenceIntegrityError(format!(
                    "stair {} references missing floor",
                    stair.id
                )));
            }
        }
    }
    Ok(())
}
