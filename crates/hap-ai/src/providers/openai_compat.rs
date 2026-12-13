use std::sync::Arc;

use async_trait::async_trait;
use serde_json::{Value, json};

use crate::providers::{
    ask_user_questions_parameters_schema, build_http_client, format_user_payload,
    map_http_status_error, map_reqwest_error, plan_layout_steps_parameters_schema,
    propose_layout_patch_parameters_schema, resolve_api_key, validate_local_endpoint,
};
use crate::{
    AiProviderError, CredentialStore, LlmProvider, LlmRequest, LlmResponse, SecretRef,
    ThinkingEffort, TokenUsage,
};

pub const DEFAULT_OPENAI_BASE_URL: &str = "https://api.openai.com/v1";
pub const DEFAULT_OPENROUTER_BASE_URL: &str = "https://openrouter.ai/api/v1";

pub struct OpenAiCompatibleProvider {
    provider_id: String,
    base_url: String,
    local: bool,
    secret_ref: Option<SecretRef>,
    credentials: Arc<dyn CredentialStore>,
    client: reqwest::Client,
}

impl OpenAiCompatibleProvider {
    pub fn openai(
        provider_id: impl Into<String>,
        endpoint_url: Option<String>,
        secret_ref: Option<SecretRef>,
        timeout_secs: u64,
        credentials: Arc<dyn CredentialStore>,
    ) -> Result<Self, AiProviderError> {
        let base_url = endpoint_url
            .unwrap_or_else(|| DEFAULT_OPENAI_BASE_URL.to_string())
            .trim_end_matches('/')
            .to_string();
        let client = build_http_client(timeout_secs, false)?;
        Ok(Self {
            provider_id: provider_id.into(),
            base_url,
            local: false,
            secret_ref,
            credentials,
            client,
        })
    }

    pub fn openrouter(
        provider_id: impl Into<String>,
        endpoint_url: Option<String>,
        secret_ref: Option<SecretRef>,
        timeout_secs: u64,
        credentials: Arc<dyn CredentialStore>,
    ) -> Result<Self, AiProviderError> {
        let base_url = endpoint_url
            .unwrap_or_else(|| DEFAULT_OPENROUTER_BASE_URL.to_string())
            .trim_end_matches('/')
            .to_string();
        let client = build_http_client(timeout_secs, false)?;
        Ok(Self {
            provider_id: provider_id.into(),
            base_url,
            local: false,
            secret_ref,
            credentials,
            client,
        })
    }

    pub fn local(
        provider_id: impl Into<String>,
        endpoint_url: String,
        secret_ref: Option<SecretRef>,
        timeout_secs: u64,
        credentials: Arc<dyn CredentialStore>,
    ) -> Result<Self, AiProviderError> {
        let validated = validate_local_endpoint(&endpoint_url)?;
        let base_url = validated.as_str().trim_end_matches('/').to_string();
        let client = build_http_client(timeout_secs, true)?;
        Ok(Self {
            provider_id: provider_id.into(),
            base_url,
            local: true,
            secret_ref,
            credentials,
            client,
        })
    }

    /// Antigravity / OpenCode 互換ゲートウェイ向けコンストラクタ（http はループバック限定、https はリモート許可）。
    pub fn gateway(
        provider_id: impl Into<String>,
        endpoint_url: String,
        secret_ref: Option<SecretRef>,
        timeout_secs: u64,
        credentials: Arc<dyn CredentialStore>,
    ) -> Result<Self, AiProviderError> {
        let parsed = url::Url::parse(&endpoint_url)
            .map_err(|e| AiProviderError::Other(format!("invalid endpoint url: {e}")))?;
        let is_local = match parsed.scheme() {
            "http" => {
                validate_local_endpoint(&endpoint_url)?;
                true
            }
            "https" => super::is_loopback_url(&parsed),
            _ => return Err(AiProviderError::NetworkBlockedForLocal),
        };
        let base_url = parsed.as_str().trim_end_matches('/').to_string();
        let client = build_http_client(timeout_secs, is_local)?;
        Ok(Self {
            provider_id: provider_id.into(),
            base_url,
            local: is_local,
            secret_ref,
            credentials,
            client,
        })
    }
}

#[async_trait]
impl LlmProvider for OpenAiCompatibleProvider {
    fn provider_id(&self) -> &str {
        &self.provider_id
    }

    fn is_local(&self) -> bool {
        self.local
    }

