use std::collections::{HashMap, HashSet};

use hap_model::{
    Column, ColumnId, ConstructionMethod, CoreError, Floor, FloorId, LockTarget, Mm, ModuleGrid,
    Opening, OpeningId, Point2, ProjectDocument, Roof, Room, RoomId, Site, Stair, StairId, Wall,
    WallId, wall_touches_room_boundary,
};
use hap_validator::{ValidationConfig, ValidationReport, validate_document};
use serde::{Deserialize, Serialize};
use thiserror::Error;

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
    SetLock {
        target: LockTarget,
        locked: bool,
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
    validation_config: ValidationConfig,
    human_validation_mode: ValidationMode,
    undo_stack: Vec<ProjectDocument>,
    redo_stack: Vec<ProjectDocument>,
    applied_results: HashMap<String, ApplyResult>,
}

impl PatchEngine {
    pub fn new(document: ProjectDocument) -> Self {
        Self {
            document,
            validation_config: ValidationConfig::default(),
            human_validation_mode: ValidationMode::Draft,
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
            applied_results: HashMap::new(),
        }
    }

    pub fn with_config(
        document: ProjectDocument,
        validation_config: ValidationConfig,
        human_validation_mode: ValidationMode,
    ) -> Self {
        Self {
            document,
            validation_config,
            human_validation_mode,
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
            applied_results: HashMap::new(),
        }
    }

    pub fn document(&self) -> &ProjectDocument {
        &self.document
    }

    pub fn validation_config(&self) -> &ValidationConfig {
        &self.validation_config
    }

    pub fn can_undo(&self) -> bool {
        !self.undo_stack.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo_stack.is_empty()
    }

    /// 外部読込等でドキュメントを差し替える（履歴は初期化）。
    pub fn replace_document(&mut self, document: ProjectDocument) {
        self.document = document;
        self.undo_stack.clear();
        self.redo_stack.clear();
        self.applied_results.clear();
    }

