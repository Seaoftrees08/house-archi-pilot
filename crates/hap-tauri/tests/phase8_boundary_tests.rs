use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

use hap_app_api::AppController;
use hap_tauri::TauriShell;

#[test]
fn tauri_shell_forwards_commands_thinly_via_json_ipc() {
    let controller = AppController::new_empty(
        "Tauri起動テスト",
        serde_json::from_str(r#"{"kind":"shaku910"}"#).unwrap(),
        None,
    );
    let shell = TauriShell::new(controller);
    let initial_vm = shell.command_get_view_model();
    assert_eq!(initial_vm.properties.project_name, "Tauri起動テスト");

    let resp_json = shell
        .command_dispatch_json(
            r#"{"command":"new_project","name":"更新プロジェクト","grid":{"kind":"meter1000"}}"#,
        )
        .expect("json command dispatch must succeed");
    let resp: hap_tauri::TauriDispatchResponse = serde_json::from_str(&resp_json).unwrap();
    assert_eq!(resp.view_model.properties.project_name, "更新プロジェクト");
}

#[test]
fn workspace_crate_dependency_dag_and_tauri_boundary_are_enforced() {
    let manifest_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    let workspace_root = manifest_dir
        .parent()
        .and_then(|p| p.parent())
        .expect("workspace root");
    let crates_dir = workspace_root.join("crates");

    // 許容される直接 hap-* 依存マップ（design-document/core-architecture.md DAG 準拠）
    let mut allowed: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
    allowed.insert("hap-model", BTreeSet::new());
    allowed.insert("hap-geometry", BTreeSet::from(["hap-model"]));
    allowed.insert(
        "hap-validator",
        BTreeSet::from(["hap-model", "hap-geometry"]),
    );
    allowed.insert("hap-engine", BTreeSet::from(["hap-model", "hap-validator"]));
    allowed.insert("hap-storage", BTreeSet::from(["hap-model"]));
    allowed.insert(
        "hap-estimator",
        BTreeSet::from(["hap-model", "hap-geometry"]),
    );
    allowed.insert(
        "hap-ai",
        BTreeSet::from(["hap-model", "hap-validator", "hap-engine"]),
    );
    allowed.insert("hap-plugin-api", BTreeSet::from(["hap-model"]));
    allowed.insert(
        "hap-app-api",
        BTreeSet::from([
            "hap-model",
            "hap-validator",
            "hap-engine",
            "hap-storage",
            "hap-estimator",
            "hap-ai",
            "hap-plugin-api",
        ]),
    );
    // hap-tauri は hap-app-api のみに依存（他クレートへの直接依存禁止）
    allowed.insert("hap-tauri", BTreeSet::from(["hap-app-api"]));

    for (crate_name, allowed_deps) in &allowed {
        let cargo_toml = fs::read_to_string(crates_dir.join(crate_name).join("Cargo.toml"))
            .expect("read Cargo.toml");
        let parsed: toml::Value = toml::from_str(&cargo_toml).expect("parse Cargo.toml");
        for section in ["dependencies", "dev-dependencies"] {
            if let Some(table) = parsed.get(section).and_then(|v| v.as_table()) {
                for dep in table.keys() {
                    if dep.starts_with("hap-") {
                        assert!(
                            allowed_deps.contains(dep.as_str()),
                            "crate '{crate_name}' has forbidden dependency '{dep}' in [{section}]"
                        );
                    }
                }
            }
        }
    }
}
