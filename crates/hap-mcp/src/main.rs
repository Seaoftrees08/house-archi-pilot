use std::fs::{self, File, OpenOptions};
use std::io::{self, BufRead, Write};
use std::path::{Path, PathBuf};

use hap_ai::{DraftTerminalOutcome, DraftToolEngine, draft_tool_names};
use hap_engine::PatchBatch;
use hap_model::ProjectDocument;
use hap_storage::load_project;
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
        attach_gui: bool,
    },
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
    if let Err(err) = fs::rename(&tmp, path) {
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

fn parse_args(args: &[String]) -> Result<ServerMode, String> {
    let mut mode: Option<String> = None;
    let mut input: Option<PathBuf> = None;
    let mut output: Option<PathBuf> = None;
    let mut events: Option<PathBuf> = None;
    let mut project: Option<PathBuf> = None;
    let mut output_draft: Option<PathBuf> = None;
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
            attach_gui,
        })
    }
}

fn handle_json_rpc_request(
    req: &JsonRpcRequest,
    engine: &mut DraftToolEngine,
    mode: &ServerMode,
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
            let tools: Vec<serde_json::Value> = draft_tool_names()
                .iter()
                .map(|name| {
                    serde_json::json!({
                        "name": name,
                        "description": format!("house-archi-pilot DraftToolEngine tool: {name}"),
                        "inputSchema": { "type": "object" }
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
            if matches!(mode, ServerMode::External { .. })
                && engine.workspace.frozen_outcome.is_some()
                && (tool_name == "get_project_context" || tool_name == "reset_draft")
            {
                if let ServerMode::External {
                    project_path: Some(pp),
                    ..
                } = mode
                    && let Ok(loaded) = load_project(pp)
                {
                    engine.reset_and_resync(loaded.document);
                } else {
                    engine.reset_draft_only();
                }
            }

            let res = engine.execute_tool(tool_name, args);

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
                        // ファイルフォールバック時は元 .hap-savefile を絶対に上書きしない
                        let target = output_draft.clone().or_else(|| {
                            project_path.as_ref().map(|p| {
                                let stem =
                                    p.file_stem().and_then(|s| s.to_str()).unwrap_or("project");
                                p.with_file_name(format!("{stem}.pending-proposal.json"))
                            })
                        });
                        if let Some(target_path) = target {
                            let file_payload = PendingProposalFile {
                                project_id: engine.workspace.base_doc.id.to_string(),
                                base_revision: engine.workspace.base_doc.revision,
                                requirements_version: engine.requirements_version(),
                                preview_only: *preview_only,
                                rationale: rationale.clone(),
                                batch: candidate.patch_batch.clone(),
                            };
                            let _ = atomic_write_json(&target_path, &file_payload);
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

fn load_initial_engine(mode: &ServerMode) -> Result<DraftToolEngine, String> {
    match mode {
        ServerMode::Ephemeral { input_path, .. } => {
            let bytes = fs::read(input_path).map_err(|e| format!("read input failed: {e}"))?;
            let inp: EphemeralInput =
                serde_json::from_slice(&bytes).map_err(|e| format!("invalid input json: {e}"))?;
            Ok(DraftToolEngine::new(
                inp.document,
                inp.validation_config,
                inp.max_tool_steps,
            ))
        }
        ServerMode::External {
            project_path,
            attach_gui,
            ..
        } => {
            if *attach_gui && let Some(pp) = project_path {
                let loaded = load_project(pp).map_err(|e| format!("load project failed: {e}"))?;
                return Ok(DraftToolEngine::with_default_steps(
                    loaded.document,
                    ValidationConfig::default(),
                ));
            }
            if let Some(pp) = project_path {
                let loaded = load_project(pp).map_err(|e| format!("load project failed: {e}"))?;
                Ok(DraftToolEngine::with_default_steps(
                    loaded.document,
                    ValidationConfig::default(),
                ))
            } else {
                let doc = hap_model::fixtures::empty_project(
                    "External MCP Session",
                    hap_model::ModuleGrid::Shaku910 {},
                );
                Ok(DraftToolEngine::with_default_steps(
                    doc,
                    ValidationConfig::default(),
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
    let mut engine = match load_initial_engine(&mode) {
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
        if let Some(resp) = handle_json_rpc_request(&req, &mut engine, &mode) {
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
        let mode = ServerMode::External {
            project_path: None,
            output_draft: None,
            attach_gui: false,
        };

        let init = JsonRpcRequest {
            jsonrpc: Some("2.0".to_string()),
            id: Some(serde_json::json!(1)),
            method: "initialize".to_string(),
            params: serde_json::json!({}),
        };
        let resp = handle_json_rpc_request(&init, &mut engine, &mode).unwrap();
        assert_eq!(resp["result"]["serverInfo"]["name"], "hap-mcp");

        let list = JsonRpcRequest {
            jsonrpc: Some("2.0".to_string()),
            id: Some(serde_json::json!(2)),
            method: "tools/list".to_string(),
            params: serde_json::json!({}),
        };
        let list_resp = handle_json_rpc_request(&list, &mut engine, &mode).unwrap();
        assert_eq!(list_resp["result"]["tools"].as_array().unwrap().len(), 15);

        let call = JsonRpcRequest {
            jsonrpc: Some("2.0".to_string()),
            id: Some(serde_json::json!(3)),
            method: "tools/call".to_string(),
            params: serde_json::json!({
                "name": "get_project_context",
                "arguments": {}
            }),
        };
        let call_resp = handle_json_rpc_request(&call, &mut engine, &mode).unwrap();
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
            attach_gui: false,
        };
        let _engine = load_initial_engine(&mode).unwrap();
        let after_hash = Sha256::digest(fs::read(&src).unwrap());
        assert_eq!(before_hash, after_hash);
        let _ = fs::remove_dir_all(&dir);
    }
}
