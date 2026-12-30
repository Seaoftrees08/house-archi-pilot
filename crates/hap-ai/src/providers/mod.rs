pub mod agy;
pub mod anthropic;
pub mod cli;
pub mod gemini;
pub mod mcp_session;
pub mod openai_compat;

use std::sync::Arc;
use std::time::Duration;

use serde_json::{Value, json};

use crate::settings::{ProviderKind, ProviderProfile};
use crate::{
    AiProviderError, AiToolMode, ChatTurn, CredentialStore, LlmProvider, LlmRequest, LlmResponse,
    LlmToolCall, SecretRef, TokenUsage, sanitize_secrets, strip_markdown_json_fence,
};

pub use agy::{AgyCliProvider, fetch_agy_cli_models};
pub use anthropic::AnthropicProvider;
pub use cli::CliSubprocessProvider;
pub use gemini::GeminiProvider;
pub use mcp_session::{EphemeralMcpSession, WINDOWS_CREATE_NO_WINDOW_FLAG};
pub use openai_compat::OpenAiCompatibleProvider;

pub(crate) fn is_loopback_url(parsed: &url::Url) -> bool {
    match parsed.host() {
        Some(url::Host::Domain(domain)) => domain
            .trim_end_matches('.')
            .eq_ignore_ascii_case("localhost"),
        Some(url::Host::Ipv4(ip)) => ip.is_loopback(),
        Some(url::Host::Ipv6(ip)) => ip.is_loopback(),
        None => false,
    }
}

