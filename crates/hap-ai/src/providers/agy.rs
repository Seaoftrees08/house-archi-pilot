use std::io::ErrorKind;
use std::process::Stdio;
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

use crate::providers::cli::{MAX_CLI_OUTPUT_BYTES, build_hidden_cli_command};
use crate::providers::mcp_session::run_cli_ephemeral_mcp;
use crate::providers::{
    format_user_payload, parse_text_envelope_to_response_with_mode, tool_definitions_for_request,
};
use crate::settings::validate_cli_command;
use crate::{
    AiActivityEvent, AiProviderError, AiToolMode, CredentialStore, DetachedAiInput,
    DetachedAiOutcome, LlmProvider, LlmRequest, LlmResponse, ThinkingEffort, TokenUsage,
    core_v2_system_instruction, sanitize_secrets,
};

/// 公式 Antigravity CLI (`agy`) ヘッドレス実行アダプタ。
///
/// - OAuth トークン抽出や非公式プロキシ・未公開エンドポイント呼び出しは一切行わない。
/// - 公式ドキュメント記載の `agy --input-format stream-json --output-format stream-json`
///   （`--disable-slash-commands`, `--sandbox`, `--model`, `--effort`, `--print-timeout`）のみを使用する。
pub struct AgyCliProvider {
    provider_id: String,
    cli_command: String,
    cli_args: Vec<String>,
    timeout_secs: u64,
    credentials: Arc<dyn CredentialStore>,
}

impl AgyCliProvider {
    pub fn new(
        provider_id: impl Into<String>,
        cli_command: String,
        cli_args: Vec<String>,
        timeout_secs: u64,
        credentials: Arc<dyn CredentialStore>,
    ) -> Result<Self, AiProviderError> {
        validate_cli_command(&cli_command).map_err(AiProviderError::Other)?;
        Ok(Self {
            provider_id: provider_id.into(),
            cli_command,
            cli_args,
            timeout_secs: timeout_secs.clamp(1, 600),
            credentials,
        })
    }
}

fn model_has_effort_suffix(model: &str) -> bool {
    let lower = model.trim().to_ascii_lowercase();
    ["-low", "-medium", "-high", "-xhigh", "-max"]
        .iter()
        .any(|suffix| lower.ends_with(suffix))
}

fn map_effort_flag(effort: ThinkingEffort) -> &'static str {
    match effort {
        ThinkingEffort::Low => "low",
        ThinkingEffort::Medium => "medium",
        ThinkingEffort::High => "high",
        ThinkingEffort::ExtraHigh => "xhigh",
    }
}

fn build_agy_prompt(request: &LlmRequest) -> String {
    let payload = format_user_payload(request);
    let mut history_block = String::new();
    if !request.conversation_history.is_empty() {
        history_block.push_str("\n[Conversation History]\n");
        for turn in &request.conversation_history {
            history_block.push_str(&format!("{}: {}\n", turn.role, turn.content));
        }
    }
    let tool_names: Vec<String> = tool_definitions_for_request(request)
        .into_iter()
        .map(|t| {
            format!(
                "  - {}: {} (schema: {})",
                t.name, t.description, t.parameters
            )
        })
        .collect();
    format!(
        "{sys}\n\n[Execution Rules for Headless CAD Mode]\n\
- Do NOT inspect, read, or write local workspace files or run shell commands.\n\
- Respond ONLY with ONE complete, syntactically valid raw JSON object (no markdown fences, no prose before/after) using:\n\
  {{\"tool\":\"<tool_name>\",\"args\":{{...}}}}\n\
  or {{\"tool\":\"message\",\"text\":\"...\"}}\n\
- When using `ask_user_questions`, keep it concise (3-5 questions, 2-4 options each) so the JSON is never truncated.\n\
- Allowed tools for this turn:\n{tools}\n\
{history}\n[Current Request Payload]\n{payload}\n",
        sys = request.system_instruction,
        tools = tool_names.join("\n"),
        history = history_block,
        payload = payload,
    )
}

