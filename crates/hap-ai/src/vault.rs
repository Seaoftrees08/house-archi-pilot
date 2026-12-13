use std::collections::{BTreeMap, HashMap};
use std::fmt;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use argon2::Argon2;
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as B64;
use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{ChaCha20Poly1305, Key, Nonce};
use rand::RngCore;
use rand::rngs::OsRng;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::credentials::{CredentialError, ManagedCredentialStore, VaultStatusMode};
use crate::{CredentialStore, SecretRef};

pub const VAULT_FORMAT_VERSION: u32 = 1;
pub const VAULT_AAD: &[u8] = b"house-archi-pilot.ai-vault.v1";
pub const VAULT_MASTER_KEY_USER: &str = "vault-master-key";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VaultKdfMode {
    OsMasterKey,
    Argon2idPassphrase,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct VaultEnvelope {
    format_version: u32,
    kdf_mode: VaultKdfMode,
    salt_b64: String,
    nonce_b64: String,
    ciphertext_b64: String,
}

#[derive(Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct VaultPayload {
    secrets: BTreeMap<String, String>,
}

/// 32-byte マスター暗号鍵の保管バックエンド抽象化。
pub trait MasterKeyBackend: Send + Sync {
    fn get_master_key(&self) -> Result<Option<[u8; 32]>, CredentialError>;
    fn set_master_key(&self, key: &[u8; 32]) -> Result<(), CredentialError>;
    fn delete_master_key(&self) -> Result<(), CredentialError>;
}

/// 旧バージョンの OS 資格情報ストアからの互換マイグレーション抽象化。
pub trait LegacyCredentialMigrator: Send + Sync {
    fn get_legacy_secret(&self, key_id: &str) -> Result<Option<String>, CredentialError>;
    fn delete_legacy_secret(&self, key_id: &str) -> Result<(), CredentialError>;
}

/// OS 資格情報ストアにアプリ用マスター鍵 1 本のみを保管するバックエンド。
#[derive(Clone, Debug)]
pub struct OsKeyringMasterKeyBackend {
    service_name: String,
}

impl OsKeyringMasterKeyBackend {
    pub fn new(service_name: impl Into<String>) -> Self {
        Self {
            service_name: service_name.into(),
        }
    }

    fn entry(&self, user: &str) -> Result<keyring::Entry, CredentialError> {
        keyring::Entry::new(&self.service_name, user)
            .map_err(|e| CredentialError::VaultUnavailable(e.to_string()))
    }
}

impl MasterKeyBackend for OsKeyringMasterKeyBackend {
    fn get_master_key(&self) -> Result<Option<[u8; 32]>, CredentialError> {
        let entry = self.entry(VAULT_MASTER_KEY_USER)?;
        match entry.get_password() {
            Ok(encoded) => {
                let bytes = B64.decode(encoded.trim()).map_err(|e| {
                    CredentialError::VaultCorrupted(format!("invalid master key encoding: {e}"))
                })?;
                if bytes.len() != 32 {
                    return Err(CredentialError::VaultCorrupted(format!(
                        "invalid master key length: expected 32, got {}",
                        bytes.len()
                    )));
                }
                let mut key = [0u8; 32];
                key.copy_from_slice(&bytes);
                Ok(Some(key))
            }
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(e) => Err(CredentialError::VaultUnavailable(e.to_string())),
        }
    }

    fn set_master_key(&self, key: &[u8; 32]) -> Result<(), CredentialError> {
        let entry = self.entry(VAULT_MASTER_KEY_USER)?;
        let encoded = B64.encode(key);
        entry
            .set_password(&encoded)
            .map_err(|e| CredentialError::VaultUnavailable(e.to_string()))
    }

    fn delete_master_key(&self) -> Result<(), CredentialError> {
        let entry = self.entry(VAULT_MASTER_KEY_USER)?;
        match entry.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(e) => Err(CredentialError::VaultUnavailable(e.to_string())),
        }
    }
}

impl LegacyCredentialMigrator for OsKeyringMasterKeyBackend {
    fn get_legacy_secret(&self, key_id: &str) -> Result<Option<String>, CredentialError> {
        if key_id.trim().is_empty() || key_id == VAULT_MASTER_KEY_USER {
            return Ok(None);
        }
        let entry = self.entry(key_id)?;
        match entry.get_password() {
            Ok(val) if !val.is_empty() => Ok(Some(val)),
            Ok(_) | Err(keyring::Error::NoEntry) => Ok(None),
            Err(e) => Err(CredentialError::VaultUnavailable(e.to_string())),
        }
    }