/// ローカル LLM 向けエンドポイントがループバックアドレス限定であることを検証する。
pub fn validate_local_endpoint(raw_url: &str) -> Result<url::Url, AiProviderError> {
    let parsed = url::Url::parse(raw_url)
        .map_err(|e| AiProviderError::Other(format!("invalid endpoint url: {e}")))?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return Err(AiProviderError::NetworkBlockedForLocal);
    }
    if !is_loopback_url(&parsed) {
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

pub fn calculate_area_budget_parameters_schema() -> Value {
    json!({
        "type": "object",
        "required": ["target_floors", "desired_rooms"],
        "properties": {
            "target_floors": { "type": "integer", "description": "Target number of floors (1, 2, or 3)" },
            "target_total_tsubo": { "type": "number", "description": "Optional target total floor area in tsubo" },
            "subdivision": { "type": "integer", "description": "Grid subdivision factor (1=standard pitch, 2=half pitch)" },
            "desired_rooms": {
                "type": "array",
                "description": "List of requested rooms with desired area in tatami",
                "items": {
                    "type": "object",
                    "required": ["name", "kind", "floor_index", "desired_tatami"],
                    "properties": {
                        "name": { "type": "string" },
                        "kind": {
                            "type": "string",
                            "enum": ["living", "kitchen", "bedroom", "bathroom", "toilet", "washroom", "entrance", "hallway", "storage", "balcony", "void", "other"]
                        },
                        "floor_index": { "type": "integer" },
                        "desired_tatami": { "type": "number" }
                    }
                }
            }
        }
    })
}

pub fn plan_architectural_zoning_parameters_schema() -> Value {
    let side_enum = json!(["north", "south", "east", "west"]);
    let zone_enum = json!([
        "north_west",
        "north",
        "north_east",
        "west",
        "center",
        "east",
        "south_west",
        "south",
        "south_east"
    ]);
    json!({
        "type": "object",
        "required": ["entrance_side", "daylight_rooms_side", "wet_zone_region", "floor_volumes", "acoustic_buffer_strategy", "rationale"],
        "properties": {
            "entrance_side": { "type": "string", "enum": side_enum },
            "daylight_rooms_side": { "type": "string", "enum": side_enum },
            "stair_region": { "type": "string", "enum": zone_enum },
            "wet_zone_region": { "type": "string", "enum": zone_enum },
            "floor_volumes": {
                "type": "array",
                "items": {
                    "type": "object",
                    "required": ["floor_index", "cols", "rows", "is_partial_upper_floor"],
                    "properties": {
                        "floor_index": { "type": "integer" },
                        "cols": { "type": "integer" },
                        "rows": { "type": "integer" },
                        "is_partial_upper_floor": { "type": "boolean" },
                        "hallway_hub_connected_rooms": {
                            "type": "array",
                            "items": { "type": "string" }
                        }
                    }
                }
            },
            "acoustic_buffer_strategy": { "type": "string" },
            "rationale": { "type": "string" }
        }
    })
}

pub fn compile_floorplan_blueprint_parameters_schema() -> Value {
    let side_enum = json!(["north", "south", "east", "west"]);
    let grid_rect_schema = json!({
        "type": "object",
        "required": ["x", "y", "w", "h"],
        "properties": {
            "x": { "type": "integer" },
            "y": { "type": "integer" },
            "w": { "type": "integer" },
            "h": { "type": "integer" }
        }
    });
    json!({
        "type": "object",
        "required": ["scope", "grid_cols", "grid_rows", "floors", "idempotency_key", "rationale"],
        "properties": {
            "scope": {
                "type": "object",
                "required": ["mode"],
                "properties": {
                    "mode": { "type": "string", "enum": ["full_building", "floor_only"] },
                    "floor_id": { "type": "string", "description": "Required UUID when mode is floor_only" }
                }
            },
            "subdivision": { "type": "integer" },
            "grid_cols": { "type": "integer" },
            "grid_rows": { "type": "integer" },
            "floors": {
                "type": "array",
                "items": {
                    "type": "object",
                    "required": ["floor_index", "name", "rooms", "doors"],
                    "properties": {
                        "floor_index": { "type": "integer" },
                        "name": { "type": "string" },
                        "rooms": {
                            "type": "array",
                            "items": {
                                "type": "object",
                                "required": ["key", "name", "kind", "rects"],
                                "properties": {
                                    "key": { "type": "string" },
                                    "name": { "type": "string" },
                                    "kind": {
                                        "type": "string",
                                        "enum": ["living", "kitchen", "bedroom", "bathroom", "toilet", "washroom", "entrance", "hallway", "storage", "balcony", "void", "other"]
                                    },
                                    "rects": { "type": "array", "items": grid_rect_schema },
                                    "ceiling_height_override": { "type": "integer" }
                                }
                            }
                        },
                        "doors": {
                            "type": "array",
                            "items": {
                                "type": "object",
                                "required": ["from", "to"],
                                "properties": {
                                    "from": { "type": "string" },
                                    "to": { "type": "string" },
                                    "prefer": { "type": "string", "enum": ["hinged", "sliding", "double", "open_passage"] }
                                }
                            }
                        },
                        "windows": {
                            "type": "array",
                            "items": {
                                "type": "object",
                                "required": ["room", "side"],
                                "properties": {
                                    "room": { "type": "string" },
                                    "side": { "type": "string", "enum": side_enum },
                                    "style": { "type": "string", "enum": ["sweep_window", "standard_window", "high_side_window", "small_window"] }
                                }
                            }
                        }
                    }
                }
            },
            "stairs": {
                "type": "array",
                "items": {
                    "type": "object",
                    "required": ["rect", "kind", "from_floor_index", "to_floor_index", "entry_side_1f", "exit_side_2f"],
                    "properties": {
                        "rect": grid_rect_schema,
                        "kind": { "type": "string", "enum": ["straight", "l_shaped", "u_shaped"] },
                        "from_floor_index": { "type": "integer" },
                        "to_floor_index": { "type": "integer" },
                        "entry_side_1f": { "type": "string", "enum": side_enum },
                        "exit_side_2f": { "type": "string", "enum": side_enum }
                    }
                }
            },
            "roof_kind": { "type": "string", "enum": ["gable", "hip", "shed", "flat"] },
            "idempotency_key": { "type": "string" },
            "rationale": { "type": "string" }
        }
    })
}

pub fn propose_design_brief_parameters_schema() -> Value {
    let axis_enum = json!([
        "zoning_acoustics",
        "daily_circulation",
        "passive_site",
        "structure_cost",
        "spatial_comfort",
        "storage_first",
        "future_flexibility"
    ]);
    json!({
        "type": "object",
        "required": ["priority_ranking", "rationale"],
        "properties": {
            "priority_ranking": {
                "type": "array",
                "description": "All 7 DesignPrincipleAxis values in unique priority order (index 0 is highest priority).",
                "minItems": 7,
                "maxItems": 7,
                "items": { "type": "string", "enum": axis_enum }
            },
            "must_haves": {
                "type": "array",
                "description": "Up to 12 short required tags (each <= 80 chars).",
                "maxItems": 12,
                "items": { "type": "string" }
            },
            "avoid_list": {
                "type": "array",
                "description": "Up to 12 short items to avoid (each <= 80 chars).",
                "maxItems": 12,
                "items": { "type": "string" }
            },
            "tradeoff_summary": {
                "type": "string",
                "description": "Brief summary of how to resolve conflicting goals (<= 240 chars)."
            },
            "rationale": {
                "type": "string",
                "description": "Reason for proposing this DesignBrief update."
            }
        }
    })
}

pub fn propose_circulation_preferences_parameters_schema() -> Value {
    json!({
        "type": "object",
        "required": ["rationale"],
        "properties": {
            "allow_separate_bath_and_washroom": {
                "type": "boolean",
                "description": "If true, suppresses CIRC-002 warning when bathroom and washroom are separated."
            },
            "strict_toilet_isolation": {
                "type": "boolean",
                "description": "If true, escalates CIRC-004 (toilet direct to LDK or bedroom-only) to Error."
            },
            "lifestyle_goals": {
                "type": "array",
                "description": "Approved lifestyle circulation goals using the 6 standard templates.",
                "items": {
                    "type": "object",
                    "required": ["id", "template_id", "name", "max_intermediate_rooms", "rationale"],
                    "properties": {
                        "id": { "type": "string" },
                        "template_id": {
                            "type": "string",
                            "enum": [
                                "return_handwash",
                                "toilet_to_washroom",
                                "grocery_to_pantry",
                                "laundry_flow",
                                "guest_separation",
                                "one_floor_aging"
                            ]
                        },
                        "name": { "type": "string" },
                        "max_intermediate_rooms": { "type": "integer", "minimum": 0, "maximum": 4 },
                        "max_distance_mm": { "type": "integer", "minimum": 0 },
                        "priority": { "type": "string", "enum": ["must", "prefer"] },
                        "rationale": { "type": "string" }
                    }
                }
            },
            "rationale": {
                "type": "string",
                "description": "Reason for proposing this CirculationPreferences update."
            }
        }
    })
}

pub fn review_floorplan_parameters_schema() -> Value {
    json!({
        "type": "object",
        "required": ["verdict", "summary", "actionable_issues"],
        "properties": {
            "verdict": { "type": "string", "enum": ["approve", "revise"] },
            "summary": { "type": "string" },
            "actionable_issues": {
                "type": "array",
                "items": {
                    "type": "object",
                    "required": ["severity", "description", "suggestion"],
                    "properties": {
                        "severity": { "type": "string", "enum": ["critical", "major", "minor"] },
                        "floor_index": { "type": "integer" },
                        "room_keys": { "type": "array", "items": { "type": "string" } },
                        "principle_axis": {
                            "type": "string",
                            "enum": ["zoning_acoustics", "daily_circulation", "passive_site", "structure_cost", "spatial_comfort", "storage_first", "future_flexibility"]
                        },
                        "description": { "type": "string" },
                        "suggestion": { "type": "string" }
                    }
                }
            }
        }
    })
}

pub fn web_search_parameters_schema() -> Value {
    json!({
        "type": "object",
        "required": ["query"],
        "properties": {
            "query": {
                "type": "string",
                "description": "Search query for current housing trends, subsidies, manufacturer specs, or appliance/furniture dimensions."
            },
            "max_results": {
                "type": "integer",
                "description": "Maximum number of results to return (1..=8, default 5)."
            }
        }
    })
}

pub fn web_fetch_parameters_schema() -> Value {
    json!({
        "type": "object",
        "required": ["url"],
        "properties": {
            "url": {
                "type": "string",
                "description": "Target https:// URL to fetch and extract as Markdown (public hosts only)."
            }
        }
    })
}

/// プロバイダ横断のツール定義。
#[derive(Debug, Clone)]
pub struct ToolDefinition {
    pub name: &'static str,
    pub description: &'static str,
    pub parameters: Value,
}

/// `AiToolMode` に応じて許可されたツール定義のみを返す。
pub fn tool_definitions_for_mode(mode: AiToolMode) -> Vec<ToolDefinition> {
    match mode {
        AiToolMode::DesignRouter => vec![
            ToolDefinition {
                name: "calculate_area_budget",
                description: "Stage 1: Calculate deterministic area budgets, site approach/daylight sides, and recommended building grid sizes for a new floorplan, full redesign, OR redesigning an entire unlocked floor (e.g. redesigning 2F while 1F is locked).",
                parameters: calculate_area_budget_parameters_schema(),
            },
            ToolDefinition {
                name: "propose_layout_patch",
                description: "Propose small targeted incremental patches (e.g. adding a window/door, renaming a room, minor edit on an existing floor) — do NOT use for redesigning a whole floor.",
                parameters: propose_layout_patch_parameters_schema(),
            },
            ToolDefinition {
                name: "ask_user_questions",
                description: "Ask the user structured multiple-choice questions to clarify floorplan requirements.",
                parameters: ask_user_questions_parameters_schema(),
            },
            ToolDefinition {
                name: "propose_design_brief",
                description: "Propose a human-approved update to the project DesignBrief (7-axis priority ranking, must-haves, avoid list, tradeoff summary). Use when summarizing or adjusting design priorities with the user.",
                parameters: propose_design_brief_parameters_schema(),
            },
            ToolDefinition {
                name: "propose_circulation_preferences",
                description: "Propose a human-approved update to circulation policy (separate bath/washroom allowance, strict toilet isolation) and lifestyle circulation goal templates.",
                parameters: propose_circulation_preferences_parameters_schema(),
            },
        ],
        AiToolMode::Stage2Zoning => vec![ToolDefinition {
            name: "plan_architectural_zoning",
            description: "Stage 2: Declare building zoning, entrance side, daylight side, stair core region, and floor volumes.",
            parameters: plan_architectural_zoning_parameters_schema(),
        }],
        AiToolMode::Stage3Blueprint => vec![ToolDefinition {
            name: "compile_floorplan_blueprint",
            description: "Stage 3: Submit a grid-based architectural blueprint (rooms as GridRects, stairs, doors, windows) for deterministic Rust compilation and strict validation.",
            parameters: compile_floorplan_blueprint_parameters_schema(),
        }],
        AiToolMode::IncrementalPatchOnly => vec![ToolDefinition {
            name: "propose_layout_patch",
            description: "Propose structured incremental layout patches respecting locked elements.",
            parameters: propose_layout_patch_parameters_schema(),
        }],
        AiToolMode::ReviewerReadOnly => vec![ToolDefinition {
            name: "review_floorplan",
            description: "Return a read-only structured architectural review report.",
            parameters: review_floorplan_parameters_schema(),
        }],
        AiToolMode::WebSearchOnly => Vec::new(),
        AiToolMode::DraftToolLoop => crate::draft_tool_definitions(),
    }
}

/// `LlmRequest` のツールモードおよびオプトイン Web ツールフラグに応じて許可されたツール定義を返す。
pub fn tool_definitions_for_request(request: &LlmRequest) -> Vec<ToolDefinition> {
    let mut defs = tool_definitions_for_mode(request.tool_mode);
    if request.tool_mode == AiToolMode::DesignRouter {
        if request.allow_web_search_tool {
            defs.push(ToolDefinition {
                name: "web_search",
                description: "Search the public web for up-to-date architectural trends, subsidies, manufacturer specifications, or appliance/furniture dimensions (read-only).",
                parameters: web_search_parameters_schema(),
            });
        }
        if request.allow_web_fetch_tool {
            defs.push(ToolDefinition {
                name: "web_fetch",
                description: "Fetch an https:// public web page and extract its main content/tables as Markdown (read-only, untrusted data).",
                parameters: web_fetch_parameters_schema(),
            });
        }
    }
    defs
}

/// ツール JSON エンベロープの解析失敗を `run_ai_agent` へ安全に伝える内部マーカーツール名。
pub const INVALID_TOOL_ENVELOPE_MARKER: &str = "__invalid_tool_envelope__";

const KNOWN_TOOL_NAMES: &[&str] = &[
    "ask_user_questions",
    "calculate_area_budget",
    "propose_layout_patch",
    "propose_design_brief",
    "propose_circulation_preferences",
    "plan_architectural_zoning",
    "compile_floorplan_blueprint",
    "review_floorplan",
    "web_search",
    "web_fetch",
    "get_project_context",
    "apply_draft_blueprint",
    "inspect_draft",
    "reassign_draft_cells",
    "resize_draft_room",
    "adjust_draft_opening",
    "adjust_draft_stair",
    "apply_draft_patch",
    "reset_draft",
    "submit_draft_for_approval",
];

fn extract_fenced_json_block(raw: &str) -> Option<&str> {
    let trimmed = raw.trim();
    // 単一行フェンス（改行なし）: ```json {...}``` または ```{...}```
    if !trimmed.contains('\n')
        && let Some(rest) = trimmed.strip_prefix("```")
        && let Some(inner) = rest.strip_suffix("```")
    {
        let inner_trimmed = inner.trim();
        if let Some(after_lang) = inner_trimmed
            .strip_prefix("json")
            .or_else(|| inner_trimmed.strip_prefix("JSON"))
            .or_else(|| inner_trimmed.strip_prefix("Json"))
        {
            let after_lang = after_lang.trim_start();
            if after_lang.starts_with('{') {
                return Some(after_lang);
            }
        } else if inner_trimmed.starts_with('{') {
            return Some(inner_trimmed);
        }
        return None;
    }

    // 複数フェンス混在・他言語フェンス混在を考慮し、言語タグが空または json（大文字小文字無視）の最初の閉じブロックを走査
    let mut cursor = 0;
    while let Some(rel_start) = trimmed[cursor..].find("```") {
        let open_pos = cursor + rel_start;
        let after_open = &trimmed[open_pos + 3..];
        let Some(nl) = after_open.find('\n') else {
            break;
        };
        let lang = after_open[..nl].trim();
        let body_start = open_pos + 3 + nl + 1;
        let body = &trimmed[body_start..];
        let Some(end_rel) = body.find("```") else {
            break;
        };
        if lang.is_empty() || lang.eq_ignore_ascii_case("json") {
            return Some(body[..end_rel].trim());
        }
        cursor = body_start + end_rel + 3;
    }
    None
}

/// 閉じられた JSON フェンス、または途中打ち切り（未閉鎖）の ```json / ``` フェンス直後の本文を抽出する。
fn extract_fenced_or_unclosed_json_body(raw: &str) -> Option<&str> {
    if let Some(closed) = extract_fenced_json_block(raw) {
        return Some(closed);
    }
    let trimmed = raw.trim();
    let mut cursor = 0;
    while let Some(rel_start) = trimmed[cursor..].find("```") {
        let open_pos = cursor + rel_start;
        let after_open = &trimmed[open_pos + 3..];
        let Some(nl) = after_open.find('\n') else {
            // 改行なしの途中切れ: ```json {"questions":[...
            let rest = after_open.trim();
            if let Some(after_lang) = rest
                .strip_prefix("json")
                .or_else(|| rest.strip_prefix("JSON"))
                .or_else(|| rest.strip_prefix("Json"))
            {
                let body = after_lang.trim_start();
                if body.starts_with('{') {
                    return Some(body);
                }
            } else if rest.starts_with('{') {
                return Some(rest);
            }
            break;
        };
        let lang = after_open[..nl].trim();
        let body_start = open_pos + 3 + nl + 1;
        let body = &trimmed[body_start..];
        if let Some(end_rel) = body.find("```") {
            // 閉じている非 JSON ブロックはスキップして後続を探す
            cursor = body_start + end_rel + 3;
            continue;
        }
        if lang.is_empty() || lang.eq_ignore_ascii_case("json") {
            return Some(body.trim());
        }
        break;
    }
    None
}

/// JSON 文字列リテラル外の末尾カンマ（`,}` / `,]`）のみを安全に除去する。
fn strip_trailing_commas_outside_strings(input: &str) -> String {
    let chars: Vec<char> = input.chars().collect();
    let mut out = String::with_capacity(input.len());
    let mut in_string = false;
    let mut escaped = false;
    let len = chars.len();
    for i in 0..len {
        let ch = chars[i];
        if in_string {
            out.push(ch);
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                in_string = false;
            }
            continue;
        }
        if ch == '"' {
            in_string = true;
            out.push(ch);
            continue;
        }
        if ch == ',' {
            let mut j = i + 1;
            while j < len && chars[j].is_ascii_whitespace() {
                j += 1;
            }
            if j < len && matches!(chars[j], '}' | ']') {
                continue;
            }
        }
        out.push(ch);
    }
    out
}