fn parse_agy_stream_output(
    stdout_str: &str,
    secrets: &[String],
    tool_mode: Option<AiToolMode>,
) -> Result<LlmResponse, AiProviderError> {
    let mut final_result: Option<Value> = None;
    for raw_line in stdout_str.lines() {
        let trimmed = raw_line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if let Ok(val) = serde_json::from_str::<Value>(trimmed) {
            if val.get("event").and_then(|v| v.as_str()) == Some("result") {
                if let Some(res) = val.get("result") {
                    final_result = Some(res.clone());
                }
            } else if val.get("status").is_some() && val.get("response").is_some() {
                final_result = Some(val);
            }
        }
    }

    let res = final_result.ok_or_else(|| {
        let snippet: String = sanitize_secrets(stdout_str, secrets)
            .chars()
            .take(300)
            .collect();
        AiProviderError::Other(format!(
            "agy CLI produced no terminal result JSON event: {snippet}"
        ))
    })?;

    let status = res
        .get("status")
        .and_then(|v| v.as_str())
        .unwrap_or("UNKNOWN");
    if status != "SUCCESS" {
        let err_msg = res
            .get("error")
            .and_then(|v| v.as_str())
            .unwrap_or("agy CLI execution failed");
        return Err(AiProviderError::Other(sanitize_secrets(
            &format!("agy CLI status={status}: {err_msg}"),
            secrets,
        )));
    }

    let usage_obj = res.get("usage");
    let token_usage = TokenUsage {
        input_tokens: usage_obj
            .and_then(|u| u.get("input_tokens"))
            .and_then(|v| v.as_u64())
            .unwrap_or(0),
        output_tokens: usage_obj
            .and_then(|u| u.get("output_tokens"))
            .and_then(|v| v.as_u64())
            .unwrap_or(0),
    };

    let response_text = res
        .get("response")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim();

    Ok(parse_text_envelope_to_response_with_mode(
        response_text,
        token_usage,
        tool_mode,
    ))
}

/// 公式 `agy models` サブコマンドから利用可能モデルスラグ一覧を取得する。
pub async fn fetch_agy_cli_models(
    cli_command: &str,
    timeout_secs: u64,
) -> Result<Vec<String>, AiProviderError> {
    validate_cli_command(cli_command).map_err(AiProviderError::Other)?;
    let mut child = build_hidden_cli_command(cli_command)
        .arg("models")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .map_err(|e| {
            AiProviderError::Other(format!("failed to spawn '{cli_command} models': {e}"))
        })?;

    let stdout_pipe = child.stdout.take();
    let stderr_pipe = child.stderr.take();

    let stdout_task = tokio::spawn(async move {
        let mut buf = Vec::new();
        if let Some(pipe) = stdout_pipe {
            let _ = pipe.take(MAX_CLI_OUTPUT_BYTES).read_to_end(&mut buf).await;
        }
        buf
    });
    let stderr_task = tokio::spawn(async move {
        let mut buf = Vec::new();
        if let Some(pipe) = stderr_pipe {
            let _ = pipe.take(MAX_CLI_OUTPUT_BYTES).read_to_end(&mut buf).await;
        }
        buf
    });

    let timeout = Duration::from_secs(timeout_secs.clamp(1, 60));
    let status = tokio::select! {
        wait_res = child.wait() => {
            wait_res.map_err(|e| AiProviderError::Other(format!("'{cli_command} models' wait error: {e}")))?
        }
        _ = tokio::time::sleep(timeout) => {
            let _ = child.kill().await;
            let _ = child.wait().await;
            stdout_task.abort();
            stderr_task.abort();
            return Err(AiProviderError::Timeout);
        }
    };

    let stdout_bytes = stdout_task.await.unwrap_or_default();
    let stderr_bytes = stderr_task.await.unwrap_or_default();
    if !status.success() {
        let err_msg = String::from_utf8_lossy(&stderr_bytes);
        return Err(AiProviderError::Other(format!(
            "'{cli_command} models' exited with {status}: {}",
            err_msg.trim()
        )));
    }

    let stdout_str = String::from_utf8_lossy(&stdout_bytes);
    let mut models = Vec::new();
    for line in stdout_str.lines() {
        if let Some(slug) = line.split_whitespace().next()
            && !slug.is_empty()
            && !models.iter().any(|m| m == slug)
        {
            models.push(slug.to_string());
        }
    }
    Ok(models)
}

#[async_trait]
impl LlmProvider for AgyCliProvider {
    fn provider_id(&self) -> &str {
        &self.provider_id
    }

    async fn execute_with_ephemeral_mcp(
        &self,
        input: &DetachedAiInput,
        cancel_rx: Option<tokio::sync::watch::Receiver<bool>>,
        activity_tx: Option<tokio::sync::mpsc::UnboundedSender<AiActivityEvent>>,
    ) -> Option<Result<DetachedAiOutcome, AiProviderError>> {
        if validate_cli_command(&self.cli_command).is_err() {
            return None;
        }
        let mut extra_args = vec![
            "--input-format".to_string(),
            "stream-json".to_string(),
            "--output-format".to_string(),
            "stream-json".to_string(),
            "--print-timeout".to_string(),
            format!("{}s", self.timeout_secs),
        ];
        if !input.model_name.trim().is_empty() {
            extra_args.push("--model".to_string());
            extra_args.push(input.model_name.trim().to_string());
        }
        if !model_has_effort_suffix(&input.model_name) {
            extra_args.push("--effort".to_string());
            extra_args.push(map_effort_flag(input.thinking_effort).to_string());
        }
        extra_args.extend(self.cli_args.clone());

        let prompt_body = format!(
            "{}\n\n[User Request]\n{}\n\nUse the attached `house-archi-pilot` MCP tools to inspect context, build/refine the draft, and call `submit_draft_for_approval` when ready.",
            core_v2_system_instruction(),
            input.safe_prompt
        );
        let stdin_line = format!(
            "{}\n",
            json!({
                "event": "user",
                "message": { "content": prompt_body }
            })
        );
        run_cli_ephemeral_mcp(
            &self.provider_id,
            &self.cli_command,
            &extra_args,
            self.timeout_secs,
            stdin_line,
            input,
            cancel_rx,
            activity_tx,
        )
        .await
    }