    fn delete_legacy_secret(&self, key_id: &str) -> Result<(), CredentialError> {
        if key_id.trim().is_empty() || key_id == VAULT_MASTER_KEY_USER {
            return Ok(());
        }
        let entry = self.entry(key_id)?;
        match entry.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(e) => Err(CredentialError::VaultUnavailable(e.to_string())),
        }
    }
}

/// テスト・オフライン検証用のメモリ内マスター鍵 + レガシー鍵ストア。
#[derive(Default)]
pub struct InMemoryVaultBackend {
    master_key: Mutex<Option<[u8; 32]>>,
    legacy_secrets: Mutex<HashMap<String, String>>,
    unavailable_reason: Mutex<Option<String>>,
}

impl InMemoryVaultBackend {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn unavailable(reason: impl Into<String>) -> Self {
        Self {
            master_key: Mutex::new(None),
            legacy_secrets: Mutex::new(HashMap::new()),
            unavailable_reason: Mutex::new(Some(reason.into())),
        }
    }

    pub fn insert_legacy_secret(&self, key_id: impl Into<String>, value: impl Into<String>) {
        self.legacy_secrets
            .lock()
            .expect("legacy secrets lock")
            .insert(key_id.into(), value.into());
    }

    pub fn has_master_key(&self) -> bool {
        self.master_key.lock().expect("master key lock").is_some()
    }

    pub fn has_legacy_secret(&self, key_id: &str) -> bool {
        self.legacy_secrets
            .lock()
            .expect("legacy secrets lock")
            .contains_key(key_id)
    }

    fn check_available(&self) -> Result<(), CredentialError> {
        if let Some(reason) = self
            .unavailable_reason
            .lock()
            .expect("unavailable reason lock")
            .as_ref()
        {
            return Err(CredentialError::VaultUnavailable(reason.clone()));
        }
        Ok(())
    }
}

impl MasterKeyBackend for InMemoryVaultBackend {
    fn get_master_key(&self) -> Result<Option<[u8; 32]>, CredentialError> {
        self.check_available()?;
        Ok(*self.master_key.lock().expect("master key lock"))
    }

    fn set_master_key(&self, key: &[u8; 32]) -> Result<(), CredentialError> {
        self.check_available()?;
        *self.master_key.lock().expect("master key lock") = Some(*key);
        Ok(())
    }

    fn delete_master_key(&self) -> Result<(), CredentialError> {
        self.check_available()?;
        *self.master_key.lock().expect("master key lock") = None;
        Ok(())
    }
}

impl LegacyCredentialMigrator for InMemoryVaultBackend {
    fn get_legacy_secret(&self, key_id: &str) -> Result<Option<String>, CredentialError> {
        self.check_available()?;
        Ok(self
            .legacy_secrets
            .lock()
            .expect("legacy secrets lock")
            .get(key_id)
            .cloned())
    }

    fn delete_legacy_secret(&self, key_id: &str) -> Result<(), CredentialError> {
        self.check_available()?;
        self.legacy_secrets
            .lock()
            .expect("legacy secrets lock")
            .remove(key_id);
        Ok(())
    }
}

struct VaultState {
    kdf_mode: VaultKdfMode,
    locked: bool,
    master_key: Option<[u8; 32]>,
    salt: [u8; 16],
    secrets: HashMap<String, String>,
}

/// VS Code / Electron 準拠のアプリ専用 AEAD 暗号化ストア（`ai-secrets.vault`）。
#[derive(Clone)]
pub struct EncryptedVaultCredentialStore {
    vault_path: PathBuf,
    master_backend: Arc<dyn MasterKeyBackend>,
    legacy_migrator: Option<Arc<dyn LegacyCredentialMigrator>>,
    state: Arc<Mutex<VaultState>>,
}

