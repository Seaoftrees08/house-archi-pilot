use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use hap_app_api::ModuleGrid::Shaku910;
use hap_app_api::{
    AiActivityEvent, AiCancelHandle, AiSettings, AppController, DomainEvent,
    EncryptedVaultCredentialStore, ManagedCredentialStore, ModuleGrid, OsKeyringMasterKeyBackend,
    ProviderKind, SecretRef, ThinkingEffort, UiCommand, UnavailableVaultCredentialStore, ViewModel,
};
use tauri::{Emitter, Manager};
use tauri_plugin_dialog::DialogExt;

use crate::{AiSettingsViewDto, TauriDispatchResponse};

pub const DOMAIN_EVENT_CHANNEL: &str = "hap://domain-event";
pub const KEYRING_SERVICE_NAME: &str = "house-archi-pilot";

pub struct GuiAppState {
    pub controller: Arc<Mutex<AppController>>,
    pub active_cancels: Arc<Mutex<HashMap<String, (String, AiCancelHandle)>>>,
}

fn emit_events(app: &tauri::AppHandle, events: &[DomainEvent]) {
    for ev in events {
        let _ = app.emit(DOMAIN_EVENT_CHANNEL, ev);
    }
}

fn build_ai_settings_dto(guard: &AppController) -> AiSettingsViewDto {
    AiSettingsViewDto {
        settings: guard.ai_settings().clone(),
        configured_secret_keys: guard.configured_secret_keys(),
        vault_status: guard.vault_status(),
    }
}

struct AiRunGuard {
    app: tauri::AppHandle,
    controller: Arc<Mutex<AppController>>,
    active_cancels: Arc<Mutex<HashMap<String, (String, AiCancelHandle)>>>,
    session_id: String,
    run_id: String,
    completed: bool,
}

impl Drop for AiRunGuard {
    fn drop(&mut self) {
        if self.completed {
            return;
        }
        if let Ok(mut cancel_guard) = self.active_cancels.lock()
            && cancel_guard
                .get(&self.session_id)
                .is_some_and(|(id, _)| id == &self.run_id)
        {
            cancel_guard.remove(&self.session_id);
        }
        if let Ok(mut ctrl) = self.controller.lock() {
            let events = ctrl.abort_ai_prompt_in_session(&self.session_id, &self.run_id);
            emit_events(&self.app, &events);
        }
    }
}

#[tauri::command]
pub fn get_view_model(state: tauri::State<'_, GuiAppState>) -> Result<ViewModel, String> {
    let guard = state
        .controller
        .lock()
        .map_err(|_| "controller lock poisoned".to_string())?;
    Ok(guard.view_model())
}

#[tauri::command]
pub async fn dispatch_command(
    app: tauri::AppHandle,
    state: tauri::State<'_, GuiAppState>,
    command: UiCommand,
) -> Result<TauriDispatchResponse, String> {
    // プロジェクト切替時は進行中の全セッション AI タスクをキャンセルする
    if matches!(
        command,
        UiCommand::NewProject { .. } | UiCommand::OpenProject { .. }
    ) && let Ok(mut cancel_guard) = state.active_cancels.lock()
    {
        for (_, (_, handle)) in cancel_guard.drain() {
            let _ = handle.cancel();
        }
    }

    let controller = Arc::clone(&state.controller);
    let resp = tokio::task::spawn_blocking(move || {
        let mut guard = controller
            .lock()
            .map_err(|_| "controller lock poisoned".to_string())?;
        let events = guard.dispatch_sync(command).map_err(|e| e.to_string())?;
        let view_model = guard.view_model();
        Ok::<TauriDispatchResponse, String>(TauriDispatchResponse { events, view_model })
    })
    .await
    .map_err(|e| format!("dispatch_command worker failed: {e}"))??;

    emit_events(&app, &resp.events);
    Ok(resp)
}

#[tauri::command(rename_all = "snake_case")]
pub async fn create_ai_session(
    app: tauri::AppHandle,
    state: tauri::State<'_, GuiAppState>,
    title: Option<String>,
    profile_id: Option<String>,
) -> Result<TauriDispatchResponse, String> {
    let controller = Arc::clone(&state.controller);
    let resp = tokio::task::spawn_blocking(move || {
        let mut guard = controller
            .lock()
            .map_err(|_| "controller lock poisoned".to_string())?;
        let (_, events) = guard
            .create_ai_session(title, profile_id)
            .map_err(|e| e.to_string())?;
        let view_model = guard.view_model();
        Ok::<TauriDispatchResponse, String>(TauriDispatchResponse { events, view_model })
    })
    .await
    .map_err(|e| format!("create_ai_session worker failed: {e}"))??;

    emit_events(&app, &resp.events);
    Ok(resp)
}

