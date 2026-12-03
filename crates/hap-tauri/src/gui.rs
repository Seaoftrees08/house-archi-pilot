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
    pub active_cancel: Arc<Mutex<Option<AiCancelHandle>>>,
}

fn emit_events(app: &tauri::AppHandle, events: &[DomainEvent]) {
    for ev in events {
        let _ = app.emit(DOMAIN_EVENT_CHANNEL, ev);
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
pub fn dispatch_command(
    app: tauri::AppHandle,
    state: tauri::State<'_, GuiAppState>,
    command: UiCommand,
) -> Result<TauriDispatchResponse, String> {
    let resp = {
        let mut guard = state
            .controller
            .lock()
            .map_err(|_| "controller lock poisoned".to_string())?;
        let events = guard.dispatch_sync(command).map_err(|e| e.to_string())?;
        let view_model = guard.view_model();
        TauriDispatchResponse { events, view_model }
    };
    emit_events(&app, &resp.events);
    Ok(resp)
}

#[tauri::command]
pub async fn submit_ai_prompt(
    app: tauri::AppHandle,
    state: tauri::State<'_, GuiAppState>,
    prompt: String,
) -> Result<TauriDispatchResponse, String> {
    // Stage 1: 短時間ロックで実行コンテキストを準備し即ロック解放
    let prepared = {
        let mut guard = state
            .controller
            .lock()
            .map_err(|_| "controller lock poisoned".to_string())?;
        let (prepared, cancel_handle) = guard.begin_ai_prompt(prompt).map_err(|e| e.to_string())?;
        let mut cancel_guard = state
            .active_cancel
            .lock()
            .map_err(|_| "cancel lock poisoned".to_string())?;
        *cancel_guard = Some(cancel_handle);
        prepared
    };

    let _ = app.emit(
        DOMAIN_EVENT_CHANNEL,
        &DomainEvent::AiStateChanged {
            state_name: "generating_patch".to_string(),
        },
    );

    // Stage 2: ロックを一切保持せずに非同期 LLM 通信 + 検証リトライを実行
    let outcome = AppController::execute_ai_prompt_detached(prepared).await;

    // Stage 3: 短時間ロックで結果を反映
    let resp = {
        if let Ok(mut cancel_guard) = state.active_cancel.lock() {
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
    Ok(guard.as_ref().is_some_and(AiCancelHandle::cancel))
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
pub fn update_ai_settings(
    app: tauri::AppHandle,
    state: tauri::State<'_, GuiAppState>,
    settings: AiSettings,
) -> Result<AiSettingsViewDto, String> {
    let (dto, events) = {
        let mut guard = state
            .controller
            .lock()
            .map_err(|_| "controller lock poisoned".to_string())?;
        let events = guard
            .update_ai_settings(settings)
            .map_err(|e| e.to_string())?;
        let dto = AiSettingsViewDto {
            settings: guard.ai_settings().clone(),
            configured_secret_keys: guard.configured_secret_keys(),
        };
        (dto, events)
    };
    emit_events(&app, &events);
    Ok(dto)
}

#[tauri::command(rename_all = "snake_case")]
pub fn store_api_key(
    app: tauri::AppHandle,
    state: tauri::State<'_, GuiAppState>,
    key_id: String,
    api_key: String,
) -> Result<SecretRef, String> {
    let secret_ref = {
        let mut guard = state
            .controller
            .lock()
            .map_err(|_| "controller lock poisoned".to_string())?;
        guard
            .store_api_key(&key_id, &api_key)
            .map_err(|e| e.to_string())?
    };
    let _ = app.emit(DOMAIN_EVENT_CHANNEL, &DomainEvent::AiSettingsUpdated);
    Ok(secret_ref)
}

#[tauri::command(rename_all = "snake_case")]
pub fn delete_api_key(
    app: tauri::AppHandle,
    state: tauri::State<'_, GuiAppState>,
    key_id: String,
) -> Result<(), String> {
    {
        let mut guard = state
            .controller
            .lock()
            .map_err(|_| "controller lock poisoned".to_string())?;
        guard.delete_api_key(&key_id).map_err(|e| e.to_string())?;
    }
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