impl fmt::Debug for EncryptedVaultCredentialStore {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let guard = self.state.lock().expect("vault state lock");
        let keys: Vec<&str> = guard.secrets.keys().map(|k| k.as_str()).collect();
        f.debug_struct("EncryptedVaultCredentialStore")
            .field("vault_path", &self.vault_path)
            .field("kdf_mode", &guard.kdf_mode)
            .field("locked", &guard.locked)
            .field("key_ids", &keys)
            .field("values", &"[REDACTED]")
            .finish()
    }
}

fn random_bytes<const N: usize>() -> [u8; N] {
    let mut buf = [0u8; N];
    OsRng.fill_bytes(&mut buf);
    buf
}

fn derive_argon2id_key(passphrase: &str, salt: &[u8; 16]) -> Result<[u8; 32], CredentialError> {
    if passphrase.is_empty() {
        return Err(CredentialError::InvalidPassphrase);
    }
    let mut key = [0u8; 32];
    Argon2::default()
        .hash_password_into(passphrase.as_bytes(), salt, &mut key)
        .map_err(|e| CredentialError::VaultUnavailable(format!("argon2id failure: {e}")))?;
    Ok(key)
}

fn encrypt_payload(
    key: &[u8; 32],
    kdf_mode: VaultKdfMode,
    salt: &[u8; 16],
    secrets: &HashMap<String, String>,
) -> Result<VaultEnvelope, CredentialError> {
    let mut ordered = BTreeMap::new();
    for (k, v) in secrets {
        ordered.insert(k.clone(), v.clone());
    }
    let payload_json = serde_json::to_vec(&VaultPayload { secrets: ordered })
        .map_err(|e| CredentialError::VaultCorrupted(e.to_string()))?;

    let nonce_bytes = random_bytes::<12>();
    let cipher = ChaCha20Poly1305::new(Key::from_slice(key));
    let ciphertext = cipher
        .encrypt(
            Nonce::from_slice(&nonce_bytes),
            Payload {
                msg: &payload_json,
                aad: VAULT_AAD,
            },
        )
        .map_err(|e| CredentialError::VaultCorrupted(format!("aead encrypt failed: {e}")))?;

    Ok(VaultEnvelope {
        format_version: VAULT_FORMAT_VERSION,
        kdf_mode,
        salt_b64: B64.encode(salt),
        nonce_b64: B64.encode(nonce_bytes),
        ciphertext_b64: B64.encode(ciphertext),
    })
}

fn decrypt_envelope(
    envelope: &VaultEnvelope,
    key: &[u8; 32],
) -> Result<HashMap<String, String>, CredentialError> {
    if envelope.format_version != VAULT_FORMAT_VERSION {
        return Err(CredentialError::VaultCorrupted(format!(
            "unsupported vault format_version: {}",
            envelope.format_version
        )));
    }
    let nonce_bytes = B64
        .decode(envelope.nonce_b64.trim())
        .map_err(|e| CredentialError::VaultCorrupted(format!("invalid nonce_b64: {e}")))?;
    if nonce_bytes.len() != 12 {
        return Err(CredentialError::VaultCorrupted(format!(
            "invalid nonce length: expected 12, got {}",
            nonce_bytes.len()
        )));
    }
    let ciphertext = B64
        .decode(envelope.ciphertext_b64.trim())
        .map_err(|e| CredentialError::VaultCorrupted(format!("invalid ciphertext_b64: {e}")))?;

    let cipher = ChaCha20Poly1305::new(Key::from_slice(key));
    let plaintext = cipher
        .decrypt(
            Nonce::from_slice(&nonce_bytes),
            Payload {
                msg: &ciphertext,
                aad: VAULT_AAD,
            },
        )
        .map_err(|_| {
            if envelope.kdf_mode == VaultKdfMode::Argon2idPassphrase {
                CredentialError::InvalidPassphrase
            } else {
                CredentialError::VaultCorrupted(
                    "vault decryption failed (tampered file or key mismatch)".to_string(),
                )
            }
        })?;

    let payload: VaultPayload = serde_json::from_slice(&plaintext)
        .map_err(|e| CredentialError::VaultCorrupted(format!("invalid vault payload json: {e}")))?;
    Ok(payload.secrets.into_iter().collect())
}

