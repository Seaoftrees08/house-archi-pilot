use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use hap_app_api::ModuleGrid::Shaku910;
use hap_app_api::{
    AiCancelHandle, AiSettings, AppController, DomainEvent, ModuleGrid, OsKeyringCredentialStore,
    SecretRef, UiCommand, ViewModel,
};
use tauri::{Emitter, Manager};
use tauri_plugin_dialog::DialogExt;

use crate::{AiSettingsViewDto, TauriDispatchResponse};

pub const DOMAIN_EVENT_CHANNEL: &str = "hap://domain-event";
pub const KEYRING_SERVICE_NAME: &str = "house-archi-pilot";

pub struct GuiAppState {
    pub controller: Arc<Mutex<AppController>>,
    pub active_cancel: Arc<Mutex<Option<(String, AiCancelHandle)>>>,
}

fn emit_events(app: &tauri::AppHandle, events: &[DomainEvent]) {
    for ev in events {
        let _ = app.emit(DOMAIN_EVENT_CHANNEL, ev);
    }
}

struct AiRunGuard {
    app: tauri::AppHandle,
    controller: Arc<Mutex<AppController>>,
    active_cancel: Arc<Mutex<Option<(String, AiCancelHandle)>>>,
    run_id: String,
    completed: bool,
}

impl Drop for AiRunGuard {
    fn drop(&mut self) {
        if self.completed {
            return;
        }
        if let Ok(mut cancel_guard) = self.active_cancel.lock()
            && cancel_guard
                .as_ref()
                .is_some_and(|(id, _)| id == &self.run_id)
        {
            *cancel_guard = None;
        }
        if let Ok(mut ctrl) = self.controller.lock() {
            let events = ctrl.abort_ai_prompt(&self.run_id);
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
    // プロジェクト切替時は進行中の AI タスクをキャンセルし、古いハンドルを破棄する
    if matches!(
        command,
        UiCommand::NewProject { .. } | UiCommand::OpenProject { .. }
    ) && let Ok(mut cancel_guard) = state.active_cancel.lock()
        && let Some((_, handle)) = cancel_guard.take()
    {
        let _ = handle.cancel();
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

#[tauri::command]
pub async fn submit_ai_prompt(
    app: tauri::AppHandle,
    state: tauri::State<'_, GuiAppState>,
    prompt: String,
    thinking_effort: Option<hap_app_api::ThinkingEffort>,
) -> Result<TauriDispatchResponse, String> {
    // Stage 1: active_cancel ロック確認のうえ短時間ロックで実行コンテキストを準備し即ロック解放
    let prepared = {
        let mut cancel_guard = state
            .active_cancel
            .lock()
            .map_err(|_| "cancel lock poisoned".to_string())?;
        let mut guard = state
            .controller
            .lock()
            .map_err(|_| "controller lock poisoned".to_string())?;
        let (prepared, cancel_handle) = guard
            .begin_ai_prompt_with_effort(prompt, thinking_effort.unwrap_or_default())
            .map_err(|e| e.to_string())?;
        let run_id = prepared.run_id().to_string();
        *cancel_guard = Some((run_id, cancel_handle));
        prepared
    };

    let run_id = prepared.run_id().to_string();
    let mut run_guard = AiRunGuard {
        app: app.clone(),
        controller: Arc::clone(&state.controller),
        active_cancel: Arc::clone(&state.active_cancel),
        run_id: run_id.clone(),
        completed: false,
    };

    let _ = app.emit(
        DOMAIN_EVENT_CHANNEL,
        &DomainEvent::AiStateChanged {
            state_name: "generating_patch".to_string(),
        },
    );

    // Stage 2: ロックを一切保持せずに非同期 LLM 通信 + 検証リトライを実行
    let (progress_tx, mut progress_rx) =
        tokio::sync::mpsc::unbounded_channel::<hap_app_api::AiProgressEvent>();
    let app_for_progress = app.clone();
    let progress_task = tokio::spawn(async move {
        while let Some(ev) = progress_rx.recv().await {
            let _ = app_for_progress.emit(
                DOMAIN_EVENT_CHANNEL,
                &DomainEvent::AiProgress {
                    run_id: ev.run_id,
                    attempt: ev.attempt,
                    max_attempts: ev.max_attempts,
                    stage: ev.stage,
                    detail: ev.detail,
                },
            );
        }
    });
    let outcome =
        AppController::execute_ai_prompt_detached_with_progress(prepared, progress_tx).await;
    let _ = progress_task.await;

    // Stage 3: 短時間ロックで結果を反映（自身の run_id 一致時のみキャンセルハンドルを解除）
    run_guard.completed = true;
    let resp = {
        if let Ok(mut cancel_guard) = state.active_cancel.lock()
            && cancel_guard.as_ref().is_some_and(|(id, _)| id == &run_id)
        {
            *cancel_guard = None;
        }
        let mut guard = state
            .controller
            .lock()
            .map_err(|_| "controller lock poisoned".to_string())?;
        let events = guard.finish_ai_prompt(outcome).map_err(|e| e.to_string())?;
        let view_model = guard.view_model();
        TauriDispatchResponse { events, view_model }
    };
    emit_events(&app, &resp.events);
    Ok(resp)
}

#[tauri::command]
pub fn cancel_ai_prompt(state: tauri::State<'_, GuiAppState>) -> Result<bool, String> {
    let guard = state
        .active_cancel
        .lock()
        .map_err(|_| "cancel lock poisoned".to_string())?;
    Ok(guard
        .as_ref()
        .is_some_and(|(_, handle)| AiCancelHandle::cancel(handle)))
}

#[tauri::command]
pub fn get_ai_settings(state: tauri::State<'_, GuiAppState>) -> Result<AiSettingsViewDto, String> {
    let guard = state
        .controller
        .lock()
        .map_err(|_| "controller lock poisoned".to_string())?;
    Ok(AiSettingsViewDto {
        settings: guard.ai_settings().clone(),
        configured_secret_keys: guard.configured_secret_keys(),
    })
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
        let dto = AiSettingsViewDto {
            settings: guard.ai_settings().clone(),
            configured_secret_keys: guard.configured_secret_keys(),
        };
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

fn ensure_hap_extension(path: PathBuf) -> String {
    let s = path.to_string_lossy().into_owned();
    if s.ends_with(".hap-savefile") {
        s
    } else {
        format!("{s}.hap-savefile")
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

            let store = Arc::new(OsKeyringCredentialStore::new(KEYRING_SERVICE_NAME));
            let grid: ModuleGrid = Shaku910 {};
            let mut controller = AppController::with_managed_store(
                hap_app_api::AppController::new_empty("Untitled Project", grid, None)
                    .document()
                    .clone(),
                Some(live_scene_dir),
                store,
                Some(ai_settings_path),
            );
            if let Err(err) = controller.hydrate_credentials() {
                eprintln!("warning: failed to hydrate credentials on startup: {err}");
            }

            app.manage(GuiAppState {
                controller: Arc::new(Mutex::new(controller)),
                active_cancel: Arc::new(Mutex::new(None)),
            });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            get_view_model,
            dispatch_command,
            submit_ai_prompt,
            cancel_ai_prompt,
            get_ai_settings,
            update_ai_settings,
            store_api_key,
            delete_api_key,
            pick_open_file,
            pick_save_file,
        ])
        .run(tauri::generate_context!())
        .expect("error while running house-archi-pilot tauri application");
}