    /// パッチを事前にステージング検証する（モデル状態は一切変更しない）。
    pub fn dry_run(&self, batch: &PatchBatch) -> Result<ValidationReport, EngineError> {
        if batch.operations.is_empty() {
            return Err(EngineError::EmptyPatchBatch);
        }
        if batch.idempotency_key.trim().is_empty() {
            return Err(EngineError::EmptyIdempotencyKey);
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

        let report = validate_document(&staged, &self.validation_config);
        let mode = match batch.source {
            ChangeSource::AiProposal => ValidationMode::Strict,
            ChangeSource::Human => self.human_validation_mode,
        };
        if mode == ValidationMode::Strict && report.has_errors() {
            return Err(EngineError::ValidationFailed(report));
        }

        Ok(report)
    }

    /// パッチバッチを原子的に適用する。失敗時は元モデルを一切変更しない。
    pub fn apply(&mut self, batch: &PatchBatch) -> Result<ApplyResult, EngineError> {
        if batch.operations.is_empty() {
            return Err(EngineError::EmptyPatchBatch);
        }
        if batch.idempotency_key.trim().is_empty() {
            return Err(EngineError::EmptyIdempotencyKey);
        }

        // 冪等性キー重複チェック
        if let Some(prev) = self.applied_results.get(&batch.idempotency_key) {
            let mut res = prev.clone();
            res.already_applied = true;
            return Ok(res);
        }

        // AI 提案時はロック保護を機械的に強制
        if batch.source == ChangeSource::AiProposal {
            self.check_ai_locks(batch)?;
        }

        // ステージング複製へ順次適用
        let mut staged = self.document.clone();
        for op in &batch.operations {
            apply_single_op(&mut staged, op)?;
        }

        // 不変条件と参照整合チェック
        staged.validate_invariants()?;
        check_reference_integrity(&staged)?;

        // 決定論的整合性検査
        let report = validate_document(&staged, &self.validation_config);
        let mode = match batch.source {
            ChangeSource::AiProposal => ValidationMode::Strict,
            ChangeSource::Human => self.human_validation_mode,
        };
        if mode == ValidationMode::Strict && report.has_errors() {
            return Err(EngineError::ValidationFailed(report));
        }

        // 確定
        staged.revision += 1;
        let prev = std::mem::replace(&mut self.document, staged);
        self.undo_stack.push(prev);
        self.redo_stack.clear();

        let result = ApplyResult {
            revision: self.document.revision,
            already_applied: false,
            report,
        };
        self.applied_results
            .insert(batch.idempotency_key.clone(), result.clone());
        Ok(result)
    }

    pub fn undo(&mut self) -> Result<&ProjectDocument, EngineError> {
        let prev = self.undo_stack.pop().ok_or(EngineError::NothingToUndo)?;
        let current = std::mem::replace(&mut self.document, prev);
        self.redo_stack.push(current);
        Ok(&self.document)
    }

    pub fn redo(&mut self) -> Result<&ProjectDocument, EngineError> {
        let next = self.redo_stack.pop().ok_or(EngineError::NothingToRedo)?;
        let current = std::mem::replace(&mut self.document, next);
        self.undo_stack.push(current);
        Ok(&self.document)
    }

    fn check_ai_locks(&self, batch: &PatchBatch) -> Result<(), EngineError> {
        let doc = &self.document;
        let locks = &doc.locks;
        let mut violations = Vec::new();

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
                    if locks.site_locked || !locks.locked_floors.is_empty() {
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
                    }
                }
                PatchOp::RemoveWall { floor_id, wall_id } => {
                    if locks.is_effectively_locked(doc, &LockTarget::Floor(*floor_id))
                        || locks.is_effectively_locked(doc, &LockTarget::Wall(*wall_id))
                    {
                        violations.push(wall_id.to_string());
                    }
                }
                PatchOp::AddColumn { floor_id, column } => {
                    if locks.is_effectively_locked(doc, &LockTarget::Floor(*floor_id))
                        || locks.locked_columns.contains(&column.id)
                    {
                        violations.push(column.id.to_string());
                    }
                }
                PatchOp::UpdateColumn { floor_id, column } => {
                    if locks.is_effectively_locked(doc, &LockTarget::Floor(*floor_id))
                        || locks.is_effectively_locked(doc, &LockTarget::Column(column.id))
                    {
                        violations.push(column.id.to_string());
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
                    if locks.is_effectively_locked(doc, &LockTarget::Floor(*floor_id))
                        || locks.is_effectively_locked(doc, &LockTarget::Stair(stair.id))
                    {
                        violations.push(stair.id.to_string());
                    }
                }
                PatchOp::RemoveStair { floor_id, stair_id } => {
                    if locks.is_effectively_locked(doc, &LockTarget::Floor(*floor_id))
                        || locks.is_effectively_locked(doc, &LockTarget::Stair(*stair_id))
                    {
                        violations.push(stair_id.to_string());
                    }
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
            let before = doc.building.floors.len();
            doc.building.floors.retain(|f| f.id != *floor_id);
            if doc.building.floors.len() == before {
                return Err(EngineError::EntityNotFound(format!("floor {floor_id}")));
            }
        }
        PatchOp::AddRoom { floor_id, room } => {
            let floor = find_floor_mut(doc, *floor_id)?;
            if floor.rooms.iter().any(|r| r.id == room.id) {
                return Err(EngineError::DuplicateEntityId(format!("room {}", room.id)));
            }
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
        }
        PatchOp::AddWall { floor_id, wall } => {
            let floor = find_floor_mut(doc, *floor_id)?;
            if floor.walls.iter().any(|w| w.id == wall.id) {
                return Err(EngineError::DuplicateEntityId(format!("wall {}", wall.id)));
            }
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
        }
        PatchOp::AddColumn { floor_id, column } => {
            let floor = find_floor_mut(doc, *floor_id)?;
            if floor.columns.iter().any(|c| c.id == column.id) {
                return Err(EngineError::DuplicateEntityId(format!(
                    "column {}",
                    column.id
                )));
            }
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
        }
        PatchOp::AddOpening { floor_id, opening } => {
            let floor = find_floor_mut(doc, *floor_id)?;
            if floor.openings.iter().any(|o| o.id == opening.id) {
                return Err(EngineError::DuplicateEntityId(format!(
                    "opening {}",
                    opening.id
                )));
            }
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
        }
        PatchOp::AddStair { floor_id, stair } => {
            let floor = find_floor_mut(doc, *floor_id)?;
            if floor.stairs.iter().any(|s| s.id == stair.id) {
                return Err(EngineError::DuplicateEntityId(format!(
                    "stair {}",
                    stair.id
                )));
            }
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
        }
        PatchOp::SetLock { target, locked } => {
            doc.locks.set_locked(target, *locked);
        }
    }
    Ok(())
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