    async fn generate(&self, request: LlmRequest) -> Result<LlmResponse, AiProviderError> {
        validate_cli_command(&self.cli_command).map_err(AiProviderError::Other)?;
        let secrets = self.credentials.all_secret_values();
        let prompt_text = build_agy_prompt(&request);
        let input_line = format!(
            "{}\n",
            serde_json::to_string(&json!({
                "event": "user",
                "message": { "content": prompt_text }
            }))
            .map_err(|e| AiProviderError::Other(format!("failed to serialize agy input: {e}")))?
        );

        let mut args = vec![
            "--input-format".to_string(),
            "stream-json".to_string(),
            "--output-format".to_string(),
            "stream-json".to_string(),
            "--disable-slash-commands".to_string(),
            "--sandbox".to_string(),
            "--print-timeout".to_string(),
            format!("{}s", self.timeout_secs),
        ];
        if !request.model_name.trim().is_empty() {
            args.push("--model".to_string());
            args.push(request.model_name.trim().to_string());
        }
        if !model_has_effort_suffix(&request.model_name) {
            args.push("--effort".to_string());
            args.push(map_effort_flag(request.thinking_effort).to_string());
        }
        args.extend(self.cli_args.clone());

        let mut child = build_hidden_cli_command(&self.cli_command)
            .args(&args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .map_err(|e| {
                AiProviderError::Other(sanitize_secrets(
                    &format!("failed to spawn agy cli '{}': {e}", self.cli_command),
                    &secrets,
                ))
            })?;

        let stdout_pipe = child.stdout.take();
        let stderr_pipe = child.stderr.take();
        let stdin_pipe = child.stdin.take();

        let stdout_task = tokio::spawn(async move {
            let mut buf = Vec::new();
            if let Some(pipe) = stdout_pipe {
                let _ = pipe.take(MAX_CLI_OUTPUT_BYTES).read_to_end(&mut buf).await;
            }
            buf
        });
        let stderr_task = tokio::spawn(async move {
            let mut buf = Vec::new();
            if let Some(pipe) = stderr_pipe {
                let _ = pipe.take(MAX_CLI_OUTPUT_BYTES).read_to_end(&mut buf).await;
            }
            buf
        });
        let stdin_task = tokio::spawn(async move {
            if let Some(mut stdin) = stdin_pipe {
                if let Err(err) = stdin.write_all(input_line.as_bytes()).await
                    && err.kind() != ErrorKind::BrokenPipe
                {
                    return Err(format!("failed to write agy stdin: {err}"));
                }
                if let Err(err) = stdin.shutdown().await
                    && err.kind() != ErrorKind::BrokenPipe
                {
                    return Err(format!("failed to close agy stdin: {err}"));
                }
            }
            Ok::<(), String>(())
        });

        let timeout = Duration::from_secs(self.timeout_secs);
        let status = tokio::select! {
            wait_res = child.wait() => {
                wait_res.map_err(|e| {
                    AiProviderError::Other(sanitize_secrets(&format!("agy wait error: {e}"), &secrets))
                })?
            }
            _ = tokio::time::sleep(timeout) => {
                stdin_task.abort();
                let _ = child.kill().await;
                let _ = child.wait().await;
                stdout_task.abort();
                stderr_task.abort();
                return Err(AiProviderError::Timeout);
            }
        };

        if let Ok(Err(stdin_err)) = stdin_task.await {
            return Err(AiProviderError::Other(sanitize_secrets(
                &stdin_err, &secrets,
            )));
        }
        let stdout_bytes = stdout_task.await.unwrap_or_default();
        let stderr_bytes = stderr_task.await.unwrap_or_default();
        let stdout_str = String::from_utf8_lossy(&stdout_bytes);

        if !status.success() && stdout_str.trim().is_empty() {
            let stderr_str = String::from_utf8_lossy(&stderr_bytes);
            return Err(AiProviderError::Other(sanitize_secrets(
                &format!("agy exited with status {status}: {}", stderr_str.trim()),
                &secrets,
            )));
        }

        parse_agy_stream_output(&stdout_str, &secrets, Some(request.tool_mode))
    }
}
