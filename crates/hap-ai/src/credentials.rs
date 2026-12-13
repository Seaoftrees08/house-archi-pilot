use std::fmt;
use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::{CredentialStore, InMemoryCredentialStore, SecretRef};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VaultStatusMode {
    OsMasterKey,
    PassphraseUnlocked,
    PassphraseLocked,
    Unavailable,
}

#[derive(Debug, Error)]
pub enum CredentialError {
    #[error("credential key_id must not be empty")]
    EmptyKeyId,

    #[error("credential secret value must not be empty")]
    EmptySecretValue,

    #[error("os keyring error: {0}")]
    Keyring(String),

    #[error("secret vault is locked; passphrase required")]
    VaultLocked,

    #[error("secret vault unavailable: {0}")]
    VaultUnavailable(String),

    #[error("secret vault corrupted or tampered: {0}")]
    VaultCorrupted(String),

    #[error("invalid vault passphrase")]
    InvalidPassphrase,

    #[error("vault io error: {0}")]
    Io(#[from] std::io::Error),
}

/// 登録・削除・一覧復元まで含む管理可能な資格情報ストアトレイト。
pub trait ManagedCredentialStore: CredentialStore + Send + Sync {
    fn store_secret(&self, key_id: &str, value: &str) -> Result<SecretRef, CredentialError>;
    fn delete_secret(&self, secret_ref: &SecretRef) -> Result<(), CredentialError>;
    fn list_known_key_ids(&self) -> Vec<String>;
    fn hydrate_known_key_ids(&self, key_ids: &[String]);

    fn vault_status(&self) -> VaultStatusMode {
        VaultStatusMode::OsMasterKey
    }

    fn is_vault_locked(&self) -> bool {
        matches!(self.vault_status(), VaultStatusMode::PassphraseLocked)
    }

    fn unlock_with_passphrase(&self, _passphrase: &str) -> Result<(), CredentialError> {
        Ok(())
    }

    fn set_passphrase(&self, _passphrase: Option<&str>) -> Result<(), CredentialError> {
        Err(CredentialError::VaultUnavailable(
            "passphrase protection is not supported by this credential store".to_string(),
        ))
    }

    fn migrate_legacy_keys(&self, _key_ids: &[String]) -> Result<usize, CredentialError> {
        Ok(0)
    }
}

impl ManagedCredentialStore for InMemoryCredentialStore {
    fn store_secret(&self, key_id: &str, value: &str) -> Result<SecretRef, CredentialError> {
        if key_id.trim().is_empty() {
            return Err(CredentialError::EmptyKeyId);
        }
        if value.is_empty() {
            return Err(CredentialError::EmptySecretValue);
        }
        Ok(self.insert(key_id, value))
    }

    fn delete_secret(&self, secret_ref: &SecretRef) -> Result<(), CredentialError> {
        if secret_ref.key_id.trim().is_empty() {
            return Err(CredentialError::EmptyKeyId);
        }
        self.remove(&secret_ref.key_id);
        Ok(())
    }

    fn list_known_key_ids(&self) -> Vec<String> {
        self.keys()
    }

    fn hydrate_known_key_ids(&self, key_ids: &[String]) {
        // メモリ内ストアでは既存エントリと一致するもののみ保持（存在しないキーは無視）
        let existing = self.keys();
        let _ = (existing, key_ids);
    }
}

/// OS 資格情報ストア（Windows Credential Manager / macOS Keychain / Linux Secret Service）実装。
#[derive(Clone)]
pub struct OsKeyringCredentialStore {
    service_name: String,
    known_key_ids: Arc<Mutex<Vec<String>>>,
}

impl fmt::Debug for OsKeyringCredentialStore {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let keys = self
            .known_key_ids
            .lock()
            .expect("os keyring known_key_ids lock")
            .clone();
        f.debug_struct("OsKeyringCredentialStore")
            .field("service_name", &self.service_name)
            .field("key_ids", &keys)
            .field("values", &"[REDACTED]")
            .finish()
    }
}

impl OsKeyringCredentialStore {
    pub fn new(service_name: impl Into<String>) -> Self {
        Self {
            service_name: service_name.into(),
            known_key_ids: Arc::new(Mutex::new(Vec::new())),
        }
    }

