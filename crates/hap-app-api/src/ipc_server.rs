use std::collections::HashMap;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use hap_ai::check_machine_must_requirements;
use hap_engine::{ChangeSource, EngineError, PatchBatch, PatchEngine};
use hap_model::ProjectDocument;
use hap_validator::{ValidationConfig, ValidationProfile};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// 008 §7.3 Loopback IPC リクエストボディ上限（4 MiB）。
pub const MAX_IPC_BODY_BYTES: usize = 4 * 1024 * 1024;
pub const IPC_PROTOCOL_VERSION: u32 = 1;

/// `ipc-session.json` ディスカバリーファイルスキーマ。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct IpcSessionInfo {
    pub pid: u32,
    pub port: u16,
    pub token: String,
    pub protocol_version: u32,
    pub project_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project_path: Option<String>,
}

/// 外部提案（`POST /v1/proposals` および `.pending-proposal.json` 共通契約）。
///
/// 009 01 §5.2: `requirements_version` を必須とし、外部の ValidationReport は受け付けない。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExternalProposalPayload {
    pub project_id: String,
    pub base_revision: u64,
    pub requirements_version: u64,
    #[serde(default)]
    pub preview_only: bool,
    pub rationale: String,
    pub batch: PatchBatch,
}

/// IPC / ファイル読込の検証結果（HTTP ステータス相当を保持）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IpcValidationOutcome {
    pub status_code: u16,
    pub reason: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub violation_ids: Vec<String>,
    pub preview_only: bool,
}

/// 定数時間バイト列比較（Bearer トークンタイミング攻撃対策）。
pub fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff: u8 = 0;
    for (x, y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

/// 暗号論的乱数 256-bit Bearer トークンを生成する。
pub fn generate_bearer_token() -> String {
    format!("{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple())
}

/// HTTP リクエストヘッダの防御チェック（Bearer 認証・Host 厳格限定・Origin 全拒否・ボディ上限）。
pub fn validate_ipc_http_headers(
    expected_port: u16,
    expected_token: &str,
    headers: &HashMap<String, String>,
    body_len: usize,
) -> Result<(), (u16, &'static str)> {
    if body_len > MAX_IPC_BODY_BYTES {
        return Err((413, "payload_too_large"));
    }
    if headers.keys().any(|k| k.eq_ignore_ascii_case("origin")) {
        return Err((403, "origin_header_forbidden"));
    }
    let expected_host = format!("127.0.0.1:{expected_port}");
    let host_ok = headers
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case("host"))
        .is_some_and(|(_, v)| v.trim() == expected_host);
    if !host_ok {
        return Err((403, "invalid_host_header"));
    }
    let auth_header = headers
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case("authorization"))
        .map(|(_, v)| v.trim());
    let Some(token) = auth_header.and_then(|v| v.strip_prefix("Bearer ")) else {
        return Err((401, "missing_bearer_token"));
    };
    if !constant_time_eq(token.as_bytes(), expected_token.as_bytes()) {
        return Err((401, "invalid_bearer_token"));
    }
    Ok(())
}