#[tauri::command(rename_all = "snake_case")]
pub async fn switch_ai_session(
    app: tauri::AppHandle,
    state: tauri::State<'_, GuiAppState>,
    session_id: String,
) -> Result<TauriDispatchResponse, String> {
    let controller = Arc::clone(&state.controller);
    let resp = tokio::task::spawn_blocking(move || {
        let mut guard = controller
            .lock()
            .map_err(|_| "controller lock poisoned".to_string())?;
        let events = guard
            .switch_ai_session(&session_id)
            .map_err(|e| e.to_string())?;
        let view_model = guard.view_model();
        Ok::<TauriDispatchResponse, String>(TauriDispatchResponse { events, view_model })
    })
    .await
    .map_err(|e| format!("switch_ai_session worker failed: {e}"))??;

    emit_events(&app, &resp.events);
    Ok(resp)
}

#[tauri::command(rename_all = "snake_case")]
pub async fn delete_ai_session(
    app: tauri::AppHandle,
    state: tauri::State<'_, GuiAppState>,
    session_id: String,
) -> Result<TauriDispatchResponse, String> {
    let controller = Arc::clone(&state.controller);
    let resp = tokio::task::spawn_blocking(move || {
        let mut guard = controller
            .lock()
            .map_err(|_| "controller lock poisoned".to_string())?;
        let events = guard
            .delete_ai_session(&session_id)
            .map_err(|e| e.to_string())?;
        let view_model = guard.view_model();
        Ok::<TauriDispatchResponse, String>(TauriDispatchResponse { events, view_model })
    })
    .await
    .map_err(|e| format!("delete_ai_session worker failed: {e}"))??;

    emit_events(&app, &resp.events);
    Ok(resp)
}

#[tauri::command(rename_all = "snake_case")]
pub async fn update_ai_session_config(
    app: tauri::AppHandle,
    state: tauri::State<'_, GuiAppState>,
    session_id: String,
    profile_id: Option<String>,
    thinking_effort: Option<ThinkingEffort>,
) -> Result<TauriDispatchResponse, String> {
    let controller = Arc::clone(&state.controller);
    let resp = tokio::task::spawn_blocking(move || {
        let mut guard = controller
            .lock()
            .map_err(|_| "controller lock poisoned".to_string())?;
        let events = guard
            .update_ai_session_config(&session_id, profile_id, thinking_effort)
            .map_err(|e| e.to_string())?;
        let view_model = guard.view_model();
        Ok::<TauriDispatchResponse, String>(TauriDispatchResponse { events, view_model })
    })
    .await
    .map_err(|e| format!("update_ai_session_config worker failed: {e}"))??;

    emit_events(&app, &resp.events);
    Ok(resp)
}