fn try_parse_json_object_from_text(candidate: &str) -> Result<Option<Value>, String> {
    let trimmed = candidate.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    if let Ok(val @ Value::Object(_)) = serde_json::from_str::<Value>(trimmed) {
        return Ok(Some(val));
    }
    let cleaned_full = strip_trailing_commas_outside_strings(trimmed);
    if let Ok(val @ Value::Object(_)) = serde_json::from_str::<Value>(&cleaned_full) {
        return Ok(Some(val));
    }
    let Some(first_brace) = trimmed.find('{') else {
        return Ok(None);
    };
    for (brace_idx, _) in trimmed.match_indices('{').take(32) {
        let slice = &trimmed[brace_idx..];
        if let Some(Ok(val @ Value::Object(_))) = serde_json::Deserializer::from_str(slice)
            .into_iter::<Value>()
            .next()
        {
            return Ok(Some(val));
        }
    }
    for (brace_idx, _) in cleaned_full.match_indices('{').take(32) {
        let cleaned_slice = &cleaned_full[brace_idx..];
        if let Some(Ok(val @ Value::Object(_))) = serde_json::Deserializer::from_str(cleaned_slice)
            .into_iter::<Value>()
            .next()
        {
            return Ok(Some(val));
        }
    }
    let err = serde_json::from_str::<Value>(&trimmed[first_brace..])
        .err()
        .map(|e| e.to_string())
        .unwrap_or_else(|| "invalid JSON object".to_string());
    Err(err)
}