/// 009 01 §5.2 準拠の外部提案再検証（IPC・`.pending-proposal.json` 共通）。
///
/// 1. `project_id`, `base_revision`, `requirements_version` 不一致または既存承認待ちあり → `409 Conflict`
/// 2. GUI 側で `dry_run` + ロック + `hap-validator` + 機械判定可能必須照合を再実行
///    - Hard / ロック違反 → `422 Unprocessable Entity`
///    - 通常提出（`preview_only == false`）の必須違反 → `422 Unprocessable Entity`
/// 3. `preview_only == true` は Hard / ロック違反なしの場合のみ閲覧専用で受理（適用不可）
pub fn revalidate_external_proposal(
    current_doc: &ProjectDocument,
    validation_config: &ValidationConfig,
    has_pending_proposal: bool,
    payload: &ExternalProposalPayload,
) -> IpcValidationOutcome {
    let current_req_ver = current_doc
        .intake
        .as_ref()
        .map_or(0, |i| i.requirements_version);

    if has_pending_proposal {
        return IpcValidationOutcome {
            status_code: 409,
            reason: "pending_proposal_exists".to_string(),
            violation_ids: vec![],
            preview_only: false,
        };
    }
    if payload.project_id != current_doc.id.to_string()
        || payload.base_revision != current_doc.revision
        || payload.requirements_version != current_req_ver
    {
        return IpcValidationOutcome {
            status_code: 409,
            reason: format!(
                "version_conflict: expected project={} rev={} req_ver={}",
                current_doc.id, current_doc.revision, current_req_ver
            ),
            violation_ids: vec![],
            preview_only: false,
        };
    }

    let mut batch = payload.batch.clone();
    batch.source = ChangeSource::AiProposal;

    let mut engine = PatchEngine::new(current_doc.clone());
    engine.set_validation_config(validation_config.clone());
    let staged_doc = match engine.apply_with_profile(&batch, ValidationProfile::BlueprintFull) {
        Ok(_) => engine.document().clone(),
        Err(EngineError::LockedElementViolation { target_ids }) => {
            return IpcValidationOutcome {
                status_code: 422,
                reason: "locked_element_violation".to_string(),
                violation_ids: target_ids,
                preview_only: false,
            };
        }
        Err(EngineError::ValidationFailed(report)) => {
            let ids: Vec<String> = report
                .diagnostics
                .iter()
                .filter(|d| d.severity == hap_validator::Severity::Error)
                .map(|d| d.rule_id.clone())
                .collect();
            return IpcValidationOutcome {
                status_code: 422,
                reason: "hard_validation_failed".to_string(),
                violation_ids: ids,
                preview_only: false,
            };
        }
        Err(err) => {
            return IpcValidationOutcome {
                status_code: 422,
                reason: format!("engine_rejected: {err}"),
                violation_ids: vec![],
                preview_only: false,
            };
        }
    };

    let unsat_must = check_machine_must_requirements(&staged_doc, current_doc);
    if !unsat_must.is_empty() && !payload.preview_only {
        return IpcValidationOutcome {
            status_code: 422,
            reason: "must_requirements_unsatisfied".to_string(),
            violation_ids: unsat_must,
            preview_only: false,
        };
    }

    IpcValidationOutcome {
        status_code: 200,
        reason: if payload.preview_only {
            "accepted_preview_only".to_string()
        } else {
            "accepted".to_string()
        },
        violation_ids: unsat_must,
        preview_only: payload.preview_only,
    }
}

/// `.pending-proposal.json` を厳格スキーマ検証付きで読み込み、同一再検証ロジックへ通す。
pub fn load_and_validate_pending_proposal_file(
    path: &Path,
    current_doc: &ProjectDocument,
    validation_config: &ValidationConfig,
    has_pending_proposal: bool,
) -> Result<(ExternalProposalPayload, IpcValidationOutcome), String> {
    let bytes = fs::read(path).map_err(|e| format!("read pending proposal failed: {e}"))?;
    if bytes.len() > MAX_IPC_BODY_BYTES {
        return Err("payload_too_large (413)".to_string());
    }
    let payload: ExternalProposalPayload = serde_json::from_slice(&bytes).map_err(|e| {
        format!("invalid pending proposal schema (requirements_version required): {e}")
    })?;
    let outcome = revalidate_external_proposal(
        current_doc,
        validation_config,
        has_pending_proposal,
        &payload,
    );
    Ok((payload, outcome))
}

/// `ipc-session.json` を原子的書き込みする（Unix は `0600`、Windows はバックオフ付き置換）。
pub fn write_ipc_session_file(
    dir: &Path,
    info: &IpcSessionInfo,
) -> Result<PathBuf, std::io::Error> {
    fs::create_dir_all(dir)?;
    let target = dir.join("ipc-session.json");
    let tmp = dir.join(format!("ipc-session.tmp-{}", Uuid::new_v4()));
    let bytes = serde_json::to_vec_pretty(info)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
    {
        let mut opts = fs::OpenOptions::new();
        opts.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }
        let mut f = opts.open(&tmp)?;
        f.write_all(&bytes)?;
        f.sync_all()?;
    }
    if let Err(err) = hap_storage::atomic_replace_file(&tmp, &target) {
        let _ = fs::remove_file(&tmp);
        return Err(err);
    }
    Ok(target)
}

/// `ipc-session.json` を削除する。
pub fn remove_ipc_session_file(dir: &Path) {
    let target = dir.join("ipc-session.json");
    let _ = fs::remove_file(target);
}