#[tauri::command(rename_all = "snake_case")]
pub async fn submit_ai_prompt(
    app: tauri::AppHandle,
    state: tauri::State<'_, GuiAppState>,
    session_id: Option<String>,
    prompt: String,
    profile_id: Option<String>,
    thinking_effort: Option<ThinkingEffort>,
    include_selection: Option<bool>,
) -> Result<TauriDispatchResponse, String> {
    // Stage 1: セッション単位のキャンセル登録＋短時間ロックで実行コンテキスト準備
    let (prepared, target_sid) = {
        let mut cancel_guard = state
            .active_cancels
            .lock()
            .map_err(|_| "cancel lock poisoned".to_string())?;
        let mut guard = state
            .controller
            .lock()
            .map_err(|_| "controller lock poisoned".to_string())?;
        let target_sid = session_id
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| guard.active_session_id().to_string());
        let (prepared, cancel_handle) = guard
            .begin_ai_prompt_for_session_with_options(
                &target_sid,
                prompt,
                profile_id,
                thinking_effort,
                include_selection.unwrap_or(true),
            )
            .map_err(|e| e.to_string())?;
        let run_id = prepared.run_id().to_string();
        cancel_guard.insert(target_sid.clone(), (run_id, cancel_handle));
        (prepared, target_sid)
    };

    let run_id = prepared.run_id().to_string();
    let mut run_guard = AiRunGuard {
        app: app.clone(),
        controller: Arc::clone(&state.controller),
        active_cancels: Arc::clone(&state.active_cancels),
        session_id: target_sid.clone(),
        run_id: run_id.clone(),
        completed: false,
    };

    let _ = app.emit(
        DOMAIN_EVENT_CHANNEL,
        &DomainEvent::AiStateChanged {
            session_id: Some(target_sid.clone()),
            state_name: "generating_patch".to_string(),
        },
    );
    let _ = app.emit(DOMAIN_EVENT_CHANNEL, &DomainEvent::AiSessionsUpdated);

    // Stage 2: ロックを一切保持せずに非同期 LLM 通信 + 検証リトライを実行
    let (activity_tx, mut activity_rx) = tokio::sync::mpsc::unbounded_channel::<AiActivityEvent>();
    let app_for_activity = app.clone();
    let sid_for_activity = target_sid.clone();
    let activity_task = tokio::spawn(async move {
        while let Some(ev) = activity_rx.recv().await {
            let _ = app_for_activity.emit(
                DOMAIN_EVENT_CHANNEL,
                &DomainEvent::AiActivityUpdated {
                    session_id: sid_for_activity.clone(),
                    run_id: ev.run_id,
                    item: ev.item,
                },
            );
        }
    });
    let outcome =
        AppController::execute_ai_prompt_detached_with_activities(prepared, activity_tx).await;
    let _ = activity_task.await;

    // Stage 3: 短時間ロックで結果を反映（該当 session_id & run_id 一致時のみキャンセルハンドル解除）
    run_guard.completed = true;
    let resp = {
        if let Ok(mut cancel_guard) = state.active_cancels.lock()
            && cancel_guard
                .get(&target_sid)
                .is_some_and(|(id, _)| id == &run_id)
        {
            cancel_guard.remove(&target_sid);
        }
        let mut guard = state
            .controller
            .lock()
            .map_err(|_| "controller lock poisoned".to_string())?;
        let events = guard
            .finish_ai_prompt_for_session(&target_sid, outcome)
            .map_err(|e| e.to_string())?;
        let view_model = guard.view_model();
        TauriDispatchResponse { events, view_model }
    };
    emit_events(&app, &resp.events);
    Ok(resp)
}

#[tauri::command(rename_all = "snake_case")]
pub async fn request_ai_review(
    app: tauri::AppHandle,
    state: tauri::State<'_, GuiAppState>,
    session_id: String,
    reviewer_profile_id: Option<String>,
) -> Result<TauriDispatchResponse, String> {
    struct ReviewAbortGuard {
        controller: Arc<Mutex<AppController>>,
        active_cancels: Arc<Mutex<HashMap<String, (String, AiCancelHandle)>>>,
        session_id: String,
        run_id: String,
        completed: bool,
    }
    impl Drop for ReviewAbortGuard {
        fn drop(&mut self) {
            if !self.completed {
                if let Ok(mut cancel_guard) = self.active_cancels.lock()
                    && cancel_guard
                        .get(&self.session_id)
                        .is_some_and(|(id, _)| id == &self.run_id)
                {
                    cancel_guard.remove(&self.session_id);
                }
                if let Ok(mut guard) = self.controller.lock() {
                    let _ = guard.abort_ai_review_in_session(&self.session_id);
                }
            }
        }
    }

    // Stage 1: 短時間ロックで 4 条件ガード検証 & レビュー準備
    let (prepared, cancel_handle, run_id) = {
        let mut guard = state
            .controller
            .lock()
            .map_err(|_| "controller lock poisoned".to_string())?;
        let (prepared, handle) = guard
            .prepare_detached_ai_review(&session_id, reviewer_profile_id.as_deref())
            .map_err(|e| e.to_string())?;
        let rid = format!("review-{}", prepared.run_id());
        if let Ok(mut cancel_guard) = state.active_cancels.lock() {
            cancel_guard.insert(session_id.clone(), (rid.clone(), handle.clone()));
        }
        (prepared, handle, rid)
    };
    let _ = cancel_handle;
    let mut abort_guard = ReviewAbortGuard {
        controller: Arc::clone(&state.controller),
        active_cancels: Arc::clone(&state.active_cancels),
        session_id: session_id.clone(),
        run_id: run_id.clone(),
        completed: false,
    };

    // Stage 2: ロック外でレビュー AI 通信 & 修正・非退行検証
    let (activity_tx, mut activity_rx) = tokio::sync::mpsc::unbounded_channel::<AiActivityEvent>();
    let app_for_activity = app.clone();
    let sid_for_activity = session_id.clone();
    let activity_task = tokio::spawn(async move {
        while let Some(ev) = activity_rx.recv().await {
            let _ = app_for_activity.emit(
                DOMAIN_EVENT_CHANNEL,
                &DomainEvent::AiActivityUpdated {
                    session_id: sid_for_activity.clone(),
                    run_id: ev.run_id,
                    item: ev.item,
                },
            );
        }
    });
    let outcome =
        AppController::execute_ai_review_detached_with_activities(prepared, activity_tx).await;
    let _ = activity_task.await;

    // Stage 3: 短時間ロックで結果反映
    abort_guard.completed = true;
    let resp = {
        if let Ok(mut cancel_guard) = state.active_cancels.lock()
            && cancel_guard
                .get(&session_id)
                .is_some_and(|(id, _)| id == &run_id)
        {
            cancel_guard.remove(&session_id);
        }
        let mut guard = state
            .controller
            .lock()
            .map_err(|_| "controller lock poisoned".to_string())?;
        let events = guard
            .finish_ai_review_for_session(&session_id, outcome)
            .map_err(|e| e.to_string())?;
        let view_model = guard.view_model();
        TauriDispatchResponse { events, view_model }
    };
    emit_events(&app, &resp.events);
    Ok(resp)
}

