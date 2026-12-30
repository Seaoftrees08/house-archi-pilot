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

fn check_dep_table(
    crate_name: &str,
    section: &str,
    table: &toml::map::Map<String, toml::Value>,
    allowed_deps: &BTreeSet<&str>,
) {
    for (key, val) in table {
        // キー名または table 内の package = "hap-..."（リネーム依存）の両方を検査
        let actual_pkg = val
            .as_table()
            .and_then(|t| t.get("package"))
            .and_then(|p| p.as_str())
            .unwrap_or(key.as_str());
        if actual_pkg.starts_with("hap-") || key.starts_with("hap-") {
            assert!(
                allowed_deps.contains(actual_pkg),
                "crate '{crate_name}' has forbidden dependency '{actual_pkg}' (key='{key}') in [{section}]"
            );
        }
    }
}

#[test]
fn workspace_crate_dependency_dag_and_tauri_boundary_are_enforced() {
    let manifest_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    let workspace_root = manifest_dir
        .parent()
        .and_then(|p| p.parent())
        .expect("workspace root");
    let crates_dir = workspace_root.join("crates");

    let root_toml_str =
        fs::read_to_string(workspace_root.join("Cargo.toml")).expect("read root Cargo.toml");
    let root_toml: toml::Value = toml::from_str(&root_toml_str).expect("parse root Cargo.toml");
    let members: BTreeSet<String> = root_toml
        .get("workspace")
        .and_then(|w| w.get("members"))
        .and_then(|m| m.as_array())
        .expect("workspace.members")
        .iter()
        .filter_map(|v| v.as_str())
        .map(|s| s.strip_prefix("crates/").unwrap_or(s).to_string())
        .collect();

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
    allowed.insert(
        "hap-mcp",
        BTreeSet::from([
            "hap-model",
            "hap-validator",
            "hap-engine",
            "hap-storage",
            "hap-ai",
        ]),
    );
    allowed.insert("hap-tauri", BTreeSet::from(["hap-app-api"]));

    let allowed_keys: BTreeSet<String> = allowed.keys().map(|k| k.to_string()).collect();
    assert_eq!(
        members, allowed_keys,
        "workspace.members must match DAG allow-list keys exactly"
    );

    for (crate_name, allowed_deps) in &allowed {
        let cargo_toml = fs::read_to_string(crates_dir.join(crate_name).join("Cargo.toml"))
            .expect("read Cargo.toml");
        let parsed: toml::Value = toml::from_str(&cargo_toml).expect("parse Cargo.toml");
        for section in ["dependencies", "dev-dependencies", "build-dependencies"] {
            if let Some(table) = parsed.get(section).and_then(|v| v.as_table()) {
                check_dep_table(crate_name, section, table, allowed_deps);
            }
        }
        if let Some(target_map) = parsed.get("target").and_then(|v| v.as_table()) {
            for (target_cfg, cfg_val) in target_map {
                for section in ["dependencies", "dev-dependencies", "build-dependencies"] {
                    if let Some(table) = cfg_val.get(section).and_then(|v| v.as_table()) {
                        check_dep_table(
                            crate_name,
                            &format!("target.{target_cfg}.{section}"),
                            table,
                            allowed_deps,
                        );
                    }
                }
            }
        }
    }
}