/// 受理済み外部提案を `AppController` 側へ引き渡すコールバック型。
pub type ProposalAcceptedCallback =
    std::sync::Arc<dyn Fn(ExternalProposalPayload, IpcValidationOutcome) + Send + Sync>;

/// 実 Loopback HTTP/1.1 IPC サーバーが参照する共有状態。
pub struct IpcServerState {
    pub document: ProjectDocument,
    pub validation_config: ValidationConfig,
    pub has_pending_proposal: bool,
    pub last_accepted_proposal: Option<ExternalProposalPayload>,
    pub on_proposal_accepted: Option<ProposalAcceptedCallback>,
}

/// 起動中の Loopback IPC サーバーハンドル（Drop / shutdown で停止・discovery 削除）。
pub struct LoopbackIpcHandle {
    pub port: u16,
    pub token: String,
    pub session_dir: Option<PathBuf>,
    shutdown_tx: Option<tokio::sync::oneshot::Sender<()>>,
}

impl LoopbackIpcHandle {
    pub fn shutdown(mut self) {
        if let Some(tx) = self.shutdown_tx.take() {
            let _ = tx.send(());
        }
        if let Some(dir) = self.session_dir.as_deref() {
            remove_ipc_session_file(dir);
        }
    }
}

impl Drop for LoopbackIpcHandle {
    fn drop(&mut self) {
        if let Some(tx) = self.shutdown_tx.take() {
            let _ = tx.send(());
        }
        if let Some(dir) = self.session_dir.as_deref() {
            remove_ipc_session_file(dir);
        }
    }
}

async fn write_http_json(
    stream: &mut tokio::net::TcpStream,
    status: u16,
    reason: &str,
    body: &serde_json::Value,
) {
    use tokio::io::AsyncWriteExt;
    let payload = serde_json::to_vec(body).unwrap_or_default();
    let header = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        payload.len()
    );
    let _ = stream.write_all(header.as_bytes()).await;
    let _ = stream.write_all(&payload).await;
    let _ = stream.flush().await;
}