#[tauri::command(rename_all = "snake_case")]
pub fn cancel_ai_prompt(
    state: tauri::State<'_, GuiAppState>,
    session_id: Option<String>,
) -> Result<bool, String> {
    let target_sid = match session_id.filter(|s| !s.trim().is_empty()) {
        Some(sid) => sid,
        None => {
            let ctrl = state
                .controller
                .lock()
                .map_err(|_| "controller lock poisoned".to_string())?;
            ctrl.active_session_id().to_string()
        }
    };
    let guard = state
        .active_cancels
        .lock()
        .map_err(|_| "cancel lock poisoned".to_string())?;
    Ok(guard
        .get(&target_sid)
        .is_some_and(|(_, handle)| AiCancelHandle::cancel(handle)))
}

#[tauri::command]
pub fn get_ai_settings(state: tauri::State<'_, GuiAppState>) -> Result<AiSettingsViewDto, String> {
    let guard = state
        .controller
        .lock()
        .map_err(|_| "controller lock poisoned".to_string())?;
    Ok(build_ai_settings_dto(&guard))
}

#[tauri::command]
pub async fn update_ai_settings(
    app: tauri::AppHandle,
    state: tauri::State<'_, GuiAppState>,
    settings: AiSettings,
) -> Result<AiSettingsViewDto, String> {
    let controller = Arc::clone(&state.controller);
    let (dto, events) = tokio::task::spawn_blocking(move || {
        let mut guard = controller
            .lock()
            .map_err(|_| "controller lock poisoned".to_string())?;
        let events = guard
            .update_ai_settings(settings)
            .map_err(|e| e.to_string())?;
        let dto = build_ai_settings_dto(&guard);
        Ok::<(AiSettingsViewDto, Vec<DomainEvent>), String>((dto, events))
    })
    .await
    .map_err(|e| format!("update_ai_settings worker failed: {e}"))??;

    emit_events(&app, &events);
    Ok(dto)
}

