use std::sync::Arc;

use async_trait::async_trait;
use serde_json::{Value, json};

use crate::providers::{
    build_http_client, format_user_payload, map_http_status_error, map_reqwest_error,
    resolve_api_key, tool_definitions_for_request, validate_local_endpoint,
};
use crate::{
    AiProviderError, AiToolMode, CredentialStore, LlmProvider, LlmRequest, LlmResponse,
    LlmToolCall, SecretRef, ThinkingEffort, TokenUsage, sanitize_secrets,
};
use hap_model::{WebCitation, clamp_web_citations};

pub const DEFAULT_OPENAI_BASE_URL: &str = "https://api.openai.com/v1";
pub const DEFAULT_OPENROUTER_BASE_URL: &str = "https://openrouter.ai/api/v1";

pub struct OpenAiCompatibleProvider {
    provider_id: String,
    base_url: String,
    local: bool,
    native_web_search_supported: bool,
    image_attachments_supported: bool,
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
            native_web_search_supported: true,
            image_attachments_supported: true,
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
            native_web_search_supported: false,
            image_attachments_supported: true,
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
            native_web_search_supported: false,
            image_attachments_supported: false,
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
            native_web_search_supported: false,
            image_attachments_supported: false,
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

    fn supports_native_web_search(&self) -> bool {
        self.native_web_search_supported && !self.local
    }

    fn supports_image_attachments(&self) -> bool {
        self.image_attachments_supported && !self.local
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
        let user_payload = format_user_payload(&request);
        if request.image_attachments.is_empty() || !self.supports_image_attachments() {
            messages.push(json!({
                "role": "user",
                "content": user_payload
            }));
        } else {
            let mut parts = vec![json!({
                "type": "text",
                "text": user_payload
            })];
            for att in &request.image_attachments {
                if let Some(label) = &att.label
                    && !label.is_empty()
                {
                    parts.push(json!({
                        "type": "text",
                        "text": label
                    }));
                }
                parts.push(json!({
                    "type": "image_url",
                    "image_url": {
                        "url": format!("data:{};base64,{}", att.mime_type, att.data_base64),
                        "detail": "high"
                    }
                }));
            }
            messages.push(json!({
                "role": "user",
                "content": parts
            }));
        }

        let use_native_search = self.native_web_search_supported
            && !self.local
            && request.tool_mode == AiToolMode::WebSearchOnly
            && request.enable_native_web_search;
        let tools: Vec<Value> = if use_native_search {
            Vec::new()
        } else {
            tool_definitions_for_request(&request)
                .into_iter()
                .map(|t| {
                    json!({
                        "type": "function",
                        "function": {
                            "name": t.name,
                            "description": t.description,
                            "parameters": t.parameters
                        }
                    })
                })
                .collect()
        };
        let mut payload = json!({
            "model": request.model_name,
            "messages": messages
        });
        if use_native_search {
            if let Some(obj) = payload.as_object_mut() {
                obj.insert("web_search_options".to_string(), json!({}));
            }
        } else if !tools.is_empty()
            && let Some(obj) = payload.as_object_mut()
        {
            obj.insert("tools".to_string(), json!(tools));
            obj.insert("tool_choice".to_string(), json!("auto"));
        }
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

        let mut tool_calls = Vec::new();
        let mut raw_tool_json = String::new();
        let mut raw_questions_json = None;
        let mut assistant_message = None;

        if let Some(arr) = message.get("tool_calls").and_then(Value::as_array)
            && !arr.is_empty()
        {
            for tc in arr {
                if let Some(args) = tc.pointer("/function/arguments") {
                    let raw = match args {
                        Value::String(s) => s.clone(),
                        other => other.to_string(),
                    };
                    let name = tc
                        .pointer("/function/name")
                        .and_then(Value::as_str)
                        .unwrap_or("propose_layout_patch");
                    tool_calls.push(LlmToolCall {
                        name: name.to_string(),
                        arguments_json: raw.clone(),
                    });
                    if name == "ask_user_questions" && raw_questions_json.is_none() {
                        raw_questions_json = Some(raw);
                    } else if name == "propose_layout_patch" && raw_tool_json.is_empty() {
                        raw_tool_json = raw;
                    }
                }
            }
        } else if let Some(Value::String(content)) = message.get("content") {
            let fallback = crate::providers::parse_text_envelope_to_response_with_mode(
                content,
                TokenUsage::default(),
                Some(request.tool_mode),
            );
            raw_tool_json = fallback.raw_tool_json;
            assistant_message = fallback.assistant_message;
            raw_questions_json = fallback.raw_questions_json;
            tool_calls = fallback.tool_calls;
        } else {
            return Err(AiProviderError::Other(
                "OpenAI response contained neither tool_calls nor content".to_string(),
            ));
        }

        let mut citations = Vec::new();
        if let Some(annos) = message.get("annotations").and_then(Value::as_array) {
            for ann in annos {
                if let Some(url) = ann.pointer("/url_citation/url").and_then(Value::as_str) {
                    let title = ann
                        .pointer("/url_citation/title")
                        .and_then(Value::as_str)
                        .unwrap_or(url);
                    citations.push(WebCitation {
                        title: sanitize_secrets(title, &secrets),
                        url: sanitize_secrets(url, &secrets),
                        snippet: None,
                    });
                }
            }
            clamp_web_citations(&mut citations);
        }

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
            tool_calls,
            thinking_summary: None,
            citations,
        })
    }
}