/// テキストがツール呼び出し JSON エンベロープの意図を持つか判定する（通常会話文の誤検知を避ける）。
pub fn looks_like_tool_envelope_attempt(text: &str, tool_mode: Option<AiToolMode>) -> bool {
    let trimmed = text.trim();
    let candidate = extract_fenced_or_unclosed_json_body(trimmed).unwrap_or(trimmed);
    if !candidate.contains('{') {
        return false;
    }
    let starts_with_brace = candidate.starts_with('{');
    let has_tool_key = candidate.contains("\"tool\"");
    let has_known_tool = KNOWN_TOOL_NAMES
        .iter()
        .any(|name| candidate.contains(&format!("\"{name}\"")));
    if has_tool_key
        && (starts_with_brace
            || has_known_tool
            || candidate.contains("\"args\"")
            || candidate.contains("\"arguments\"")
            || candidate.contains("\"message\""))
    {
        return true;
    }
    if starts_with_brace
        && (candidate.contains("\"questions\"")
            || candidate.contains("\"patches\"")
            || (candidate.contains("\"desired_rooms\"") && candidate.contains("\"target_floors\""))
            || candidate.contains("\"priority_ranking\""))
    {
        return true;
    }
    if starts_with_brace
        && matches!(
            tool_mode,
            Some(
                AiToolMode::Stage2Zoning
                    | AiToolMode::Stage3Blueprint
                    | AiToolMode::ReviewerReadOnly
                    | AiToolMode::IncrementalPatchOnly
                    | AiToolMode::DraftToolLoop
            )
        )
    {
        return true;
    }
    false
}

