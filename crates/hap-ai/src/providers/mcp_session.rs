use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::{Duration, Instant};

use hap_model::{AiActivityItem, AiActivityKind, AiActivityStatus, ProjectDocument};
use hap_validator::ValidationConfig;
use serde::Serialize;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use uuid::Uuid;

use crate::draft_engine::DraftTerminalOutcome;
use crate::providers::cli::{MAX_CLI_OUTPUT_BYTES, build_hidden_cli_command};
use crate::settings::{MAX_MAX_TOOL_STEPS, MIN_MAX_TOOL_STEPS};
use crate::{
    AiActivityEvent, AiProviderError, DetachedAiInput, DetachedAiOutcome, TokenUsage,
    draft_outcome_to_detached_outcome, sanitize_and_clamp_activity_item,
};

/// Windows 子プロセス生成時のコンソールウィンドウ非表示フラグ（`CREATE_NO_WINDOW`）。
pub const WINDOWS_CREATE_NO_WINDOW_FLAG: u32 = 0x0800_0000;

/// Mode 1（内蔵 CLI）エフェメラル MCP セッションの一時ファイル束。
///
/// 終了時は `Drop` によって一時ディレクトリを確実に削除する。
/// `session-input.json` / `mcp-settings.json` には API キー・認証情報を一切含めない。
pub struct EphemeralMcpSession {
    pub temp_dir: PathBuf,
    pub input_path: PathBuf,
    pub output_path: PathBuf,
    pub events_path: PathBuf,
    pub settings_path: PathBuf,
}

#[derive(Debug, Serialize)]
struct EphemeralInputPayload<'a> {
    document: &'a ProjectDocument,
    validation_config: &'a ValidationConfig,
    max_tool_steps: u8,
}

impl EphemeralMcpSession {
    /// 一時ディレクトリを作成し、`session-input.json` と `mcp-settings.json` を書き出す。
    pub fn create(
        hap_mcp_binary: &Path,
        doc: &ProjectDocument,
        validation_config: &ValidationConfig,
        max_tool_steps: u8,
    ) -> std::io::Result<Self> {
        let temp_dir = std::env::temp_dir().join(format!("hap-mcp-session-{}", Uuid::new_v4()));
        fs::create_dir_all(&temp_dir)?;

        let input_path = temp_dir.join("session-input.json");
        let output_path = temp_dir.join("session-outcome.json");
        let events_path = temp_dir.join("activity-events.jsonl");
        let settings_path = temp_dir.join("mcp-settings.json");

        let input_payload = EphemeralInputPayload {
            document: doc,
            validation_config,
            max_tool_steps,
        };
        let input_bytes = serde_json::to_vec_pretty(&input_payload)
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
        File::create(&input_path)?.write_all(&input_bytes)?;

        let settings_json = serde_json::json!({
            "mcpServers": {
                "house-archi-pilot": {
                    "command": hap_mcp_binary.display().to_string(),
                    "args": [
                        "--mode", "ephemeral",
                        "--input", input_path.display().to_string(),
                        "--output", output_path.display().to_string(),
                        "--events", events_path.display().to_string()
                    ]
                }
            }
        });
        let settings_bytes = serde_json::to_vec_pretty(&settings_json)
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
        File::create(&settings_path)?.write_all(&settings_bytes)?;

        Ok(Self {
            temp_dir,
            input_path,
            output_path,
            events_path,
            settings_path,
        })
    }

    /// `hap-mcp` が同一ディレクトリまたは PATH 上に存在するか探す（不在時は 007 フォールバック）。
    pub fn locate_hap_mcp_binary() -> Option<PathBuf> {
        let exe_name = if cfg!(windows) {
            "hap-mcp.exe"
        } else {
            "hap-mcp"
        };
        if let Ok(cur_exe) = std::env::current_exe()
            && let Some(dir) = cur_exe.parent()
        {
            let candidate = dir.join(exe_name);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
        None
    }

    /// 対応 CLI 向けのセッション限定設定引数を返す（非対応 CLI は `None` → 007 フォールバック）。
    pub fn cli_mcp_args(&self, cli_command: &str) -> Option<Vec<String>> {
        let cmd = Path::new(cli_command)
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or(cli_command)
            .to_ascii_lowercase();
        let settings = self.settings_path.display().to_string();
        match cmd.as_str() {
            "agy" => Some(vec![
                "--settings".to_string(),
                settings,
                "--sandbox".to_string(),
                "--disable-slash-commands".to_string(),
            ]),
            "claude" => Some(vec![
                "--mcp-config".to_string(),
                settings,
                "--strict-mcp-config".to_string(),
            ]),
            _ => None,
        }
    }
}

impl Drop for EphemeralMcpSession {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.temp_dir);
    }
}