    async fn generate(&self, request: LlmRequest) -> Result<LlmResponse, AiProviderError> {
        // 2段階検証: 送信直前にもローカル限定を強制
        if self.local {
            validate_local_endpoint(&self.base_url)?;
        }

        let mut secrets = self.credentials.all_secret_values();
        let api_key = if self.local {
            self.secret_ref
                .as_ref()
                .and_then(|sr| self.credentials.resolve_secret(sr))
        } else {
            Some(resolve_api_key(
                self.credentials.as_ref(),
                self.secret_ref.as_ref(),
                &self.provider_id,
            )?)
        };
        if let Some(ref key) = api_key
            && !secrets.contains(key)
        {
            secrets.push(key.clone());
        }

        let url = format!("{}/chat/completions", self.base_url);
        let mut messages = vec![json!({
            "role": "system",
            "content": request.system_instruction
        })];
        for turn in &request.conversation_history {
            messages.push(json!({
                "role": if turn.role == "assistant" { "assistant" } else { "user" },
                "content": turn.content
            }));
        }
        messages.push(json!({
            "role": "user",
            "content": format_user_payload(&request)
        }));

        let mut payload = json!({
            "model": request.model_name,
            "messages": messages,
            "tools": [
                {
                    "type": "function",
                    "function": {
                        "name": "propose_layout_patch",
                        "description": "Propose structured architectural layout patches.",
                        "parameters": propose_layout_patch_parameters_schema()
                    }
                },
                {
                    "type": "function",
                    "function": {
                        "name": "ask_user_questions",
                        "description": "Ask the user structured multiple-choice questions to clarify floorplan requirements.",
                        "parameters": ask_user_questions_parameters_schema()
                    }
                },
                {
                    "type": "function",
                    "function": {
                        "name": "plan_layout_steps",
                        "description": "Decompose a complex or multi-floor layout request into sequential execution steps.",
                        "parameters": plan_layout_steps_parameters_schema()
                    }
                }
            ],
            "tool_choice": "auto"
        });
        if !self.local
            && let Some(obj) = payload.as_object_mut()
        {
            let effort_str = match request.thinking_effort {
                ThinkingEffort::Low => "low",
                ThinkingEffort::Medium => "medium",
                ThinkingEffort::High | ThinkingEffort::ExtraHigh => "high",
            };
            obj.insert("reasoning_effort".to_string(), json!(effort_str));
        }

        let mut req_builder = self.client.post(&url).json(&payload);
        if let Some(ref key) = api_key {
            req_builder = req_builder.bearer_auth(key);
        }

        let resp = req_builder
            .send()
            .await
            .map_err(|e| map_reqwest_error(e, &secrets, self.local))?;

        let mut status = resp.status();
        if self.local && status.is_redirection() {
            return Err(AiProviderError::NetworkBlockedForLocal);
        }
        let mut body_text = resp
            .text()
            .await
            .map_err(|e| map_reqwest_error(e, &secrets, self.local))?;

        if status.as_u16() == 400
            && body_text.contains("reasoning_effort")
            && let Some(obj) = payload.as_object_mut()
        {
            obj.remove("reasoning_effort");
            let mut retry_builder = self.client.post(&url).json(&payload);
            if let Some(ref key) = api_key {
                retry_builder = retry_builder.bearer_auth(key);
            }
            let retry_resp = retry_builder
                .send()
                .await
                .map_err(|e| map_reqwest_error(e, &secrets, self.local))?;
            status = retry_resp.status();
            body_text = retry_resp
                .text()
                .await
                .map_err(|e| map_reqwest_error(e, &secrets, self.local))?;
        }

        if !status.is_success() {
            return Err(map_http_status_error(status, &body_text, &secrets));
        }

        let parsed: Value = serde_json::from_str(&body_text)
            .map_err(|e| AiProviderError::Other(format!("invalid OpenAI response JSON: {e}")))?;

        let message = parsed
            .pointer("/choices/0/message")
            .ok_or_else(|| AiProviderError::Other("missing choices[0].message".to_string()))?;

        let (raw_tool_json, assistant_message, raw_questions_json, raw_plan_json) =
            if let Some(tool_call) = message.pointer("/tool_calls/0")
                && let Some(args) = tool_call.pointer("/function/arguments")
            {
                let raw = match args {
                    Value::String(s) => s.clone(),
                    other => other.to_string(),
                };
                match tool_call.pointer("/function/name").and_then(Value::as_str) {
                    Some("ask_user_questions") => (String::new(), None, Some(raw), None),
                    Some("plan_layout_steps") => (String::new(), None, None, Some(raw)),
                    _ => (raw, None, None, None),
                }
            } else if let Some(Value::String(content)) = message.get("content") {
                let trimmed = crate::strip_markdown_json_fence(content);
                if trimmed.starts_with('{') && trimmed.contains("\"patches\"") {
                    (trimmed.to_string(), None, None, None)
                } else {
                    (String::new(), Some(content.clone()), None, None)
                }
            } else {
                return Err(AiProviderError::Other(
                    "OpenAI response contained neither tool_calls nor content".to_string(),
                ));
            };

        let input_tokens = parsed
            .pointer("/usage/prompt_tokens")
            .and_then(Value::as_u64)
            .unwrap_or(0);
        let output_tokens = parsed
            .pointer("/usage/completion_tokens")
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
        })
    }
}