fn write_atomic_json<T: Serialize>(path: &Path, value: &T) -> Result<(), CredentialError> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)?;
    }
    let json = serde_json::to_string_pretty(value)
        .map_err(|e| CredentialError::VaultCorrupted(e.to_string()))?;
    let file_name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("ai-secrets.vault");
    let tmp_path = path.with_file_name(format!(".{file_name}.{}.tmp", Uuid::new_v4()));
    {
        let mut f = fs::File::create(&tmp_path)?;
        f.write_all(json.as_bytes())?;
        f.sync_all()?;
    }
    if let Err(err) = fs::rename(&tmp_path, path) {
        if path.exists() {
            let bak_path = path.with_file_name(format!(".{file_name}.{}.bak", Uuid::new_v4()));
            if let Err(bak_err) = fs::rename(path, &bak_path) {
                let _ = fs::remove_file(&tmp_path);
                return Err(bak_err.into());
            }
            if let Err(replace_err) = fs::rename(&tmp_path, path) {
                let _ = fs::rename(&bak_path, path);
                let _ = fs::remove_file(&tmp_path);
                return Err(replace_err.into());
            }
            let _ = fs::remove_file(&bak_path);
        } else {
            let _ = fs::remove_file(&tmp_path);
            return Err(err.into());
        }
    }
    Ok(())
}

fn read_envelope(path: &Path) -> Result<VaultEnvelope, CredentialError> {
    let raw = fs::read_to_string(path)?;
    let env: VaultEnvelope = serde_json::from_str(&raw)
        .map_err(|e| CredentialError::VaultCorrupted(format!("invalid vault envelope: {e}")))?;
    if env.format_version != VAULT_FORMAT_VERSION {
        return Err(CredentialError::VaultCorrupted(format!(
            "unsupported vault format_version: {}",
            env.format_version
        )));
    }
    Ok(env)
}

fn decode_salt(salt_b64: &str) -> Result<[u8; 16], CredentialError> {
    let bytes = B64
        .decode(salt_b64.trim())
        .map_err(|e| CredentialError::VaultCorrupted(format!("invalid salt_b64: {e}")))?;
    if bytes.len() != 16 {
        return Err(CredentialError::VaultCorrupted(format!(
            "invalid salt length: expected 16, got {}",
            bytes.len()
        )));
    }
    let mut salt = [0u8; 16];
    salt.copy_from_slice(&bytes);
    Ok(salt)
}

impl EncryptedVaultCredentialStore {
    pub fn open_or_init(
        vault_path: PathBuf,
        master_backend: Arc<dyn MasterKeyBackend>,
        legacy_migrator: Option<Arc<dyn LegacyCredentialMigrator>>,
    ) -> Result<Self, CredentialError> {
        if vault_path.exists() {
            let env = read_envelope(&vault_path)?;
            let salt = decode_salt(&env.salt_b64)?;
            let state = match env.kdf_mode {
                VaultKdfMode::OsMasterKey => {
                    let key = master_backend.get_master_key()?.ok_or_else(|| {
                        CredentialError::VaultUnavailable(
                            "os master key missing from OS credential store".to_string(),
                        )
                    })?;
                    let secrets = decrypt_envelope(&env, &key)?;
                    VaultState {
                        kdf_mode: VaultKdfMode::OsMasterKey,
                        locked: false,
                        master_key: Some(key),
                        salt,
                        secrets,
                    }
                }
                VaultKdfMode::Argon2idPassphrase => VaultState {
                    kdf_mode: VaultKdfMode::Argon2idPassphrase,
                    locked: true,
                    master_key: None,
                    salt,
                    secrets: HashMap::new(),
                },
            };
            return Ok(Self {
                vault_path,
                master_backend,
                legacy_migrator,
                state: Arc::new(Mutex::new(state)),
            });
        }

        let key = match master_backend.get_master_key()? {
            Some(existing) => existing,
            None => {
                let generated = random_bytes::<32>();
                master_backend.set_master_key(&generated)?;
                generated
            }
        };
        let salt = random_bytes::<16>();
        let secrets = HashMap::new();
        let envelope = encrypt_payload(&key, VaultKdfMode::OsMasterKey, &salt, &secrets)?;
        write_atomic_json(&vault_path, &envelope)?;

        Ok(Self {
            vault_path,
            master_backend,
            legacy_migrator,
            state: Arc::new(Mutex::new(VaultState {
                kdf_mode: VaultKdfMode::OsMasterKey,
                locked: false,
                master_key: Some(key),
                salt,
                secrets,
            })),
        })
    }

