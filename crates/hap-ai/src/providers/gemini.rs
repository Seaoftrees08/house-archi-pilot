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

pub const DEFAULT_GEMINI_BASE_URL: &str = "https://generativelanguage.googleapis.com";

pub struct GeminiProvider {
    provider_id: String,
    base_url: String,
    secret_ref: Option<SecretRef>,
    credentials: Arc<dyn CredentialStore>,
    client: reqwest::Client,
}

impl GeminiProvider {
    pub fn new(
        provider_id: impl Into<String>,
        endpoint_url: Option<String>,
        secret_ref: Option<SecretRef>,
        timeout_secs: u64,
        credentials: Arc<dyn CredentialStore>,
    ) -> Result<Self, AiProviderError> {
        let base_url = endpoint_url
            .unwrap_or_else(|| DEFAULT_GEMINI_BASE_URL.to_string())
            .trim_end_matches('/')
            .to_string();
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

fn validate_gemini_model_name(model_name: &str) -> Result<(), AiProviderError> {
    let trimmed = model_name.trim();
    if trimmed.is_empty()
        || trimmed != model_name
        || model_name.contains("..")
        || model_name
            .chars()
            .any(|c| c.is_whitespace() || c.is_control() || matches!(c, '/' | '\\' | '?' | '#'))
    {
        return Err(AiProviderError::Other(
            "invalid Gemini model_name".to_string(),
        ));
    }
    Ok(())
}

fn uses_gemini_thinking_level(model_name: &str) -> bool {
    let lower = model_name.to_ascii_lowercase();
    !(lower.starts_with("gemini-1.") || lower.starts_with("gemini-2."))
}

fn build_gemini_thinking_config(model_name: &str, effort: ThinkingEffort) -> Value {
    if uses_gemini_thinking_level(model_name) {
        let level = match effort {
            ThinkingEffort::Low => "low",
            ThinkingEffort::Medium => "medium",
            ThinkingEffort::High => "high",
            ThinkingEffort::ExtraHigh => "xhigh",
        };
        json!({
            "thinkingLevel": level,
            "includeThoughts": true
        })
    } else {
        let budget: u64 = match effort {
            ThinkingEffort::Low => 1024,
            ThinkingEffort::Medium => 4096,
            ThinkingEffort::High => 12288,
            ThinkingEffort::ExtraHigh => 24576,
        };
        json!({
            "thinkingBudget": budget,
            "includeThoughts": true
        })
    }
}

#[async_trait]
impl LlmProvider for GeminiProvider {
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
        validate_gemini_model_name(&request.model_name)?;
        let mut secrets = self.credentials.all_secret_values();
        let api_key = resolve_api_key(
            self.credentials.as_ref(),
            self.secret_ref.as_ref(),
            &self.provider_id,
        )?;
        if !secrets.contains(&api_key) {
            secrets.push(api_key.clone());
        }

        // API キーは必ず x-goog-api-key ヘッダで送信し、URL クエリ ?key= への埋め込みを禁止する
        let url = format!(
            "{}/v1beta/models/{}:generateContent",
            self.base_url, request.model_name
        );

        let turns =
            normalize_turns_with_user(&request.conversation_history, format_user_payload(&request));
        let last_idx = turns.len().saturating_sub(1);
        let contents: Vec<Value> = turns
            .into_iter()
            .enumerate()
            .map(|(idx, t)| {
                let mut parts = vec![json!({ "text": t.content })];
                if idx == last_idx && t.role != "assistant" && !request.image_attachments.is_empty()
                {
                    for att in &request.image_attachments {
                        if let Some(label) = &att.label
                            && !label.is_empty()
                        {
                            parts.push(json!({ "text": label }));
                        }
                        parts.push(json!({
                            "inlineData": {
                                "mimeType": att.mime_type,
                                "data": att.data_base64
                            }
                        }));
                    }
                }
                json!({
                    "role": if t.role == "assistant" { "model" } else { "user" },
                    "parts": parts
                })
            })
            .collect();

        let thinking_config =
            build_gemini_thinking_config(&request.model_name, request.thinking_effort);
        let use_native_search =
            request.tool_mode == AiToolMode::WebSearchOnly && request.enable_native_web_search;
        let fn_decls: Vec<Value> = if use_native_search {
            Vec::new()
        } else {
            tool_definitions_for_request(&request)
                .into_iter()
                .map(|t| {
                    json!({
                        "name": t.name,
                        "description": t.description,
                        "parameters": t.parameters
                    })
                })
                .collect()
        };
        let mut payload = json!({
            "systemInstruction": {
                "parts": [
                    { "text": request.system_instruction }
                ]
            },
            "contents": contents,
            "generationConfig": {
                "thinkingConfig": thinking_config
            }
        });
        if use_native_search {
            if let Some(obj) = payload.as_object_mut() {
                obj.insert("tools".to_string(), json!([{ "google_search": {} }]));
            }
        } else if !fn_decls.is_empty()
            && let Some(obj) = payload.as_object_mut()
        {
            obj.insert(
                "tools".to_string(),
                json!([{ "functionDeclarations": fn_decls }]),
            );
            obj.insert(
                "toolConfig".to_string(),
                json!({ "functionCallingConfig": { "mode": "AUTO" } }),
            );
        }

        let resp = self
            .client
            .post(&url)
            .header("x-goog-api-key", &api_key)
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
            && uses_gemini_thinking_level(&request.model_name)
            && request.thinking_effort == ThinkingEffort::ExtraHigh
            && (body_text.contains("thinkingLevel")
                || body_text.contains("xhigh")
                || body_text.contains("XHIGH"))
        {
            if let Some(level) =
                payload.pointer_mut("/generationConfig/thinkingConfig/thinkingLevel")
            {
                *level = json!("high");
            }
            let retry_resp = self
                .client
                .post(&url)
                .header("x-goog-api-key", &api_key)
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

        if status.as_u16() == 400
            && (body_text.contains("thinkingConfig")
                || body_text.contains("thinkingBudget")
                || body_text.contains("thinkingLevel")
                || body_text.contains("includeThoughts"))
            && let Some(obj) = payload.as_object_mut()
        {
            obj.remove("generationConfig");
            let retry_resp = self
                .client
                .post(&url)
                .header("x-goog-api-key", &api_key)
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
            .map_err(|e| AiProviderError::Other(format!("invalid Gemini response JSON: {e}")))?;

        let parts = parsed
            .pointer("/candidates/0/content/parts")
            .and_then(Value::as_array)
            .ok_or_else(|| {
                AiProviderError::Other("missing Gemini candidates[0].content.parts".to_string())
            })?;

        let mut raw_tool_json = None;
        let mut raw_questions_json = None;
        let mut tool_calls = Vec::new();
        let mut text_parts = Vec::new();
        let mut thinking_parts = Vec::new();
        for part in parts {
            if part.get("thought").and_then(Value::as_bool) == Some(true) {
                if let Some(t) = part.get("text").and_then(Value::as_str)
                    && !t.trim().is_empty()
                {
                    thinking_parts.push(t.trim().to_string());
                }
                continue;
            }
            if let Some(args) = part.pointer("/functionCall/args") {
                let name = part
                    .pointer("/functionCall/name")
                    .and_then(Value::as_str)
                    .unwrap_or("propose_layout_patch");
                let args_str = args.to_string();
                tool_calls.push(LlmToolCall {
                    name: name.to_string(),
                    arguments_json: args_str.clone(),
                });
                if name == "ask_user_questions" && raw_questions_json.is_none() {
                    raw_questions_json = Some(args_str);
                } else if name == "propose_layout_patch" && raw_tool_json.is_none() {
                    raw_tool_json = Some(args_str);
                }
                continue;
            }
            if let Some(text) = part.get("text").and_then(Value::as_str) {
                text_parts.push(text.to_string());
            }
        }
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
                "Gemini response contained no functionCall or text part".to_string(),
            ));
        };

        let mut citations = Vec::new();
        if let Some(chunks) = parsed
            .pointer("/candidates/0/groundingMetadata/groundingChunks")
            .and_then(Value::as_array)
        {
            for ch in chunks {
                if let Some(uri) = ch.pointer("/web/uri").and_then(Value::as_str) {
                    let title = ch
                        .pointer("/web/title")
                        .and_then(Value::as_str)
                        .unwrap_or(uri);
                    citations.push(WebCitation {
                        title: sanitize_secrets(title, &secrets),
                        url: sanitize_secrets(uri, &secrets),
                        snippet: None,
                    });
                }
            }
            clamp_web_citations(&mut citations);
        }

        let input_tokens = parsed
            .pointer("/usageMetadata/promptTokenCount")
            .and_then(Value::as_u64)
            .unwrap_or(0);
        let output_tokens = parsed
            .pointer("/usageMetadata/candidatesTokenCount")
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uses_thinking_level_for_gemini_3_4_and_helium() {
        assert!(!uses_gemini_thinking_level("gemini-2.5-flash"));
        assert!(!uses_gemini_thinking_level("gemini-2.5-pro"));
        assert!(!uses_gemini_thinking_level("gemini-1.5-pro"));
        assert!(uses_gemini_thinking_level("gemini-4-hydrogen"));
        assert!(uses_gemini_thinking_level("gemini-3-flash-preview"));
        assert!(uses_gemini_thinking_level("gemini-helium"));
    }

    #[test]
    fn build_thinking_config_selects_level_or_budget() {
        assert_eq!(
            build_gemini_thinking_config("gemini-2.5-pro", ThinkingEffort::Medium),
            json!({ "thinkingBudget": 4096, "includeThoughts": true })
        );
        for (effort, expected) in [
            (ThinkingEffort::Low, "low"),
            (ThinkingEffort::Medium, "medium"),
            (ThinkingEffort::High, "high"),
            (ThinkingEffort::ExtraHigh, "xhigh"),
        ] {
            assert_eq!(
                build_gemini_thinking_config("gemini-4-hydrogen", effort),
                json!({
                    "thinkingLevel": expected,
                    "includeThoughts": true
                })
            );
        }
    }
}