#[tauri::command(rename_all = "snake_case")]
pub async fn store_api_key(
    app: tauri::AppHandle,
    state: tauri::State<'_, GuiAppState>,
    key_id: String,
    api_key: String,
) -> Result<SecretRef, String> {
    let controller = Arc::clone(&state.controller);
    let secret_ref = tokio::task::spawn_blocking(move || {
        let mut guard = controller
            .lock()
            .map_err(|_| "controller lock poisoned".to_string())?;
        guard
            .store_api_key(&key_id, &api_key)
            .map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| format!("store_api_key worker failed: {e}"))??;

    let _ = app.emit(DOMAIN_EVENT_CHANNEL, &DomainEvent::AiSettingsUpdated);
    Ok(secret_ref)
}

#[tauri::command(rename_all = "snake_case")]
pub async fn delete_api_key(
    app: tauri::AppHandle,
    state: tauri::State<'_, GuiAppState>,
    key_id: String,
) -> Result<(), String> {
    let controller = Arc::clone(&state.controller);
    tokio::task::spawn_blocking(move || {
        let mut guard = controller
            .lock()
            .map_err(|_| "controller lock poisoned".to_string())?;
        guard.delete_api_key(&key_id).map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| format!("delete_api_key worker failed: {e}"))??;

    let _ = app.emit(DOMAIN_EVENT_CHANNEL, &DomainEvent::AiSettingsUpdated);
    Ok(())
}

#[tauri::command(rename_all = "snake_case")]
pub async fn fetch_provider_models(
    state: tauri::State<'_, GuiAppState>,
    kind: ProviderKind,
    endpoint_url: Option<String>,
    profile_id: Option<String>,
    api_key: Option<String>,
) -> Result<Vec<String>, String> {
    let resolved_key = {
        let guard = state
            .controller
            .lock()
            .map_err(|_| "controller lock poisoned".to_string())?;
        guard.resolve_api_key_for_model_fetch(profile_id.as_deref(), api_key)
    };
    hap_app_api::fetch_provider_models(kind, endpoint_url, resolved_key, 20)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command(rename_all = "snake_case")]
pub async fn set_vault_passphrase(
    app: tauri::AppHandle,
    state: tauri::State<'_, GuiAppState>,
    passphrase: Option<String>,
) -> Result<AiSettingsViewDto, String> {
    let controller = Arc::clone(&state.controller);
    let (dto, events) = tokio::task::spawn_blocking(move || {
        let mut guard = controller
            .lock()
            .map_err(|_| "controller lock poisoned".to_string())?;
        let events = guard
            .set_vault_passphrase(passphrase.as_deref())
            .map_err(|e| e.to_string())?;
        let dto = build_ai_settings_dto(&guard);
        Ok::<(AiSettingsViewDto, Vec<DomainEvent>), String>((dto, events))
    })
    .await
    .map_err(|e| format!("set_vault_passphrase worker failed: {e}"))??;

    emit_events(&app, &events);
    Ok(dto)
}

#[tauri::command(rename_all = "snake_case")]
pub async fn unlock_secret_vault(
    app: tauri::AppHandle,
    state: tauri::State<'_, GuiAppState>,
    passphrase: String,
) -> Result<AiSettingsViewDto, String> {
    let controller = Arc::clone(&state.controller);
    let (dto, events) = tokio::task::spawn_blocking(move || {
        let mut guard = controller
            .lock()
            .map_err(|_| "controller lock poisoned".to_string())?;
        let events = guard
            .unlock_secret_vault(&passphrase)
            .map_err(|e| e.to_string())?;
        let dto = build_ai_settings_dto(&guard);
        Ok::<(AiSettingsViewDto, Vec<DomainEvent>), String>((dto, events))
    })
    .await
    .map_err(|e| format!("unlock_secret_vault worker failed: {e}"))??;

    emit_events(&app, &events);
    Ok(dto)
}

#[tauri::command]
pub async fn pick_open_file(app: tauri::AppHandle) -> Result<Option<String>, String> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    app.dialog()
        .file()
        .add_filter("house-archi-pilot", &["hap-savefile"])
        .pick_file(move |file_path| {
            let resolved = file_path
                .and_then(|fp| fp.into_path().ok())
                .map(|p| p.to_string_lossy().into_owned());
            let _ = tx.send(resolved);
        });
    rx.await
        .map_err(|_| "file open dialog channel closed".to_string())
}

#[tauri::command(rename_all = "snake_case")]
pub async fn pick_save_file(
    app: tauri::AppHandle,
    default_name: Option<String>,
) -> Result<Option<String>, String> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    let mut builder = app
        .dialog()
        .file()
        .add_filter("house-archi-pilot", &["hap-savefile"]);
    if let Some(name) = default_name {
        builder = builder.set_file_name(name);
    }
    builder.save_file(move |file_path| {
        let resolved = file_path
            .and_then(|fp| fp.into_path().ok())
            .map(ensure_hap_extension);
        let _ = tx.send(resolved);
    });
    rx.await
        .map_err(|_| "file save dialog channel closed".to_string())
}

