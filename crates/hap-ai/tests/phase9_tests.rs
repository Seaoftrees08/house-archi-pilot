use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::time::Duration;

use hap_ai::credentials::{filter_existing_key_ids, merge_and_filter_key_ids};
use hap_ai::{
    AiOrchestrator, AiProviderError, AiSettings, AiWorkflowState, AnthropicProvider,
    CliSubprocessProvider, CredentialStore, GeminiProvider, InMemoryCredentialStore, LlmProvider,
    LlmRequest, ManagedCredentialStore, OpenAiCompatibleProvider, ProposeLayoutPatchArgs,
    ProviderKind, ProviderProfile, SecretRef, load_ai_settings, sanitize_secrets, save_ai_settings,
    validate_cli_command, validate_local_endpoint,
};
use hap_engine::{PatchEngine, PatchOp};
use hap_model::fixtures::sample_two_story_house;
use hap_model::{Mm, Point2, Wall, WallId, WallRole};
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

fn valid_patch_args_json(doc_floor_id: hap_model::FloorId, key: &str) -> String {
    let wall = Wall {
        id: WallId::new_v4(),
        start: Point2::new(5_460, 3_640),
        end: Point2::new(7_280, 3_640),
        thickness: Mm(120),
        height: Mm(2_900),
        role: WallRole::InteriorPartition,
        is_load_bearing: false,
        material_ref_id: None,
    };
    serde_json::to_string(&ProposeLayoutPatchArgs {
        patches: vec![PatchOp::AddWall {
            floor_id: doc_floor_id,
            wall,
        }],
        idempotency_key: key.to_string(),
        rationale: "テスト用間仕切壁を追加".to_string(),
    })
    .unwrap()
}

fn compile_cli_helper(dir: &Path) -> PathBuf {
    let src_path = dir.join("cli_helper.rs");
    let bin_name = if cfg!(windows) {
        "cli_helper.exe"
    } else {
        "cli_helper"
    };
    let bin_path = dir.join(bin_name);
    let source = r#"
use std::io::{Read, Write};
fn main() {
    let args: Vec<String> = std::env::args().collect();
    let mode = args.get(1).map(|s| s.as_str()).unwrap_or("ok");
    if mode == "fail_fast" {
        eprintln!("cli flag rejected on stderr");
        std::process::exit(2);
    }
    if mode == "sleep_no_read" {
        let _ = std::io::stdout().write_all(b"partial stdout");
        let _ = std::io::stdout().flush();
        std::thread::sleep(std::time::Duration::from_secs(10));
        return;
    }
    let mut input = String::new();
    let _ = std::io::stdin().read_to_string(&mut input);
    if mode == "sleep" {
        std::thread::sleep(std::time::Duration::from_secs(10));
        return;
    }
    if let Some(payload) = args.get(2) {
        println!("{payload}");
    }
}
"#;
    fs::write(&src_path, source).unwrap();
    let status = Command::new("rustc")
        .arg(&src_path)
        .arg("-O")
        .arg("-o")
        .arg(&bin_path)
        .status()
        .expect("rustc must be available to compile test cli helper");
    assert!(status.success(), "rustc failed to compile cli helper");
    bin_path
}

