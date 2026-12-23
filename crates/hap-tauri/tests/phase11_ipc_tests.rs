use std::fs;
use std::path::Path;

use hap_app_api::{
    AiSettings, AppController, DomainEvent, ModuleGrid, ProviderKind, ProviderProfile, SecretRef,
    SelectionTarget, UiCommand, VaultStatusMode, ViewModel,
};
use hap_tauri::{AiSettingsViewDto, TauriDispatchResponse, TauriShell};

#[test]
fn t_t04_ipc_dtos_roundtrip_and_reject_unknown_fields() {
    let controller = AppController::new_empty("IPC契約テスト", ModuleGrid::Shaku910 {}, None);
    let shell = TauriShell::new(controller);

    let vm = shell.command_get_view_model();
    let vm_json = serde_json::to_string(&vm).unwrap();
    let vm_roundtrip: ViewModel = serde_json::from_str(&vm_json).unwrap();
    assert_eq!(vm, vm_roundtrip);

    // ViewModel に未知フィールドが入ると拒否されること
    let mut vm_val: serde_json::Value = serde_json::from_str(&vm_json).unwrap();
    // Phase 1.5b: design_brief / quality_score 未設定時は JSON 省略され、後方互換で復元可能
    assert!(vm_val.get("design_brief").is_none());
    assert!(vm_val.get("quality_score").is_none());
    vm_val
        .as_object_mut()
        .unwrap()
        .insert("unexpected_field".to_string(), serde_json::json!(true));
    assert!(serde_json::from_value::<ViewModel>(vm_val).is_err());

    // UiCommand (SelectElement) 往復 & 未知フィールド拒否
    let sel_cmd = UiCommand::SelectElement {
        target: SelectionTarget::Site,
    };
    let sel_json = serde_json::to_string(&sel_cmd).unwrap();
    let resp_json = shell.command_dispatch_json(&sel_json).unwrap();
    let resp: TauriDispatchResponse = serde_json::from_str(&resp_json).unwrap();
    assert!(matches!(
        resp.events[0],
        DomainEvent::SelectionChanged {
            target: SelectionTarget::Site
        }
    ));
    assert!(
        shell
            .command_dispatch_json(
                r#"{"command":"select_element","target":{"kind":"site"},"extra":1}"#
            )
            .is_err()
    );

    // AiSettingsViewDto 往復 & 未知フィールド拒否
    let dto = AiSettingsViewDto {
        settings: AiSettings {
            active_profile_id: Some("p1".to_string()),
            profiles: vec![ProviderProfile {
                id: "p1".to_string(),
                kind: ProviderKind::LocalLlm,
                display_name: "Local".to_string(),
                model_name: "llama3".to_string(),
                endpoint_url: Some("http://localhost:11434/v1".to_string()),
                cli_command: None,
                cli_args: vec![],
                secret_ref: Some(SecretRef {
                    key_id: "local_k".to_string(),
                }),
                timeout_secs: 60,
            }],
            registered_secret_keys: vec!["local_k".to_string()],
            max_retries: 2,
            ..AiSettings::default()
        },
        configured_secret_keys: vec!["local_k".to_string()],
        vault_status: VaultStatusMode::OsMasterKey,
    };
    let dto_json = serde_json::to_string(&dto).unwrap();
    let dto_back: AiSettingsViewDto = serde_json::from_str(&dto_json).unwrap();
    assert_eq!(dto, dto_back);

    let mut dto_val: serde_json::Value = serde_json::from_str(&dto_json).unwrap();
    dto_val
        .as_object_mut()
        .unwrap()
        .insert("raw_api_key".to_string(), serde_json::json!("forbidden"));
    assert!(serde_json::from_value::<AiSettingsViewDto>(dto_val).is_err());

    // DomainEvent::AiActivityUpdated 往復 & 未知フィールド拒否（トップレベル・item 内）
    let act_ev = DomainEvent::AiActivityUpdated {
        session_id: "default".to_string(),
        run_id: "run-1".to_string(),
        item: hap_app_api::AiActivityItem {
            id: "thinking-1".to_string(),
            kind: hap_app_api::AiActivityKind::Thinking,
            status: hap_app_api::AiActivityStatus::Completed,
            summary: "Thought for 3s".to_string(),
            detail: Some("検討要約".to_string()),
            duration_ms: Some(3000),
            badge: Some("Stage 1".to_string()),
        },
    };
    let act_json = serde_json::to_string(&act_ev).unwrap();
    let act_back: DomainEvent = serde_json::from_str(&act_json).unwrap();
    assert_eq!(act_ev, act_back);

    let mut act_top_bad: serde_json::Value = serde_json::from_str(&act_json).unwrap();
    act_top_bad
        .as_object_mut()
        .unwrap()
        .insert("extra".to_string(), serde_json::json!(1));
    assert!(serde_json::from_value::<DomainEvent>(act_top_bad).is_err());

    let mut act_item_bad: serde_json::Value = serde_json::from_str(&act_json).unwrap();
    act_item_bad
        .get_mut("item")
        .and_then(|v| v.as_object_mut())
        .unwrap()
        .insert("unexpected".to_string(), serde_json::json!("x"));
    assert!(serde_json::from_value::<DomainEvent>(act_item_bad).is_err());
}

