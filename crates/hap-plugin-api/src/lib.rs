use std::collections::HashMap;
use std::fmt;
use std::fs;
use std::path::Path;

use hap_model::{
    Building, LockSet, PluginId, ProjectDocument, ProjectId, ProjectMetadata, SCHEMA_VERSION, Site,
};
use serde::{Deserialize, Serialize};
use thiserror::Error;

/// プラグイン実行形態。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum PluginKind {
    Declarative,
    Wasm,
    ExternalProcess,
}

/// プラグイン要求権限。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum PluginCapability {
    ReadModel,
    AppendNamespace,
    AddEditorTab,
    RegisterHeavyCalc,
}

/// `Plugins/<plugin-id>/plugin.toml` または `manifest.json` のマニフェスト。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PluginManifest {
    pub id: PluginId,
    pub version: String,
    pub min_core_schema: u32,
    pub kind: PluginKind,
    pub capabilities: Vec<PluginCapability>,
}

/// プラグインへ公開する単一モデルへの読取専用ビュー（他プラグインの `plugin_extensions` を完全に隔離）。
#[derive(Clone, Copy)]
pub struct ReadOnlyModelView<'a> {
    owner_plugin_id: &'a PluginId,
    document: &'a ProjectDocument,
}

impl fmt::Debug for ReadOnlyModelView<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ReadOnlyModelView")
            .field("owner_plugin_id", &self.owner_plugin_id)
            .field("schema_version", &self.document.schema_version)
            .field("revision", &self.document.revision)
            .field("id", &self.document.id)
            .field("own_extension", &self.own_extension())
            .finish()
    }
}

impl<'a> ReadOnlyModelView<'a> {
    pub(crate) const fn new(owner_plugin_id: &'a PluginId, document: &'a ProjectDocument) -> Self {
        Self {
            owner_plugin_id,
            document,
        }
    }

    pub fn schema_version(&self) -> u32 {
        self.document.schema_version
    }

    pub fn revision(&self) -> u64 {
        self.document.revision
    }

    pub fn id(&self) -> ProjectId {
        self.document.id
    }

    pub fn metadata(&self) -> &'a ProjectMetadata {
        &self.document.metadata
    }

    pub fn site(&self) -> &'a Site {
        &self.document.site
    }

    pub fn building(&self) -> &'a Building {
        &self.document.building
    }

    pub fn locks(&self) -> &'a LockSet {
        &self.document.locks
    }

    /// 自プラグイン自身の名前空間拡張データのみ参照する。
    pub fn own_extension(&self) -> Option<&'a serde_json::Value> {
        self.document.plugin_extensions.get(self.owner_plugin_id)
    }
}

/// プラグインによる自名前空間への追記パッチ。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PluginExtensionPatch {
    pub actor_plugin_id: PluginId,
    pub target_namespace: PluginId,
    pub payload: serde_json::Value,
}

#[derive(Debug, Error)]
pub enum PluginError {
    #[error("plugin '{0}' is already registered")]
    DuplicatePluginId(String),

    #[error("plugin '{0}' is not registered")]
    UnregisteredPlugin(String),

    #[error("plugin '{0}' lacks capability {1:?}")]
    MissingCapability(String, PluginCapability),

    #[error("cross-namespace write denied: actor '{actor}' attempted write to '{target}'")]
    CrossNamespaceWriteDenied { actor: String, target: String },

    #[error("plugin '{id}' requires core schema >= {required}, current is {SCHEMA_VERSION}")]
    UnsupportedSchemaRequirement { id: String, required: u32 },