    pub fn vault_path(&self) -> &Path {
        &self.vault_path
    }

    fn persist_locked(vault_path: &Path, guard: &VaultState) -> Result<(), CredentialError> {
        let key = guard
            .master_key
            .as_ref()
            .ok_or(CredentialError::VaultLocked)?;
        let envelope = encrypt_payload(key, guard.kdf_mode, &guard.salt, &guard.secrets)?;
        write_atomic_json(vault_path, &envelope)
    }
}

impl CredentialStore for EncryptedVaultCredentialStore {
    fn resolve_secret(&self, secret_ref: &SecretRef) -> Option<String> {
        if secret_ref.key_id.trim().is_empty() {
            return None;
        }
        let guard = self.state.lock().expect("vault state lock");
        if guard.locked {
            return None;
        }
        guard.secrets.get(&secret_ref.key_id).cloned()
    }

    fn all_secret_values(&self) -> Vec<String> {
        let guard = self.state.lock().expect("vault state lock");
        if guard.locked {
            return Vec::new();
        }
        guard.secrets.values().cloned().collect()
    }
}

impl ManagedCredentialStore for EncryptedVaultCredentialStore {
    fn store_secret(&self, key_id: &str, value: &str) -> Result<SecretRef, CredentialError> {
        if key_id.trim().is_empty() {
            return Err(CredentialError::EmptyKeyId);
        }
        if value.is_empty() {
            return Err(CredentialError::EmptySecretValue);
        }
        let mut guard = self.state.lock().expect("vault state lock");
        if guard.locked {
            return Err(CredentialError::VaultLocked);
        }
        let prev = guard.secrets.insert(key_id.to_string(), value.to_string());
        if let Err(err) = Self::persist_locked(&self.vault_path, &guard) {
            if let Some(old) = prev {
                guard.secrets.insert(key_id.to_string(), old);
            } else {
                guard.secrets.remove(key_id);
            }
            return Err(err);
        }
        Ok(SecretRef {
            key_id: key_id.to_string(),
        })
    }

    fn delete_secret(&self, secret_ref: &SecretRef) -> Result<(), CredentialError> {
        if secret_ref.key_id.trim().is_empty() {
            return Err(CredentialError::EmptyKeyId);
        }
        let mut guard = self.state.lock().expect("vault state lock");
        if guard.locked {
            return Err(CredentialError::VaultLocked);
        }
        if let Some(old) = guard.secrets.remove(&secret_ref.key_id)
            && let Err(err) = Self::persist_locked(&self.vault_path, &guard)
        {
            guard.secrets.insert(secret_ref.key_id.clone(), old);
            return Err(err);
        }
        Ok(())
    }

    fn list_known_key_ids(&self) -> Vec<String> {
        let guard = self.state.lock().expect("vault state lock");
        if guard.locked {
            return Vec::new();
        }
        let mut keys: Vec<String> = guard.secrets.keys().cloned().collect();
        keys.sort();
        keys
    }

    fn hydrate_known_key_ids(&self, key_ids: &[String]) {
        let _ = self.migrate_legacy_keys(key_ids);
    }

    fn vault_status(&self) -> VaultStatusMode {
        let guard = self.state.lock().expect("vault state lock");
        match (guard.kdf_mode, guard.locked) {
            (VaultKdfMode::OsMasterKey, false) => VaultStatusMode::OsMasterKey,
            (VaultKdfMode::Argon2idPassphrase, false) => VaultStatusMode::PassphraseUnlocked,
            (_, true) => VaultStatusMode::PassphraseLocked,
        }
    }

    fn unlock_with_passphrase(&self, passphrase: &str) -> Result<(), CredentialError> {
        let mut guard = self.state.lock().expect("vault state lock");
        if !guard.locked {
            return Ok(());
        }
        let env = read_envelope(&self.vault_path)?;
        let salt = decode_salt(&env.salt_b64)?;
        let key = derive_argon2id_key(passphrase, &salt)?;
        let secrets = decrypt_envelope(&env, &key)?;
        guard.kdf_mode = env.kdf_mode;
        guard.salt = salt;
        guard.master_key = Some(key);
        guard.secrets = secrets;
        guard.locked = false;
        Ok(())
    }

