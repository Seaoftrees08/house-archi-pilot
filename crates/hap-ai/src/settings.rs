use std::collections::HashSet;
use std::fs;
use std::io::Write;
use std::path::Path;

use serde::{Deserialize, Serialize};
use thiserror::Error;
use uuid::Uuid;

use crate::providers::validate_local_endpoint;
use crate::{DEFAULT_MAX_RETRIES, SecretRef};

pub const MIN_PROVIDER_TIMEOUT_SECS: u64 = 1;
pub const MAX_PROVIDER_TIMEOUT_SECS: u64 = 600;
pub const DEFAULT_PROVIDER_TIMEOUT_SECS: u64 = 180;
pub const DEFAULT_REVIEWER_MAX_ROUNDS: u8 = 1;
pub const MIN_REVIEWER_MAX_ROUNDS: u8 = 1;
pub const MAX_REVIEWER_MAX_ROUNDS: u8 = 2;
pub const DEFAULT_WEB_SEARCH_MAX_CALLS_PER_TURN: u8 = 3;
pub const MIN_WEB_SEARCH_CALLS_PER_TURN: u8 = 1;
pub const MAX_WEB_SEARCH_CALLS_PER_TURN: u8 = 3;
pub const DEFAULT_MAX_TOOL_STEPS: u8 = 10;
pub const MIN_MAX_TOOL_STEPS: u8 = 3;
pub const MAX_MAX_TOOL_STEPS: u8 = 20;
pub const DEFAULT_TAVILY_KEY_ID: &str = "web_search_tavily_key";
pub const DEFAULT_BRAVE_KEY_ID: &str = "web_search_brave_key";
pub const ALLOWED_CLI_COMMANDS: &[&str] =
    &["claude", "codex", "gemini", "ollama", "opencode", "agy"];

fn default_reviewer_max_rounds() -> u8 {
    DEFAULT_REVIEWER_MAX_ROUNDS
}

fn default_web_search_max_calls() -> u8 {
    DEFAULT_WEB_SEARCH_MAX_CALLS_PER_TURN
}

fn default_max_tool_steps() -> u8 {
    DEFAULT_MAX_TOOL_STEPS
}

/// 第 2 層 BYOK Web 検索プロバイダ種別。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum WebSearchProviderKind {
    #[default]
    None,
    Tavily,
    Brave,
}

/// AI チャット向け Web 検索・URL 取得設定（既定 OFF・明示オプトイン）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WebSearchSettings {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub enable_provider_native_search: bool,
    #[serde(default)]
    pub search_provider: WebSearchProviderKind,
    #[serde(default)]
    pub tavily_secret_ref: Option<SecretRef>,
    #[serde(default)]
    pub brave_secret_ref: Option<SecretRef>,
    #[serde(default = "default_web_search_max_calls")]
    pub max_calls_per_turn: u8,
}

impl Default for WebSearchSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            enable_provider_native_search: false,
            search_provider: WebSearchProviderKind::None,
            tavily_secret_ref: None,
            brave_secret_ref: None,
            max_calls_per_turn: DEFAULT_WEB_SEARCH_MAX_CALLS_PER_TURN,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum ProviderKind {
    OpenAi,
    Anthropic,
    Gemini,
    OpenRouter,
    Antigravity,
    OpenCode,
    LocalLlm,
    Cli,
}