/// `session-outcome.json` が存在する場合に `DraftTerminalOutcome` を読み込む。
pub fn read_ephemeral_outcome(output_path: &Path) -> Result<Option<DraftTerminalOutcome>, String> {
    if !output_path.is_file() {
        return Ok(None);
    }
    let bytes = fs::read(output_path).map_err(|e| format!("failed to read mcp outcome: {e}"))?;
    if bytes.is_empty() {
        return Ok(None);
    }
    let outcome: DraftTerminalOutcome =
        serde_json::from_slice(&bytes).map_err(|e| format!("invalid mcp outcome json: {e}"))?;
    Ok(Some(outcome))
}

/// `activity-events.jsonl` の追記分を読み込み、秘密マスク済み `AiActivityEvent` 一覧へ変換する。
pub fn read_new_activity_events(
    events_path: &Path,
    byte_offset: &mut usize,
    run_id: &str,
    secrets: &[String],
) -> Vec<AiActivityEvent> {
    let Ok(bytes) = fs::read(events_path) else {
        return Vec::new();
    };
    if bytes.len() <= *byte_offset {
        return Vec::new();
    }
    let slice = &bytes[*byte_offset..];
    let text = String::from_utf8_lossy(slice);
    let mut consumed = 0usize;
    let mut events = Vec::new();

    for segment in text.split_inclusive('\n') {
        if !segment.ends_with('\n') {
            break;
        }
        consumed += segment.len();
        let trimmed = segment.trim();
        if trimmed.is_empty() {
            continue;
        }
        if let Ok(val) = serde_json::from_str::<serde_json::Value>(trimmed) {
            let id = val
                .get("id")
                .and_then(|v| v.as_str())
                .map(ToOwned::to_owned)
                .unwrap_or_else(|| format!("mcp-{}", Uuid::new_v4()));
            let status = match val.get("status").and_then(|v| v.as_str()) {
                Some("running") => AiActivityStatus::Running,
                Some("failed") => AiActivityStatus::Failed,
                _ => AiActivityStatus::Completed,
            };
            let summary = val
                .get("summary")
                .and_then(|v| v.as_str())
                .unwrap_or("[MCP] tool_call")
                .to_string();
            let mut item = AiActivityItem {
                id,
                kind: AiActivityKind::ToolCall,
                status,
                summary,
                detail: None,
                duration_ms: None,
                badge: Some("MCP".to_string()),
            };
            sanitize_and_clamp_activity_item(&mut item, secrets);
            events.push(AiActivityEvent {
                run_id: run_id.to_string(),
                item,
            });
        }
    }
    *byte_offset += consumed;
    events
}