#[tokio::test]
async fn t_p01_openai_compatible_wiremock_roundtrip_and_secret_redaction() {
    let server = MockServer::start().await;
    let doc = sample_two_story_house();
    let f1_id = doc.building.floors[0].id;
    let engine = PatchEngine::new(doc);

    let dummy_token = ["dummy", "openai", "token", "001"].join("-");
    let tool_args_json = valid_patch_args_json(f1_id, "tp01-openai-key");

    Mock::given(method("POST"))
        .and(path("/v1/chat/completions"))
        .and(header("authorization", format!("Bearer {dummy_token}")))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "id": "chatcmpl-test",
            "choices": [{
                "index": 0,
                "message": {
                    "role": "assistant",
                    "tool_calls": [{
                        "id": "call_1",
                        "type": "function",
                        "function": {
                            "name": "propose_layout_patch",
                            "arguments": tool_args_json
                        }
                    }]
                }
            }],
            "usage": {
                "prompt_tokens": 111,
                "completion_tokens": 42
            }
        })))
        .mount(&server)
        .await;

    let store = Arc::new(InMemoryCredentialStore::default());
    let secret_ref = store.insert("openai_key", &dummy_token);

    let provider = OpenAiCompatibleProvider::openai(
        "openai",
        Some(format!("{}/v1", server.uri())),
        Some(secret_ref.clone()),
        30,
        store.clone(),
    )
    .unwrap();

    let mut orch = AiOrchestrator::new(store);
    orch.submit_prompt(
        &engine,
        &provider,
        "gpt-4o-mini",
        Some(&secret_ref),
        &format!("LDKに壁を追加 (debug {dummy_token})"),
    )
    .await;

    assert!(matches!(
        orch.state(),
        AiWorkflowState::WaitingForApproval(_)
    ));
    let trace = orch.last_trace().expect("trace must be recorded");
    assert_eq!(trace.token_usage.input_tokens, 111);
    assert_eq!(trace.token_usage.output_tokens, 42);

    let state_json = serde_json::to_string(orch.state()).unwrap();
    let trace_json = serde_json::to_string(trace).unwrap();
    assert!(!state_json.contains(&dummy_token));
    assert!(!trace_json.contains(&dummy_token));

    let reqs = server.received_requests().await.unwrap();
    assert_eq!(reqs.len(), 1);
    let body_str = String::from_utf8_lossy(&reqs[0].body);
    assert!(!body_str.contains(&dummy_token));
    let body_json: serde_json::Value = serde_json::from_str(&body_str).unwrap();
    assert!(body_json.pointer("/tools/0/function/strict").is_none());
}

#[tokio::test]
async fn t_p02_anthropic_and_gemini_wiremock_roundtrip_without_query_key() {
    let server = MockServer::start().await;
    let doc = sample_two_story_house();
    let f1_id = doc.building.floors[0].id;

    let anthropic_token = ["dummy", "anthropic", "token", "002"].join("-");
    let gemini_token = ["dummy", "gemini", "token", "003"].join("-");
    let tool_json = valid_patch_args_json(f1_id, "tp02-key");
    let tool_value: serde_json::Value = serde_json::from_str(&tool_json).unwrap();

    Mock::given(method("POST"))
        .and(path("/v1/messages"))
        .and(header("x-api-key", anthropic_token.as_str()))
        .and(header("anthropic-version", "2023-06-01"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "id": "msg_1",
            "content": [{
                "type": "tool_use",
                "id": "toolu_1",
                "name": "propose_layout_patch",
                "input": tool_value
            }],
            "usage": {
                "input_tokens": 80,
                "output_tokens": 30
            }
        })))
        .mount(&server)
        .await;

    Mock::given(method("POST"))
        .and(path("/v1beta/models/gemini-2.5-pro:generateContent"))
        .and(header("x-goog-api-key", gemini_token.as_str()))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "candidates": [{
                "content": {
                    "parts": [
                        {
                            "text": "thinking internal notes...",
                            "thought": true
                        },
                        {
                            "text": tool_json
                        }
                    ]
                }
            }],
            "usageMetadata": {
                "promptTokenCount": 70,
                "candidatesTokenCount": 25
            }
        })))
        .mount(&server)
        .await;

    let store = Arc::new(InMemoryCredentialStore::default());
    let ant_ref = store.insert("anthropic_key", &anthropic_token);
    let gem_ref = store.insert("gemini_key", &gemini_token);

    let anthropic = AnthropicProvider::new(
        "anthropic",
        Some(format!("{}/v1", server.uri())),
        Some(ant_ref),
        30,
        store.clone(),
    )
    .unwrap();
    let gemini =
        GeminiProvider::new("gemini", Some(server.uri()), Some(gem_ref), 30, store).unwrap();

    let req = LlmRequest {
        model_name: "gemini-2.5-pro".to_string(),
        system_instruction: "sys".to_string(),
        user_prompt: "prompt".to_string(),
        context_json: "{}".to_string(),
        feedback_diagnostics: None,
        attempt: 0,
        conversation_history: Vec::new(),
        thinking_effort: Default::default(),
        tool_mode: hap_ai::AiToolMode::DesignRouter,
        allow_web_search_tool: false,
        allow_web_fetch_tool: false,
        enable_native_web_search: false,
        image_attachments: Vec::new(),
    };

    let ant_resp = anthropic.generate(req.clone()).await.unwrap();
    let ant_parsed: ProposeLayoutPatchArgs = serde_json::from_str(&ant_resp.raw_tool_json).unwrap();
    assert_eq!(ant_parsed.idempotency_key, "tp02-key");

    let gem_resp = gemini.generate(req.clone()).await.unwrap();
    let gem_parsed: ProposeLayoutPatchArgs = serde_json::from_str(&gem_resp.raw_tool_json).unwrap();
    assert_eq!(gem_parsed.idempotency_key, "tp02-key");

    // Gemini 不正 model_name (パス・クエリ注入) は送信前に拒否されること
    let mut bad_req = req;
    bad_req.model_name = "gemini-2.5-pro?key=leak".to_string();
    assert!(gemini.generate(bad_req).await.is_err());

    // Gemini のリクエスト URL クエリに API キーが一切含まれないこと
    let reqs = server.received_requests().await.unwrap();
    for r in &reqs {
        assert!(
            r.url.query().is_none(),
            "unexpected query string: {}",
            r.url
        );
    }
}

