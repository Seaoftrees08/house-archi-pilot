#[cfg(feature = "tauri-gui-dev")]
pub mod gui;

use std::sync::Mutex;

use hap_app_api::{
    AiSettings, AppController, AppError, DomainEvent, UiCommand, VaultStatusMode, ViewModel,
};
use serde::{Deserialize, Serialize};

/// 薄い Tauri コマンドバインディング境界（業務ロジック保持禁止、将来 GPUI 置換対象）。
pub struct TauriShell {
    controller: Mutex<AppController>,
}

/// JSON 経由でフロントエンド WebView とやり取りするためのレスポンス DTO。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TauriDispatchResponse {
    pub events: Vec<DomainEvent>,
    pub view_model: ViewModel,
}

fn default_vault_status() -> VaultStatusMode {
    VaultStatusMode::OsMasterKey
}

/// 非機密 AI 設定と登録済みキー ID 一覧 DTO（平文キーは絶対に含めない）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AiSettingsViewDto {
    pub settings: AiSettings,
    pub configured_secret_keys: Vec<String>,
    #[serde(default = "default_vault_status")]
    pub vault_status: VaultStatusMode,
}

impl TauriShell {
    pub fn new(controller: AppController) -> Self {
        Self {
            controller: Mutex::new(controller),
        }
    }

    /// `#[tauri::command] get_view_model` 相当の薄いハンドラ。
    pub fn command_get_view_model(&self) -> ViewModel {
        let guard = self.controller.lock().expect("controller lock");
        guard.view_model()
    }

    /// `#[tauri::command] dispatch_command` 相当の薄いハンドラ。
    pub fn command_dispatch_sync(&self, cmd: UiCommand) -> Result<TauriDispatchResponse, AppError> {
        let mut guard = self.controller.lock().expect("controller lock");
        let events = guard.dispatch_sync(cmd)?;
        let view_model = guard.view_model();
        Ok(TauriDispatchResponse { events, view_model })
    }

    /// JSON 文字列を受け取る IPC コマンドハンドラ境界。
    pub fn command_dispatch_json(&self, command_json: &str) -> Result<String, String> {
        let cmd: UiCommand =
            serde_json::from_str(command_json).map_err(|e| format!("invalid command json: {e}"))?;
        let resp = self.command_dispatch_sync(cmd).map_err(|e| e.to_string())?;
        serde_json::to_string(&resp).map_err(|e| format!("serialize response failed: {e}"))
    }

    pub fn command_get_ai_settings(&self) -> AiSettingsViewDto {
        let guard = self.controller.lock().expect("controller lock");
        AiSettingsViewDto {
            settings: guard.ai_settings().clone(),
            configured_secret_keys: guard.configured_secret_keys(),
            vault_status: guard.vault_status(),
        }
    }
}
