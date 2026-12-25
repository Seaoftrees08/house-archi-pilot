use std::fs;
use std::path::PathBuf;
use std::sync::Arc;

use hap_ai::{
    AiOrchestrator, AiProviderError, AiSettings, AiWorkflowState, CredentialError, CredentialStore,
    EncryptedVaultCredentialStore, InMemoryCredentialStore, InMemoryVaultBackend, LlmResponse,
    ManagedCredentialStore, MockLlmProvider, ProposeLayoutPatchArgs, ProviderFactory, ProviderKind,
    ProviderProfile, SecretRef, TokenUsage, VaultStatusMode, fetch_agy_cli_models,
    fetch_provider_models, validate_cli_command,
};
use hap_engine::{PatchEngine, PatchOp};
use hap_model::fixtures::sample_two_story_house;
use hap_model::{
    Mm, Opening, OpeningId, OpeningKind, Point2, SwingDirection, SwingSide, Wall, WallId, WallRole,
};
use hap_validator::Severity;
use serde_json::json;
use uuid::Uuid;
use wiremock::matchers::{header, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

struct TempDirGuard {
    path: PathBuf,
}

impl TempDirGuard {
    fn new(prefix: &str) -> Self {
        let path = std::env::temp_dir().join(format!("{prefix}-{}", Uuid::new_v4()));
        fs::create_dir_all(&path).unwrap();
        Self { path }
    }
}

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

#[test]
fn t_18_01_encrypted_vault_roundtrip_tamper_passphrase_and_legacy_migration() {
    let dir = TempDirGuard::new("hap-t18-01");
    let vault_path = dir.path.join("ai-secrets.vault");
    let backend = Arc::new(InMemoryVaultBackend::new());
    let dummy_secret = ["dummy", "vault", "sample", "123456"].join("-");
    let dummy_secret = dummy_secret.as_str();

    // 1. OSマスター鍵モードでの初回作成・保存・暗号化確認
    {
        let store = EncryptedVaultCredentialStore::open_or_init(
            vault_path.clone(),
            backend.clone(),
            Some(backend.clone()),
        )
        .expect("vault init must succeed");
        assert_eq!(store.vault_status(), VaultStatusMode::OsMasterKey);
        assert!(backend.has_master_key());

        store
            .store_secret("openai_default", dummy_secret)
            .expect("store_secret must succeed");
        assert_eq!(
            store
                .resolve_secret(&SecretRef {
                    key_id: "openai_default".to_string()
                })
                .as_deref(),
            Some(dummy_secret)
        );
    }

    let raw_vault = fs::read_to_string(&vault_path).expect("vault file must exist");
    assert!(
        !raw_vault.contains(dummy_secret),
        "vault must not contain plaintext secret"
    );
    assert!(raw_vault.contains("\"os_master_key\""));

    // 2. 再オープンでの復元確認
    {
        let reopened = EncryptedVaultCredentialStore::open_or_init(
            vault_path.clone(),
            backend.clone(),
            Some(backend.clone()),
        )
        .expect("vault reopen must succeed");
        assert_eq!(
            reopened
                .resolve_secret(&SecretRef {
                    key_id: "openai_default".to_string()
                })
                .as_deref(),
            Some(dummy_secret)
        );

        // 3. Argon2id パスフレーズ保護への切り替え → OSマスター鍵削除
        reopened
            .set_passphrase(Some("correct-horse-battery-staple"))
            .expect("set_passphrase must succeed");
        assert_eq!(reopened.vault_status(), VaultStatusMode::PassphraseUnlocked);
        assert!(
            !backend.has_master_key(),
            "os master key must be removed in passphrase mode"
        );
    }

    // 4. パスフレーズモードで再オープンするとロック状態になる
    let locked_store = EncryptedVaultCredentialStore::open_or_init(
        vault_path.clone(),
        backend.clone(),
        Some(backend.clone()),
    )
    .expect("passphrase vault open must succeed in locked state");
    assert_eq!(
        locked_store.vault_status(),
        VaultStatusMode::PassphraseLocked
    );
    assert!(locked_store.is_vault_locked());
    assert!(
        locked_store
            .resolve_secret(&SecretRef {
                key_id: "openai_default".to_string()
            })
            .is_none()
    );
    assert!(matches!(
        locked_store.store_secret("other", "val"),
        Err(CredentialError::VaultLocked)
    ));

    // 誤パスフレーズ拒否
    assert!(matches!(
        locked_store.unlock_with_passphrase("wrong-pass"),
        Err(CredentialError::InvalidPassphrase)
    ));

    // 正パスフレーズ解除
    locked_store
        .unlock_with_passphrase("correct-horse-battery-staple")
        .expect("unlock must succeed");
    assert_eq!(
        locked_store.vault_status(),
        VaultStatusMode::PassphraseUnlocked
    );
    assert_eq!(
        locked_store
            .resolve_secret(&SecretRef {
                key_id: "openai_default".to_string()
            })
            .as_deref(),
        Some(dummy_secret)
    );

    // 5. OSマスター鍵モードへ戻す + レガシーキー移行
    locked_store
        .set_passphrase(None)
        .expect("clear passphrase must succeed");
    assert_eq!(locked_store.vault_status(), VaultStatusMode::OsMasterKey);
    assert!(backend.has_master_key());

    let legacy_val = ["dummy", "legacy", "gemini", "val"].join("-");
    backend.insert_legacy_secret("legacy_gemini", &legacy_val);
    let migrated = locked_store
        .migrate_legacy_keys(&["legacy_gemini".to_string()])
        .expect("legacy migration must succeed");
    assert_eq!(migrated, 1);
    assert!(
        !backend.has_legacy_secret("legacy_gemini"),
        "legacy entry must be deleted after migration"
    );
    assert_eq!(
        locked_store
            .resolve_secret(&SecretRef {
                key_id: "legacy_gemini".to_string()
            })
            .as_deref(),
        Some(legacy_val.as_str())
    );

    // 6. 改ざんファイル検知（AEAD 拒否）
    let mut env_json: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&vault_path).unwrap()).unwrap();
    env_json["ciphertext_b64"] = json!("AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA");
    fs::write(
        &vault_path,
        serde_json::to_string_pretty(&env_json).unwrap(),
    )
    .unwrap();
    let tampered = EncryptedVaultCredentialStore::open_or_init(vault_path.clone(), backend, None);
    assert!(matches!(tampered, Err(CredentialError::VaultCorrupted(_))));

    // 7. OS 鍵ストア利用不可時に平文フォールバックしない
    let unavailable = Arc::new(InMemoryVaultBackend::unavailable(
        "dbus secret service missing",
    ));
    let unavailable_path = dir.path.join("unavailable.vault");
    let res =
        EncryptedVaultCredentialStore::open_or_init(unavailable_path.clone(), unavailable, None);
    assert!(matches!(res, Err(CredentialError::VaultUnavailable(_))));
    assert!(!unavailable_path.exists());
}