async fn handle_ipc_connection(
    mut stream: tokio::net::TcpStream,
    expected_port: u16,
    expected_token: String,
    state: std::sync::Arc<std::sync::Mutex<IpcServerState>>,
) {
    use tokio::io::AsyncReadExt;
    let read_res = tokio::time::timeout(std::time::Duration::from_secs(10), async {
        let mut buf = Vec::with_capacity(4096);
        let mut chunk = [0u8; 4096];
        let header_end;
        loop {
            match stream.read(&mut chunk).await {
                Ok(0) => return None,
                Ok(n) => {
                    buf.extend_from_slice(&chunk[..n]);
                    if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                        header_end = pos + 4;
                        break;
                    }
                    if buf.len() > 64 * 1024 {
                        return Some(Err((431u16, "headers_too_large")));
                    }
                }
                Err(_) => return None,
            }
        }

        let header_text = String::from_utf8_lossy(&buf[..header_end]).into_owned();
        let mut lines = header_text.split("\r\n");
        let req_line = lines.next()?.to_string();
        let mut parts = req_line.split_whitespace();
        let method = parts.next().unwrap_or_default().to_string();
        let path = parts.next().unwrap_or_default().to_string();

        let mut headers = HashMap::new();
        let mut content_length: usize = 0;
        for line in lines {
            if line.is_empty() {
                continue;
            }
            let Some((k, v)) = line.split_once(':') else {
                return Some(Err((400, "malformed_header")));
            };
            let key = k.trim().to_ascii_lowercase();
            let val = v.trim().to_string();
            if key == "transfer-encoding" {
                return Some(Err((400, "transfer_encoding_not_supported")));
            }
            if matches!(
                key.as_str(),
                "host" | "authorization" | "content-length" | "origin"
            ) && headers.contains_key(&key)
            {
                return Some(Err((400, "duplicate_security_header")));
            }
            if key == "content-length" {
                content_length = match val.parse::<usize>() {
                    Ok(v) => v,
                    Err(_) => return Some(Err((400, "invalid_content_length"))),
                };
            }
            headers.insert(key, val);
        }

        if let Err((code, reason)) =
            validate_ipc_http_headers(expected_port, &expected_token, &headers, content_length)
        {
            return Some(Err((code, reason)));
        }

        let mut body = buf[header_end..].to_vec();
        while body.len() < content_length {
            match stream.read(&mut chunk).await {
                Ok(0) => break,
                Ok(n) => {
                    body.extend_from_slice(&chunk[..n]);
                    if body.len() > MAX_IPC_BODY_BYTES {
                        return Some(Err((413, "payload_too_large")));
                    }
                }
                Err(_) => return None,
            }
        }
        body.truncate(content_length);
        Some(Ok((method, path, body)))
    })
    .await;

    let (method, path, body) = match read_res {
        Ok(Some(Ok(req))) => req,
        Ok(Some(Err((code, reason)))) => {
            write_http_json(
                &mut stream,
                code,
                reason,
                &serde_json::json!({ "error": reason }),
            )
            .await;
            return;
        }
        Ok(None) => return,
        Err(_) => {
            write_http_json(
                &mut stream,
                408,
                "Request Timeout",
                &serde_json::json!({ "error": "request_timeout" }),
            )
            .await;
            return;
        }
    };

    match (method.as_str(), path.as_str()) {
        ("GET", "/v1/health") => {
            let body = {
                let snap = state.lock().expect("ipc state lock");
                let req_ver = snap
                    .document
                    .intake
                    .as_ref()
                    .map_or(0, |i| i.requirements_version);
                serde_json::json!({
                    "ok": true,
                    "protocol_version": IPC_PROTOCOL_VERSION,
                    "project_id": snap.document.id.to_string(),
                    "revision": snap.document.revision,
                    "requirements_version": req_ver,
                    "has_pending_proposal": snap.has_pending_proposal,
                })
            };
            write_http_json(&mut stream, 200, "OK", &body).await;
        }
        ("GET", "/v1/context") => {
            let body = {
                let snap = state.lock().expect("ipc state lock");
                let sanitized = hap_ai::build_sanitized_intake_context(&snap.document, false);
                let mut doc_sanitized = snap.document.clone();
                if let Some(intake) = doc_sanitized.intake.as_mut() {
                    intake.answers.clear();
                    intake.requirements = sanitized.requirements.clone();
                    intake.assumptions = sanitized.assumptions.clone();
                }
                serde_json::json!({
                    "project_id": snap.document.id.to_string(),
                    "revision": snap.document.revision,
                    "requirements_version": sanitized.requirements_version,
                    "site": snap.document.site,
                    "locks": snap.document.locks,
                    "design_brief": snap.document.design_brief,
                    "sanitized_intake": sanitized,
                    "document": doc_sanitized,
                })
            };
            write_http_json(&mut stream, 200, "OK", &body).await;
        }
        ("POST", "/v1/proposals") => {
            let payload: ExternalProposalPayload = match serde_json::from_slice(&body) {
                Ok(p) => p,
                Err(e) => {
                    write_http_json(
                        &mut stream,
                        400,
                        "Bad Request",
                        &serde_json::json!({ "error": format!("invalid schema: {e}") }),
                    )
                    .await;
                    return;
                }
            };
            let (outcome, callback) = {
                let mut snap = state.lock().expect("ipc state lock");
                let out = revalidate_external_proposal(
                    &snap.document,
                    &snap.validation_config,
                    snap.has_pending_proposal,
                    &payload,
                );
                let cb = if out.status_code == 200 {
                    snap.has_pending_proposal = true;
                    snap.last_accepted_proposal = Some(payload.clone());
                    snap.on_proposal_accepted.clone()
                } else {
                    None
                };
                (out, cb)
            };
            if let Some(cb) = callback {
                cb(payload, outcome.clone());
            }
            write_http_json(
                &mut stream,
                outcome.status_code,
                &outcome.reason,
                &serde_json::to_value(&outcome).unwrap_or_default(),
            )
            .await;
        }
        _ => {
            write_http_json(
                &mut stream,
                404,
                "Not Found",
                &serde_json::json!({ "error": "not_found" }),
            )
            .await;
        }
    }
}