impl ProviderKind {
    pub fn default_endpoint_url(self) -> Option<&'static str> {
        match self {
            Self::OpenAi => Some("https://api.openai.com/v1"),
            Self::Anthropic => Some("https://api.anthropic.com/v1"),
            Self::Gemini => Some("https://generativelanguage.googleapis.com"),
            Self::OpenRouter => Some("https://openrouter.ai/api/v1"),
            Self::Antigravity => None,
            Self::OpenCode => None,
            Self::LocalLlm => Some("http://localhost:11434/v1"),
            Self::Cli => None,
        }
    }

    pub fn default_cli_command(self) -> Option<&'static str> {
        match self {
            Self::Antigravity => Some("agy"),
            Self::OpenCode => Some("opencode"),
            Self::Cli => Some("claude"),
            _ => None,
        }
    }

    pub fn recommended_models(self) -> &'static [&'static str] {
        match self {
            Self::OpenAi => &["gpt-5", "gpt-4.1", "o4-mini", "gpt-4o-mini"],
            Self::Anthropic => &["claude-sonnet-4-5", "claude-opus-4-5", "claude-haiku-4-5"],
            Self::Gemini => &["gemini-2.5-pro", "gemini-2.5-flash", "gemini-4-hydrogen"],
            Self::OpenRouter => &[
                "openai/gpt-5",
                "anthropic/claude-sonnet-4.5",
                "google/gemini-2.5-pro",
            ],
            Self::Antigravity => &[
                "gemini-4-hydrogen-medium",
                "gemini-4-hydrogen-high",
                "gemini-4-neon-medium",
                "claude-sonnet-5-5-medium",
            ],
            Self::OpenCode => &["gpt-5", "claude-sonnet-4-5", "gemini-2.5-pro"],
            Self::LocalLlm => &["qwen2.5-coder:14b", "llama3.3:70b", "gemma3:12b"],
            Self::Cli => &["claude-sonnet-4-5", "gpt-5", "gemini-2.5-pro"],
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProviderProfile {
    pub id: String,
    pub kind: ProviderKind,
    pub display_name: String,
    pub model_name: String,
    pub endpoint_url: Option<String>,
    pub cli_command: Option<String>,
    pub cli_args: Vec<String>,
    pub secret_ref: Option<SecretRef>,
    pub timeout_secs: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AiSettings {
    pub active_profile_id: Option<String>,
    pub profiles: Vec<ProviderProfile>,
    pub registered_secret_keys: Vec<String>,
    pub max_retries: u8,
    /// 自動壁打ちレビューの有効/無効（既定: false＝手動トリガー既定）。
    #[serde(default)]
    pub reviewer_enabled: bool,
    /// レビュー AI に使用する登録済みプロファイル ID。
    #[serde(default)]
    pub reviewer_profile_id: Option<String>,
    /// 自動壁打ち有効時の最大ラウンド数（既定: 1、許容範囲: 1..=2）。
    #[serde(default = "default_reviewer_max_rounds")]
    pub reviewer_max_rounds: u8,
    /// Web 検索・URL 参照設定（既定 OFF・明示オプトイン）。
    #[serde(default)]
    pub web_search: WebSearchSettings,
    /// DraftToolEngine の最大生成・編集ステップ数（既定: 10、許容範囲: 3..=20）。
    #[serde(default = "default_max_tool_steps")]
    pub max_tool_steps: u8,
    /// 外部 MCP 連携（Loopback IPC）を受け入れるか（既定: false＝明示オプトイン）。
    #[serde(default)]
    pub external_mcp_enabled: bool,
}

impl Default for AiSettings {
    fn default() -> Self {
        Self {
            active_profile_id: None,
            profiles: Vec::new(),
            registered_secret_keys: Vec::new(),
            max_retries: DEFAULT_MAX_RETRIES,
            reviewer_enabled: false,
            reviewer_profile_id: None,
            reviewer_max_rounds: DEFAULT_REVIEWER_MAX_ROUNDS,
            web_search: WebSearchSettings::default(),
            max_tool_steps: DEFAULT_MAX_TOOL_STEPS,
            external_mcp_enabled: false,
        }
    }
}

#[derive(Debug, Error)]
pub enum AiSettingsError {
    #[error("max_retries ({0}) exceeds allowed hard cap ({DEFAULT_MAX_RETRIES})")]
    InvalidMaxRetries(u8),

    #[error("profile id must not be empty")]
    EmptyProfileId,

    #[error("duplicate profile id '{0}'")]
    DuplicateProfileId(String),

    #[error("profile '{0}' model_name must not be empty")]
    EmptyModelName(String),

    #[error(
        "profile '{0}' timeout_secs ({1}) must be in {MIN_PROVIDER_TIMEOUT_SECS}..={MAX_PROVIDER_TIMEOUT_SECS}"
    )]
    InvalidTimeout(String, u64),

    #[error("active_profile_id '{0}' does not match any configured profile")]
    UnknownActiveProfile(String),

    #[error("reviewer_profile_id '{0}' does not match any configured profile")]
    UnknownReviewerProfile(String),

    #[error("reviewer_profile_id is required when reviewer_enabled is true")]
    MissingReviewerProfileWhenEnabled,

    #[error(
        "reviewer_max_rounds ({0}) must be in {MIN_REVIEWER_MAX_ROUNDS}..={MAX_REVIEWER_MAX_ROUNDS}"
    )]
    InvalidReviewerMaxRounds(u8),

    #[error(
        "web_search.max_calls_per_turn ({0}) must be in {MIN_WEB_SEARCH_CALLS_PER_TURN}..={MAX_WEB_SEARCH_CALLS_PER_TURN}"
    )]
    InvalidWebSearchMaxCalls(u8),

    #[error("local_llm profile '{0}' requires a loopback endpoint_url: {1}")]
    InvalidLocalEndpoint(String, String),

    #[error("profile '{0}' endpoint_url is invalid: {1}")]
    InvalidEndpointUrl(String, String),

    #[error("cli profile '{0}' cli_command is invalid: {1}")]
    InvalidCliCommand(String, String),

    #[error("registered_secret_keys contains empty or duplicate key '{0}'")]
    InvalidRegisteredSecretKey(String),

    #[error("settings io error: {0}")]
    Io(#[from] std::io::Error),

    #[error("settings json error: {0}")]
    Json(#[from] serde_json::Error),
}

pub fn validate_cli_command(cmd: &str) -> Result<(), String> {
    if cmd.is_empty() {
        return Err("cli_command must not be empty".to_string());
    }
    const SHELL_META: &[char] = &[
        ';', '|', '&', '$', '`', '<', '>', '(', ')', '{', '}', '*', '?', '~', '!', '"', '\'',
    ];
    if cmd
        .chars()
        .any(|c| c.is_whitespace() || c.is_control() || SHELL_META.contains(&c))
    {
        return Err(
            "cli_command must be a single executable without spaces or shell metacharacters"
                .to_string(),
        );
    }
    if ALLOWED_CLI_COMMANDS.contains(&cmd) {
        return Ok(());
    }
    let path = Path::new(cmd);
    if path.is_absolute() {
        if matches!(
            path.components().next(),
            Some(std::path::Component::Prefix(p))
                if matches!(
                    p.kind(),
                    std::path::Prefix::UNC(..)
                        | std::path::Prefix::VerbatimUNC(..)
                        | std::path::Prefix::DeviceNS(..)
                )
        ) {
            return Err(format!("UNC or device cli_command '{cmd}' is not allowed"));
        }
        let meta = fs::metadata(path)
            .map_err(|_| format!("absolute cli_command '{cmd}' does not exist or is unreadable"))?;
        if !meta.is_file() {
            return Err(format!(
                "absolute cli_command '{cmd}' must be a regular file"
            ));
        }
        return Ok(());
    }
    Err(format!(
        "cli_command '{cmd}' is not in allow-list {ALLOWED_CLI_COMMANDS:?} and is not an existing absolute file path"
    ))
}

impl AiSettings {
    pub fn validate(&self) -> Result<(), AiSettingsError> {
        if self.max_retries > DEFAULT_MAX_RETRIES {
            return Err(AiSettingsError::InvalidMaxRetries(self.max_retries));
        }

        let mut profile_ids = HashSet::new();
        for profile in &self.profiles {
            if profile.id.trim().is_empty() {
                return Err(AiSettingsError::EmptyProfileId);
            }
            if !profile_ids.insert(profile.id.as_str()) {
                return Err(AiSettingsError::DuplicateProfileId(profile.id.clone()));
            }
            if profile.model_name.trim().is_empty() {
                return Err(AiSettingsError::EmptyModelName(profile.id.clone()));
            }
            if !(MIN_PROVIDER_TIMEOUT_SECS..=MAX_PROVIDER_TIMEOUT_SECS)
                .contains(&profile.timeout_secs)
            {
                return Err(AiSettingsError::InvalidTimeout(
                    profile.id.clone(),
                    profile.timeout_secs,
                ));
            }
            match profile.kind {
                ProviderKind::LocalLlm => {
                    let raw = profile.endpoint_url.as_deref().ok_or_else(|| {
                        AiSettingsError::InvalidLocalEndpoint(
                            profile.id.clone(),
                            "endpoint_url is required for local_llm".to_string(),
                        )
                    })?;
                    validate_local_endpoint(raw).map_err(|e| {
                        AiSettingsError::InvalidLocalEndpoint(profile.id.clone(), e.to_string())
                    })?;
                }
                ProviderKind::Cli => {
                    let cmd = profile.cli_command.as_deref().ok_or_else(|| {
                        AiSettingsError::InvalidCliCommand(
                            profile.id.clone(),
                            "cli_command is required for cli provider".to_string(),
                        )
                    })?;
                    validate_cli_command(cmd).map_err(|reason| {
                        AiSettingsError::InvalidCliCommand(profile.id.clone(), reason)
                    })?;
                }
                ProviderKind::Antigravity => {
                    if let Some(raw) = &profile.endpoint_url
                        && !raw.trim().is_empty()
                    {
                        return Err(AiSettingsError::InvalidEndpointUrl(
                            profile.id.clone(),
                            "antigravity uses official 'agy' CLI only; HTTP endpoints are disallowed"
                                .to_string(),
                        ));
                    }
                    let cmd = profile.cli_command.as_deref().unwrap_or("agy");
                    validate_cli_command(cmd).map_err(|reason| {
                        AiSettingsError::InvalidCliCommand(profile.id.clone(), reason)
                    })?;
                }
                ProviderKind::OpenCode => {
                    if let Some(raw) = &profile.endpoint_url
                        && !raw.trim().is_empty()
                    {
                        let parsed = url::Url::parse(raw).map_err(|e| {
                            AiSettingsError::InvalidEndpointUrl(profile.id.clone(), e.to_string())
                        })?;
                        if !matches!(parsed.scheme(), "http" | "https") {
                            return Err(AiSettingsError::InvalidEndpointUrl(
                                profile.id.clone(),
                                "scheme must be http or https".to_string(),
                            ));
                        }
                        if parsed.scheme() == "http" {
                            validate_local_endpoint(raw).map_err(|e| {
                                AiSettingsError::InvalidLocalEndpoint(
                                    profile.id.clone(),
                                    e.to_string(),
                                )
                            })?;
                        }
                    } else {
                        let cmd = profile.cli_command.as_deref().unwrap_or("opencode");
                        validate_cli_command(cmd).map_err(|reason| {
                            AiSettingsError::InvalidCliCommand(profile.id.clone(), reason)
                        })?;
                    }
                }
                ProviderKind::OpenAi
                | ProviderKind::Anthropic
                | ProviderKind::Gemini
                | ProviderKind::OpenRouter => {
                    if let Some(raw) = &profile.endpoint_url {
                        let parsed = url::Url::parse(raw).map_err(|e| {
                            AiSettingsError::InvalidEndpointUrl(profile.id.clone(), e.to_string())
                        })?;
                        if !matches!(parsed.scheme(), "http" | "https") {
                            return Err(AiSettingsError::InvalidEndpointUrl(
                                profile.id.clone(),
                                "scheme must be http or https".to_string(),
                            ));
                        }
                    }
                }
            }
        }

        if let Some(active_id) = &self.active_profile_id
            && !profile_ids.contains(active_id.as_str())
        {
            return Err(AiSettingsError::UnknownActiveProfile(active_id.clone()));
        }

        if !(MIN_REVIEWER_MAX_ROUNDS..=MAX_REVIEWER_MAX_ROUNDS).contains(&self.reviewer_max_rounds)
        {
            return Err(AiSettingsError::InvalidReviewerMaxRounds(
                self.reviewer_max_rounds,
            ));
        }

        if !(MIN_WEB_SEARCH_CALLS_PER_TURN..=MAX_WEB_SEARCH_CALLS_PER_TURN)
            .contains(&self.web_search.max_calls_per_turn)
        {
            return Err(AiSettingsError::InvalidWebSearchMaxCalls(
                self.web_search.max_calls_per_turn,
            ));
        }

        if self.reviewer_enabled
            && self
                .reviewer_profile_id
                .as_deref()
                .map(str::trim)
                .unwrap_or("")
                .is_empty()
        {
            return Err(AiSettingsError::MissingReviewerProfileWhenEnabled);
        }

        if let Some(reviewer_id) = &self.reviewer_profile_id
            && !profile_ids.contains(reviewer_id.as_str())
        {
            return Err(AiSettingsError::UnknownReviewerProfile(reviewer_id.clone()));
        }

        let mut secret_keys = HashSet::new();
        for key in &self.registered_secret_keys {
            if key.trim().is_empty() || !secret_keys.insert(key.as_str()) {
                return Err(AiSettingsError::InvalidRegisteredSecretKey(key.clone()));
            }
        }

        Ok(())
    }

    pub fn active_profile(&self) -> Option<&ProviderProfile> {
        let active_id = self.active_profile_id.as_deref()?;
        self.profiles.iter().find(|p| p.id == active_id)
    }

    pub fn collect_all_secret_key_ids(&self) -> Vec<String> {
        let mut seen = HashSet::new();
        let mut out = Vec::new();
        for k in &self.registered_secret_keys {
            if !k.trim().is_empty() && seen.insert(k.clone()) {
                out.push(k.clone());
            }
        }
        for p in &self.profiles {
            if let Some(s) = &p.secret_ref
                && !s.key_id.trim().is_empty()
                && seen.insert(s.key_id.clone())
            {
                out.push(s.key_id.clone());
            }
        }
        for sr in [
            &self.web_search.tavily_secret_ref,
            &self.web_search.brave_secret_ref,
        ] {
            if let Some(s) = sr
                && !s.key_id.trim().is_empty()
                && seen.insert(s.key_id.clone())
            {
                out.push(s.key_id.clone());
            }
        }
        out
    }

    pub fn register_secret_key(&mut self, key_id: &str) {
        if !key_id.trim().is_empty()
            && !self
                .registered_secret_keys
                .iter()
                .any(|existing| existing == key_id)
        {
            self.registered_secret_keys.push(key_id.to_string());
        }
    }

    pub fn unregister_secret_key(&mut self, key_id: &str) {
        self.registered_secret_keys.retain(|k| k != key_id);
    }
}

/// 非機密 `AiSettings` を検証後に原子的に保存する（API キー平文は一切含めない）。
pub fn save_ai_settings(path: &Path, settings: &AiSettings) -> Result<(), AiSettingsError> {
    settings.validate()?;
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)?;
    }
    let json = serde_json::to_string_pretty(settings)?;
    let file_name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("ai-settings.json");
    let tmp_name = format!(".{file_name}.{}.tmp", Uuid::new_v4());
    let tmp_path = path.with_file_name(tmp_name);
    {
        let mut f = fs::File::create(&tmp_path)?;
        f.write_all(json.as_bytes())?;
        f.sync_all()?;
    }
    if let Err(err) = fs::rename(&tmp_path, path) {
        // Windows での既存ファイル上書き失敗時はバックアップ退避でデータ喪失を防ぐ
        if path.exists() {
            let bak_path = path.with_file_name(format!(".{file_name}.{}.bak", Uuid::new_v4()));
            if let Err(bak_err) = fs::rename(path, &bak_path) {
                let _ = fs::remove_file(&tmp_path);
                return Err(bak_err.into());
            }
            if let Err(replace_err) = fs::rename(&tmp_path, path) {
                let _ = fs::rename(&bak_path, path);
                let _ = fs::remove_file(&tmp_path);
                return Err(replace_err.into());
            }
            let _ = fs::remove_file(&bak_path);
        } else {
            let _ = fs::remove_file(&tmp_path);
            return Err(err.into());
        }
    }
    Ok(())
}

/// `ai-settings.json` を読み込み、`validate()` 検証済み `AiSettings` を返す。
pub fn load_ai_settings(path: &Path) -> Result<AiSettings, AiSettingsError> {
    let raw = fs::read_to_string(path)?;
    let parsed: AiSettings = serde_json::from_str(&raw)?;
    parsed.validate()?;
    Ok(parsed)
}
