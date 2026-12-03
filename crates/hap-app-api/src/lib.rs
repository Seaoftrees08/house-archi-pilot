use std::path::PathBuf;
use std::sync::Arc;

use hap_ai::{
    AiOrchestrator, AiWorkflowError, AiWorkflowState, CredentialStore, InMemoryCredentialStore,
    LlmProvider, SecretRef,
};
use hap_engine::{ChangeSource, EngineError, PatchBatch, PatchEngine, PatchOp};
use hap_estimator::{EstimateSummary, EstimatorError, estimate_project};
use hap_model::fixtures::empty_project;
use hap_model::{LockTarget, ModuleGrid, PluginId, Point2, ProjectDocument, WallRole};
use hap_plugin_api::{PluginError, PluginExtensionPatch, PluginHost};
use hap_storage::{
    AssetPayload, StorageError, load_project, save_project, write_live_scene_snapshot,
};
use hap_validator::{ValidationReport, validate_document};
use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Milestone 3 向け重量計算種別（予約枠）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum CalculationKind {
    WallQuantityMilestone3,
    EnergyMilestone3,
    VentilationMilestone3,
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
    },
    TriggerHeavyCalculation {
        kind: CalculationKind,
    },
}

/// 描画用の部屋 DTO（Read-Only）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RoomViewDto {
    pub id: String,
    pub name: String,
    pub polygon: Vec<Point2>,
    pub is_void: bool,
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
    pub role: WallRole,
    pub is_load_bearing: bool,
    pub is_locked: bool,
}

