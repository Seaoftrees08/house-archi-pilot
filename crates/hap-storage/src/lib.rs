pub mod intake_draft;
pub use intake_draft::{
    IntakeDraftFile, IntakeDraftResumeStatus, delete_intake_draft, load_intake_draft,
    save_intake_draft,
};

use std::collections::HashSet;
use std::fs::{self, File};
use std::io::{ErrorKind, Read, Write};
use std::path::{Path, PathBuf};
use std::thread;
use std::time::Duration;

use hap_model::{Building, ProjectDocument, SCHEMA_VERSION, Site};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use thiserror::Error;
use uuid::Uuid;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

/// 保存ファイル拡張子。
pub const SAVEFILE_EXTENSION: &str = "hap-savefile";
/// コンテナフォーマットバージョン。
pub const FORMAT_VERSION: u32 = 1;
/// 3D ビューワー連携用ライブスナップショットファイル名。
pub const LIVE_SCENE_FILENAME: &str = "live-scene.json";

/// Zip Bomb 対策の上限定数。
pub const MAX_ARCHIVE_ENTRIES: usize = 1024;
pub const MAX_JSON_ENTRY_BYTES: u64 = 32 * 1024 * 1024;
pub const MAX_ASSET_ENTRY_BYTES: u64 = 64 * 1024 * 1024;
pub const MAX_TOTAL_UNCOMPRESSED_BYTES: u64 = 256 * 1024 * 1024;

/// `.hap-savefile` 内 `manifest.json` スキーマ。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SavefileManifest {
    pub format_version: u32,
    pub schema_version: u32,
    pub app_version: String,
    pub project_sha256: String,
    pub assets: Vec<AssetEntry>,
}

/// マニフェスト内アセットメタデータ。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AssetEntry {
    /// ZIP 内の相対パス（例: `assets/<id>_texture.png`）
    pub path: String,
    pub sha256: String,
    pub size_bytes: u64,
    pub mime_type: String,
}

/// 保存・読込時に受け渡すアセット本体。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AssetPayload {
    /// ZIP 内の相対パス（`assets/...` またはファイル名。ファイル名のみの場合は自動で `assets/` 配下へ格納）
    pub relative_path: String,
    pub mime_type: String,
    pub bytes: Vec<u8>,
}

/// 読込済みプロジェクトパッケージ。
#[derive(Debug, Clone, PartialEq)]
pub struct LoadedSavefile {
    pub manifest: SavefileManifest,
    pub document: ProjectDocument,
    pub assets: Vec<AssetPayload>,
}

/// 別プロセス 3D ビューワー（Godot 等）連携用の軽量スナップショット。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LiveSceneSnapshot {
    pub schema_version: u32,
    pub revision: u64,
    pub project_id: hap_model::ProjectId,
    pub site: Site,
    pub building: Building,
    pub asset_dir: Option<String>,
}

/// 永続化・3D 連携エラー。
#[derive(Debug, Error)]
pub enum StorageError {
    #[error("invalid savefile extension: expected .{SAVEFILE_EXTENSION}, got {0}")]
    InvalidExtension(String),

    #[error("unsafe archive entry path (possible zip slip): '{0}'")]
    UnsafeEntryPath(String),

    #[error("invalid asset path: '{0}'")]
    InvalidAssetPath(String),

    #[error("duplicate asset path: '{0}'")]
    DuplicateAssetPath(String),

    #[error("missing required archive entry: '{0}'")]
    MissingEntry(String),

    #[error("unexpected or duplicate archive entry: '{0}'")]
    UnexpectedArchiveEntry(String),

    #[error("archive limit exceeded: {0}")]
    ArchiveLimitExceeded(String),

    #[error("unsupported savefile format_version: {0}")]
    UnsupportedFormatVersion(u32),

    #[error("unsupported schema_version: {0} (max supported: {SCHEMA_VERSION})")]
    UnsupportedSchemaVersion(u32),

    #[error("schema_version mismatch: manifest={manifest}, document={document}")]
    SchemaVersionMismatch { manifest: u32, document: u32 },

    #[error("checksum mismatch for '{path}': expected {expected}, actual {actual}")]
    ChecksumMismatch {
        path: String,
        expected: String,
        actual: String,
    },

    #[error("asset size mismatch for '{path}': expected {expected}, actual {actual}")]
    AssetSizeMismatch {
        path: String,
        expected: u64,
        actual: u64,
    },