#[tauri::command(rename_all = "snake_case")]
pub async fn pick_diagnostic_export_file(
    app: tauri::AppHandle,
    default_name: Option<String>,
) -> Result<Option<String>, String> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    let mut builder = app
        .dialog()
        .file()
        .add_filter("JSON Diagnostic Report", &["json"]);
    builder = builder.set_file_name(
        default_name
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| "hap-diagnostics.json".to_string()),
    );
    builder.save_file(move |file_path| {
        let resolved = file_path
            .and_then(|fp| fp.into_path().ok())
            .map(ensure_json_extension);
        let _ = tx.send(resolved);
    });
    rx.await
        .map_err(|_| "diagnostic save dialog channel closed".to_string())
}

#[tauri::command(rename_all = "snake_case")]
pub async fn export_diagnostic_report(
    state: tauri::State<'_, GuiAppState>,
    path: String,
) -> Result<String, String> {
    let controller = Arc::clone(&state.controller);
    tokio::task::spawn_blocking(move || {
        let guard = controller
            .lock()
            .map_err(|_| "controller lock poisoned".to_string())?;
        let saved = guard
            .export_diagnostic_report(std::path::Path::new(&path))
            .map_err(|e| e.to_string())?;
        Ok::<String, String>(saved.to_string_lossy().into_owned())
    })
    .await
    .map_err(|e| format!("export_diagnostic_report worker failed: {e}"))?
}

#[tauri::command(rename_all = "snake_case")]
pub async fn get_diagnostic_report_json(
    state: tauri::State<'_, GuiAppState>,
) -> Result<String, String> {
    let controller = Arc::clone(&state.controller);
    tokio::task::spawn_blocking(move || {
        let guard = controller
            .lock()
            .map_err(|_| "controller lock poisoned".to_string())?;
        guard
            .build_diagnostic_report_json()
            .map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| format!("get_diagnostic_report_json worker failed: {e}"))?
}

fn ensure_hap_extension(path: PathBuf) -> String {
    let s = path.to_string_lossy().into_owned();
    if s.ends_with(".hap-savefile") {
        s
    } else {
        format!("{s}.hap-savefile")
    }
}

fn ensure_json_extension(path: PathBuf) -> String {
    let s = path.to_string_lossy().into_owned();
    if s.to_ascii_lowercase().ends_with(".json") {
        s
    } else {
        format!("{s}.json")
    }
}

pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .setup(|app| {
            let app_data_dir = app
                .path()
                .app_local_data_dir()
                .unwrap_or_else(|_| std::env::temp_dir().join("house-archi-pilot"));
            let live_scene_dir = app_data_dir.join("live-scene");
            let ai_settings_path = app_data_dir.join("ai-settings.json");
            let vault_path = app_data_dir.join("ai-secrets.vault");

            let keyring_backend = Arc::new(OsKeyringMasterKeyBackend::new(KEYRING_SERVICE_NAME));
            let store: Arc<dyn ManagedCredentialStore> =
                match EncryptedVaultCredentialStore::open_or_init(
                    vault_path,
                    keyring_backend.clone(),
                    Some(keyring_backend),
                ) {
                    Ok(vault) => Arc::new(vault),
                    Err(err) => {
                        eprintln!("warning: encrypted secret vault unavailable: {err}");
                        Arc::new(UnavailableVaultCredentialStore::new(err.to_string()))
                    }
                };
            let grid: ModuleGrid = Shaku910 {};
            let mut controller = AppController::with_managed_store(
                hap_app_api::AppController::new_empty("Untitled Project", grid, None)
                    .document()
                    .clone(),
                Some(live_scene_dir),
                store,
                Some(ai_settings_path),
            );
            controller.set_validation_profile(hap_app_api::ValidationProfile::HumanDraft);
            if let Err(err) = controller.hydrate_credentials() {
                eprintln!("warning: failed to hydrate credentials on startup: {err}");
            }

            app.manage(GuiAppState {
                controller: Arc::new(Mutex::new(controller)),
                active_cancels: Arc::new(Mutex::new(HashMap::new())),
            });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            get_view_model,
            dispatch_command,
            create_ai_session,
            switch_ai_session,
            delete_ai_session,
            update_ai_session_config,
            submit_ai_prompt,
            request_ai_review,
            cancel_ai_prompt,
            get_ai_settings,
            update_ai_settings,
            store_api_key,
            delete_api_key,
            fetch_provider_models,
            set_vault_passphrase,
            unlock_secret_vault,
            pick_open_file,
            pick_save_file,
            pick_diagnostic_export_file,
            export_diagnostic_report,
            get_diagnostic_report_json,
        ])
        .run(tauri::generate_context!())
        .expect("error while running house-archi-pilot tauri application");
}
