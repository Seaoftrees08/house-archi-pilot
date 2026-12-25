use std::sync::Arc;

use async_trait::async_trait;
use serde_json::{Value, json};

use crate::providers::{
    build_http_client, format_user_payload, map_http_status_error, map_reqwest_error,
    normalize_turns_with_user, resolve_api_key, tool_definitions_for_request,
};
use crate::{
    AiProviderError, AiToolMode, CredentialStore, LlmProvider, LlmRequest, LlmResponse,
    LlmToolCall, SecretRef, ThinkingEffort, TokenUsage, sanitize_secrets,
};
use hap_model::{WebCitation, clamp_web_citations};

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

    fn supports_native_web_search(&self) -> bool {
        true
    }

    fn supports_image_attachments(&self) -> bool {
        true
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
        let turns =
            normalize_turns_with_user(&request.conversation_history, format_user_payload(&request));
        let last_idx = turns.len().saturating_sub(1);
        let messages: Vec<Value> = turns
            .into_iter()
            .enumerate()
            .map(|(idx, t)| {
                if idx == last_idx && t.role == "user" && !request.image_attachments.is_empty() {
                    let mut blocks = vec![json!({
                        "type": "text",
                        "text": t.content
                    })];
                    for att in &request.image_attachments {
                        if let Some(label) = &att.label
                            && !label.is_empty()
                        {
                            blocks.push(json!({
                                "type": "text",
                                "text": label
                            }));
                        }
                        blocks.push(json!({
                            "type": "image",
                            "source": {
                                "type": "base64",
                                "media_type": att.mime_type,
                                "data": att.data_base64
                            }
                        }));
                    }
                    json!({
                        "role": t.role,
                        "content": blocks
                    })
                } else {
                    json!({
                        "role": t.role,
                        "content": t.content
                    })
                }
            })
            .collect();

        let budget_tokens: u64 = match request.thinking_effort {
            ThinkingEffort::Low => 1024,
            ThinkingEffort::Medium => 4096,
            ThinkingEffort::High => 10240,
            ThinkingEffort::ExtraHigh => 20480,
        };
        let use_native_search =
            request.tool_mode == AiToolMode::WebSearchOnly && request.enable_native_web_search;
        let tools: Vec<Value> = if use_native_search {
            vec![json!({
                "type": "web_search_20250305",
                "name": "web_search",
                "max_uses": 3
            })]
        } else {
            tool_definitions_for_request(&request)
                .into_iter()
                .map(|t| {
                    json!({
                        "name": t.name,
                        "description": t.description,
                        "input_schema": t.parameters
                    })
                })
                .collect()
        };
        let mut payload = json!({
            "model": request.model_name,
            "max_tokens": budget_tokens + 4096,
            "thinking": {
                "type": "enabled",
                "budget_tokens": budget_tokens
            },
            "system": request.system_instruction,
            "messages": messages
        });
        if !tools.is_empty()
            && let Some(obj) = payload.as_object_mut()
        {
            obj.insert("tools".to_string(), json!(tools));
            if !use_native_search {
                obj.insert("tool_choice".to_string(), json!({ "type": "auto" }));
            }
        }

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
        let mut tool_calls = Vec::new();
        let mut text_parts = Vec::new();
        let mut thinking_parts = Vec::new();
        let mut citations = Vec::new();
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
                        }
                    }
                }
                Some("web_search_tool_result") => {
                    if let Some(arr) = block.get("content").and_then(Value::as_array) {
                        for item in arr {
                            if let Some(url) = item.get("url").and_then(Value::as_str) {
                                let title =
                                    item.get("title").and_then(Value::as_str).unwrap_or(url);
                                citations.push(WebCitation {
                                    title: sanitize_secrets(title, &secrets),
                                    url: sanitize_secrets(url, &secrets),
                                    snippet: None,
                                });
                            }
                        }
                    }
                }
                Some("text") => {
                    if let Some(txt) = block.get("text").and_then(Value::as_str) {
                        text_parts.push(txt.to_string());
                    }
                    if let Some(arr) = block.get("citations").and_then(Value::as_array) {
                        for c in arr {
                            if let Some(url) = c.get("url").and_then(Value::as_str) {
                                let title = c.get("title").and_then(Value::as_str).unwrap_or(url);
                                let snippet = c
                                    .get("cited_text")
                                    .and_then(Value::as_str)
                                    .map(|s| sanitize_secrets(s, &secrets));
                                citations.push(WebCitation {
                                    title: sanitize_secrets(title, &secrets),
                                    url: sanitize_secrets(url, &secrets),
                                    snippet,
                                });
                            }
                        }
                    }
                }
                _ => {}
            }
        }
        clamp_web_citations(&mut citations);
        let thinking_summary = if thinking_parts.is_empty() {
            None
        } else {
            Some(sanitize_secrets(&thinking_parts.join("\n"), &secrets))
        };
        let (raw_tool_json, assistant_message, raw_questions_json) = if !tool_calls.is_empty() {
            (
                raw_tool_json.unwrap_or_default(),
                if text_parts.is_empty() {
                    None
                } else {
                    Some(text_parts.join("\n"))
                },
                raw_questions_json,
            )
        } else if !text_parts.is_empty() {
            let joined = text_parts.join("\n");
            let fallback = crate::providers::parse_text_envelope_to_response_with_mode(
                &joined,
                TokenUsage::default(),
                Some(request.tool_mode),
            );
            tool_calls = fallback.tool_calls;
            (
                fallback.raw_tool_json,
                fallback.assistant_message,
                fallback.raw_questions_json,
            )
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
            tool_calls,
            thinking_summary,
            citations,
        })
    }
}
