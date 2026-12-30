use std::fs::{self, File, OpenOptions};
use std::io::{self, BufRead, Write};
use std::path::{Path, PathBuf};

use hap_ai::{DraftTerminalOutcome, DraftToolEngine, draft_tool_definitions};
use hap_engine::PatchBatch;
use hap_model::ProjectDocument;
use hap_storage::{atomic_replace_file, load_project};
use hap_validator::ValidationConfig;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// `hap-mcp` 起動引数。
#[derive(Debug, Clone)]
enum ServerMode {
    Ephemeral {
        input_path: PathBuf,
        output_path: PathBuf,
        events_path: Option<PathBuf>,
    },
    External {
        project_path: Option<PathBuf>,
        output_draft: Option<PathBuf>,
        ipc_session_path: Option<PathBuf>,
        attach_gui: bool,
    },
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct IpcSessionInfo {
    #[allow(dead_code)]
    pid: u32,
    port: u16,
    token: String,
    #[allow(dead_code)]
    protocol_version: u32,
    project_id: String,
    #[serde(default)]
    #[allow(dead_code)]
    project_path: Option<String>,
}

/// GUI の Loopback IPC へ接続する最小クライアント。
#[derive(Debug, Clone)]
struct IpcClient {
    port: u16,
    token: String,
}

impl IpcClient {
    fn base_url(&self, path: &str) -> String {
        format!("http://127.0.0.1:{}{path}", self.port)
    }

    fn get_json(&self, path: &str) -> Result<serde_json::Value, String> {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|e| format!("runtime error: {e}"))?;
        rt.block_on(async {
            let client = reqwest::Client::builder()
                .timeout(std::time::Duration::from_secs(5))
                .build()
                .map_err(|e| format!("http client error: {e}"))?;
            let resp = client
                .get(self.base_url(path))
                .header("Authorization", format!("Bearer {}", self.token))
                .header("Host", format!("127.0.0.1:{}", self.port))
                .send()
                .await
                .map_err(|e| format!("ipc GET {path} failed: {e}"))?;
            let status = resp.status().as_u16();
            let val: serde_json::Value = resp
                .json()
                .await
                .map_err(|e| format!("ipc GET {path} json error: {e}"))?;
            if status != 200 {
                return Err(format!("ipc GET {path} returned {status}: {val}"));
            }
            Ok(val)
        })
    }

    fn post_proposal(
        &self,
        payload: &PendingProposalFile,
    ) -> Result<(u16, serde_json::Value), String> {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|e| format!("runtime error: {e}"))?;
        rt.block_on(async {
            let client = reqwest::Client::builder()
                .timeout(std::time::Duration::from_secs(10))
                .build()
                .map_err(|e| format!("http client error: {e}"))?;
            let resp = client
                .post(self.base_url("/v1/proposals"))
                .header("Authorization", format!("Bearer {}", self.token))
                .header("Host", format!("127.0.0.1:{}", self.port))
                .json(payload)
                .send()
                .await
                .map_err(|e| format!("ipc POST /v1/proposals failed: {e}"))?;
            let status = resp.status().as_u16();
            let val: serde_json::Value = resp
                .json()
                .await
                .unwrap_or_else(|_| serde_json::json!({ "status": status }));
            Ok((status, val))
        })
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct EphemeralInput {
    document: ProjectDocument,
    #[serde(default)]
    validation_config: ValidationConfig,
    #[serde(default = "default_max_tool_steps")]
    max_tool_steps: u8,
}

fn default_max_tool_steps() -> u8 {
    10
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct PendingProposalFile {
    project_id: String,
    base_revision: u64,
    requirements_version: u64,
    #[serde(default)]
    preview_only: bool,
    rationale: String,
    batch: PatchBatch,
}

#[derive(Debug, Deserialize)]
struct JsonRpcRequest {
    #[allow(dead_code)]
    jsonrpc: Option<String>,
    id: Option<serde_json::Value>,
    method: String,
    #[serde(default)]
    params: serde_json::Value,
}

fn atomic_write_json<T: Serialize>(path: &Path, value: &T) -> io::Result<()> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)?;
    }
    let bytes = serde_json::to_vec_pretty(value)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
    let tmp = path.with_extension(format!("tmp-{}", Uuid::new_v4()));
    {
        let mut f = File::create(&tmp)?;
        f.write_all(&bytes)?;
        f.sync_all()?;
    }
    if let Err(err) = atomic_replace_file(&tmp, path) {
        let _ = fs::remove_file(&tmp);
        return Err(err);
    }
    Ok(())
}

