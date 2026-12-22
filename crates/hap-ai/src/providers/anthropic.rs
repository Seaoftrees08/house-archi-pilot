use std::sync::Arc;

use async_trait::async_trait;
use serde_json::{Value, json};

use crate::providers::{
    build_http_client, format_user_payload, map_http_status_error, map_reqwest_error,
    normalize_turns_with_user, resolve_api_key, tool_definitions_for_mode,
};
use crate::{
    AiProviderError, CredentialStore, LlmProvider, LlmRequest, LlmResponse, LlmToolCall, SecretRef,
    ThinkingEffort, TokenUsage, sanitize_secrets,
};

pub const DEFAULT_ANTHROPIC_BASE_URL: &str = "https://api.anthropic.com/v1";
pub const ANTHROPIC_VERSION: &str = "2023-06-01";

pub struct AnthropicProvider {
    provider_id: String,
    base_url: String,
    secret_ref: Option<SecretRef>,
    credentials: Arc<dyn CredentialStore>,
    client: reqwest::Client,
}

impl AnthropicProvider {
    pub fn new(
        provider_id: impl Into<String>,
        endpoint_url: Option<String>,
        secret_ref: Option<SecretRef>,
        timeout_secs: u64,
        credentials: Arc<dyn CredentialStore>,
    ) -> Result<Self, AiProviderError> {
        let raw = endpoint_url
            .unwrap_or_else(|| DEFAULT_ANTHROPIC_BASE_URL.to_string())
            .trim_end_matches('/')
            .to_string();
        let base_url = if raw.eq_ignore_ascii_case("https://api.anthropic.com") {
            DEFAULT_ANTHROPIC_BASE_URL.to_string()
        } else {
            raw
        };
        let client = build_http_client(timeout_secs, false)?;
        Ok(Self {
            provider_id: provider_id.into(),
            base_url,
            secret_ref,
            credentials,
            client,
        })
    }
}

#[async_trait]
impl LlmProvider for AnthropicProvider {
    fn provider_id(&self) -> &str {
        &self.provider_id
    }

