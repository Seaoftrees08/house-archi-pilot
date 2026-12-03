use std::fs::{self, File};
use std::io::Write;
use std::path::PathBuf;

use hap_model::fixtures::sample_two_story_house;
use hap_storage::{
    AssetPayload, LIVE_SCENE_FILENAME, LiveSceneSnapshot, MAX_ARCHIVE_ENTRIES,
    MAX_JSON_ENTRY_BYTES, StorageError, load_project, save_project, write_live_scene_snapshot,
};
use sha2::{Digest, Sha256};
use uuid::Uuid;
use zip::ZipWriter;
use zip::write::SimpleFileOptions;

struct TempDirGuard {
    path: PathBuf,
}

impl TempDirGuard {
    fn new(prefix: &str) -> Self {
        let path = std::env::temp_dir().join(format!("{prefix}-{}", Uuid::new_v4()));
        fs::create_dir_all(&path).expect("create temp dir");
        Self { path }
    }
}

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn sha256(bytes: &[u8]) -> Vec<u8> {
    Sha256::digest(bytes).to_vec()
}

#[test]
fn t_s01_save_and_load_roundtrip_with_assets_and_unicode_path() {
    let dir = TempDirGuard::new("hap-s01");
    let save_path = dir.path.join("鈴木邸_設計データ.hap-savefile");

    let mut doc = sample_two_story_house();
    doc.metadata.name = "鈴木邸プロジェクト".to_string();

    let assets = vec![
        AssetPayload {
            relative_path: "a1_敷地図.png".to_string(),
            mime_type: "image/png".to_string(),
            bytes: vec![0x89, 0x50, 0x4E, 0x47, 1, 2, 3, 4],
        },
        AssetPayload {
            relative_path: "assets/a2_oak_floor.jpg".to_string(),
            mime_type: "image/jpeg".to_string(),
            bytes: vec![0xFF, 0xD8, 0xFF, 9, 8, 7],
        },
    ];

    save_project(&save_path, &doc, &assets).expect("save_project must succeed");
    let loaded = load_project(&save_path).expect("load_project must succeed");

    assert_eq!(loaded.document, doc);
    assert_eq!(loaded.assets.len(), 2);
    assert_eq!(loaded.assets[0].relative_path, "assets/a1_敷地図.png");
    assert_eq!(loaded.assets[0].bytes, assets[0].bytes);
    assert_eq!(loaded.assets[1].relative_path, "assets/a2_oak_floor.jpg");
    assert_eq!(loaded.assets[1].bytes, assets[1].bytes);

    // 不正拡張子拒否
    let bad_ext = dir.path.join("project.zip");
    assert!(matches!(
        save_project(&bad_ext, &doc, &[]),
        Err(StorageError::InvalidExtension(_))
    ));
}