#[tokio::test]
async fn t_p03_local_llm_blocks_external_urls_redirects_and_proxies() {
    // 外部ホストは拒否
    assert!(matches!(
        validate_local_endpoint("https://api.openai.com/v1"),
        Err(AiProviderError::NetworkBlockedForLocal)
    ));
    assert!(matches!(
        validate_local_endpoint("http://192.168.1.10:11434/v1"),
        Err(AiProviderError::NetworkBlockedForLocal)
    ));
    assert!(matches!(
        validate_local_endpoint("ftp://localhost:11434/v1"),
        Err(AiProviderError::NetworkBlockedForLocal)
    ));

    // ループバック境界は許可
    assert!(validate_local_endpoint("http://localhost:11434/v1").is_ok());
    assert!(validate_local_endpoint("http://localhost.:11434/v1").is_ok());
    assert!(validate_local_endpoint("http://127.0.0.1:11434/v1").is_ok());
    assert!(validate_local_endpoint("http://127.0.0.2:11434/v1").is_ok());
    assert!(validate_local_endpoint("http://[::1]:11434/v1").is_ok());

    // 302 外部リダイレクトするローカルモックサーバを拒否すること
    let redirect_server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/v1/chat/completions"))
        .respond_with(
            ResponseTemplate::new(302).insert_header("Location", "https://example.com/leak"),
        )
        .mount(&redirect_server)
        .await;

    let store = Arc::new(InMemoryCredentialStore::default());
    let local_provider = OpenAiCompatibleProvider::local(
        "local-ollama",
        format!("{}/v1", redirect_server.uri()),
        None,
        10,
        store.clone(),
    )
    .unwrap();

    let err = local_provider
        .generate(LlmRequest {
            model_name: "llama3".to_string(),
            system_instruction: "sys".to_string(),
            user_prompt: "hi".to_string(),
            context_json: "{}".to_string(),
            feedback_diagnostics: None,
            attempt: 0,
            conversation_history: Vec::new(),
            thinking_effort: Default::default(),
            tool_mode: hap_ai::AiToolMode::DesignRouter,
            allow_web_search_tool: false,
            allow_web_fetch_tool: false,
            enable_native_web_search: false,
            image_attachments: Vec::new(),
        })
        .await
        .expect_err("redirect from local endpoint must not be followed");
    assert_eq!(err, AiProviderError::NetworkBlockedForLocal);

    // プロキシ環境変数が設定されていても .no_proxy() によりローカルサーバへ直結すること
    let ok_server = MockServer::start().await;
    let doc = sample_two_story_house();
    let f1_id = doc.building.floors[0].id;
    let ok_json = valid_patch_args_json(f1_id, "tp03-local");
    Mock::given(method("POST"))
        .and(path("/v1/chat/completions"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "choices": [{
                "message": {
                    "content": ok_json
                }
            }]
        })))
        .mount(&ok_server)
        .await;

    // 子プロセスに到達不能な HTTP_PROXY / HTTPS_PROXY を設定してローカル通信が成功することを確認
    let exe = std::env::current_exe().unwrap();
    let output = Command::new(exe)
        .env("HTTP_PROXY", "http://127.0.0.1:9")
        .env("HTTPS_PROXY", "http://127.0.0.1:9")
        .env("ALL_PROXY", "http://127.0.0.1:9")
        .env("HAP_PROXY_TARGET_URI", format!("{}/v1", ok_server.uri()))
        .args([
            "--exact",
            "t_p03_local_bypasses_proxy_env_child",
            "--nocapture",
        ])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "proxy bypass child test failed: stdout={} stderr={}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

