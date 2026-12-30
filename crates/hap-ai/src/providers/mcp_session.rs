use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};

use hap_model::ProjectDocument;
use hap_validator::ValidationConfig;
use serde::Serialize;
use uuid::Uuid;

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
