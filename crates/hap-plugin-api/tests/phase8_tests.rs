use std::fs;
use std::path::PathBuf;

use hap_model::fixtures::sample_two_story_house;
use hap_model::{PluginId, ProjectId};
use hap_plugin_api::{
    PluginCapability, PluginError, PluginExtensionPatch, PluginHost, PluginKind, PluginManifest,
};

#[test]
fn t_u01_plugin_isolation_allows_own_namespace_and_denies_other() {
    let mut host = PluginHost::new();
    let plugin_a = PluginId::new("plugin_a").unwrap();
    let plugin_b = PluginId::new("plugin_b").unwrap();

    host.register(PluginManifest {
        id: plugin_a.clone(),
        version: "1.0.0".to_string(),
        min_core_schema: 1,
        kind: PluginKind::Declarative,
        capabilities: vec![
            PluginCapability::ReadModel,
            PluginCapability::AppendNamespace,
        ],
    })
    .unwrap();
    host.register(PluginManifest {
        id: plugin_b.clone(),
        version: "1.0.0".to_string(),
        min_core_schema: 1,
        kind: PluginKind::Wasm,
        capabilities: vec![
            PluginCapability::ReadModel,
            PluginCapability::AppendNamespace,
        ],
    })
    .unwrap();

    let mut doc = sample_two_story_house();

    // プラグイン A による自身の名前空間追記は成功
    host.apply_extension_patch(
        &plugin_a,
        &mut doc,
        PluginExtensionPatch {
            actor_plugin_id: plugin_a.clone(),
            target_namespace: plugin_a.clone(),
            payload: serde_json::json!({"finish_table": ["oak", "hinoki"]}),
        },
    )
    .expect("own namespace write must succeed");
    assert!(doc.plugin_extensions.contains_key(&plugin_a));

    // プラグイン A がプラグイン B の名前空間へ書込試行 -> 拒否
    let err = host
        .apply_extension_patch(
            &plugin_a,
            &mut doc,
            PluginExtensionPatch {
                actor_plugin_id: plugin_a.clone(),
                target_namespace: plugin_b.clone(),
                payload: serde_json::json!({"tamper": true}),
            },
        )
        .expect_err("cross-namespace write must be denied");
    assert!(matches!(err, PluginError::CrossNamespaceWriteDenied { .. }));
    assert!(!doc.plugin_extensions.contains_key(&plugin_b));

    // ReadOnlyModelView が自身の名前空間のみ参照可能（他プラグイン領域には一切アクセス不可）
    doc.plugin_extensions
        .insert(plugin_b.clone(), serde_json::json!({"secret_b": 42}));
    let view_a = host.read_only_view(&plugin_a, &doc).unwrap();
    assert_eq!(
        view_a.own_extension(),
        Some(&serde_json::json!({"finish_table": ["oak", "hinoki"]}))
    );
    assert_eq!(view_a.revision(), doc.revision);
    let view_debug = format!("{view_a:?}");
    assert!(!view_debug.contains("secret_b"));
    assert!(!view_debug.contains(&plugin_b.to_string()));

    // 同一 PluginId の重複登録はエラー
    let dup = host.register(PluginManifest {
        id: plugin_a,
        version: "2.0.0".to_string(),
        min_core_schema: 1,
        kind: PluginKind::Declarative,
        capabilities: vec![PluginCapability::ReadModel],
    });
    assert!(matches!(dup, Err(PluginError::DuplicatePluginId(_))));
}

#[test]
fn load_plugin_manifests_from_plugins_directory() {
    let temp_dir: PathBuf =
        std::env::temp_dir().join(format!("hap-plugins-{}", ProjectId::new_v4()));
    let plugin_dir = temp_dir.join("finish-master");
    fs::create_dir_all(&plugin_dir).unwrap();
    fs::write(
        plugin_dir.join("plugin.toml"),
        r#"
id = "finish-master"
version = "0.1.0"
min_core_schema = 1
kind = "declarative"
capabilities = ["read_model", "append_namespace"]
"#,
    )
    .unwrap();

    let mut host = PluginHost::new();
    let loaded = host.load_from_dir(&temp_dir).unwrap();
    assert_eq!(loaded.len(), 1);
    assert_eq!(loaded[0].id.as_str(), "finish-master");

    let _ = fs::remove_dir_all(&temp_dir);
}
