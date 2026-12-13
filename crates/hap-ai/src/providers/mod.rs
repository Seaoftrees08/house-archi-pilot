pub mod anthropic;
pub mod cli;
pub mod gemini;
pub mod openai_compat;

use std::sync::Arc;
use std::time::Duration;

use serde_json::{Value, json};

use crate::settings::{ProviderKind, ProviderProfile};
use crate::{
    AiProviderError, CredentialStore, LlmProvider, LlmRequest, SecretRef, sanitize_secrets,
};

pub use anthropic::AnthropicProvider;
pub use cli::CliSubprocessProvider;
pub use gemini::GeminiProvider;
pub use openai_compat::OpenAiCompatibleProvider;

/// ローカル LLM 向けエンドポイントがループバックアドレス限定であることを検証する。
pub fn validate_local_endpoint(raw_url: &str) -> Result<url::Url, AiProviderError> {
    let parsed = url::Url::parse(raw_url)
        .map_err(|e| AiProviderError::Other(format!("invalid endpoint url: {e}")))?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return Err(AiProviderError::NetworkBlockedForLocal);
    }
    let is_loopback = match parsed.host() {
        Some(url::Host::Domain(domain)) => domain
            .trim_end_matches('.')
            .eq_ignore_ascii_case("localhost"),
        Some(url::Host::Ipv4(ip)) => ip.is_loopback(),
        Some(url::Host::Ipv6(ip)) => ip.is_loopback(),
        None => false,
    };
    if !is_loopback {
        return Err(AiProviderError::NetworkBlockedForLocal);
    }
    Ok(parsed)
}

pub(crate) fn build_http_client(
    timeout_secs: u64,
    local_only: bool,
) -> Result<reqwest::Client, AiProviderError> {
    let mut builder =
        reqwest::Client::builder().timeout(Duration::from_secs(timeout_secs.clamp(1, 300)));
    if local_only {
        builder = builder
            .redirect(reqwest::redirect::Policy::none())
            .no_proxy();
    }
    builder
        .build()
        .map_err(|e| AiProviderError::Other(format!("failed to build http client: {e}")))
}

pub(crate) fn map_reqwest_error(
    err: reqwest::Error,
    secrets: &[String],
    local_only: bool,
) -> AiProviderError {
    if err.is_timeout() {
        return AiProviderError::Timeout;
    }
    if local_only && err.is_redirect() {
        return AiProviderError::NetworkBlockedForLocal;
    }
    let msg = sanitize_secrets(&err.to_string(), secrets);
    AiProviderError::Other(msg)
}

pub(crate) fn map_http_status_error(
    status: reqwest::StatusCode,
    body: &str,
    secrets: &[String],
) -> AiProviderError {
    if status == reqwest::StatusCode::TOO_MANY_REQUESTS {
        return AiProviderError::RateLimited;
    }
    if status == reqwest::StatusCode::UNAUTHORIZED || status == reqwest::StatusCode::FORBIDDEN {
        return AiProviderError::Other("authentication failed (HTTP 401/403)".to_string());
    }
    let safe_body = sanitize_secrets(body, secrets);
    let snippet: String = safe_body.chars().take(400).collect();
    AiProviderError::Other(format!("HTTP {}: {}", status.as_u16(), snippet))
}

pub(crate) fn resolve_api_key(
    credentials: &dyn CredentialStore,
    secret_ref: Option<&SecretRef>,
    provider_label: &str,
) -> Result<String, AiProviderError> {
    let sr = secret_ref.ok_or_else(|| {
        AiProviderError::Other(format!("{provider_label} requires a configured secret_ref"))
    })?;
    credentials.resolve_secret(sr).ok_or_else(|| {
        AiProviderError::Other(format!(
            "missing credential for key_id '{}' ({provider_label})",
            sr.key_id
        ))
    })
}

pub(crate) fn format_user_payload(request: &LlmRequest) -> String {
    let context_val: Value = serde_json::from_str(&request.context_json)
        .unwrap_or_else(|_| Value::String(request.context_json.clone()));
    json!({
        "user_prompt": request.user_prompt,
        "attempt": request.attempt,
        "feedback_diagnostics": request.feedback_diagnostics,
        "context": context_val,
    })
    .to_string()
}