fn build_response_excerpt(text: &str) -> String {
    let chars: Vec<char> = text.trim().chars().collect();
    if chars.len() <= 600 {
        return chars.into_iter().collect();
    }
    let head: String = chars[..300].iter().collect();
    let tail: String = chars[chars.len() - 300..].iter().collect();
    format!(
        "{head} ... [truncated {} chars] ... {tail}",
        chars.len() - 600
    )
}

fn build_invalid_envelope_response(
    err_msg: String,
    raw_text: &str,
    token_usage: TokenUsage,
) -> LlmResponse {
    let excerpt = build_response_excerpt(raw_text);
    LlmResponse {
        raw_tool_json: String::new(),
        token_usage,
        assistant_message: None,
        raw_questions_json: None,
        tool_calls: vec![LlmToolCall {
            name: INVALID_TOOL_ENVELOPE_MARKER.to_string(),
            arguments_json: json!({
                "error": err_msg,
                "excerpt": excerpt,
            })
            .to_string(),
        }],
        thinking_summary: None,
        citations: Vec::new(),
    }
}

fn build_tool_call_response(
    tool_name: &str,
    args_str: String,
    token_usage: TokenUsage,
) -> LlmResponse {
    let call = LlmToolCall {
        name: tool_name.to_string(),
        arguments_json: args_str.clone(),
    };
    LlmResponse {
        raw_tool_json: if tool_name == "propose_layout_patch" {
            args_str.clone()
        } else {
            String::new()
        },
        token_usage,
        assistant_message: None,
        raw_questions_json: (tool_name == "ask_user_questions").then_some(args_str),
        tool_calls: vec![call],
        thinking_summary: None,
        citations: Vec::new(),
    }
}