/// `127.0.0.1:0` で Loopback IPC サーバーを起動する（`external_mcp_enabled == true` のときのみ呼ぶ）。
pub async fn start_loopback_ipc_server(
    state: std::sync::Arc<std::sync::Mutex<IpcServerState>>,
    session_dir: Option<PathBuf>,
    project_path: Option<String>,
) -> std::io::Result<LoopbackIpcHandle> {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let port = listener.local_addr()?.port();
    let token = generate_bearer_token();

    if let Some(dir) = session_dir.as_deref() {
        let project_id = state
            .lock()
            .expect("ipc state lock")
            .document
            .id
            .to_string();
        let info = IpcSessionInfo {
            pid: std::process::id(),
            port,
            token: token.clone(),
            protocol_version: IPC_PROTOCOL_VERSION,
            project_id,
            project_path,
        };
        write_ipc_session_file(dir, &info)?;
    }

    let (shutdown_tx, mut shutdown_rx) = tokio::sync::oneshot::channel::<()>();
    let token_clone = token.clone();
    tokio::spawn(async move {
        loop {
            tokio::select! {
                _ = &mut shutdown_rx => break,
                accepted = listener.accept() => {
                    if let Ok((stream, _)) = accepted {
                        let st = state.clone();
                        let tk = token_clone.clone();
                        tokio::spawn(handle_ipc_connection(stream, port, tk, st));
                    }
                }
            }
        }
    });

    Ok(LoopbackIpcHandle {
        port,
        token,
        session_dir,
        shutdown_tx: Some(shutdown_tx),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use hap_engine::PatchOp;
    use hap_model::{
        EvaluationCategory, ModuleGrid, ProjectIntake, RequirementItem, RequirementPolarity,
        RequirementPredicate, RequirementPriority, RequirementTimeScope, RoomKind,
        fixtures::empty_project,
    };

    #[test]
    fn ipc_header_defense_blocks_auth_host_origin_and_size() {
        let token = generate_bearer_token();
        let port = 43210;

        let mut h = HashMap::new();
        h.insert("Host".to_string(), format!("127.0.0.1:{port}"));
        h.insert("Authorization".to_string(), format!("Bearer {token}"));
        assert!(validate_ipc_http_headers(port, &token, &h, 100).is_ok());

        // 413
        assert_eq!(
            validate_ipc_http_headers(port, &token, &h, MAX_IPC_BODY_BYTES + 1),
            Err((413, "payload_too_large"))
        );

        // 403 Origin
        let mut h_orig = h.clone();
        h_orig.insert("Origin".to_string(), "http://evil.example".to_string());
        assert_eq!(
            validate_ipc_http_headers(port, &token, &h_orig, 100),
            Err((403, "origin_header_forbidden"))
        );

        // 403 Host
        let mut h_host = h.clone();
        h_host.insert("Host".to_string(), "evil.example:43210".to_string());
        assert_eq!(
            validate_ipc_http_headers(port, &token, &h_host, 100),
            Err((403, "invalid_host_header"))
        );

        // 401 token mismatch
        let mut h_bad = h;
        h_bad.insert("Authorization".to_string(), "Bearer wrong".to_string());
        assert_eq!(
            validate_ipc_http_headers(port, &token, &h_bad, 100),
            Err((401, "invalid_bearer_token"))
        );
    }

    #[test]
    fn external_proposal_revalidation_enforces_409_422_and_preview_only() {
        let mut doc = empty_project("IPC", ModuleGrid::Shaku910 {});
        doc.intake = Some(ProjectIntake {
            requirements_version: 2,
            requirements: vec![RequirementItem {
                id: "REQ-BED".to_string(),
                source_answer_ids: vec![],
                category: EvaluationCategory::PlanRationalityA,
                purpose: "寝室1室以上".to_string(),
                means: None,
                target_room_ids: vec![],
                phase_scope: RequirementTimeScope::Current,
                priority: RequirementPriority::Must,
                polarity: RequirementPolarity::Affirm,
                predicate: RequirementPredicate::RoomCount {
                    room_kind: RoomKind::Bedroom,
                    floor_index: None,
                    min_count: 1,
                    max_count: None,
                },
                confirmed_by: None,
                rationale: String::new(),
                not_applicable: false,
            }],
            ..Default::default()
        });

        let payload = ExternalProposalPayload {
            project_id: doc.id.to_string(),
            base_revision: doc.revision,
            requirements_version: 1, // 古い版 -> 409
            preview_only: false,
            rationale: "test".to_string(),
            batch: PatchBatch {
                idempotency_key: "k1".to_string(),
                source: ChangeSource::AiProposal,
                description: "noop".to_string(),
                operations: vec![PatchOp::UpdateDesignBrief { brief: None }],
            },
        };
        let r_409 =
            revalidate_external_proposal(&doc, &ValidationConfig::default(), false, &payload);
        assert_eq!(r_409.status_code, 409);

        // 既存承認待ちあり -> 409
        let mut p_ok_ver = payload;
        p_ok_ver.requirements_version = 2;
        let r_pending =
            revalidate_external_proposal(&doc, &ValidationConfig::default(), true, &p_ok_ver);
        assert_eq!(r_pending.status_code, 409);

        // 通常提出で必須違反 -> 422
        let r_422 =
            revalidate_external_proposal(&doc, &ValidationConfig::default(), false, &p_ok_ver);
        assert_eq!(r_422.status_code, 422);
        assert_eq!(r_422.violation_ids, vec!["REQ-BED"]);

        // preview_only = true は閲覧専用で200受理
        let mut p_prev = p_ok_ver;
        p_prev.preview_only = true;
        let r_prev =
            revalidate_external_proposal(&doc, &ValidationConfig::default(), false, &p_prev);
        assert_eq!(r_prev.status_code, 200);
        assert!(r_prev.preview_only);
    }

    async fn send_raw_get(port: u16, path: &str, extra_headers: &str) -> String {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let mut s = tokio::net::TcpStream::connect(("127.0.0.1", port))
            .await
            .unwrap();
        let req = format!(
            "GET {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n{extra_headers}Connection: close\r\n\r\n"
        );
        s.write_all(req.as_bytes()).await.unwrap();
        let mut resp = String::new();
        s.read_to_string(&mut resp).await.unwrap();
        resp
    }

    #[tokio::test]
    async fn loopback_ipc_server_serves_health_context_and_cleans_session_file() {
        let dir = std::env::temp_dir().join(format!("hap-ipc-srv-test-{}", Uuid::new_v4()));
        let doc = empty_project("IPC Live", ModuleGrid::Shaku910 {});
        let state = std::sync::Arc::new(std::sync::Mutex::new(IpcServerState {
            document: doc.clone(),
            validation_config: ValidationConfig::default(),
            has_pending_proposal: false,
            last_accepted_proposal: None,
            on_proposal_accepted: None,
        }));

        let handle = start_loopback_ipc_server(state, Some(dir.clone()), None)
            .await
            .unwrap();
        let session_path = dir.join("ipc-session.json");
        assert!(session_path.exists());

        // 401 without token
        let unauth = send_raw_get(handle.port, "/v1/health", "").await;
        assert!(unauth.starts_with("HTTP/1.1 401 "));

        // 403 with Origin header
        let origin_res = send_raw_get(
            handle.port,
            "/v1/health",
            &format!(
                "Authorization: Bearer {}\r\nOrigin: http://evil.example\r\n",
                handle.token
            ),
        )
        .await;
        assert!(origin_res.starts_with("HTTP/1.1 403 "));

        // 200 valid request
        let ok_res = send_raw_get(
            handle.port,
            "/v1/health",
            &format!("Authorization: Bearer {}\r\n", handle.token),
        )
        .await;
        assert!(ok_res.starts_with("HTTP/1.1 200 "));
        assert!(ok_res.contains(&doc.id.to_string()));

        // 400 duplicate Host header
        let dup_host = send_raw_get(
            handle.port,
            "/v1/health",
            &format!(
                "host: 127.0.0.1:{}\r\nAuthorization: Bearer {}\r\n",
                handle.port, handle.token
            ),
        )
        .await;
        assert!(dup_host.starts_with("HTTP/1.1 400 "));

        // 400 transfer-encoding chunked
        let chunked = send_raw_get(
            handle.port,
            "/v1/health",
            &format!(
                "Transfer-Encoding: chunked\r\nAuthorization: Bearer {}\r\n",
                handle.token
            ),
        )
        .await;
        assert!(chunked.starts_with("HTTP/1.1 400 "));

        // 400 invalid content-length
        let bad_cl = send_raw_get(
            handle.port,
            "/v1/health",
            &format!(
                "Content-Length: abc\r\nAuthorization: Bearer {}\r\n",
                handle.token
            ),
        )
        .await;
        assert!(bad_cl.starts_with("HTTP/1.1 400 "));

        handle.shutdown();
        assert!(!session_path.exists());
        let _ = fs::remove_dir_all(&dir);
    }
}