pub(crate) fn propose_layout_patch_parameters_schema() -> Value {
    json!({
        "type": "object",
        "required": ["patches", "idempotency_key", "rationale"],
        "properties": {
            "patches": {
                "type": "array",
                "description": "Ordered list of PatchOp objects to apply to ProjectDocument.",
                "items": {
                    "type": "object",
                    "required": ["op"],
                    "properties": {
                        "op": {
                            "type": "string",
                            "enum": [
                                "update_site",
                                "update_building_meta",
                                "update_roof",
                                "add_floor",
                                "update_floor",
                                "remove_floor",
                                "add_room",
                                "update_room",
                                "remove_room",
                                "add_wall",
                                "update_wall",
                                "remove_wall",
                                "add_column",
                                "update_column",
                                "remove_column",
                                "add_opening",
                                "update_opening",
                                "remove_opening",
                                "add_stair",
                                "update_stair",
                                "remove_stair"
                            ]
                        },
                        "floor_id": { "type": "string", "description": "Target floor UUID" },
                        "floor": { "type": "object" },
                        "room": { "type": "object" },
                        "room_id": { "type": "string" },
                        "wall": { "type": "object" },
                        "wall_id": { "type": "string" },
                        "column": { "type": "object" },
                        "column_id": { "type": "string" },
                        "opening": { "type": "object" },
                        "opening_id": { "type": "string" },
                        "stair": { "type": "object" },
                        "stair_id": { "type": "string" },
                        "site": { "type": "object" },
                        "roof": { "type": "object" },
                        "building_footprint_offset": { "type": "object" },
                        "construction_method": { "type": "string" },
                        "module_grid": { "type": "object" },
                        "name": { "type": "string" },
                        "fl_elevation": { "type": "integer" },
                        "floor_height": { "type": "integer" },
                        "default_ceiling_height": { "type": "integer" }
                    }
                }
            },
            "idempotency_key": {
                "type": "string",
                "description": "Unique idempotency key for this proposal batch."
            },
            "rationale": {
                "type": "string",
                "description": "Brief architectural explanation for the proposed patches."
            }
        }
    })
}

/// プロファイルと資格情報ストアから実 `LlmProvider` を構築するファクトリ。
pub struct ProviderFactory;

impl ProviderFactory {
    pub fn build(
        profile: &ProviderProfile,
        credentials: Arc<dyn CredentialStore>,
    ) -> Result<Arc<dyn LlmProvider>, AiProviderError> {
        match profile.kind {
            ProviderKind::OpenAi => Ok(Arc::new(OpenAiCompatibleProvider::openai(
                profile.id.clone(),
                profile.endpoint_url.clone(),
                profile.secret_ref.clone(),
                profile.timeout_secs,
                credentials,
            )?)),
            ProviderKind::OpenRouter => Ok(Arc::new(OpenAiCompatibleProvider::openrouter(
                profile.id.clone(),
                profile.endpoint_url.clone(),
                profile.secret_ref.clone(),
                profile.timeout_secs,
                credentials,
            )?)),
            ProviderKind::LocalLlm => {
                let endpoint = profile.endpoint_url.clone().ok_or_else(|| {
                    AiProviderError::Other("local_llm requires endpoint_url".to_string())
                })?;
                Ok(Arc::new(OpenAiCompatibleProvider::local(
                    profile.id.clone(),
                    endpoint,
                    profile.secret_ref.clone(),
                    profile.timeout_secs,
                    credentials,
                )?))
            }
            ProviderKind::Anthropic => Ok(Arc::new(AnthropicProvider::new(
                profile.id.clone(),
                profile.endpoint_url.clone(),
                profile.secret_ref.clone(),
                profile.timeout_secs,
                credentials,
            )?)),
            ProviderKind::Gemini => Ok(Arc::new(GeminiProvider::new(
                profile.id.clone(),
                profile.endpoint_url.clone(),
                profile.secret_ref.clone(),
                profile.timeout_secs,
                credentials,
            )?)),
            ProviderKind::Cli => {
                let cmd = profile.cli_command.clone().ok_or_else(|| {
                    AiProviderError::Other("cli provider requires cli_command".to_string())
                })?;
                Ok(Arc::new(CliSubprocessProvider::new(
                    profile.id.clone(),
                    cmd,
                    profile.cli_args.clone(),
                    profile.timeout_secs,
                    credentials,
                )?))
            }
        }
    }
}