fn convert_parsed_json_to_response(
    parsed: Value,
    original_trimmed: &str,
    token_usage: TokenUsage,
    tool_mode: Option<AiToolMode>,
    depth: u8,
) -> Option<LlmResponse> {
    if let Some(tool_name) = parsed.get("tool").and_then(Value::as_str) {
        if tool_name == "message" {
            let text = parsed
                .get("text")
                .or_else(|| parsed.get("args").and_then(|a| a.get("text")))
                .and_then(Value::as_str)
                .unwrap_or(original_trimmed);
            // モデルが {"tool":"message","text":"{\"tool\":\"ask_user_questions\",...}"} と二重ラップした場合を 1 段のみ展開
            if depth == 0 && looks_like_tool_envelope_attempt(text, tool_mode) {
                return Some(parse_text_envelope_inner(text, token_usage, tool_mode, 1));
            }
            return Some(LlmResponse {
                raw_tool_json: String::new(),
                token_usage,
                assistant_message: Some(text.to_string()),
                raw_questions_json: None,
                tool_calls: Vec::new(),
                thinking_summary: None,
                citations: Vec::new(),
            });
        }
        let args_str = parsed
            .get("args")
            .or_else(|| parsed.get("arguments"))
            .map(|a| match a {
                Value::String(s) => s.clone(),
                other => other.to_string(),
            })
            .unwrap_or_default();
        return Some(build_tool_call_response(tool_name, args_str, token_usage));
    }

    let serialized = parsed.to_string();
    if parsed.get("patches").is_some() {
        return Some(build_tool_call_response(
            "propose_layout_patch",
            serialized,
            token_usage,
        ));
    }
    if parsed.get("questions").is_some() {
        return Some(build_tool_call_response(
            "ask_user_questions",
            serialized,
            token_usage,
        ));
    }
    if parsed.get("desired_rooms").is_some() && parsed.get("target_floors").is_some() {
        return Some(build_tool_call_response(
            "calculate_area_budget",
            serialized,
            token_usage,
        ));
    }
    if parsed.get("priority_ranking").is_some() {
        return Some(build_tool_call_response(
            "propose_design_brief",
            serialized,
            token_usage,
        ));
    }
    match tool_mode {
        Some(AiToolMode::Stage2Zoning) => Some(build_tool_call_response(
            "plan_architectural_zoning",
            serialized,
            token_usage,
        )),
        Some(AiToolMode::Stage3Blueprint) => Some(build_tool_call_response(
            "compile_floorplan_blueprint",
            serialized,
            token_usage,
        )),
        Some(AiToolMode::ReviewerReadOnly) => Some(build_tool_call_response(
            "review_floorplan",
            serialized,
            token_usage,
        )),
        Some(AiToolMode::IncrementalPatchOnly) => Some(build_tool_call_response(
            "propose_layout_patch",
            serialized,
            token_usage,
        )),
        _ => None,
    }
}

fn parse_text_envelope_inner(
    response_text: &str,
    token_usage: TokenUsage,
    tool_mode: Option<AiToolMode>,
    depth: u8,
) -> LlmResponse {
    let trimmed = response_text.trim();
    let candidate = extract_fenced_or_unclosed_json_body(trimmed)
        .unwrap_or_else(|| strip_markdown_json_fence(trimmed));

    match try_parse_json_object_from_text(candidate) {
        Ok(Some(parsed)) => {
            if let Some(resp) = convert_parsed_json_to_response(
                parsed,
                trimmed,
                token_usage.clone(),
                tool_mode,
                depth,
            ) {
                return resp;
            }
            if looks_like_tool_envelope_attempt(trimmed, tool_mode) {
                return build_invalid_envelope_response(
                    "JSON object did not match any allowed tool envelope schema".to_string(),
                    trimmed,
                    token_usage,
                );
            }
        }
        Ok(None) => {}
        Err(parse_err) => {
            if looks_like_tool_envelope_attempt(trimmed, tool_mode) {
                return build_invalid_envelope_response(parse_err, trimmed, token_usage);
            }
        }
    }

    LlmResponse {
        raw_tool_json: String::new(),
        token_usage,
        assistant_message: Some(trimmed.to_string()),
        raw_questions_json: None,
        tool_calls: Vec::new(),
        thinking_summary: None,
        citations: Vec::new(),
    }
}

/// テキスト JSON エンベロープ（`agy` / `cli` / テキストフォールバック用）を `LlmResponse` へ正規化する共通パーサ（`AiToolMode` 対応）。
pub fn parse_text_envelope_to_response_with_mode(
    response_text: &str,
    token_usage: TokenUsage,
    tool_mode: Option<AiToolMode>,
) -> LlmResponse {
    parse_text_envelope_inner(response_text, token_usage, tool_mode, 0)
}