#[test]
fn t_s02_rejects_zip_slip_tampered_sha256_corrupt_zip_and_unknown_schema() {
    let dir = TempDirGuard::new("hap-s02");

    // 1. Zip Slip (../evil) を含むアーカイブ拒否
    let slip_path = dir.path.join("slip.hap-savefile");
    {
        let f = File::create(&slip_path).unwrap();
        let mut zw = ZipWriter::new(f);
        let opts = SimpleFileOptions::default();
        zw.start_file("../evil.txt", opts).unwrap();
        zw.write_all(b"pwned").unwrap();
        zw.finish().unwrap();
    }
    assert!(matches!(
        load_project(&slip_path),
        Err(StorageError::UnsafeEntryPath(_))
    ));

    // 2. SHA-256 改ざん検知
    let tampered_path = dir.path.join("tampered.hap-savefile");
    let doc = sample_two_story_house();
    save_project(&tampered_path, &doc, &[]).unwrap();
    // project.json だけ差し替えた偽アーカイブを作成
    let tampered_zip = dir.path.join("tampered2.hap-savefile");
    {
        let orig = File::open(&tampered_path).unwrap();
        let mut zr = zip::ZipArchive::new(orig).unwrap();
        let manifest_str = {
            let mut m = zr.by_name("manifest.json").unwrap();
            let mut s = String::new();
            std::io::Read::read_to_string(&mut m, &mut s).unwrap();
            s
        };
        let mut mod_doc = doc.clone();
        mod_doc.revision = 999;

        let f = File::create(&tampered_zip).unwrap();
        let mut zw = ZipWriter::new(f);
        let opts = SimpleFileOptions::default();
        zw.start_file("manifest.json", opts).unwrap();
        zw.write_all(manifest_str.as_bytes()).unwrap();
        zw.start_file("project.json", opts).unwrap();
        zw.write_all(&serde_json::to_vec(&mod_doc).unwrap())
            .unwrap();
        zw.finish().unwrap();
    }
    assert!(matches!(
        load_project(&tampered_zip),
        Err(StorageError::ChecksumMismatch { .. })
    ));

    // 3. 未知 schema_version 拒否
    let future_path = dir.path.join("future.hap-savefile");
    {
        let mut future_doc = doc.clone();
        future_doc.schema_version = 99;
        let project_bytes = serde_json::to_vec(&future_doc).unwrap();
        let mut hasher = Sha256::new();
        hasher.update(&project_bytes);
        let digest = hasher
            .finalize()
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<String>();
        let manifest = hap_storage::SavefileManifest {
            format_version: 1,
            schema_version: 99,
            app_version: "9.9.9".to_string(),
            project_sha256: digest,
            assets: vec![],
        };
        let f = File::create(&future_path).unwrap();
        let mut zw = ZipWriter::new(f);
        let opts = SimpleFileOptions::default();
        zw.start_file("manifest.json", opts).unwrap();
        zw.write_all(&serde_json::to_vec(&manifest).unwrap())
            .unwrap();
        zw.start_file("project.json", opts).unwrap();
        zw.write_all(&project_bytes).unwrap();
        zw.finish().unwrap();
    }
    assert!(matches!(
        load_project(&future_path),
        Err(StorageError::UnsupportedSchemaVersion(99))
    ));

    // 4. 破損 ZIP の安全失敗
    let corrupt_path = dir.path.join("corrupt.hap-savefile");
    fs::write(&corrupt_path, b"not-a-zip-archive").unwrap();
    assert!(matches!(
        load_project(&corrupt_path),
        Err(StorageError::Zip(_))
    ));
}

#[test]
fn t_s03_failed_overwrite_preserves_existing_savefile_bytes() {
    let dir = TempDirGuard::new("hap-s03");
    let save_path = dir.path.join("house.hap-savefile");

    let doc = sample_two_story_house();
    save_project(&save_path, &doc, &[]).unwrap();
    let before_bytes = fs::read(&save_path).unwrap();
    let before_hash = sha256(&before_bytes);

    // 不正なアセットパスで上書き保存を失敗させる
    let bad_assets = vec![AssetPayload {
        relative_path: "../escape.png".to_string(),
        mime_type: "image/png".to_string(),
        bytes: vec![1, 2, 3],
    }];
    let err = save_project(&save_path, &doc, &bad_assets).expect_err("must fail");
    assert!(matches!(err, StorageError::InvalidAssetPath(_)));

    let after_bytes = fs::read(&save_path).unwrap();
    assert_eq!(sha256(&after_bytes), before_hash);
    assert_eq!(after_bytes, before_bytes);
}

#[test]
fn t_s04_live_scene_snapshot_reflects_revision_updates() {
    let dir = TempDirGuard::new("hap-s04");
    let mut doc = sample_two_story_house();
    let asset_dir = dir.path.join("assets");

    let out1 = write_live_scene_snapshot(&dir.path, &doc, Some(&asset_dir)).unwrap();
    assert_eq!(out1, dir.path.join(LIVE_SCENE_FILENAME));
    let snap1: LiveSceneSnapshot = serde_json::from_slice(&fs::read(&out1).unwrap()).unwrap();
    assert_eq!(snap1.revision, doc.revision);

    doc.revision += 1;
    let out2 = write_live_scene_snapshot(&dir.path, &doc, Some(&asset_dir)).unwrap();
    let snap2: LiveSceneSnapshot = serde_json::from_slice(&fs::read(&out2).unwrap()).unwrap();
    assert_eq!(snap2.revision, snap1.revision + 1);
}