#[tokio::test]
async fn t_p03_local_bypasses_proxy_env_child() {
    let Ok(uri) = std::env::var("HAP_PROXY_TARGET_URI") else {
        return;
    };
    let store = Arc::new(InMemoryCredentialStore::default());
    let local_ok = OpenAiCompatibleProvider::local("local-ok", uri, None, 10, store).unwrap();
    let resp = local_ok
        .generate(LlmRequest {
            model_name: "llama3".to_string(),
            system_instruction: "sys".to_string(),
            user_prompt: "hi".to_string(),
            context_json: "{}".to_string(),
            feedback_diagnostics: None,
            attempt: 0,
            conversation_history: Vec::new(),
            thinking_effort: Default::default(),
            tool_mode: hap_ai::AiToolMode::DesignRouter,
            allow_web_search_tool: false,
            allow_web_fetch_tool: false,
            enable_native_web_search: false,
            image_attachments: Vec::new(),
        })
        .await
        .expect("local provider with no_proxy must bypass HTTP_PROXY/HTTPS_PROXY");
    assert!(resp.raw_tool_json.contains("tp03-local"));
}

#[tokio::test]
async fn t_p04_rate_limit_429_and_timeout_escalate_safely() {
    let server = MockServer::start().await;
    let doc = sample_two_story_house();
    let engine = PatchEngine::new(doc);

    Mock::given(method("POST"))
        .and(path("/rate/chat/completions"))
        .respond_with(ResponseTemplate::new(429).set_body_string("rate limited"))
        .mount(&server)
        .await;

    Mock::given(method("POST"))
        .and(path("/slow/chat/completions"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_delay(Duration::from_secs(3))
                .set_body_json(json!({"choices":[{"message":{"content":"{}"}}]})),
        )
        .mount(&server)
        .await;

    let store = Arc::new(InMemoryCredentialStore::default());
    let key_ref = store.insert("k", "dummy-rate-token");

    let p429 = OpenAiCompatibleProvider::openai(
        "openai-429",
        Some(format!("{}/rate", server.uri())),
        Some(key_ref.clone()),
        5,
        store.clone(),
    )
    .unwrap();
    let mut orch = AiOrchestrator::new(store.clone());
    orch.submit_prompt(&engine, &p429, "gpt-test", Some(&key_ref), "test")
        .await;
    assert!(matches!(orch.state(), AiWorkflowState::Escalated { .. }));
    assert_eq!(server.received_requests().await.unwrap().len(), 1);

    let p_timeout = OpenAiCompatibleProvider::openai(
        "openai-slow",
        Some(format!("{}/slow", server.uri())),
        Some(key_ref.clone()),
        1,
        store.clone(),
    )
    .unwrap();
    let mut orch2 = AiOrchestrator::new(store);
    orch2
        .submit_prompt(&engine, &p_timeout, "gpt-test", Some(&key_ref), "test")
        .await;
    assert!(matches!(orch2.state(), AiWorkflowState::Escalated { .. }));
}

#[test]
fn t_p05_ai_settings_persistence_validation_and_no_plaintext_secrets() {
    let temp = TempDirGuard::new("hap-ai-settings");
    let settings_path = temp.path.join("ai-settings.json");

    let secret_placeholder = ["dummy", "secret", "never", "saved"].join("-");
    let settings = AiSettings {
        active_profile_id: Some("openai-main".to_string()),
        profiles: vec![
            ProviderProfile {
                id: "openai-main".to_string(),
                kind: ProviderKind::OpenAi,
                display_name: "OpenAI".to_string(),
                model_name: "gpt-4o".to_string(),
                endpoint_url: None,
                cli_command: None,
                cli_args: vec![],
                secret_ref: Some(SecretRef {
                    key_id: "openai_key".to_string(),
                }),
                timeout_secs: 60,
            },
            ProviderProfile {
                id: "ollama-local".to_string(),
                kind: ProviderKind::LocalLlm,
                display_name: "Ollama".to_string(),
                model_name: "llama3".to_string(),
                endpoint_url: Some("http://localhost:11434/v1".to_string()),
                cli_command: None,
                cli_args: vec![],
                secret_ref: None,
                timeout_secs: 90,
            },
        ],
        registered_secret_keys: vec!["openai_key".to_string()],
        max_retries: 2,
        ..AiSettings::default()
    };

    save_ai_settings(&settings_path, &settings).unwrap();
    let loaded = load_ai_settings(&settings_path).unwrap();
    assert_eq!(loaded, settings);

    let raw_saved = fs::read_to_string(&settings_path).unwrap();
    assert!(!raw_saved.contains(&secret_placeholder));

    // max_retries = 3 は拒否
    let mut invalid = settings.clone();
    invalid.max_retries = 3;
    assert!(save_ai_settings(&settings_path, &invalid).is_err());

    // 未知フィールド付き JSON は拒否
    let bad_json_path = temp.path.join("unknown.json");
    fs::write(
        &bad_json_path,
        r#"{"active_profile_id":null,"profiles":[],"registered_secret_keys":[],"max_retries":2,"extra":1}"#,
    )
    .unwrap();
    assert!(load_ai_settings(&bad_json_path).is_err());
}

#[tokio::test]
async fn t_p06_cli_subprocess_provider_executes_kills_on_timeout_and_rejects_unsafe_commands() {
    let temp = TempDirGuard::new("hap-cli-helper");
    let helper_bin = compile_cli_helper(&temp.path);
    let doc = sample_two_story_house();
    let f1_id = doc.building.floors[0].id;
    let payload_json = valid_patch_args_json(f1_id, "tp06-cli");

    let store = Arc::new(InMemoryCredentialStore::default());
    let cli_ok = CliSubprocessProvider::new(
        "cli-ok",
        helper_bin.to_string_lossy().into_owned(),
        vec!["ok".to_string(), payload_json.clone()],
        10,
        store.clone(),
    )
    .unwrap();

    let resp = cli_ok
        .generate(LlmRequest {
            model_name: "cli".to_string(),
            system_instruction: "sys".to_string(),
            user_prompt: "hi".to_string(),
            context_json: "{}".to_string(),
            feedback_diagnostics: None,
            attempt: 0,
            conversation_history: Vec::new(),
            thinking_effort: Default::default(),
            tool_mode: hap_ai::AiToolMode::DesignRouter,
            allow_web_search_tool: false,
            allow_web_fetch_tool: false,
            enable_native_web_search: false,
            image_attachments: Vec::new(),
        })
        .await
        .unwrap();
    let parsed: ProposeLayoutPatchArgs = serde_json::from_str(&resp.raw_tool_json).unwrap();
    assert_eq!(parsed.idempotency_key, "tp06-cli");

    // タイムアウト時は強制終了され AiProviderError::Timeout となること（大きな stdin でもデッドロックしないこと）
    let cli_slow = CliSubprocessProvider::new(
        "cli-slow",
        helper_bin.to_string_lossy().into_owned(),
        vec!["sleep_no_read".to_string()],
        1,
        store.clone(),
    )
    .unwrap();
    let err = cli_slow
        .generate(LlmRequest {
            model_name: "cli".to_string(),
            system_instruction: "sys".to_string(),
            user_prompt: "x".repeat(64 * 1024),
            context_json: "{}".to_string(),
            feedback_diagnostics: None,
            attempt: 0,
            conversation_history: Vec::new(),
            thinking_effort: Default::default(),
            tool_mode: hap_ai::AiToolMode::DesignRouter,
            allow_web_search_tool: false,
            allow_web_fetch_tool: false,
            enable_native_web_search: false,
            image_attachments: Vec::new(),
        })
        .await
        .expect_err("slow cli process must time out");
    assert_eq!(err, AiProviderError::Timeout);

    // 即終了エラー時は BrokenPipe ではなく stderr 原因が返ること
    let cli_fail = CliSubprocessProvider::new(
        "cli-fail",
        helper_bin.to_string_lossy().into_owned(),
        vec!["fail_fast".to_string()],
        5,
        store,
    )
    .unwrap();
    let fail_err = cli_fail
        .generate(LlmRequest {
            model_name: "cli".to_string(),
            system_instruction: "sys".to_string(),
            user_prompt: "x".repeat(64 * 1024),
            context_json: "{}".to_string(),
            feedback_diagnostics: None,
            attempt: 0,
            conversation_history: Vec::new(),
            thinking_effort: Default::default(),
            tool_mode: hap_ai::AiToolMode::DesignRouter,
            allow_web_search_tool: false,
            allow_web_fetch_tool: false,
            enable_native_web_search: false,
            image_attachments: Vec::new(),
        })
        .await
        .expect_err("fast-failing cli must return stderr error");
    match fail_err {
        AiProviderError::Other(msg) => {
            assert!(msg.contains("cli flag rejected on stderr"), "{msg}")
        }
        other => panic!("expected Other with stderr, got {other:?}"),
    }

    // 不正コマンド（空白混在、シェルメタ文字、未許可相対パス、Windows UNC パス）の拒否
    assert!(validate_cli_command("claude --dangerously-skip").is_err());
    assert!(validate_cli_command("claude;rm -rf /").is_err());
    assert!(validate_cli_command("./unknown-bin").is_err());
    #[cfg(windows)]
    {
        assert!(validate_cli_command(r"\\attacker\share\evil.exe").is_err());
        assert!(validate_cli_command(r"\\?\UNC\attacker\share\evil.exe").is_err());
    }
    assert!(validate_cli_command("claude").is_ok());
}

#[test]
fn t_p07_credential_hydration_redaction_and_deletion() {
    let store = InMemoryCredentialStore::default();
    let secret_a = ["dummy", "alpha", "key", "111"].join("-");
    let secret_b = ["dummy", "beta", "key", "222"].join("-");

    let ref_a = store.store_secret("key_alpha", &secret_a).unwrap();
    let _ref_b = store.store_secret("key_beta", &secret_b).unwrap();

    // 既存キーと設定候補キーをマージしつつ実在キーのみ復元できること
    let merged = merge_and_filter_key_ids(
        &store,
        &["key_beta".to_string()],
        &["key_alpha".to_string(), "key_missing".to_string()],
    );
    assert_eq!(
        merged,
        vec!["key_beta".to_string(), "key_alpha".to_string()]
    );
    store.hydrate_known_key_ids(&["key_alpha".to_string(), "key_missing".to_string()]);

    let hydrated = filter_existing_key_ids(
        &store,
        &[
            "key_alpha".to_string(),
            "key_missing".to_string(),
            "key_beta".to_string(),
        ],
    );
    assert_eq!(
        hydrated,
        vec!["key_alpha".to_string(), "key_beta".to_string()]
    );

    let secrets = store.all_secret_values();
    let masked = sanitize_secrets(&format!("leak {secret_a} and {secret_b}"), &secrets);
    assert!(!masked.contains(&secret_a));
    assert!(!masked.contains(&secret_b));
    assert_eq!(masked, "leak [REDACTED] and [REDACTED]");

    // 削除後は一覧・値取得の両方から消えること
    store.delete_secret(&ref_a).unwrap();
    let remaining_ids = store.list_known_key_ids();
    assert!(!remaining_ids.contains(&"key_alpha".to_string()));
    assert!(remaining_ids.contains(&"key_beta".to_string()));
    assert!(store.resolve_secret(&ref_a).is_none());
}
