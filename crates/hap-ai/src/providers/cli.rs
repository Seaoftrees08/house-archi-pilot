use std::process::Stdio;
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::process::Command;

use crate::settings::validate_cli_command;
use crate::{
    AiProviderError, CredentialStore, LlmProvider, LlmRequest, LlmResponse, TokenUsage,
    sanitize_secrets,
};

pub struct CliSubprocessProvider {
    provider_id: String,
    cli_command: String,
    cli_args: Vec<String>,
    timeout_secs: u64,
    credentials: Arc<dyn CredentialStore>,
}

impl CliSubprocessProvider {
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
            timeout_secs: timeout_secs.clamp(1, 300),
            credentials,
        })
    }
}

#[async_trait]
impl LlmProvider for CliSubprocessProvider {
    fn provider_id(&self) -> &str {
        &self.provider_id
    }

    async fn generate(&self, request: LlmRequest) -> Result<LlmResponse, AiProviderError> {
        // 実行直前にもコマンド安全性を再検証（シェル経由は絶対禁止）
        validate_cli_command(&self.cli_command).map_err(AiProviderError::Other)?;
        let secrets = self.credentials.all_secret_values();
        let req_json = serde_json::to_string(&request)
            .map_err(|e| AiProviderError::Other(format!("failed to serialize request: {e}")))?;

        let mut child = Command::new(&self.cli_command)
            .args(&self.cli_args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .map_err(|e| {
                AiProviderError::Other(sanitize_secrets(
                    &format!("failed to spawn cli '{}': {e}", self.cli_command),
                    &secrets,
                ))
            })?;

        if let Some(mut stdin) = child.stdin.take() {
            stdin
                .write_all(req_json.as_bytes())
                .await
                .map_err(|e| AiProviderError::Other(format!("failed to write cli stdin: {e}")))?;
            stdin
                .shutdown()
                .await
                .map_err(|e| AiProviderError::Other(format!("failed to close cli stdin: {e}")))?;
        }

        let mut stdout_pipe = child.stdout.take();
        let mut stderr_pipe = child.stderr.take();

        let stdout_task = tokio::spawn(async move {
            let mut buf = Vec::new();
            if let Some(ref mut pipe) = stdout_pipe {
                let _ = pipe.read_to_end(&mut buf).await;
            }
            buf
        });
        let stderr_task = tokio::spawn(async move {
            let mut buf = Vec::new();
            if let Some(ref mut pipe) = stderr_pipe {
                let _ = pipe.read_to_end(&mut buf).await;
            }
            buf
        });

        let timeout = Duration::from_secs(self.timeout_secs);
        let status = tokio::select! {
            wait_res = child.wait() => {
                wait_res.map_err(|e| {
                    AiProviderError::Other(sanitize_secrets(&format!("cli wait error: {e}"), &secrets))
                })?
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
            let stderr = String::from_utf8_lossy(&stderr_bytes);
            let safe_err = sanitize_secrets(stderr.trim(), &secrets);
            return Err(AiProviderError::Other(format!(
                "cli exited with status {}: {}",
                status, safe_err
            )));
        }

        let stdout = String::from_utf8_lossy(&stdout_bytes).trim().to_string();
        if stdout.is_empty() {
            return Err(AiProviderError::Other(
                "cli produced empty stdout".to_string(),
            ));
        }

        Ok(LlmResponse {
            raw_tool_json: stdout,
            token_usage: TokenUsage::default(),
        })
    }
}