/// Mode 1（内蔵 CLI）エフェメラル MCP セッション実行の共通ヘルパー。
///
/// `hap-mcp` バイナリ不在・非対応 CLI・`session-outcome.json` 未生成時は `None` を返し、
/// 呼び出し元で既存の 007 テキストエンベロープ経路へ透過フォールバックする。
#[allow(clippy::too_many_arguments)]
pub(crate) async fn run_cli_ephemeral_mcp(
    provider_id: &str,
    cli_command: &str,
    extra_args: &[String],
    timeout_secs: u64,
    prompt_stdin: String,
    input: &DetachedAiInput,
    mut cancel_rx: Option<tokio::sync::watch::Receiver<bool>>,
    activity_tx: Option<tokio::sync::mpsc::UnboundedSender<AiActivityEvent>>,
) -> Option<Result<DetachedAiOutcome, AiProviderError>> {
    let hap_mcp_bin = EphemeralMcpSession::locate_hap_mcp_binary()?;
    let max_steps = input
        .max_tool_steps
        .clamp(MIN_MAX_TOOL_STEPS, MAX_MAX_TOOL_STEPS);
    let session = EphemeralMcpSession::create(
        &hap_mcp_bin,
        input.engine_snapshot.document(),
        input.engine_snapshot.validation_config(),
        max_steps,
    )
    .ok()?;
    let mut args = session.cli_mcp_args(cli_command)?;
    args.extend(extra_args.iter().cloned());

    let start = Instant::now();
    let mut child = match build_hidden_cli_command(cli_command)
        .args(&args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
    {
        Ok(c) => c,
        Err(_) => return None,
    };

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
            let _ = stdin.write_all(prompt_stdin.as_bytes()).await;
            let _ = stdin.shutdown().await;
        }
    });

    let mut byte_offset = 0usize;
    let mut collected_activities = Vec::new();
    let mut poll = tokio::time::interval(Duration::from_millis(200));
    let deadline = tokio::time::sleep(Duration::from_secs(timeout_secs.clamp(1, 600)));
    tokio::pin!(deadline);

    loop {
        tokio::select! {
            _ = child.wait() => {
                break;
            }
            _ = poll.tick() => {
                let new_evs = read_new_activity_events(
                    &session.events_path,
                    &mut byte_offset,
                    &input.run_id,
                    &input.secrets,
                );
                for ev in new_evs {
                    if let Some(tx) = &activity_tx {
                        let _ = tx.send(ev.clone());
                    }
                    collected_activities.push(ev.item);
                }
            }
            _ = async {
                match cancel_rx.as_mut() {
                    Some(rx) => loop {
                        if *rx.borrow() {
                            break;
                        }
                        if rx.changed().await.is_err() {
                            std::future::pending::<()>().await;
                        }
                    },
                    None => std::future::pending::<()>().await,
                }
            } => {
                stdin_task.abort();
                stdout_task.abort();
                stderr_task.abort();
                let _ = child.kill().await;
                let _ = child.wait().await;
                return Some(Err(AiProviderError::Other("mcp session cancelled".to_string())));
            }
            _ = &mut deadline => {
                stdin_task.abort();
                stdout_task.abort();
                stderr_task.abort();
                let _ = child.kill().await;
                let _ = child.wait().await;
                return Some(Err(AiProviderError::Timeout));
            }
        }
    }

    let _ = stdin_task.await;
    let _ = stdout_task.await;
    let _ = stderr_task.await;

    let remaining = read_new_activity_events(
        &session.events_path,
        &mut byte_offset,
        &input.run_id,
        &input.secrets,
    );
    for ev in remaining {
        if let Some(tx) = &activity_tx {
            let _ = tx.send(ev.clone());
        }
        collected_activities.push(ev.item);
    }

    match read_ephemeral_outcome(&session.output_path) {
        Ok(Some(outcome)) => {
            let detached = draft_outcome_to_detached_outcome(
                input,
                provider_id,
                start,
                outcome,
                vec!["mcp_ephemeral_session".to_string()],
                0,
                Vec::new(),
                TokenUsage::default(),
                collected_activities,
                Vec::new(),
                None,
                None,
            );
            Some(Ok(detached))
        }
        Ok(None) => None,
        Err(err) => Some(Err(AiProviderError::Other(err))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use hap_model::ModuleGrid;
    use hap_model::fixtures::empty_project;

    #[test]
    fn ephemeral_mcp_session_contains_no_secrets_and_cleans_up_on_drop() {
        let doc = empty_project("MCP Session Test", ModuleGrid::Shaku910 {});
        let temp_dir_path;
        {
            let session = EphemeralMcpSession::create(
                Path::new("hap-mcp.exe"),
                &doc,
                &ValidationConfig::default(),
                10,
            )
            .unwrap();
            temp_dir_path = session.temp_dir.clone();
            assert!(session.input_path.exists());
            assert!(session.settings_path.exists());

            let input_str = fs::read_to_string(&session.input_path).unwrap();
            let settings_str = fs::read_to_string(&session.settings_path).unwrap();
            assert!(!input_str.to_ascii_lowercase().contains("api_key"));
            assert!(!settings_str.to_ascii_lowercase().contains("api_key"));
            assert!(!settings_str.to_ascii_lowercase().contains("bearer"));

            let agy_args = session.cli_mcp_args("agy").unwrap();
            assert!(agy_args.contains(&"--settings".to_string()));
            assert!(session.cli_mcp_args("claude").is_some());
            assert!(session.cli_mcp_args("ollama").is_none());
        }
        assert!(!temp_dir_path.exists());
    }
}