#[tokio::test]
async fn t_18_02_fetch_provider_models_and_secret_redaction() {
    let server = MockServer::start().await;
    let secret = ["dummy", "fetch", "val", "999"].join("-");
    let secret = secret.as_str();

    // OpenAI / Antigravity 互換 /v1/models
    Mock::given(method("GET"))
        .and(path("/v1/models"))
        .and(header("authorization", format!("Bearer {secret}")))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "data": [
                { "id": "gpt-5" },
                { "id": "gemini-4-hydrogen" }
            ]
        })))
        .mount(&server)
        .await;

    let openai_models = fetch_provider_models(
        ProviderKind::OpenAi,
        Some(format!("{}/v1", server.uri())),
        Some(secret.to_string()),
        10,
    )
    .await
    .expect("openai fetch models");
    assert_eq!(openai_models, vec!["gpt-5", "gemini-4-hydrogen"]);

    // Antigravity は公式 agy CLI のみ許可し、HTTP エンドポイント指定を拒否する（BAN防止）
    let ag_http_err = fetch_provider_models(
        ProviderKind::Antigravity,
        Some(format!("{}/v1", server.uri())),
        None,
        10,
    )
    .await
    .expect_err("antigravity HTTP endpoint must be rejected");
    assert!(ag_http_err.to_string().contains("agy"));

    // Gemini /v1beta/models
    Mock::given(method("GET"))
        .and(path("/v1beta/models"))
        .and(header("x-goog-api-key", secret))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "models": [
                { "name": "models/gemini-2.5-pro" },
                { "name": "models/gemini-2.5-flash" }
            ]
        })))
        .mount(&server)
        .await;

    let gemini_models = fetch_provider_models(
        ProviderKind::Gemini,
        Some(server.uri()),
        Some(secret.to_string()),
        10,
    )
    .await
    .expect("gemini fetch models");
    assert_eq!(gemini_models, vec!["gemini-2.5-pro", "gemini-2.5-flash"]);

    // Ollama /api/tags フォールバック
    let ollama_server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/v1/models"))
        .respond_with(ResponseTemplate::new(404))
        .mount(&ollama_server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/tags"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "models": [
                { "name": "qwen2.5-coder:14b" },
                { "name": "gemma3:12b" }
            ]
        })))
        .mount(&ollama_server)
        .await;

    let ollama_models = fetch_provider_models(
        ProviderKind::LocalLlm,
        Some(format!("{}/v1", ollama_server.uri())),
        None,
        10,
    )
    .await
    .expect("ollama fetch models");
    assert_eq!(ollama_models, vec!["qwen2.5-coder:14b", "gemma3:12b"]);

    // エラー時シークレットマスク
    let err_server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/v1/models"))
        .respond_with(
            ResponseTemplate::new(500)
                .set_body_string(format!("upstream error with token {secret}")),
        )
        .mount(&err_server)
        .await;
    let err = fetch_provider_models(
        ProviderKind::OpenCode,
        Some(format!("{}/v1", err_server.uri())),
        Some(secret.to_string()),
        10,
    )
    .await
    .expect_err("500 must error");
    let msg = err.to_string();
    assert!(!msg.contains(secret), "secret leaked in error: {msg}");
    assert!(msg.contains("[REDACTED]"));

    // Antigravity の HTTP エンドポイントは設定検証でも拒否されること
    let ag_bad_settings = AiSettings {
        active_profile_id: Some("ag-bad".to_string()),
        profiles: vec![ProviderProfile {
            id: "ag-bad".to_string(),
            kind: ProviderKind::Antigravity,
            display_name: "Bad".to_string(),
            model_name: "gemini-4-hydrogen-medium".to_string(),
            endpoint_url: Some("http://localhost:8080/v1".to_string()),
            cli_command: Some("agy".to_string()),
            cli_args: vec![],
            secret_ref: None,
            timeout_secs: 60,
        }],
        registered_secret_keys: vec![],
        max_retries: 2,
        ..AiSettings::default()
    };
    assert!(ag_bad_settings.validate().is_err());

    // OpenCode の非ループバック http は拒否されること
    let opencode_bad = AiSettings {
        active_profile_id: Some("oc-bad".to_string()),
        profiles: vec![ProviderProfile {
            id: "oc-bad".to_string(),
            kind: ProviderKind::OpenCode,
            display_name: "Bad".to_string(),
            model_name: "gpt-5".to_string(),
            endpoint_url: Some("http://example.com/v1".to_string()),
            cli_command: None,
            cli_args: vec![],
            secret_ref: None,
            timeout_secs: 60,
        }],
        registered_secret_keys: vec![],
        max_retries: 2,
        ..AiSettings::default()
    };
    assert!(opencode_bad.validate().is_err());

    let err_local = fetch_provider_models(
        ProviderKind::OpenCode,
        Some("http://example.com/v1".to_string()),
        None,
        10,
    )
    .await
    .expect_err("non-loopback http must be rejected");
    assert!(matches!(err_local, AiProviderError::NetworkBlockedForLocal));

    // 公式 agy CLI の allow-list・agy models・stream-json ヘッドレス実行アダプタ検証（モックバイナリ）
    assert!(validate_cli_command("agy").is_ok());
    let helper_dir = TempDirGuard::new("hap-agy-cli-mock");
    let src_path = helper_dir.path.join("agy_mock.rs");
    let bin_path = helper_dir.path.join(if cfg!(windows) {
        "agy_mock.exe"
    } else {
        "agy_mock"
    });
    let doc = sample_two_story_house();
    let f1_id = doc.building.floors[0].id;
    let wall_json = serde_json::to_string(&ProposeLayoutPatchArgs {
        patches: vec![PatchOp::AddWall {
            floor_id: f1_id,
            wall: Wall {
                id: WallId::new_v4(),
                start: Point2::new(5_460, 3_640),
                end: Point2::new(7_280, 3_640),
                thickness: Mm(120),
                height: Mm(2_900),
                role: WallRole::InteriorPartition,
                is_load_bearing: false,
                material_ref_id: None,
            },
        }],
        idempotency_key: "agy-cli-test".to_string(),
        rationale: "agy CLI 経由で間仕切壁を提案".to_string(),
    })
    .unwrap();
    let envelope_json = serde_json::json!({
        "tool": "propose_layout_patch",
        "args": serde_json::from_str::<serde_json::Value>(&wall_json).unwrap()
    })
    .to_string();
    let result_event = serde_json::json!({
        "event": "result",
        "result": {
            "conversation_id": "conv-1",
            "status": "SUCCESS",
            "response": envelope_json,
            "usage": { "input_tokens": 120, "output_tokens": 60 }
        }
    })
    .to_string();
    let helper_src = format!(
        r#"use std::io::Read;
fn main() {{
    let args: Vec<String> = std::env::args().collect();
    if args.get(1).map(|s| s.as_str()) == Some("models") {{
        println!("gemini-4-hydrogen-medium\tGemini 4 Hydrogen (Medium)");
        println!("claude-sonnet-5-5-medium\tClaude Sonnet 5.5 (Medium)");
        return;
    }}
    assert!(args.contains(&"--input-format".to_string()));
    assert!(args.contains(&"stream-json".to_string()));
    assert!(args.contains(&"--output-format".to_string()));
    assert!(args.contains(&"--disable-slash-commands".to_string()));
    assert!(args.contains(&"--sandbox".to_string()));
    assert!(!args.contains(&"--dangerously-skip-permissions".to_string()));
    let mut stdin_buf = String::new();
    let _ = std::io::stdin().read_to_string(&mut stdin_buf);
    assert!(stdin_buf.contains("\"event\":\"user\""));
    println!("{{}}", {result_literal:?});
}}
"#,
        result_literal = result_event
    );
    fs::write(&src_path, helper_src).unwrap();
    let compile_status = std::process::Command::new("rustc")
        .arg(&src_path)
        .arg("-O")
        .arg("-o")
        .arg(&bin_path)
        .status()
        .expect("rustc must compile mock agy binary");
    assert!(compile_status.success());

    let fetched = fetch_agy_cli_models(bin_path.to_str().unwrap(), 10)
        .await
        .expect("fetch_agy_cli_models");
    assert_eq!(
        fetched,
        vec!["gemini-4-hydrogen-medium", "claude-sonnet-5-5-medium"]
    );

    let ag_profile = ProviderProfile {
        id: "ag-cli".to_string(),
        kind: ProviderKind::Antigravity,
        display_name: "Antigravity".to_string(),
        model_name: "gemini-4-hydrogen-medium".to_string(),
        endpoint_url: None,
        cli_command: Some(bin_path.to_str().unwrap().to_string()),
        cli_args: vec![],
        secret_ref: None,
        timeout_secs: 30,
    };
    let ag_settings = AiSettings {
        active_profile_id: Some("ag-cli".to_string()),
        profiles: vec![ag_profile.clone()],
        registered_secret_keys: vec![],
        max_retries: 2,
        ..AiSettings::default()
    };
    ag_settings.validate().expect("valid agy profile");

    let store = Arc::new(InMemoryCredentialStore::default());
    let provider =
        ProviderFactory::build(&ag_profile, store.clone()).expect("build AgyCliProvider");
    let engine = PatchEngine::new(doc);
    let mut orch = AiOrchestrator::new(store);
    orch.submit_prompt(
        &engine,
        provider.as_ref(),
        "gemini-4-hydrogen-medium",
        None,
        "間仕切壁を追加して",
    )
    .await;
    assert!(matches!(
        orch.state(),
        AiWorkflowState::WaitingForApproval(_)
    ));
}