    fn entry(&self, key_id: &str) -> Result<keyring::Entry, CredentialError> {
        keyring::Entry::new(&self.service_name, key_id)
            .map_err(|e| CredentialError::Keyring(e.to_string()))
    }

    fn record_known_key(&self, key_id: &str) {
        let mut guard = self
            .known_key_ids
            .lock()
            .expect("os keyring known_key_ids lock");
        if !guard.iter().any(|k| k == key_id) {
            guard.push(key_id.to_string());
        }
    }

    fn remove_known_key(&self, key_id: &str) {
        let mut guard = self
            .known_key_ids
            .lock()
            .expect("os keyring known_key_ids lock");
        guard.retain(|k| k != key_id);
    }
}

impl CredentialStore for OsKeyringCredentialStore {
    fn resolve_secret(&self, secret_ref: &SecretRef) -> Option<String> {
        if secret_ref.key_id.trim().is_empty() {
            return None;
        }
        let entry = self.entry(&secret_ref.key_id).ok()?;
        match entry.get_password() {
            Ok(val) if !val.is_empty() => Some(val),
            _ => None,
        }
    }

    fn all_secret_values(&self) -> Vec<String> {
        let keys = self.list_known_key_ids();
        let mut out = Vec::new();
        for key_id in keys {
            if let Some(val) = self.resolve_secret(&SecretRef { key_id }) {
                out.push(val);
            }
        }
        out
    }
}

impl ManagedCredentialStore for OsKeyringCredentialStore {
    fn store_secret(&self, key_id: &str, value: &str) -> Result<SecretRef, CredentialError> {
        if key_id.trim().is_empty() {
            return Err(CredentialError::EmptyKeyId);
        }
        if value.is_empty() {
            return Err(CredentialError::EmptySecretValue);
        }
        let entry = self.entry(key_id)?;
        entry
            .set_password(value)
            .map_err(|e| CredentialError::Keyring(e.to_string()))?;
        self.record_known_key(key_id);
        Ok(SecretRef {
            key_id: key_id.to_string(),
        })
    }

    fn delete_secret(&self, secret_ref: &SecretRef) -> Result<(), CredentialError> {
        if secret_ref.key_id.trim().is_empty() {
            return Err(CredentialError::EmptyKeyId);
        }
        let entry = self.entry(&secret_ref.key_id)?;
        match entry.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => {
                self.remove_known_key(&secret_ref.key_id);
                Ok(())
            }
            Err(e) => Err(CredentialError::Keyring(e.to_string())),
        }
    }

    fn list_known_key_ids(&self) -> Vec<String> {
        self.known_key_ids
            .lock()
            .expect("os keyring known_key_ids lock")
            .clone()
    }

    fn hydrate_known_key_ids(&self, key_ids: &[String]) {
        let existing = self.list_known_key_ids();
        let hydrated = merge_and_filter_key_ids(self, &existing, key_ids);
        let mut guard = self
            .known_key_ids
            .lock()
            .expect("os keyring known_key_ids lock");
        *guard = hydrated;
    }
}

/// 既存の `known_key_ids` と候補 `key_ids` をマージし、ストア内に実在するキーのみを返す。
pub fn merge_and_filter_key_ids(
    store: &dyn CredentialStore,
    existing_keys: &[String],
    candidate_keys: &[String],
) -> Vec<String> {
    let mut merged = Vec::with_capacity(existing_keys.len() + candidate_keys.len());
    for k in existing_keys.iter().chain(candidate_keys.iter()) {
        if !k.trim().is_empty() && !merged.iter().any(|x| x == k) {
            merged.push(k.clone());
        }
    }
    filter_existing_key_ids(store, &merged)
}

/// 任意の `CredentialStore` へ非機密のキー一覧を復元する際の共通ヘルパ（テストでも使用）。
pub fn filter_existing_key_ids(store: &dyn CredentialStore, candidates: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    for k in candidates {
        if k.trim().is_empty() || out.iter().any(|x| x == k) {
            continue;
        }
        if store
            .resolve_secret(&SecretRef { key_id: k.clone() })
            .is_some()
        {
            out.push(k.clone());
        }
    }
    out
}