fn append_activity_event(path: Option<&Path>, tool_name: &str, ok: bool, summary: &str) {
    let Some(p) = path else {
        return;
    };
    if let Some(parent) = p.parent()
        && !parent.as_os_str().is_empty()
    {
        let _ = fs::create_dir_all(parent);
    }
    if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(p) {
        let ev = serde_json::json!({
            "id": Uuid::new_v4().to_string(),
            "kind": "tool_call",
            "status": if ok { "completed" } else { "failed" },
            "summary": format!("[MCP] {tool_name}: {summary}"),
        });
        let _ = writeln!(f, "{ev}");
    }
}

fn default_ipc_session_path() -> Option<PathBuf> {
    #[cfg(windows)]
    {
        std::env::var_os("LOCALAPPDATA").map(|p| {
            PathBuf::from(p)
                .join("house-archi-pilot")
                .join("ipc-session.json")
        })
    }
    #[cfg(not(windows))]
    {
        std::env::var_os("HOME").map(|p| {
            PathBuf::from(p)
                .join(".local")
                .join("share")
                .join("house-archi-pilot")
                .join("ipc-session.json")
        })
    }
}

fn try_connect_ipc(
    explicit_path: Option<&Path>,
    attach_gui: bool,
    expected_project_id: Option<&str>,
) -> Option<IpcClient> {
    let session_path = explicit_path
        .map(PathBuf::from)
        .or_else(default_ipc_session_path)?;
    if !session_path.exists() {
        return None;
    }
    let bytes = fs::read(&session_path).ok()?;
    let info: IpcSessionInfo = serde_json::from_slice(&bytes).ok()?;
    if !attach_gui
        && let Some(expected_id) = expected_project_id
        && info.project_id != expected_id
    {
        return None;
    }
    let client = IpcClient {
        port: info.port,
        token: info.token,
    };
    let health = client.get_json("/v1/health").ok()?;
    if health.get("ok").and_then(|v| v.as_bool()) == Some(true) {
        Some(client)
    } else {
        None
    }
}

fn fetch_ipc_context_document(client: &IpcClient) -> Result<ProjectDocument, String> {
    let ctx = client.get_json("/v1/context")?;
    let doc_val = ctx
        .get("document")
        .ok_or("ipc /v1/context missing document field")?;
    serde_json::from_value::<ProjectDocument>(doc_val.clone())
        .map_err(|e| format!("invalid document in /v1/context: {e}"))
}

fn parse_args(args: &[String]) -> Result<ServerMode, String> {
    let mut mode: Option<String> = None;
    let mut input: Option<PathBuf> = None;
    let mut output: Option<PathBuf> = None;
    let mut events: Option<PathBuf> = None;
    let mut project: Option<PathBuf> = None;
    let mut output_draft: Option<PathBuf> = None;
    let mut ipc_session: Option<PathBuf> = None;
    let mut attach_gui = false;

    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--mode" => {
                i += 1;
                mode = args.get(i).cloned();
            }
            "--input" => {
                i += 1;
                input = args.get(i).map(PathBuf::from);
            }
            "--output" => {
                i += 1;
                output = args.get(i).map(PathBuf::from);
            }
            "--events" => {
                i += 1;
                events = args.get(i).map(PathBuf::from);
            }
            "--project" => {
                i += 1;
                project = args.get(i).map(PathBuf::from);
            }
            "--output-draft" => {
                i += 1;
                output_draft = args.get(i).map(PathBuf::from);
            }
            "--ipc-session" => {
                i += 1;
                ipc_session = args.get(i).map(PathBuf::from);
            }
            "--attach-gui" => {
                attach_gui = true;
            }
            other => {
                return Err(format!("unknown argument: {other}"));
            }
        }
        i += 1;
    }

    if mode.as_deref() == Some("ephemeral") {
        let input_path = input.ok_or("ephemeral mode requires --input")?;
        let output_path = output.ok_or("ephemeral mode requires --output")?;
        Ok(ServerMode::Ephemeral {
            input_path,
            output_path,
            events_path: events,
        })
    } else {
        Ok(ServerMode::External {
            project_path: project,
            output_draft,
            ipc_session_path: ipc_session,
            attach_gui,
        })
    }
}