/// テキスト JSON エンベロープ（`agy` / `cli` 用）を `LlmResponse` へ正規化する共通パーサ（後方互換ラッパー）。
pub fn parse_text_envelope_to_response(
    response_text: &str,
    token_usage: TokenUsage,
) -> LlmResponse {
    parse_text_envelope_to_response_with_mode(response_text, token_usage, None)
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
            ProviderKind::Antigravity => {
                if profile
                    .endpoint_url
                    .as_deref()
                    .is_some_and(|u| !u.trim().is_empty())
                {
                    return Err(AiProviderError::Other(
                        "antigravity uses official 'agy' CLI only; HTTP endpoints are disallowed"
                            .to_string(),
                    ));
                }
                let cmd = profile
                    .cli_command
                    .clone()
                    .filter(|c| !c.trim().is_empty())
                    .unwrap_or_else(|| "agy".to_string());
                Ok(Arc::new(AgyCliProvider::new(
                    profile.id.clone(),
                    cmd,
                    profile.cli_args.clone(),
                    effective_timeout_secs,
                    credentials,
                )?))
            }
            ProviderKind::OpenCode => {
                if let Some(endpoint) = profile
                    .endpoint_url
                    .clone()
                    .filter(|u| !u.trim().is_empty())
                {
                    Ok(Arc::new(OpenAiCompatibleProvider::gateway(
                        profile.id.clone(),
                        endpoint,
                        profile.secret_ref.clone(),
                        effective_timeout_secs,
                        credentials,
                    )?))
                } else {
                    let cmd = profile
                        .cli_command
                        .clone()
                        .filter(|c| !c.trim().is_empty())
                        .unwrap_or_else(|| "opencode".to_string());
                    Ok(Arc::new(CliSubprocessProvider::new(
                        profile.id.clone(),
                        cmd,
                        profile.cli_args.clone(),
                        effective_timeout_secs,
                        credentials,
                    )?))
                }
            }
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

fn push_unique_model(out: &mut Vec<String>, model: String) {
    let trimmed = model.trim();
    if !trimmed.is_empty() && !out.iter().any(|existing| existing == trimmed) {
        out.push(trimmed.to_string());
    }
}

/// 指定プロバイダ種別・エンドポイントから利用可能モデル一覧を動的取得する。
pub async fn fetch_provider_models(
    kind: ProviderKind,
    endpoint_url: Option<String>,
    api_key: Option<String>,
    timeout_secs: u64,
) -> Result<Vec<String>, AiProviderError> {
    let secrets: Vec<String> = api_key.iter().filter(|s| !s.is_empty()).cloned().collect();

    if kind == ProviderKind::Cli {
        return Ok(kind
            .recommended_models()
            .iter()
            .map(|s| (*s).to_string())
            .collect());
    }

    if kind == ProviderKind::Antigravity {
        if endpoint_url
            .as_deref()
            .is_some_and(|u| !u.trim().is_empty())
        {
            return Err(AiProviderError::Other(
                "antigravity uses official 'agy models' CLI only; HTTP endpoints are disallowed"
                    .to_string(),
            ));
        }
        return agy::fetch_agy_cli_models("agy", timeout_secs).await;
    }

    if kind == ProviderKind::OpenCode && endpoint_url.as_deref().is_none_or(|u| u.trim().is_empty())
    {
        return Ok(kind
            .recommended_models()
            .iter()
            .map(|s| (*s).to_string())
            .collect());
    }

    let raw_base = endpoint_url
        .filter(|s| !s.trim().is_empty())
        .or_else(|| kind.default_endpoint_url().map(str::to_string))
        .ok_or_else(|| AiProviderError::Other("endpoint_url is required".to_string()))?;

    let mut base_url = raw_base.trim().trim_end_matches('/').to_string();
    if kind == ProviderKind::Anthropic && base_url.eq_ignore_ascii_case("https://api.anthropic.com")
    {
        base_url = anthropic::DEFAULT_ANTHROPIC_BASE_URL.to_string();
    }

    let parsed = url::Url::parse(&base_url).map_err(|e| {
        AiProviderError::Other(sanitize_secrets(
            &format!("invalid endpoint url: {e}"),
            &secrets,
        ))
    })?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return Err(AiProviderError::NetworkBlockedForLocal);
    }

    let local_only = match kind {
        ProviderKind::LocalLlm => {
            validate_local_endpoint(&base_url)?;
            true
        }
        ProviderKind::Antigravity | ProviderKind::OpenCode => {
            if parsed.scheme() == "http" {
                validate_local_endpoint(&base_url)?;
                true
            } else {
                is_loopback_url(&parsed)
            }
        }
        _ => is_loopback_url(&parsed),
    };

    let client = build_http_client(timeout_secs.clamp(1, 60), local_only)?;

    match kind {
        ProviderKind::Gemini => {
            let url = format!("{base_url}/v1beta/models");
            let mut req = client.get(&url);
            if let Some(ref key) = api_key
                && !key.is_empty()
            {
                req = req.header("x-goog-api-key", key);
            }
            let resp = req
                .send()
                .await
                .map_err(|e| map_reqwest_error(e, &secrets, local_only))?;
            let status = resp.status();
            let body = resp
                .text()
                .await
                .map_err(|e| map_reqwest_error(e, &secrets, local_only))?;
            if !status.is_success() {
                return Err(map_http_status_error(status, &body, &secrets));
            }
            let parsed_body: Value = serde_json::from_str(&body).map_err(|e| {
                AiProviderError::Other(sanitize_secrets(
                    &format!("failed to parse Gemini models JSON: {e}"),
                    &secrets,
                ))
            })?;
            let mut models = Vec::new();
            if let Some(arr) = parsed_body.get("models").and_then(|v| v.as_array()) {
                for item in arr {
                    if let Some(name) = item.get("name").and_then(|v| v.as_str()) {
                        let cleaned = name.strip_prefix("models/").unwrap_or(name);
                        push_unique_model(&mut models, cleaned.to_string());
                    }
                }
            }
            Ok(models)
        }
        ProviderKind::Anthropic => {
            let url = format!("{base_url}/models");
            let mut req = client
                .get(&url)
                .header("anthropic-version", anthropic::ANTHROPIC_VERSION);
            if let Some(ref key) = api_key
                && !key.is_empty()
            {
                req = req.header("x-api-key", key);
            }
            let resp = req
                .send()
                .await
                .map_err(|e| map_reqwest_error(e, &secrets, local_only))?;
            let status = resp.status();
            let body = resp
                .text()
                .await
                .map_err(|e| map_reqwest_error(e, &secrets, local_only))?;
            if !status.is_success() {
                return Err(map_http_status_error(status, &body, &secrets));
            }
            let parsed_body: Value = serde_json::from_str(&body).map_err(|e| {
                AiProviderError::Other(sanitize_secrets(
                    &format!("failed to parse Anthropic models JSON: {e}"),
                    &secrets,
                ))
            })?;
            let mut models = Vec::new();
            if let Some(arr) = parsed_body.get("data").and_then(|v| v.as_array()) {
                for item in arr {
                    if let Some(id) = item.get("id").and_then(|v| v.as_str()) {
                        push_unique_model(&mut models, id.to_string());
                    }
                }
            }
            Ok(models)
        }
        ProviderKind::LocalLlm => {
            let models_url = format!("{base_url}/models");
            let mut req = client.get(&models_url);
            if let Some(ref key) = api_key
                && !key.is_empty()
            {
                req = req.bearer_auth(key);
            }
            let first_attempt = req.send().await;
            let mut first_err: Option<AiProviderError> = None;
            if let Ok(resp) = first_attempt {
                let status = resp.status();
                let body = resp
                    .text()
                    .await
                    .map_err(|e| map_reqwest_error(e, &secrets, local_only))?;
                if status.is_success() {
                    if let Ok(val) = serde_json::from_str::<Value>(&body) {
                        let mut models = Vec::new();
                        if let Some(arr) = val.get("data").and_then(|v| v.as_array()) {
                            for item in arr {
                                if let Some(id) = item.get("id").and_then(|v| v.as_str()) {
                                    push_unique_model(&mut models, id.to_string());
                                }
                            }
                        }
                        if !models.is_empty() {
                            return Ok(models);
                        }
                    }
                } else {
                    first_err = Some(map_http_status_error(status, &body, &secrets));
                }
            } else if let Err(e) = first_attempt {
                first_err = Some(map_reqwest_error(e, &secrets, local_only));
            }

            // Ollama /api/tags フォールバック
            let root = base_url.strip_suffix("/v1").unwrap_or(&base_url);
            let tags_url = format!("{root}/api/tags");
            let tags_resp = client.get(&tags_url).send().await;
            match tags_resp {
                Ok(resp) => {
                    let status = resp.status();
                    let body = resp
                        .text()
                        .await
                        .map_err(|e| map_reqwest_error(e, &secrets, local_only))?;
                    if !status.is_success() {
                        return Err(first_err
                            .unwrap_or_else(|| map_http_status_error(status, &body, &secrets)));
                    }
                    let val: Value = serde_json::from_str(&body).map_err(|e| {
                        AiProviderError::Other(sanitize_secrets(
                            &format!("failed to parse Ollama tags JSON: {e}"),
                            &secrets,
                        ))
                    })?;
                    let mut models = Vec::new();
                    if let Some(arr) = val.get("models").and_then(|v| v.as_array()) {
                        for item in arr {
                            if let Some(name) = item.get("name").and_then(|v| v.as_str()) {
                                push_unique_model(&mut models, name.to_string());
                            }
                        }
                    }
                    Ok(models)
                }
                Err(e) => {
                    Err(first_err.unwrap_or_else(|| map_reqwest_error(e, &secrets, local_only)))
                }
            }
        }
        ProviderKind::OpenAi
        | ProviderKind::OpenRouter
        | ProviderKind::Antigravity
        | ProviderKind::OpenCode => {
            let url = format!("{base_url}/models");
            let mut req = client.get(&url);
            if let Some(ref key) = api_key
                && !key.is_empty()
            {
                req = req.bearer_auth(key);
            }
            let resp = req
                .send()
                .await
                .map_err(|e| map_reqwest_error(e, &secrets, local_only))?;
            let status = resp.status();
            let body = resp
                .text()
                .await
                .map_err(|e| map_reqwest_error(e, &secrets, local_only))?;
            if !status.is_success() {
                return Err(map_http_status_error(status, &body, &secrets));
            }
            let parsed_body: Value = serde_json::from_str(&body).map_err(|e| {
                AiProviderError::Other(sanitize_secrets(
                    &format!("failed to parse OpenAI-compatible models JSON: {e}"),
                    &secrets,
                ))
            })?;
            let mut models = Vec::new();
            if let Some(arr) = parsed_body.get("data").and_then(|v| v.as_array()) {
                for item in arr {
                    if let Some(id) = item.get("id").and_then(|v| v.as_str()) {
                        push_unique_model(&mut models, id.to_string());
                    }
                }
            }
            Ok(models)
        }
        ProviderKind::Cli => unreachable!(),
    }
}