    fn set_passphrase(&self, passphrase: Option<&str>) -> Result<(), CredentialError> {
        let mut guard = self.state.lock().expect("vault state lock");
        if guard.locked {
            return Err(CredentialError::VaultLocked);
        }
        match passphrase {
            Some(pass) => {
                let new_salt = random_bytes::<16>();
                let new_key = derive_argon2id_key(pass, &new_salt)?;
                let envelope = encrypt_payload(
                    &new_key,
                    VaultKdfMode::Argon2idPassphrase,
                    &new_salt,
                    &guard.secrets,
                )?;
                write_atomic_json(&self.vault_path, &envelope)?;
                self.master_backend.delete_master_key()?;
                guard.kdf_mode = VaultKdfMode::Argon2idPassphrase;
                guard.salt = new_salt;
                guard.master_key = Some(new_key);
            }
            None => {
                let new_key = random_bytes::<32>();
                let new_salt = random_bytes::<16>();
                self.master_backend.set_master_key(&new_key)?;
                let envelope = encrypt_payload(
                    &new_key,
                    VaultKdfMode::OsMasterKey,
                    &new_salt,
                    &guard.secrets,
                )?;
                write_atomic_json(&self.vault_path, &envelope)?;
                guard.kdf_mode = VaultKdfMode::OsMasterKey;
                guard.salt = new_salt;
                guard.master_key = Some(new_key);
            }
        }
        Ok(())
    }

    fn migrate_legacy_keys(&self, key_ids: &[String]) -> Result<usize, CredentialError> {
        let Some(migrator) = &self.legacy_migrator else {
            return Ok(0);
        };
        let mut guard = self.state.lock().expect("vault state lock");
        if guard.locked {
            return Err(CredentialError::VaultLocked);
        }
        let mut migrated_keys = Vec::new();
        let mut already_present_keys = Vec::new();
        for key_id in key_ids {
            if key_id.trim().is_empty() || key_id == VAULT_MASTER_KEY_USER {
                continue;
            }
            if guard.secrets.contains_key(key_id) {
                already_present_keys.push(key_id.clone());
                continue;
            }
            if let Some(val) = migrator.get_legacy_secret(key_id)? {
                guard.secrets.insert(key_id.clone(), val);
                migrated_keys.push(key_id.clone());
            }
        }

        if !migrated_keys.is_empty() {
            Self::persist_locked(&self.vault_path, &guard)?;
        }
        for key_id in migrated_keys.iter().chain(already_present_keys.iter()) {
            let _ = migrator.delete_legacy_secret(key_id);
        }
        Ok(migrated_keys.len())
    }
}

/// OS 資格情報ストアが利用できない場合に平文フォールバックを拒否するスタブ。
#[derive(Clone, Debug)]
pub struct UnavailableVaultCredentialStore {
    reason: String,
}

impl UnavailableVaultCredentialStore {
    pub fn new(reason: impl Into<String>) -> Self {
        Self {
            reason: reason.into(),
        }
    }
}

impl CredentialStore for UnavailableVaultCredentialStore {
    fn resolve_secret(&self, _secret_ref: &SecretRef) -> Option<String> {
        None
    }

    fn all_secret_values(&self) -> Vec<String> {
        Vec::new()
    }
}

impl ManagedCredentialStore for UnavailableVaultCredentialStore {
    fn store_secret(&self, _key_id: &str, _value: &str) -> Result<SecretRef, CredentialError> {
        Err(CredentialError::VaultUnavailable(self.reason.clone()))
    }

    fn delete_secret(&self, _secret_ref: &SecretRef) -> Result<(), CredentialError> {
        Err(CredentialError::VaultUnavailable(self.reason.clone()))
    }

    fn list_known_key_ids(&self) -> Vec<String> {
        Vec::new()
    }

    fn hydrate_known_key_ids(&self, _key_ids: &[String]) {}

    fn vault_status(&self) -> VaultStatusMode {
        VaultStatusMode::Unavailable
    }

    fn unlock_with_passphrase(&self, _passphrase: &str) -> Result<(), CredentialError> {
        Err(CredentialError::VaultUnavailable(self.reason.clone()))
    }

    fn set_passphrase(&self, _passphrase: Option<&str>) -> Result<(), CredentialError> {
        Err(CredentialError::VaultUnavailable(self.reason.clone()))
    }
}