    #[error("zip error: {0}")]
    Zip(#[from] zip::result::ZipError),

    #[error("json error: {0}")]
    Json(#[from] serde_json::Error),

    #[error("io error: {0}")]
    Io(#[from] std::io::Error),

    #[error("model invariant error: {0}")]
    Model(#[from] hap_model::CoreError),
}

pub fn validate_savefile_extension(path: &Path) -> Result<(), StorageError> {
    let ext = path
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or_default();
    if !ext.eq_ignore_ascii_case(SAVEFILE_EXTENSION) {
        return Err(StorageError::InvalidExtension(path.display().to_string()));
    }
    Ok(())
}

fn sha256_hex(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    let digest = hasher.finalize();
    let mut hex = String::with_capacity(digest.len() * 2);
    for b in digest {
        use std::fmt::Write as _;
        let _ = write!(&mut hex, "{b:02x}");
    }
    hex
}

fn is_safe_relative_zip_path(raw: &str) -> bool {
    if raw.is_empty()
        || raw.starts_with('/')
        || raw.starts_with('\\')
        || raw.contains(':')
        || raw.contains('\\')
        || raw.contains('\0')
    {
        return false;
    }
    for seg in raw.split('/') {
        if seg.is_empty() || seg == "." || seg == ".." {
            return false;
        }
    }
    true
}

fn normalize_asset_path(raw: &str) -> Result<String, StorageError> {
    if !is_safe_relative_zip_path(raw) {
        return Err(StorageError::InvalidAssetPath(raw.to_string()));
    }
    if raw.starts_with("assets/") {
        Ok(raw.to_string())
    } else {
        Ok(format!("assets/{raw}"))
    }
}

pub fn atomic_replace_file(tmp_path: &Path, target_path: &Path) -> Result<(), std::io::Error> {
    let backoff_ms = [10_u64, 20, 40, 80, 160];
    let mut last_err = None;
    for attempt in 0..=backoff_ms.len() {
        match fs::rename(tmp_path, target_path) {
            Ok(()) => return Ok(()),
            Err(err)
                if (matches!(
                    err.kind(),
                    ErrorKind::PermissionDenied | ErrorKind::WouldBlock
                ) || {
                    #[cfg(windows)]
                    {
                        matches!(err.raw_os_error(), Some(32 | 33))
                    }
                    #[cfg(not(windows))]
                    {
                        false
                    }
                }) && attempt < backoff_ms.len() =>
            {
                last_err = Some(err);
                thread::sleep(Duration::from_millis(backoff_ms[attempt]));
            }
            Err(err) => return Err(err),
        }
    }
    Err(last_err.unwrap_or_else(|| std::io::Error::other("atomic replace failed")))
}

/// プロジェクトとアセットを `.hap-savefile` へ原子的に保存する。
///
/// 保存途中で検証・書込エラーが発生しても既存ファイルは破壊されない。
pub fn save_project(
    path: &Path,
    doc: &ProjectDocument,
    assets: &[AssetPayload],
) -> Result<(), StorageError> {
    validate_savefile_extension(path)?;
    doc.validate_invariants()?;

    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(parent)?;

    let project_bytes = serde_json::to_vec_pretty(doc)?;
    let project_sha256 = sha256_hex(&project_bytes);

    let mut seen_paths = HashSet::new();
    let mut normalized_assets = Vec::with_capacity(assets.len());
    let mut manifest_assets = Vec::with_capacity(assets.len());

    for asset in assets {
        let norm_path = normalize_asset_path(&asset.relative_path)?;
        if !seen_paths.insert(norm_path.clone()) {
            return Err(StorageError::DuplicateAssetPath(norm_path));
        }
        let digest = sha256_hex(&asset.bytes);
        manifest_assets.push(AssetEntry {
            path: norm_path.clone(),
            sha256: digest,
            size_bytes: asset.bytes.len() as u64,
            mime_type: asset.mime_type.clone(),
        });
        normalized_assets.push((norm_path, &asset.bytes));
    }

    let manifest = SavefileManifest {
        format_version: FORMAT_VERSION,
        schema_version: doc.schema_version,
        app_version: env!("CARGO_PKG_VERSION").to_string(),
        project_sha256,
        assets: manifest_assets,
    };
    let manifest_bytes = serde_json::to_vec_pretty(&manifest)?;

    let tmp_name = format!(".{SAVEFILE_EXTENSION}.tmp.{}", Uuid::new_v4());
    let tmp_path = parent.join(tmp_name);

    let write_res = (|| -> Result<(), StorageError> {
        let file = File::create(&tmp_path)?;
        let mut zip = ZipWriter::new(file);
        let opts = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);

        zip.start_file("manifest.json", opts)?;
        zip.write_all(&manifest_bytes)?;

        zip.start_file("project.json", opts)?;
        zip.write_all(&project_bytes)?;

        for (asset_path, bytes) in &normalized_assets {
            zip.start_file(asset_path, opts)?;
            zip.write_all(bytes)?;
        }

        let file = zip.finish()?;
        file.sync_all()?;
        Ok(())
    })();

    if let Err(err) = write_res {
        let _ = fs::remove_file(&tmp_path);
        return Err(err);
    }

    if let Err(err) = atomic_replace_file(&tmp_path, path) {
        let _ = fs::remove_file(&tmp_path);
        return Err(StorageError::Io(err));
    }

    Ok(())
}

/// `.hap-savefile` を安全に検証・読込する（Zip Slip / Zip Bomb 対策・SHA-256 検証・schema 検証・余剰エントリ拒否）。
pub fn load_project(path: &Path) -> Result<LoadedSavefile, StorageError> {
    validate_savefile_extension(path)?;

    let file = File::open(path)?;
    let mut archive = ZipArchive::new(file)?;

    // 0. Zip Bomb エントリ数上限
    if archive.len() > MAX_ARCHIVE_ENTRIES {
        return Err(StorageError::ArchiveLimitExceeded(format!(
            "entry count {} exceeds limit {MAX_ARCHIVE_ENTRIES}",
            archive.len()
        )));
    }

    // 1. 全エントリの Zip Slip パス検査と重複・集合収集
    let mut archive_entries = HashSet::with_capacity(archive.len());
    for idx in 0..archive.len() {
        let entry = archive.by_index(idx)?;
        let raw_name = entry.name().to_string();
        if !is_safe_relative_zip_path(&raw_name) || entry.enclosed_name().is_none() {
            return Err(StorageError::UnsafeEntryPath(raw_name));
        }
        if !archive_entries.insert(raw_name.clone()) {
            return Err(StorageError::UnexpectedArchiveEntry(raw_name));
        }
    }

    let mut total_uncompressed: u64 = 0;

    // 2. manifest.json 読込
    let manifest_bytes = read_zip_entry(
        &mut archive,
        "manifest.json",
        MAX_JSON_ENTRY_BYTES,
        &mut total_uncompressed,
    )?;
    let manifest: SavefileManifest = serde_json::from_slice(&manifest_bytes)?;
    if manifest.format_version != FORMAT_VERSION {
        return Err(StorageError::UnsupportedFormatVersion(
            manifest.format_version,
        ));
    }
    if manifest.schema_version == 0 || manifest.schema_version > SCHEMA_VERSION {
        return Err(StorageError::UnsupportedSchemaVersion(
            manifest.schema_version,
        ));
    }

    // 3. project.json SHA-256 検証・マイグレーションフック・厳格デシリアライズ・schema 一致検証
    let project_bytes = read_zip_entry(
        &mut archive,
        "project.json",
        MAX_JSON_ENTRY_BYTES,
        &mut total_uncompressed,
    )?;
    let actual_project_sha = sha256_hex(&project_bytes);
    if actual_project_sha != manifest.project_sha256 {
        return Err(StorageError::ChecksumMismatch {
            path: "project.json".to_string(),
            expected: manifest.project_sha256,
            actual: actual_project_sha,
        });
    }
    #[derive(Deserialize)]
    struct RawProjectSchemaVersion {
        schema_version: u32,
    }
    let raw_header: RawProjectSchemaVersion = serde_json::from_slice(&project_bytes)?;
    if raw_header.schema_version != manifest.schema_version {
        return Err(StorageError::SchemaVersionMismatch {
            manifest: manifest.schema_version,
            document: raw_header.schema_version,
        });
    }
    let migrated_bytes = migrate_project_json(manifest.schema_version, &project_bytes)?;
    let document: ProjectDocument = serde_json::from_slice(&migrated_bytes)?;
    if document.schema_version != SCHEMA_VERSION {
        return Err(StorageError::UnsupportedSchemaVersion(
            document.schema_version,
        ));
    }
    document.validate_invariants()?;

    // 4. アセット検証・読込（重複・assets/ プレフィックス強制）
    let mut seen_assets = HashSet::with_capacity(manifest.assets.len());
    let mut assets = Vec::with_capacity(manifest.assets.len());
    for entry in &manifest.assets {
        if !is_safe_relative_zip_path(&entry.path) || !entry.path.starts_with("assets/") {
            return Err(StorageError::InvalidAssetPath(entry.path.clone()));
        }
        if !seen_assets.insert(entry.path.clone()) {
            return Err(StorageError::DuplicateAssetPath(entry.path.clone()));
        }
        let bytes = read_zip_entry(
            &mut archive,
            &entry.path,
            MAX_ASSET_ENTRY_BYTES,
            &mut total_uncompressed,
        )?;
        if bytes.len() as u64 != entry.size_bytes {
            return Err(StorageError::AssetSizeMismatch {
                path: entry.path.clone(),
                expected: entry.size_bytes,
                actual: bytes.len() as u64,
            });
        }
        let actual_sha = sha256_hex(&bytes);
        if actual_sha != entry.sha256 {
            return Err(StorageError::ChecksumMismatch {
                path: entry.path.clone(),
                expected: entry.sha256.clone(),
                actual: actual_sha,
            });
        }
        assets.push(AssetPayload {
            relative_path: entry.path.clone(),
            mime_type: entry.mime_type.clone(),
            bytes,
        });
    }

    // 5. 未記載の余剰 ZIP エントリがないこと（厳密集合一致）
    let mut expected_entries = HashSet::with_capacity(seen_assets.len() + 2);
    expected_entries.insert("manifest.json".to_string());
    expected_entries.insert("project.json".to_string());
    expected_entries.extend(seen_assets);
    if archive_entries != expected_entries {
        let extra = archive_entries
            .difference(&expected_entries)
            .next()
            .cloned()
            .unwrap_or_else(|| "missing expected entry".to_string());
        return Err(StorageError::UnexpectedArchiveEntry(extra));
    }

    Ok(LoadedSavefile {
        manifest,
        document,
        assets,
    })
}

fn read_zip_entry(
    archive: &mut ZipArchive<File>,
    name: &str,
    max_entry_bytes: u64,
    total_uncompressed: &mut u64,
) -> Result<Vec<u8>, StorageError> {
    let entry = match archive.by_name(name) {
        Ok(f) => f,
        Err(zip::result::ZipError::FileNotFound) => {
            return Err(StorageError::MissingEntry(name.to_string()));
        }
        Err(e) => return Err(StorageError::Zip(e)),
    };
    let mut buf = Vec::new();
    entry.take(max_entry_bytes + 1).read_to_end(&mut buf)?;
    if (buf.len() as u64) > max_entry_bytes {
        return Err(StorageError::ArchiveLimitExceeded(format!(
            "entry '{name}' exceeds limit {max_entry_bytes} bytes"
        )));
    }
    *total_uncompressed = total_uncompressed.saturating_add(buf.len() as u64);
    if *total_uncompressed > MAX_TOTAL_UNCOMPRESSED_BYTES {
        return Err(StorageError::ArchiveLimitExceeded(format!(
            "total uncompressed size exceeds limit {MAX_TOTAL_UNCOMPRESSED_BYTES} bytes"
        )));
    }
    Ok(buf)
}

fn migrate_project_json(schema_version: u32, raw_bytes: &[u8]) -> Result<Vec<u8>, StorageError> {
    match schema_version {
        SCHEMA_VERSION => Ok(raw_bytes.to_vec()),
        1 | 2 => {
            let mut val: serde_json::Value = serde_json::from_slice(raw_bytes)?;
            let obj = val.as_object_mut().ok_or_else(|| {
                StorageError::Json(serde_json::Error::io(std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    "project.json root must be a JSON object",
                )))
            })?;
            obj.insert(
                "schema_version".to_string(),
                serde_json::json!(SCHEMA_VERSION),
            );
            Ok(serde_json::to_vec(&val)?)
        }
        other => Err(StorageError::UnsupportedSchemaVersion(other)),
    }
}

/// 3D ビューワー連携用 `live-scene.json` スナップショットを生成する。
pub fn build_live_scene_snapshot(
    doc: &ProjectDocument,
    asset_dir: Option<&Path>,
) -> LiveSceneSnapshot {
    LiveSceneSnapshot {
        schema_version: doc.schema_version,
        revision: doc.revision,
        project_id: doc.id,
        site: doc.site.clone(),
        building: doc.building.clone(),
        asset_dir: asset_dir.map(|p| p.to_string_lossy().into_owned()),
    }
}

/// 3D ビューワー連携ディレクトリへ `live-scene.json` を原子的に書き出す。
pub fn write_live_scene_snapshot(
    runtime_dir: &Path,
    doc: &ProjectDocument,
    asset_dir: Option<&Path>,
) -> Result<PathBuf, StorageError> {
    fs::create_dir_all(runtime_dir)?;
    let snapshot = build_live_scene_snapshot(doc, asset_dir);
    let bytes = serde_json::to_vec_pretty(&snapshot)?;

    let target = runtime_dir.join(LIVE_SCENE_FILENAME);
    let tmp_path = runtime_dir.join(format!(".{LIVE_SCENE_FILENAME}.tmp.{}", Uuid::new_v4()));

    let write_res = (|| -> Result<(), std::io::Error> {
        let mut f = File::create(&tmp_path)?;
        f.write_all(&bytes)?;
        f.flush()?;
        f.sync_all()?;
        Ok(())
    })();

    if let Err(err) = write_res {
        let _ = fs::remove_file(&tmp_path);
        return Err(StorageError::Io(err));
    }

    if let Err(err) = atomic_replace_file(&tmp_path, &target) {
        let _ = fs::remove_file(&tmp_path);
        return Err(StorageError::Io(err));
    }

    Ok(target)
}