    async fn generate(&self, request: LlmRequest) -> Result<LlmResponse, AiProviderError> {
        let mut secrets = self.credentials.all_secret_values();
        let api_key = resolve_api_key(
            self.credentials.as_ref(),
            self.secret_ref.as_ref(),
            &self.provider_id,
        )?;
        if !secrets.contains(&api_key) {
            secrets.push(api_key.clone());
        }

        let url = format!("{}/messages", self.base_url);
        let messages: Vec<Value> =
            normalize_turns_with_user(&request.conversation_history, format_user_payload(&request))
                .into_iter()
                .map(|t| {
                    json!({
                        "role": t.role,
                        "content": t.content
                    })
                })
                .collect();

        let budget_tokens: u64 = match request.thinking_effort {
            ThinkingEffort::Low => 1024,
            ThinkingEffort::Medium => 4096,
            ThinkingEffort::High => 10240,
            ThinkingEffort::ExtraHigh => 20480,
        };
        let tools: Vec<Value> = tool_definitions_for_mode(request.tool_mode)
            .into_iter()
            .map(|t| {
                json!({
                    "name": t.name,
                    "description": t.description,
                    "input_schema": t.parameters
                })
            })
            .collect();
        let mut payload = json!({
            "model": request.model_name,
            "max_tokens": budget_tokens + 4096,
            "thinking": {
                "type": "enabled",
                "budget_tokens": budget_tokens
            },
            "system": request.system_instruction,
            "messages": messages,
            "tools": tools,
            "tool_choice": {
                "type": "auto"
            }
        });

        let resp = self
            .client
            .post(&url)
            .header("x-api-key", &api_key)
            .header("anthropic-version", ANTHROPIC_VERSION)
            .json(&payload)
            .send()
            .await
            .map_err(|e| map_reqwest_error(e, &secrets, false))?;

        let mut status = resp.status();
        let mut body_text = resp
            .text()
            .await
            .map_err(|e| map_reqwest_error(e, &secrets, false))?;

        if status.as_u16() == 400
            && body_text.contains("thinking")
            && let Some(obj) = payload.as_object_mut()
        {
            obj.remove("thinking");
            obj.insert("max_tokens".to_string(), json!(4096));
            let retry_resp = self
                .client
                .post(&url)
                .header("x-api-key", &api_key)
                .header("anthropic-version", ANTHROPIC_VERSION)
                .json(&payload)
                .send()
                .await
                .map_err(|e| map_reqwest_error(e, &secrets, false))?;
            status = retry_resp.status();
            body_text = retry_resp
                .text()
                .await
                .map_err(|e| map_reqwest_error(e, &secrets, false))?;
        }

        if !status.is_success() {
            return Err(map_http_status_error(status, &body_text, &secrets));
        }

        let parsed: Value = serde_json::from_str(&body_text)
            .map_err(|e| AiProviderError::Other(format!("invalid Anthropic response JSON: {e}")))?;

        let content = parsed
            .get("content")
            .and_then(Value::as_array)
            .ok_or_else(|| AiProviderError::Other("missing Anthropic content array".to_string()))?;

        let mut raw_tool_json = None;
        let mut raw_questions_json = None;
        let mut raw_plan_json = None;
        let mut tool_calls = Vec::new();
        let mut text_parts = Vec::new();
        let mut thinking_parts = Vec::new();
        for block in content {
            match block.get("type").and_then(Value::as_str) {
                Some("thinking") => {
                    if let Some(t) = block.get("thinking").and_then(Value::as_str)
                        && !t.trim().is_empty()
                    {
                        thinking_parts.push(t.trim().to_string());
                    }
                }
                Some("tool_use") => {
                    if let Some(input) = block.get("input")
                        && let Some(name) = block.get("name").and_then(Value::as_str)
                    {
                        let args_str = input.to_string();
                        tool_calls.push(LlmToolCall {
                            name: name.to_string(),
                            arguments_json: args_str.clone(),
                        });
                        if name == "propose_layout_patch" && raw_tool_json.is_none() {
                            raw_tool_json = Some(args_str);
                        } else if name == "ask_user_questions" && raw_questions_json.is_none() {
                            raw_questions_json = Some(args_str);
                        } else if name == "plan_layout_steps" && raw_plan_json.is_none() {
                            raw_plan_json = Some(args_str);
                        }
                    }
                }
                Some("text") => {
                    if let Some(txt) = block.get("text").and_then(Value::as_str) {
                        text_parts.push(txt.to_string());
                    }
                }
                _ => {}
            }
        }
        let thinking_summary = if thinking_parts.is_empty() {
            None
        } else {
            Some(sanitize_secrets(&thinking_parts.join("\n"), &secrets))
        };
        let (raw_tool_json, assistant_message, raw_questions_json, raw_plan_json) =
            if !tool_calls.is_empty() {
                (
                    raw_tool_json.unwrap_or_default(),
                    if text_parts.is_empty() {
                        None
                    } else {
                        Some(text_parts.join("\n"))
                    },
                    raw_questions_json,
                    raw_plan_json,
                )
            } else if !text_parts.is_empty() {
                (String::new(), Some(text_parts.join("\n")), None, None)
            } else {
                return Err(AiProviderError::Other(
                    "Anthropic response missing tool_use and text".to_string(),
                ));
            };

        let input_tokens = parsed
            .pointer("/usage/input_tokens")
            .and_then(Value::as_u64)
            .unwrap_or(0);
        let output_tokens = parsed
            .pointer("/usage/output_tokens")
            .and_then(Value::as_u64)
            .unwrap_or(0);

        Ok(LlmResponse {
            raw_tool_json,
            token_usage: TokenUsage {
                input_tokens,
                output_tokens,
            },
            assistant_message,
            raw_questions_json,
            raw_plan_json,
            tool_calls,
            thinking_summary,
        })
    }
}
