use std::sync::Arc;

use async_trait::async_trait;
use serde_json::{Value, json};

use crate::providers::{
    build_http_client, format_user_payload, map_http_status_error, map_reqwest_error,
    resolve_api_key,
};
use crate::{
    AiProviderError, CredentialStore, LlmProvider, LlmRequest, LlmResponse, SecretRef, TokenUsage,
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

        let payload = json!({
            "systemInstruction": {
                "parts": [
                    { "text": request.system_instruction }
                ]
            },
            "contents": [
                {
                    "role": "user",
                    "parts": [
                        { "text": format_user_payload(&request) }
                    ]
                }
            ],
            "generationConfig": {
                "responseMimeType": "application/json"
            }
        });

        let resp = self
            .client
            .post(&url)
            .header("x-goog-api-key", api_key)
            .json(&payload)
            .send()
            .await
            .map_err(|e| map_reqwest_error(e, &secrets, false))?;

        let status = resp.status();
        let body_text = resp
            .text()
            .await
            .map_err(|e| map_reqwest_error(e, &secrets, false))?;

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
        for part in parts {
            if part.get("thought").and_then(Value::as_bool) == Some(true) {
                continue;
            }
            if let Some(args) = part.pointer("/functionCall/args") {
                raw_tool_json = Some(args.to_string());
                break;
            }
            if let Some(text) = part.get("text").and_then(Value::as_str) {
                raw_tool_json = Some(text.to_string());
                break;
            }
        }
        let raw_tool_json = raw_tool_json.ok_or_else(|| {
            AiProviderError::Other("Gemini response contained no JSON part".to_string())
        })?;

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
        })
    }
}
