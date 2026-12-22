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

#[async_trait]
impl LlmProvider for GeminiProvider {
    fn provider_id(&self) -> &str {
        &self.provider_id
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

        let contents: Vec<Value> =
            normalize_turns_with_user(&request.conversation_history, format_user_payload(&request))
                .into_iter()
                .map(|t| {
                    json!({
                        "role": if t.role == "assistant" { "model" } else { "user" },
                        "parts": [{ "text": t.content }]
                    })
                })
                .collect();

        let thinking_budget: u64 = match request.thinking_effort {
            ThinkingEffort::Low => 1024,
            ThinkingEffort::Medium => 4096,
            ThinkingEffort::High => 12288,
            ThinkingEffort::ExtraHigh => 24576,
        };
        let fn_decls: Vec<Value> = tool_definitions_for_mode(request.tool_mode)
            .into_iter()
            .map(|t| {
                json!({
                    "name": t.name,
                    "description": t.description,
                    "parameters": t.parameters
                })
            })
            .collect();
        let mut payload = json!({
            "systemInstruction": {
                "parts": [
                    { "text": request.system_instruction }
                ]
            },
            "contents": contents,
            "generationConfig": {
                "thinkingConfig": {
                    "thinkingBudget": thinking_budget
                }
            },
            "tools": [
                {
                    "functionDeclarations": fn_decls
                }
            ],
            "toolConfig": {
                "functionCallingConfig": {
                    "mode": "AUTO"
                }
            }
        });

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
            && (body_text.contains("thinkingConfig") || body_text.contains("thinkingBudget"))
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
        let mut raw_plan_json = None;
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
                } else if name == "plan_layout_steps" && raw_plan_json.is_none() {
                    raw_plan_json = Some(args_str);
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
                let joined = text_parts.join("\n");
                let trimmed = crate::strip_markdown_json_fence(&joined);
                if trimmed.starts_with('{') && trimmed.contains("\"patches\"") {
                    (trimmed.to_string(), None, None, None)
                } else {
                    (String::new(), Some(joined), None, None)
                }
            } else {
                return Err(AiProviderError::Other(
                    "Gemini response contained no functionCall or text part".to_string(),
                ));
            };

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
            raw_plan_json,
            tool_calls,
            thinking_summary,
        })
    }
}