/// 描画用の階 DTO（Read-Only）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FloorViewDto {
    pub id: String,
    pub floor_index: i32,
    pub name: String,
    pub rooms: Vec<RoomViewDto>,
    pub walls: Vec<WallViewDto>,
    pub is_locked: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FloorplanViewModel {
    pub floors: Vec<FloorViewDto>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PropertiesViewModel {
    pub project_name: String,
    pub revision: u64,
    pub module_grid: ModuleGrid,
    pub site_locked: bool,
    pub roof_locked: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DiagnosticsViewModel {
    pub report: ValidationReport,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EstimateViewModel {
    pub summary: Option<EstimateSummary>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PendingAiDiffViewModel {
    pub run_id: String,
    pub base_revision: u64,
    pub idempotency_key: String,
    pub rationale: String,
    pub operations: Vec<PatchOp>,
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
}

/// Core からの通知イベント。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "event", rename_all = "snake_case", deny_unknown_fields)]
pub enum DomainEvent {
    DocumentUpdated { revision: u64 },
    AiStateChanged { state_name: String },
    Saved { path: String },
    LiveSceneSynced { path: String, revision: u64 },
    HeavyCalculationQueued { kind: CalculationKind },
    ErrorOccurred { message: String },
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

    #[error("plugin error: {0}")]
    Plugin(#[from] PluginError),

    #[error("command '{0}' requires async dispatch")]
    RequiresAsyncDispatch(String),
}

/// 単一 `ProjectDocument` を保持し、全 Core クレートを調停する薄い UI 向けファサード。
pub struct AppController {
    engine: PatchEngine,
    ai: AiOrchestrator,
    plugin_host: PluginHost,
    live_scene_dir: Option<PathBuf>,
    assets: Vec<AssetPayload>,
    last_report: ValidationReport,
    last_estimate: Option<EstimateSummary>,
    lock_op_seq: u64,
}

impl AppController {
    pub fn new(
        doc: ProjectDocument,
        live_scene_dir: Option<PathBuf>,
        credential_store: Arc<dyn CredentialStore>,
    ) -> Self {
        let engine = PatchEngine::new(doc);
        let ai = AiOrchestrator::new(credential_store);
        let mut controller = Self {
            engine,
            ai,
            plugin_host: PluginHost::new(),
            live_scene_dir,
            assets: Vec::new(),
            last_report: ValidationReport::default(),
            last_estimate: None,
            lock_op_seq: 0,
        };
        controller.recompute_derived();
        controller
    }

    pub fn with_default_store(doc: ProjectDocument, live_scene_dir: Option<PathBuf>) -> Self {
        Self::new(
            doc,
            live_scene_dir,
            Arc::new(InMemoryCredentialStore::default()),
        )
    }

    pub fn new_empty(name: &str, grid: ModuleGrid, live_scene_dir: Option<PathBuf>) -> Self {
        Self::with_default_store(empty_project(name, grid), live_scene_dir)
    }

    pub fn document(&self) -> &ProjectDocument {
        self.engine.document()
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
        Ok(())
    }

    /// 同期コマンド（編集・Undo/Redo・保存/読込・ロック切替・承認/却下・重量計算枠）を処理する。
    pub fn dispatch_sync(&mut self, cmd: UiCommand) -> Result<Vec<DomainEvent>, AppError> {
        let mut events = Vec::new();
        match cmd {
            UiCommand::NewProject { name, grid } => {
                let doc = empty_project(&name, grid);
                self.engine.replace_document(doc);
                self.assets.clear();
                self.ai.reset();
                self.recompute_derived();
                events.push(DomainEvent::DocumentUpdated {
                    revision: self.engine.document().revision,
                });
                self.sync_live_scene_if_configured(&mut events)?;
            }
            UiCommand::OpenProject { path } => {
                let loaded = load_project(&path)?;
                self.engine.replace_document(loaded.document);
                self.assets = loaded.assets;
                self.ai.reset();
                self.recompute_derived();
                events.push(DomainEvent::DocumentUpdated {
                    revision: self.engine.document().revision,
                });
                self.sync_live_scene_if_configured(&mut events)?;
            }
            UiCommand::SaveProject { path } => {
                save_project(&path, self.engine.document(), &self.assets)?;
                events.push(DomainEvent::Saved {
                    path: path.to_string_lossy().into_owned(),
                });
            }
            UiCommand::ApplyHumanPatch { mut batch } => {
                batch.source = ChangeSource::Human;
                let res = self.engine.apply(&batch)?;
                self.last_report = res.report;
                self.last_estimate = estimate_project(self.engine.document()).ok();
                events.push(DomainEvent::DocumentUpdated {
                    revision: res.revision,
                });
                self.sync_live_scene_if_configured(&mut events)?;
            }
            UiCommand::Undo => {
                self.engine.undo()?;
                self.recompute_derived();
                events.push(DomainEvent::DocumentUpdated {
                    revision: self.engine.document().revision,
                });
                self.sync_live_scene_if_configured(&mut events)?;
            }
            UiCommand::Redo => {
                self.engine.redo()?;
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
            UiCommand::ApproveAiProposal {
                run_id,
                idempotency_key,
                expected_base_revision,
            } => {
                let res = self.ai.approve_proposal(
                    &mut self.engine,
                    &run_id,
                    &idempotency_key,
                    expected_base_revision,
                )?;
                self.last_report = res.report;
                self.last_estimate = estimate_project(self.engine.document()).ok();
                events.push(DomainEvent::AiStateChanged {
                    state_name: "applied".to_string(),
                });
                events.push(DomainEvent::DocumentUpdated {
                    revision: res.revision,
                });
                self.sync_live_scene_if_configured(&mut events)?;
            }
            UiCommand::RejectAiProposal { run_id } => {
                self.ai.reject_proposal(&run_id)?;
                events.push(DomainEvent::AiStateChanged {
                    state_name: "rejected".to_string(),
                });
            }
            UiCommand::TriggerHeavyCalculation { kind } => {
                // Milestone 3 向け非同期ジョブ予約枠
                events.push(DomainEvent::HeavyCalculationQueued { kind });
            }
            UiCommand::SubmitAiPrompt { .. } => {
                return Err(AppError::RequiresAsyncDispatch(
                    "SubmitAiPrompt".to_string(),
                ));
            }
        }
        Ok(events)
    }

    /// AI プロンプト送信を含む非同期コマンドを処理する。
    pub async fn dispatch_ai_prompt(
        &mut self,
        provider: &dyn LlmProvider,
        model_name: &str,
        secret_ref: Option<&SecretRef>,
        prompt: &str,
    ) -> Vec<DomainEvent> {
        let state = self
            .ai
            .submit_prompt(&self.engine, provider, model_name, secret_ref, prompt)
            .await;
        let state_name = match state {
            AiWorkflowState::WaitingForApproval(_) => "waiting_for_approval",
            AiWorkflowState::Escalated { .. } => "escalated",
            _ => "other",
        };
        vec![DomainEvent::AiStateChanged {
            state_name: state_name.to_string(),
        }]
    }

    /// Read-Only `ViewModel` スナップショットを構築して返す。
    pub fn view_model(&self) -> ViewModel {
        let doc = self.engine.document();
        let floors = doc
            .building
            .floors
            .iter()
            .map(|f| FloorViewDto {
                id: f.id.to_string(),
                floor_index: f.floor_index,
                name: f.name.clone(),
                is_locked: doc
                    .locks
                    .is_effectively_locked(doc, &LockTarget::Floor(f.id)),
                rooms: f
                    .rooms
                    .iter()
                    .map(|r| RoomViewDto {
                        id: r.id.to_string(),
                        name: r.name.clone(),
                        polygon: r.polygon.clone(),
                        is_void: r.is_void,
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
                        role: w.role,
                        is_load_bearing: w.is_load_bearing,
                        is_locked: doc
                            .locks
                            .is_effectively_locked(doc, &LockTarget::Wall(w.id)),
                    })
                    .collect(),
            })
            .collect();

        let pending_ai_diff = match self.ai.state() {
            AiWorkflowState::WaitingForApproval(p) => Some(PendingAiDiffViewModel {
                run_id: p.run_id.clone(),
                base_revision: p.base_revision,
                idempotency_key: p.batch.idempotency_key.clone(),
                rationale: p.rationale.clone(),
                operations: p.batch.operations.clone(),
            }),
            _ => None,
        };

        ViewModel {
            floorplan: FloorplanViewModel { floors },
            properties: PropertiesViewModel {
                project_name: doc.metadata.name.clone(),
                revision: doc.revision,
                module_grid: doc.building.module_grid,
                site_locked: doc.locks.site_locked,
                roof_locked: doc.locks.roof_locked,
            },
            diagnostics: DiagnosticsViewModel {
                report: self.last_report.clone(),
            },
            estimate: EstimateViewModel {
                summary: self.last_estimate.clone(),
            },
            pending_ai_diff,
            ai_state: self.ai.state().clone(),
        }
    }

    fn recompute_derived(&mut self) {
        let doc = self.engine.document();
        self.last_report = validate_document(doc, self.engine.validation_config());
        self.last_estimate = estimate_project(doc).ok();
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