fn handle_json_rpc_request(
    req: &JsonRpcRequest,
    engine: &mut DraftToolEngine,
    mode: &ServerMode,
    ipc_client: &mut Option<IpcClient>,
) -> Option<serde_json::Value> {
    let id = req.id.clone()?;
    let result = match req.method.as_str() {
        "initialize" => serde_json::json!({
            "protocolVersion": "2024-11-05",
            "capabilities": { "tools": {} },
            "serverInfo": { "name": "hap-mcp", "version": env!("CARGO_PKG_VERSION") }
        }),
        "ping" => serde_json::json!({}),
        "tools/list" => {
            let tools: Vec<serde_json::Value> = draft_tool_definitions()
                .into_iter()
                .map(|def| {
                    serde_json::json!({
                        "name": def.name,
                        "description": def.description,
                        "inputSchema": def.parameters
                    })
                })
                .collect();
            serde_json::json!({ "tools": tools })
        }
        "tools/call" => {
            let tool_name = req
                .params
                .get("name")
                .and_then(|v| v.as_str())
                .unwrap_or_default();
            let args = req
                .params
                .get("arguments")
                .cloned()
                .unwrap_or_else(|| serde_json::json!({}));

            // Mode 2 長時間常駐での再同期リセット
            if let ServerMode::External {
                project_path,
                ipc_session_path,
                attach_gui,
                ..
            } = mode
                && engine.workspace.frozen_outcome.is_some()
                && (tool_name == "get_project_context" || tool_name == "reset_draft")
            {
                let expected_id = project_path
                    .as_ref()
                    .and_then(|p| load_project(p).ok().map(|l| l.document.id.to_string()));
                if let Some(client) = try_connect_ipc(
                    ipc_session_path.as_deref(),
                    *attach_gui,
                    expected_id.as_deref(),
                ) {
                    if let Ok(latest_doc) = fetch_ipc_context_document(&client) {
                        engine.reset_and_resync(latest_doc);
                        *ipc_client = Some(client);
                    } else {
                        engine.reset_draft_only();
                    }
                } else if let Some(pp) = project_path
                    && let Ok(loaded) = load_project(pp)
                {
                    *ipc_client = None;
                    engine.reset_and_resync(loaded.document);
                } else {
                    engine.reset_draft_only();
                }
            }

            let mut res = engine.execute_tool(tool_name, args);

            match mode {
                ServerMode::Ephemeral {
                    output_path,
                    events_path,
                    ..
                } => {
                    append_activity_event(events_path.as_deref(), tool_name, res.ok, &res.message);
                    if let Some(outcome) = &engine.workspace.frozen_outcome {
                        let _ = atomic_write_json(output_path, outcome);
                    } else if let Some(best) = &engine.workspace.best_valid_draft {
                        let preview = DraftTerminalOutcome::Submitted {
                            candidate: Box::new(best.clone()),
                            rationale: format!(
                                "（自動保存: ステップ {} の最良有効案）",
                                best.step_no
                            ),
                            rescued: true,
                            preview_only: !best.unsatisfied_must_ids.is_empty(),
                        };
                        let _ = atomic_write_json(output_path, &preview);
                    }
                }
                ServerMode::External {
                    project_path,
                    output_draft,
                    ..
                } => {
                    if let Some(DraftTerminalOutcome::Submitted {
                        candidate,
                        rationale,
                        preview_only,
                        ..
                    }) = &engine.workspace.frozen_outcome
                    {
                        let payload = PendingProposalFile {
                            project_id: engine.workspace.base_doc.id.to_string(),
                            base_revision: engine.workspace.base_doc.revision,
                            requirements_version: engine.requirements_version(),
                            preview_only: *preview_only,
                            rationale: rationale.clone(),
                            batch: candidate.patch_batch.clone(),
                        };

                        if let Some(client) = ipc_client.as_ref() {
                            match client.post_proposal(&payload) {
                                Ok((200, val)) => {
                                    res.data = val;
                                    res.message =
                                        "GUI IPC 経由で承認待ちへ提出しました".to_string();
                                }
                                Ok((status, val)) => {
                                    // 409 / 422 等は凍結解除して修正・再同期へ戻す
                                    engine.workspace.frozen_outcome = None;
                                    res.ok = false;
                                    res.terminal = false;
                                    res.should_stop_loop = false;
                                    res.data = val;
                                    res.message =
                                        format!("GUI IPC 検証で拒否されました (HTTP {status})");
                                }
                                Err(e) => {
                                    engine.workspace.frozen_outcome = None;
                                    res.ok = false;
                                    res.terminal = false;
                                    res.should_stop_loop = false;
                                    res.message = format!("GUI IPC 送信失敗: {e}");
                                }
                            }
                        } else {
                            // ファイルフォールバック時は元 .hap-savefile を絶対に上書きしない
                            let target = output_draft.clone().or_else(|| {
                                project_path.as_ref().map(|p| {
                                    let stem =
                                        p.file_stem().and_then(|s| s.to_str()).unwrap_or("project");
                                    p.with_file_name(format!("{stem}.pending-proposal.json"))
                                })
                            });
                            if let Some(target_path) = target {
                                let _ = atomic_write_json(&target_path, &payload);
                            }
                        }
                    }
                }
            }

            serde_json::json!({
                "content": [{
                    "type": "text",
                    "text": serde_json::to_string(&res).unwrap_or_default()
                }],
                "isError": !res.ok
            })
        }
        other => {
            return Some(serde_json::json!({
                "jsonrpc": "2.0",
                "id": id,
                "error": { "code": -32601, "message": format!("method not found: {other}") }
            }));
        }
    };

    Some(serde_json::json!({
        "jsonrpc": "2.0",
        "id": id,
        "result": result
    }))
}