#[tokio::test]
async fn t_18_03_open004_auto_rescue_and_graceful_skip_preserve_valid_layout() {
    let doc = sample_two_story_house();
    let f1 = &doc.building.floors[0];
    let f1_id = f1.id;
    let engine = PatchEngine::new(doc.clone());

    let new_wall_id = WallId::new_v4();
    let new_wall = Wall {
        id: new_wall_id,
        start: Point2::new(5_460, 0),
        end: Point2::new(5_460, 3_640),
        thickness: Mm(120),
        height: Mm(2_900),
        role: WallRole::InteriorPartition,
        is_load_bearing: false,
        material_ref_id: None,
    };
    let blocking_wall = Wall {
        id: WallId::new_v4(),
        start: Point2::new(4_550, 1_820),
        end: Point2::new(5_460, 1_820),
        thickness: Mm(120),
        height: Mm(2_900),
        role: WallRole::InteriorPartition,
        is_load_bearing: false,
        material_ref_id: None,
    };
    let bad_door = Opening {
        id: OpeningId::new_v4(),
        wall_id: new_wall_id,
        kind: OpeningKind::HingedDoor,
        offset_from_start: Mm(1_400),
        width: Mm(800),
        height: Mm(2_000),
        sill_height: Mm(0),
        swing_side: SwingSide::Left,
        swing_direction: SwingDirection::Push,
    };

    let tool_json = serde_json::to_string(&ProposeLayoutPatchArgs {
        patches: vec![
            PatchOp::AddWall {
                floor_id: f1_id,
                wall: new_wall.clone(),
            },
            PatchOp::AddWall {
                floor_id: f1_id,
                wall: blocking_wall.clone(),
            },
            PatchOp::AddOpening {
                floor_id: f1_id,
                opening: bad_door.clone(),
            },
        ],
        idempotency_key: "t18-03-rescue".to_string(),
        rationale: "間仕切壁とドアを追加".to_string(),
    })
    .unwrap();

    let resp = || {
        Ok(LlmResponse {
            raw_tool_json: tool_json.clone(),
            token_usage: TokenUsage {
                input_tokens: 50,
                output_tokens: 50,
            },
            assistant_message: None,
            raw_questions_json: None,
            tool_calls: Vec::new(),
            thinking_summary: None,
            citations: Vec::new(),
        })
    };

    let mock = MockLlmProvider::new("openai", vec![resp(), resp(), resp()]);
    let store = Arc::new(InMemoryCredentialStore::default());
    let mut orch = AiOrchestrator::new(store);
    orch.submit_prompt(&engine, &mock, "gpt-5", None, "壁とドアを追加")
        .await;

    let proposal = match orch.state() {
        AiWorkflowState::WaitingForApproval(p) => p,
        other => panic!("expected WaitingForApproval via OPEN-004 rescue, got {other:?}"),
    };
    assert!(
        proposal
            .batch
            .operations
            .iter()
            .any(|op| matches!(op, PatchOp::AddOpening { .. })),
        "rescued opening must be included"
    );

    // 次に、どう反転・引き戸化しても OPEN-004 を回避できないドアだけを追加する場合：
    let short_wall_id = WallId::new_v4();
    let short_wall = Wall {
        id: short_wall_id,
        start: Point2::new(6_370, 910),
        end: Point2::new(7_280, 910),
        thickness: Mm(120),
        height: Mm(2_900),
        role: WallRole::InteriorPartition,
        is_load_bearing: false,
        material_ref_id: None,
    };
    let cap_left = Wall {
        id: WallId::new_v4(),
        start: Point2::new(6_370, 0),
        end: Point2::new(6_370, 1_820),
        thickness: Mm(120),
        height: Mm(2_900),
        role: WallRole::InteriorPartition,
        is_load_bearing: false,
        material_ref_id: None,
    };
    let cap_right = Wall {
        id: WallId::new_v4(),
        start: Point2::new(7_280, 0),
        end: Point2::new(7_280, 1_820),
        thickness: Mm(120),
        height: Mm(2_900),
        role: WallRole::InteriorPartition,
        is_load_bearing: false,
        material_ref_id: None,
    };
    let cap_south = Wall {
        id: WallId::new_v4(),
        start: Point2::new(6_370, 500),
        end: Point2::new(7_280, 500),
        thickness: Mm(120),
        height: Mm(2_900),
        role: WallRole::InteriorPartition,
        is_load_bearing: false,
        material_ref_id: None,
    };
    let cap_north = Wall {
        id: WallId::new_v4(),
        start: Point2::new(6_370, 1_300),
        end: Point2::new(7_280, 1_300),
        thickness: Mm(120),
        height: Mm(2_900),
        role: WallRole::InteriorPartition,
        is_load_bearing: false,
        material_ref_id: None,
    };
    let unrescuable_door = Opening {
        id: OpeningId::new_v4(),
        wall_id: short_wall_id,
        kind: OpeningKind::HingedDoor,
        offset_from_start: Mm(50),
        width: Mm(800),
        height: Mm(2_000),
        sill_height: Mm(0),
        swing_side: SwingSide::Left,
        swing_direction: SwingDirection::Push,
    };

    let skip_json = serde_json::to_string(&ProposeLayoutPatchArgs {
        patches: vec![
            PatchOp::AddWall {
                floor_id: f1_id,
                wall: cap_left,
            },
            PatchOp::AddWall {
                floor_id: f1_id,
                wall: cap_right,
            },
            PatchOp::AddWall {
                floor_id: f1_id,
                wall: cap_south,
            },
            PatchOp::AddWall {
                floor_id: f1_id,
                wall: cap_north,
            },
            PatchOp::AddWall {
                floor_id: f1_id,
                wall: short_wall,
            },
            PatchOp::AddOpening {
                floor_id: f1_id,
                opening: unrescuable_door,
            },
        ],
        idempotency_key: "t18-03-skip".to_string(),
        rationale: "狭い壁とドアを追加".to_string(),
    })
    .unwrap();
    let skip_resp = || {
        Ok(LlmResponse {
            raw_tool_json: skip_json.clone(),
            token_usage: TokenUsage {
                input_tokens: 50,
                output_tokens: 50,
            },
            assistant_message: None,
            raw_questions_json: None,
            tool_calls: Vec::new(),
            thinking_summary: None,
            citations: Vec::new(),
        })
    };

    let mock2 = MockLlmProvider::new("openai", vec![skip_resp(), skip_resp(), skip_resp()]);
    let store2 = Arc::new(InMemoryCredentialStore::default());
    let mut orch2 = AiOrchestrator::new(store2);
    orch2
        .submit_prompt(&engine, &mock2, "gpt-5", None, "狭い壁とドアを追加")
        .await;

    let proposal2 = match orch2.state() {
        AiWorkflowState::WaitingForApproval(p) => p,
        other => panic!("expected WaitingForApproval with skipped door warning, got {other:?}"),
    };
    assert!(
        proposal2
            .report
            .diagnostics
            .iter()
            .any(|d| d.severity == Severity::Warning && d.rule_id == "OPEN-004-SKIPPED"),
        "expected OPEN-004-SKIPPED warning diagnostic, got {:?}",
        proposal2.report.diagnostics
    );
    assert!(
        !proposal2
            .batch
            .operations
            .iter()
            .any(|op| matches!(op, PatchOp::AddOpening { .. })),
        "unrescuable opening should be skipped while walls are preserved"
    );
    assert_eq!(proposal2.batch.operations.len(), 5);
}