    #[error("io error: {0}")]
    Io(#[from] std::io::Error),

    #[error("toml parse error: {0}")]
    Toml(#[from] toml::de::Error),

    #[error("json parse error: {0}")]
    Json(#[from] serde_json::Error),
}

/// `Plugins/` 配下のマニフェスト管理およびプラグイン隔離ホスト。
#[derive(Debug, Default, Clone)]
pub struct PluginHost {
    manifests: HashMap<PluginId, PluginManifest>,
}

impl PluginHost {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn register(&mut self, manifest: PluginManifest) -> Result<(), PluginError> {
        if manifest.min_core_schema > SCHEMA_VERSION {
            return Err(PluginError::UnsupportedSchemaRequirement {
                id: manifest.id.to_string(),
                required: manifest.min_core_schema,
            });
        }
        if self.manifests.contains_key(&manifest.id) {
            return Err(PluginError::DuplicatePluginId(manifest.id.to_string()));
        }
        self.manifests.insert(manifest.id.clone(), manifest);
        Ok(())
    }

    /// 指定ディレクトリ（例: `Plugins/`）配下のサブディレクトリからマニフェストを読み込む。
    pub fn load_from_dir(
        &mut self,
        plugins_dir: &Path,
    ) -> Result<Vec<PluginManifest>, PluginError> {
        if !plugins_dir.exists() {
            return Ok(Vec::new());
        }
        let mut loaded = Vec::new();
        for entry in fs::read_dir(plugins_dir)? {
            let entry = entry?;
            let path = entry.path();
            if !path.is_dir() {
                continue;
            }
            let toml_path = path.join("plugin.toml");
            let json_path = path.join("manifest.json");
            let manifest: PluginManifest = if toml_path.exists() {
                let raw = fs::read_to_string(&toml_path)?;
                toml::from_str(&raw)?
            } else if json_path.exists() {
                let raw = fs::read_to_string(&json_path)?;
                serde_json::from_str(&raw)?
            } else {
                continue;
            };
            self.register(manifest.clone())?;
            loaded.push(manifest);
        }
        Ok(loaded)
    }

    pub fn manifests(&self) -> &HashMap<PluginId, PluginManifest> {
        &self.manifests
    }

    /// プラグイン用の読取専用ビューを作成する（`ReadModel` capability 必須）。
    pub fn read_only_view<'a>(
        &self,
        plugin_id: &'a PluginId,
        doc: &'a ProjectDocument,
    ) -> Result<ReadOnlyModelView<'a>, PluginError> {
        let manifest = self
            .manifests
            .get(plugin_id)
            .ok_or_else(|| PluginError::UnregisteredPlugin(plugin_id.to_string()))?;
        if !manifest.capabilities.contains(&PluginCapability::ReadModel) {
            return Err(PluginError::MissingCapability(
                plugin_id.to_string(),
                PluginCapability::ReadModel,
            ));
        }
        Ok(ReadOnlyModelView::new(plugin_id, doc))
    }

    /// 拡張パッチの権限・名前空間整合を検証する。
    pub fn authorize_extension_patch(
        &self,
        actor: &PluginId,
        patch: &PluginExtensionPatch,
    ) -> Result<(), PluginError> {
        let manifest = self
            .manifests
            .get(actor)
            .ok_or_else(|| PluginError::UnregisteredPlugin(actor.to_string()))?;
        if !manifest
            .capabilities
            .contains(&PluginCapability::AppendNamespace)
        {
            return Err(PluginError::MissingCapability(
                actor.to_string(),
                PluginCapability::AppendNamespace,
            ));
        }
        if actor != &patch.actor_plugin_id || actor != &patch.target_namespace {
            return Err(PluginError::CrossNamespaceWriteDenied {
                actor: actor.to_string(),
                target: patch.target_namespace.to_string(),
            });
        }
        Ok(())
    }

    /// プラグイン拡張領域へ追記する（自名前空間のみ許可し、他プラグイン領域への書込を禁止）。
    pub fn apply_extension_patch(
        &self,
        actor: &PluginId,
        doc: &mut ProjectDocument,
        patch: PluginExtensionPatch,
    ) -> Result<(), PluginError> {
        self.authorize_extension_patch(actor, &patch)?;
        doc.plugin_extensions
            .insert(patch.target_namespace, patch.payload);
        Ok(())
    }
}