#[test]
fn t_t05_tauri_capabilities_and_csp_are_least_privilege() {
    let manifest_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    let conf_raw = fs::read_to_string(manifest_dir.join("tauri.conf.json")).unwrap();
    let conf: serde_json::Value = serde_json::from_str(&conf_raw).unwrap();

    let csp = conf
        .pointer("/app/security/csp")
        .and_then(|v| v.as_str())
        .expect("tauri.conf.json must define app.security.csp");
    assert!(csp.contains("default-src 'self'"));
    assert!(csp.contains("connect-src 'self' ipc: http://ipc.localhost"));
    assert!(!csp.contains("https://*"));

    let cap_raw = fs::read_to_string(manifest_dir.join("capabilities/default.json")).unwrap();
    let cap: serde_json::Value = serde_json::from_str(&cap_raw).unwrap();
    let perms: Vec<String> = cap
        .get("permissions")
        .and_then(|v| v.as_array())
        .expect("permissions array")
        .iter()
        .map(|v| v.as_str().unwrap().to_string())
        .collect();

    assert_eq!(
        perms,
        vec![
            "core:default".to_string(),
            "dialog:allow-open".to_string(),
            "dialog:allow-save".to_string(),
        ]
    );
    assert!(
        !perms
            .iter()
            .any(|p| p.starts_with("fs:") || p.starts_with("shell:"))
    );
}

#[test]
fn t_t05_tauri_standalone_enables_custom_protocol() {
    // スタンドアロン実行時に devUrl (localhost:5173) へ接続せず frontendDist を埋め込むこと
    // 一方、dev 用 feature (tauri-gui-dev) および dependencies.tauri 本体では custom-protocol を固定しないこと
    let manifest_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    let cargo_raw = fs::read_to_string(manifest_dir.join("Cargo.toml")).unwrap();
    let cargo_toml: toml::Value = toml::from_str(&cargo_raw).unwrap();

    let features = cargo_toml
        .get("features")
        .and_then(|v| v.as_table())
        .expect("Cargo.toml must define [features]");

    let tauri_gui_features: Vec<&str> = features
        .get("tauri-gui")
        .and_then(|v| v.as_array())
        .expect("features.tauri-gui must be an array")
        .iter()
        .filter_map(|v| v.as_str())
        .collect();
    assert!(
        tauri_gui_features.contains(&"tauri-gui-dev"),
        "features.tauri-gui must include tauri-gui-dev"
    );
    assert!(
        tauri_gui_features.contains(&"tauri/custom-protocol"),
        "features.tauri-gui must enable tauri/custom-protocol for standalone release builds"
    );

    let tauri_gui_dev_features: Vec<&str> = features
        .get("tauri-gui-dev")
        .and_then(|v| v.as_array())
        .expect("features.tauri-gui-dev must be an array")
        .iter()
        .filter_map(|v| v.as_str())
        .collect();
    assert!(
        !tauri_gui_dev_features.contains(&"tauri/custom-protocol"),
        "features.tauri-gui-dev must not enable tauri/custom-protocol so devUrl works"
    );

    let dep_tauri_features: Vec<&str> = cargo_toml
        .get("dependencies")
        .and_then(|v| v.get("tauri"))
        .and_then(|v| v.get("features"))
        .and_then(|v| v.as_array())
        .map(|arr| arr.iter().filter_map(|v| v.as_str()).collect())
        .unwrap_or_default();
    assert!(
        !dep_tauri_features.contains(&"custom-protocol"),
        "dependencies.tauri must not hardcode custom-protocol"
    );
}