fn load_initial_engine(mode: &ServerMode) -> Result<(DraftToolEngine, Option<IpcClient>), String> {
    match mode {
        ServerMode::Ephemeral { input_path, .. } => {
            let bytes = fs::read(input_path).map_err(|e| format!("read input failed: {e}"))?;
            let inp: EphemeralInput =
                serde_json::from_slice(&bytes).map_err(|e| format!("invalid input json: {e}"))?;
            Ok((
                DraftToolEngine::new(inp.document, inp.validation_config, inp.max_tool_steps),
                None,
            ))
        }
        ServerMode::External {
            project_path,
            ipc_session_path,
            attach_gui,
            ..
        } => {
            let loaded_file = match project_path {
                Some(pp) => {
                    Some(load_project(pp).map_err(|e| format!("load project failed: {e}"))?)
                }
                None => None,
            };
            let expected_id = loaded_file.as_ref().map(|l| l.document.id.to_string());
            if let Some(client) = try_connect_ipc(
                ipc_session_path.as_deref(),
                *attach_gui,
                expected_id.as_deref(),
            ) && let Ok(doc) = fetch_ipc_context_document(&client)
            {
                return Ok((
                    DraftToolEngine::with_default_steps(doc, ValidationConfig::default()),
                    Some(client),
                ));
            }
            if let Some(loaded) = loaded_file {
                Ok((
                    DraftToolEngine::with_default_steps(
                        loaded.document,
                        ValidationConfig::default(),
                    ),
                    None,
                ))
            } else {
                let doc = hap_model::fixtures::empty_project(
                    "External MCP Session",
                    hap_model::ModuleGrid::Shaku910 {},
                );
                Ok((
                    DraftToolEngine::with_default_steps(doc, ValidationConfig::default()),
                    None,
                ))
            }
        }
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let mode = match parse_args(&args) {
        Ok(m) => m,
        Err(e) => {
            eprintln!("hap-mcp: {e}");
            std::process::exit(2);
        }
    };
    let (mut engine, mut ipc_client) = match load_initial_engine(&mode) {
        Ok(e) => e,
        Err(e) => {
            eprintln!("hap-mcp: {e}");
            std::process::exit(1);
        }
    };

    let stdin = io::stdin();
    let mut stdout = io::stdout();
    for line in stdin.lock().lines() {
        let Ok(line) = line else {
            break;
        };
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let Ok(req) = serde_json::from_str::<JsonRpcRequest>(trimmed) else {
            let err_resp = serde_json::json!({
                "jsonrpc": "2.0",
                "id": serde_json::Value::Null,
                "error": { "code": -32700, "message": "parse error" }
            });
            let _ = writeln!(stdout, "{err_resp}");
            let _ = stdout.flush();
            continue;
        };
        if let Some(resp) = handle_json_rpc_request(&req, &mut engine, &mode, &mut ipc_client) {
            let _ = writeln!(stdout, "{resp}");
            let _ = stdout.flush();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use hap_model::ModuleGrid;
    use hap_model::fixtures::empty_project;

    #[test]
    fn stdio_json_rpc_initialize_tools_list_and_call_roundtrip() {
        let doc = empty_project("MCP Test", ModuleGrid::Shaku910 {});
        let mut engine = DraftToolEngine::with_default_steps(doc, ValidationConfig::default());
        let mut ipc_client = None;
        let mode = ServerMode::External {
            project_path: None,
            output_draft: None,
            ipc_session_path: None,
            attach_gui: false,
        };

        let init = JsonRpcRequest {
            jsonrpc: Some("2.0".to_string()),
            id: Some(serde_json::json!(1)),
            method: "initialize".to_string(),
            params: serde_json::json!({}),
        };
        let resp = handle_json_rpc_request(&init, &mut engine, &mode, &mut ipc_client).unwrap();
        assert_eq!(resp["result"]["serverInfo"]["name"], "hap-mcp");

        let list = JsonRpcRequest {
            jsonrpc: Some("2.0".to_string()),
            id: Some(serde_json::json!(2)),
            method: "tools/list".to_string(),
            params: serde_json::json!({}),
        };
        let list_resp =
            handle_json_rpc_request(&list, &mut engine, &mode, &mut ipc_client).unwrap();
        let tools = list_resp["result"]["tools"].as_array().unwrap();
        assert_eq!(tools.len(), 15);
        for t in tools {
            assert_eq!(t["inputSchema"]["type"], "object");
            assert!(t["inputSchema"]["properties"].is_object());
        }

        let call = JsonRpcRequest {
            jsonrpc: Some("2.0".to_string()),
            id: Some(serde_json::json!(3)),
            method: "tools/call".to_string(),
            params: serde_json::json!({
                "name": "get_project_context",
                "arguments": {}
            }),
        };
        let call_resp =
            handle_json_rpc_request(&call, &mut engine, &mode, &mut ipc_client).unwrap();
        assert_eq!(call_resp["result"]["isError"], false);
    }

    #[test]
    fn external_mode_file_fallback_never_modifies_source_savefile() {
        use hap_storage::save_project;
        use sha2::{Digest, Sha256};

        let dir = std::env::temp_dir().join(format!("hap-mcp-ro-test-{}", Uuid::new_v4()));
        fs::create_dir_all(&dir).unwrap();
        let src = dir.join("sample.hap-savefile");
        let doc = empty_project("RO Test", ModuleGrid::Shaku910 {});
        save_project(&src, &doc, &[]).unwrap();
        let before_hash = Sha256::digest(fs::read(&src).unwrap());

        let mode = ServerMode::External {
            project_path: Some(src.clone()),
            output_draft: None,
            ipc_session_path: None,
            attach_gui: false,
        };
        let (_engine, _client) = load_initial_engine(&mode).unwrap();
        let after_hash = Sha256::digest(fs::read(&src).unwrap());
        assert_eq!(before_hash, after_hash);
        let _ = fs::remove_dir_all(&dir);
    }
}