#[test]
fn rejects_zip_bomb_limits_extra_entries_and_schema_mismatch() {
    let dir = TempDirGuard::new("hap-s05-security");
    let doc = sample_two_story_house();

    // 1. エントリ数上限超過 (> MAX_ARCHIVE_ENTRIES)
    let many_path = dir.path.join("too_many.hap-savefile");
    {
        let f = File::create(&many_path).unwrap();
        let mut zw = ZipWriter::new(f);
        let opts = SimpleFileOptions::default();
        for i in 0..=MAX_ARCHIVE_ENTRIES {
            zw.start_file(format!("assets/f_{i}.txt"), opts).unwrap();
            zw.write_all(b"x").unwrap();
        }
        zw.finish().unwrap();
    }
    assert!(matches!(
        load_project(&many_path),
        Err(StorageError::ArchiveLimitExceeded(_))
    ));

    // 2. 単一 JSON エントリサイズ上限超過 (Zip Bomb 対策)
    let bomb_path = dir.path.join("bomb.hap-savefile");
    {
        let huge = vec![b' '; (MAX_JSON_ENTRY_BYTES as usize) + 16];
        let mut hasher = Sha256::new();
        hasher.update(&huge);
        let digest = hasher
            .finalize()
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<String>();
        let manifest = hap_storage::SavefileManifest {
            format_version: 1,
            schema_version: 1,
            app_version: "0.1.0".to_string(),
            project_sha256: digest,
            assets: vec![],
        };
        let f = File::create(&bomb_path).unwrap();
        let mut zw = ZipWriter::new(f);
        let opts =
            SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
        zw.start_file("manifest.json", opts).unwrap();
        zw.write_all(&serde_json::to_vec(&manifest).unwrap())
            .unwrap();
        zw.start_file("project.json", opts).unwrap();
        zw.write_all(&huge).unwrap();
        zw.finish().unwrap();
    }
    assert!(matches!(
        load_project(&bomb_path),
        Err(StorageError::ArchiveLimitExceeded(_))
    ));

    // 3. 余剰エントリ混入拒否
    let base_path = dir.path.join("base.hap-savefile");
    save_project(&base_path, &doc, &[]).unwrap();
    let extra_path = dir.path.join("extra.hap-savefile");
    {
        let orig = File::open(&base_path).unwrap();
        let mut zr = zip::ZipArchive::new(orig).unwrap();
        let f = File::create(&extra_path).unwrap();
        let mut zw = ZipWriter::new(f);
        for i in 0..zr.len() {
            let entry = zr.by_index(i).unwrap();
            zw.raw_copy_file(entry).unwrap();
        }
        zw.start_file("evil.json", SimpleFileOptions::default())
            .unwrap();
        zw.write_all(b"{}").unwrap();
        zw.finish().unwrap();
    }
    assert!(matches!(
        load_project(&extra_path),
        Err(StorageError::UnexpectedArchiveEntry(_))
    ));

    // 4. manifest.schema_version != document.schema_version 拒否
    let mismatch_path = dir.path.join("mismatch.hap-savefile");
    {
        let mut doc2 = doc;
        doc2.schema_version = 2; // manifest は 1
        let project_bytes = serde_json::to_vec(&doc2).unwrap();
        let mut hasher = Sha256::new();
        hasher.update(&project_bytes);
        let digest = hasher
            .finalize()
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<String>();
        let manifest = hap_storage::SavefileManifest {
            format_version: 1,
            schema_version: 1,
            app_version: "0.1.0".to_string(),
            project_sha256: digest,
            assets: vec![],
        };
        let f = File::create(&mismatch_path).unwrap();
        let mut zw = ZipWriter::new(f);
        let opts = SimpleFileOptions::default();
        zw.start_file("manifest.json", opts).unwrap();
        zw.write_all(&serde_json::to_vec(&manifest).unwrap())
            .unwrap();
        zw.start_file("project.json", opts).unwrap();
        zw.write_all(&project_bytes).unwrap();
        zw.finish().unwrap();
    }
    assert!(matches!(
        load_project(&mismatch_path),
        Err(StorageError::SchemaVersionMismatch { .. })
    ));
}
