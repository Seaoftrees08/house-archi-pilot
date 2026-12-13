pub mod anthropic;
pub mod cli;
pub mod gemini;
pub mod openai_compat;

use std::sync::Arc;
use std::time::Duration;

use serde_json::{Value, json};

use crate::settings::{ProviderKind, ProviderProfile};
use crate::{
    AiProviderError, ChatTurn, CredentialStore, LlmProvider, LlmRequest, SecretRef,
    sanitize_secrets,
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
        reqwest::Client::builder().timeout(Duration::from_secs(timeout_secs.clamp(1, 600)));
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

pub fn normalize_turns_with_user(
    history: &[ChatTurn],
    current_user_content: String,
) -> Vec<ChatTurn> {
    let mut normalized: Vec<ChatTurn> = Vec::new();
    let all_turns = history
        .iter()
        .map(|t| ChatTurn {
            role: if t.role == "assistant" {
                "assistant".to_string()
            } else {
                "user".to_string()
            },
            content: t.content.clone(),
        })
        .chain(std::iter::once(ChatTurn {
            role: "user".to_string(),
            content: current_user_content,
        }));

    for turn in all_turns {
        if normalized.is_empty() && turn.role == "assistant" {
            continue;
        }
        if let Some(last) = normalized.last_mut()
            && last.role == turn.role
        {
            if !turn.content.is_empty() {
                if !last.content.is_empty() {
                    last.content.push_str("\n\n");
                }
                last.content.push_str(&turn.content);
            }
        } else {
            normalized.push(turn);
        }
    }
    normalized
}

fn point2_schema() -> Value {
    json!({
        "type": "object",
        "required": ["x", "y"],
        "properties": {
            "x": { "type": "integer", "description": "X coordinate in mm (+East)" },
            "y": { "type": "integer", "description": "Y coordinate in mm (+North)" }
        }
    })
}

fn room_schema() -> Value {
    json!({
        "type": "object",
        "required": ["id", "name", "kind", "polygon", "is_void", "notes"],
        "properties": {
            "id": { "type": "string", "description": "Room UUID v4" },
            "name": { "type": "string" },
            "kind": {
                "type": "string",
                "enum": ["living", "kitchen", "bedroom", "bathroom", "toilet", "washroom", "entrance", "hallway", "storage", "balcony", "void", "other"]
            },
            "polygon": {
                "type": "array",
                "description": "CCW vertices in mm",
                "items": point2_schema()
            },
            "ceiling_height_override": { "type": "integer", "description": "Optional integer mm (omit when unset)" },
            "is_void": { "type": "boolean" },
            "finish_ref_id": { "type": "string", "description": "Optional UUID (omit when unset)" },
            "notes": { "type": "string" }
        }
    })
}

fn wall_schema() -> Value {
    json!({
        "type": "object",
        "required": ["id", "start", "end", "thickness", "height", "role", "is_load_bearing"],
        "properties": {
            "id": { "type": "string", "description": "Wall UUID v4" },
            "start": point2_schema(),
            "end": point2_schema(),
            "thickness": { "type": "integer", "description": "Wall thickness in mm (e.g. 120 or 150)" },
            "height": { "type": "integer", "description": "Wall height in mm (e.g. 2900)" },
            "role": { "type": "string", "enum": ["exterior", "interior_partition"] },
            "is_load_bearing": { "type": "boolean" },
            "material_ref_id": { "type": "string", "description": "Optional UUID (omit when unset)" }
        }
    })
}

fn opening_schema() -> Value {
    json!({
        "type": "object",
        "required": ["id", "wall_id", "kind", "offset_from_start", "width", "height", "sill_height", "swing_side", "swing_direction"],
        "properties": {
            "id": { "type": "string", "description": "Opening UUID v4" },
            "wall_id": { "type": "string", "description": "Host Wall UUID v4" },
            "kind": { "type": "string", "enum": ["hinged_door", "sliding_door", "double_door", "window", "fixed_window"] },
            "offset_from_start": { "type": "integer", "description": "Offset from wall start in mm" },
            "width": { "type": "integer", "description": "Opening width in mm" },
            "height": { "type": "integer", "description": "Opening height in mm" },
            "sill_height": { "type": "integer", "description": "Sill height in mm (0 for doors)" },
            "swing_side": { "type": "string", "enum": ["left", "right"] },
            "swing_direction": { "type": "string", "enum": ["pull", "push", "slide_positive", "slide_negative", "none"] }
        }
    })
}

fn column_schema() -> Value {
    json!({
        "type": "object",
        "required": ["id", "position", "width", "depth", "kind"],
        "properties": {
            "id": { "type": "string", "description": "Column UUID v4" },
            "position": point2_schema(),
            "width": { "type": "integer", "description": "Column width in mm (e.g. 120)" },
            "depth": { "type": "integer", "description": "Column depth in mm (e.g. 120)" },
            "kind": { "type": "string", "enum": ["through", "post"] }
        }
    })
}

fn stair_schema() -> Value {
    json!({
        "type": "object",
        "required": ["id", "kind", "footprint", "width", "step_count", "riser_height", "tread_depth", "from_floor", "to_floor"],
        "properties": {
            "id": { "type": "string", "description": "Stair UUID v4" },
            "kind": { "type": "string", "enum": ["straight", "l_shaped", "u_shaped"] },
            "footprint": {
                "type": "array",
                "description": "CCW footprint polygon in mm",
                "items": point2_schema()
            },
            "width": { "type": "integer" },
            "step_count": { "type": "integer" },
            "riser_height": { "type": "integer" },
            "tread_depth": { "type": "integer" },
            "from_floor": { "type": "string", "description": "Origin Floor UUID v4" },
            "to_floor": { "type": "string", "description": "Destination Floor UUID v4 (must differ from from_floor)" }
        }
    })
}

fn floor_schema() -> Value {
    json!({
        "type": "object",
        "required": ["id", "floor_index", "name", "fl_elevation", "floor_height", "default_ceiling_height", "rooms", "walls", "columns", "openings", "stairs"],
        "properties": {
            "id": { "type": "string", "description": "Floor UUID v4" },
            "floor_index": { "type": "integer" },
            "name": { "type": "string" },
            "fl_elevation": { "type": "integer" },
            "floor_height": { "type": "integer" },
            "default_ceiling_height": { "type": "integer" },
            "rooms": { "type": "array", "items": room_schema() },
            "walls": { "type": "array", "items": wall_schema() },
            "columns": { "type": "array", "items": column_schema() },
            "openings": { "type": "array", "items": opening_schema() },
            "stairs": { "type": "array", "items": stair_schema() }
        }
    })
}

fn site_schema() -> Value {
    json!({
        "type": "object",
        "required": ["boundary", "north_azimuth_deg", "road_edges", "regulations"],
        "properties": {
            "boundary": { "type": "array", "items": point2_schema() },
            "north_azimuth_deg": { "type": "number" },
            "road_edges": {
                "type": "array",
                "items": {
                    "type": "object",
                    "required": ["edge_index", "width", "setback_required"],
                    "properties": {
                        "edge_index": { "type": "integer" },
                        "width": { "type": "integer" },
                        "setback_required": { "type": "boolean" }
                    }
                }
            },
            "regulations": {
                "type": "object",
                "required": ["building_coverage_limit_percent", "floor_area_ratio_limit_percent"],
                "properties": {
                    "building_coverage_limit_percent": { "type": "number" },
                    "floor_area_ratio_limit_percent": { "type": "number" },
                    "max_height": { "type": "integer", "description": "Optional integer mm (omit when unset)" },
                    "north_slant": {
                        "type": "object",
                        "description": "Optional SlantLimit (omit when unset)",
                        "required": ["setback_height", "slope_ratio"],
                        "properties": {
                            "setback_height": { "type": "integer" },
                            "slope_ratio": { "type": "number" }
                        }
                    }
                }
            }
        }
    })
}

fn roof_schema() -> Value {
    json!({
        "type": "object",
        "required": ["kind", "pitch_ratio_tenths", "eaves_overhang", "ridge_elevation"],
        "properties": {
            "kind": { "type": "string", "enum": ["gable", "hip", "shed", "flat"] },
            "pitch_ratio_tenths": { "type": "integer" },
            "eaves_overhang": { "type": "integer" },
            "ridge_elevation": { "type": "integer" },
            "material_ref_id": { "type": "string", "description": "Optional UUID (omit when unset)" }
        }
    })
}

fn module_grid_schema() -> Value {
    json!({
        "type": "object",
        "required": ["kind"],
        "properties": {
            "kind": { "type": "string", "enum": ["shaku910", "meter1000", "custom"] },
            "pitch": { "type": "integer", "description": "Required when kind is custom" }
        }
    })
}

pub fn propose_layout_patch_parameters_schema() -> Value {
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
                        "floor": floor_schema(),
                        "room": room_schema(),
                        "room_id": { "type": "string" },
                        "wall": wall_schema(),
                        "wall_id": { "type": "string" },
                        "column": column_schema(),
                        "column_id": { "type": "string" },
                        "opening": opening_schema(),
                        "opening_id": { "type": "string" },
                        "stair": stair_schema(),
                        "stair_id": { "type": "string" },
                        "site": site_schema(),
                        "roof": roof_schema(),
                        "building_footprint_offset": point2_schema(),
                        "construction_method": {
                            "type": "string",
                            "enum": ["wood_post_and_beam", "wood_two_by_four", "light_steel", "rc"]
                        },
                        "module_grid": module_grid_schema(),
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

pub fn ask_user_questions_parameters_schema() -> Value {
    json!({
        "type": "object",
        "required": ["message", "questions"],
        "properties": {
            "message": {
                "type": "string",
                "description": "Brief introductory message explaining what is being asked."
            },
            "questions": {
                "type": "array",
                "description": "List of multiple-choice questions for the user.",
                "items": {
                    "type": "object",
                    "required": ["id", "question", "options"],
                    "properties": {
                        "id": { "type": "string", "description": "Short unique question ID" },
                        "question": { "type": "string", "description": "Clear question text in user's language" },
                        "multi_select": { "type": "boolean", "description": "True if user can select multiple options" },
                        "options": {
                            "type": "array",
                            "items": {
                                "type": "object",
                                "required": ["label"],
                                "properties": {
                                    "label": { "type": "string" },
                                    "description": { "type": "string" }
                                }
                            }
                        }
                    }
                }
            }
        }
    })
}

pub fn plan_layout_steps_parameters_schema() -> Value {
    json!({
        "type": "object",
        "required": ["summary", "steps"],
        "properties": {
            "summary": {
                "type": "string",
                "description": "Overall architectural design plan summary."
            },
            "steps": {
                "type": "array",
                "description": "2 to 4 small sequential execution steps (e.g. 1F rooms/stairs, 2F rooms/void, walls/openings).",
                "items": {
                    "type": "object",
                    "required": ["title", "instruction"],
                    "properties": {
                        "title": { "type": "string", "description": "Short step title" },
                        "instruction": { "type": "string", "description": "Concrete architectural edit instruction for this step" }
                    }
                }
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
        let effective_timeout_secs = if profile.timeout_secs == 60 {
            crate::DEFAULT_PROVIDER_TIMEOUT_SECS
        } else {
            profile.timeout_secs
        };
        match profile.kind {
            ProviderKind::OpenAi => Ok(Arc::new(OpenAiCompatibleProvider::openai(
                profile.id.clone(),
                profile.endpoint_url.clone(),
                profile.secret_ref.clone(),
                effective_timeout_secs,
                credentials,
            )?)),
            ProviderKind::OpenRouter => Ok(Arc::new(OpenAiCompatibleProvider::openrouter(
                profile.id.clone(),
                profile.endpoint_url.clone(),
                profile.secret_ref.clone(),
                effective_timeout_secs,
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
                    effective_timeout_secs,
                    credentials,
                )?))
            }
            ProviderKind::Anthropic => Ok(Arc::new(AnthropicProvider::new(
                profile.id.clone(),
                profile.endpoint_url.clone(),
                profile.secret_ref.clone(),
                effective_timeout_secs,
                credentials,
            )?)),
            ProviderKind::Gemini => Ok(Arc::new(GeminiProvider::new(
                profile.id.clone(),
                profile.endpoint_url.clone(),
                profile.secret_ref.clone(),
                effective_timeout_secs,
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
                    effective_timeout_secs,
                    credentials,
                )?))
            }
        }
    }
}
