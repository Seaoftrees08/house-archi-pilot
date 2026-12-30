use std::io::ErrorKind;
use std::process::Stdio;
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::process::Command;

use crate::providers::mcp_session::run_cli_ephemeral_mcp;
use crate::settings::validate_cli_command;
use crate::{
    AiActivityEvent, AiProviderError, CredentialStore, DetachedAiInput, DetachedAiOutcome,
    LlmProvider, LlmRequest, LlmResponse, TokenUsage, core_v2_system_instruction, sanitize_secrets,
};

/// CLI サブプロセスの stdout/stderr 読み取り上限（4 MiB）。
pub const MAX_CLI_OUTPUT_BYTES: u64 = 4 * 1024 * 1024;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// CLI サブプロセス用 `tokio::process::Command` を構築する。
/// Windows の GUI サブシステム（`windows_subsystem = "windows"`）から子プロセスを起動した際に
/// コマンドプロンプトウィンドウが表示されないよう `CREATE_NO_WINDOW` を付与する。
#[cfg(windows)]
pub(crate) fn build_hidden_cli_command(program: &str) -> Command {
    let mut cmd = Command::new(program);
    cmd.creation_flags(CREATE_NO_WINDOW);
    cmd
}

/// 非 Windows 環境向けの CLI サブプロセス用 `tokio::process::Command` ビルダー。
#[cfg(not(windows))]
pub(crate) fn build_hidden_cli_command(program: &str) -> Command {
    Command::new(program)
}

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
            timeout_secs: timeout_secs.clamp(1, 600),
            credentials,
        })
    }
}

#[async_trait]
impl LlmProvider for CliSubprocessProvider {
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
        let prompt_body = format!(
            "{}\n\n[User Request]\n{}\n\nUse the attached `house-archi-pilot` MCP tools to inspect context, build/refine the draft, and call `submit_draft_for_approval` when ready.",
            core_v2_system_instruction(),
            input.safe_prompt
        );
        run_cli_ephemeral_mcp(
            &self.provider_id,
            &self.cli_command,
            &self.cli_args,
            self.timeout_secs,
            prompt_body,
            input,
            cancel_rx,
            activity_tx,
        )
        .await
    }

    async fn generate(&self, request: LlmRequest) -> Result<LlmResponse, AiProviderError> {
        // 実行直前にもコマンド安全性を再検証（シェル経由は絶対禁止）
        validate_cli_command(&self.cli_command).map_err(AiProviderError::Other)?;
        let secrets = self.credentials.all_secret_values();
        let req_json = serde_json::to_string(&request)
            .map_err(|e| AiProviderError::Other(format!("failed to serialize request: {e}")))?;

        let mut child = build_hidden_cli_command(&self.cli_command)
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

        let mut stdout_pipe = child.stdout.take();
        let mut stderr_pipe = child.stderr.take();
        let stdin_pipe = child.stdin.take();

        // デッドロック・OOM 防止のため stdin 書き込みより前に上限付き stdout/stderr 読み取りタスクを起動する
        let stdout_task = tokio::spawn(async move {
            let mut buf = Vec::new();
            if let Some(pipe) = stdout_pipe.take() {
                let mut limited = pipe.take(MAX_CLI_OUTPUT_BYTES);
                let _ = limited.read_to_end(&mut buf).await;
            }
            buf
        });
        let stderr_task = tokio::spawn(async move {
            let mut buf = Vec::new();
            if let Some(pipe) = stderr_pipe.take() {
                let mut limited = pipe.take(MAX_CLI_OUTPUT_BYTES);
                let _ = limited.read_to_end(&mut buf).await;
            }
            buf
        });

        // stdin 書き込みも別タスクで実行し、タイムアウト管理下に置く（BrokenPipe は stderr 優先のため許容）
        let stdin_task = tokio::spawn(async move {
            if let Some(mut stdin) = stdin_pipe {
                if let Err(err) = stdin.write_all(req_json.as_bytes()).await
                    && err.kind() != ErrorKind::BrokenPipe
                {
                    return Err(format!("failed to write cli stdin: {err}"));
                }
                if let Err(err) = stdin.shutdown().await
                    && err.kind() != ErrorKind::BrokenPipe
                {
                    return Err(format!("failed to close cli stdin: {err}"));
                }
            }
            Ok::<(), String>(())
        });

        let timeout = Duration::from_secs(self.timeout_secs);
        let status = tokio::select! {
            wait_res = child.wait() => {
                wait_res.map_err(|e| {
                    AiProviderError::Other(sanitize_secrets(&format!("cli wait error: {e}"), &secrets))
                })?
            }
            _ = tokio::time::sleep(timeout) => {
                stdin_task.abort();
                stdout_task.abort();
                stderr_task.abort();
                let _ = child.kill().await;
                let _ = child.wait().await;
                return Err(AiProviderError::Timeout);
            }
        };

        let stdin_res = stdin_task.await;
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

        if let Ok(Err(stdin_err)) = stdin_res {
            return Err(AiProviderError::Other(sanitize_secrets(
                &stdin_err, &secrets,
            )));
        }

        let stdout = String::from_utf8_lossy(&stdout_bytes).trim().to_string();
        if stdout.is_empty() {
            return Err(AiProviderError::Other(
                "cli produced empty stdout".to_string(),
            ));
        }

        Ok(crate::providers::parse_text_envelope_to_response_with_mode(
            &stdout,
            TokenUsage::default(),
            Some(request.tool_mode),
        ))
    }
}
