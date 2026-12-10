//! Where seller credentials live.
//!
//! - [`KeyringStore`]: the operating system's secure store (Windows Credential Manager, macOS
//!   Keychain, Linux Secret Service) via the `keyring` crate. The default when available.
//! - [`FileVault`]: `credentials.vault` in the data folder, each entry sealed with
//!   XChaCha20-Poly1305 under a key derived from the app password (Argon2id → master key →
//!   HKDF). For Linux machines without a Secret Service, and for portable use.
//! - [`MemoryStore`]: tests only.
//!
//! Every value read or written is registered with the log redactor. Values are handed around
//! as `SecretString`, which never prints itself.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine as _;
use ecombites_oms_core::credentials::CredentialKind;
use ecombites_oms_core::crypto;
use ecombites_oms_core::logging::register_secret;
use secrecy::{ExposeSecret, SecretString};
use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

/// Keychain service name; matches the app identifier.
pub const SERVICE: &str = "com.ecombites.oms";
pub const VAULT_FILE: &str = "credentials.vault";
pub const VAULT_KEY_PURPOSE: &str = "credential-vault-v1";

#[derive(Debug, thiserror::Error)]
pub enum VaultError {
    #[error("the system keychain is not available: {0}")]
    KeyringUnavailable(String),
    #[error("the system keychain refused the request: {0}")]
    Keyring(String),
    #[error("the credential vault file is damaged or belongs to another data folder")]
    Damaged,
    #[error("could not read or write the credential vault: {0}")]
    Io(#[from] std::io::Error),
}

/// A place to keep secrets, addressed by (profile id, credential kind).
pub trait SecretStore: Send + Sync {
    fn put(
        &self,
        profile_id: &str,
        kind: CredentialKind,
        value: &SecretString,
    ) -> Result<(), VaultError>;
    fn get(
        &self,
        profile_id: &str,
        kind: CredentialKind,
    ) -> Result<Option<SecretString>, VaultError>;
    fn delete(&self, profile_id: &str, kind: CredentialKind) -> Result<(), VaultError>;
    /// Plain-language description for the UI, e.g. "macOS Keychain".
    fn describe(&self) -> &'static str;

    fn delete_all(&self, profile_id: &str) -> Result<(), VaultError> {
        for k in CredentialKind::ALL {
            self.delete(profile_id, k)?;
        }
        Ok(())
    }
}

fn entry_name(workspace_id: &str, profile_id: &str, kind: CredentialKind) -> String {
    format!("{workspace_id}/{profile_id}/{}", kind.as_str())
}

// ---------------------------------------------------------------- OS keychain

pub struct KeyringStore {
    workspace_id: String,
}

pub fn os_store_name() -> &'static str {
    if cfg!(target_os = "macos") {
        "macOS Keychain"
    } else if cfg!(windows) {
        "Windows Credential Manager"
    } else {
        "the system keyring (Secret Service)"
    }
}

impl KeyringStore {
    pub fn new(workspace_id: &str) -> Self {
        Self {
            workspace_id: workspace_id.to_string(),
        }
    }

    /// True if the OS store works on this machine: writes, reads back and deletes a test entry.
    pub fn probe() -> bool {
        let run = || -> Result<bool, keyring::Error> {
            let e = keyring::Entry::new(SERVICE, "probe/ecombites-oms")?;
            e.set_password("probe-value")?;
            let ok = e.get_password()? == "probe-value";
            e.delete_credential()?;
            Ok(ok)
        };
        match run() {
            Ok(ok) => ok,
            Err(e) => {
                tracing::info!(
                    "system keychain not usable, will use the encrypted vault file: {e}"
                );
                false
            }
        }
    }

    fn entry(&self, profile_id: &str, kind: CredentialKind) -> Result<keyring::Entry, VaultError> {
        keyring::Entry::new(SERVICE, &entry_name(&self.workspace_id, profile_id, kind))
            .map_err(|e| VaultError::KeyringUnavailable(e.to_string()))
    }
}

impl SecretStore for KeyringStore {
    fn put(
        &self,
        profile_id: &str,
        kind: CredentialKind,
        value: &SecretString,
    ) -> Result<(), VaultError> {
        register_secret(value.expose_secret());
        self.entry(profile_id, kind)?
            .set_password(value.expose_secret())
            .map_err(|e| VaultError::Keyring(e.to_string()))
    }

    fn get(
        &self,
        profile_id: &str,
        kind: CredentialKind,
    ) -> Result<Option<SecretString>, VaultError> {
        match self.entry(profile_id, kind)?.get_password() {
            Ok(v) => {
                register_secret(&v);
                Ok(Some(SecretString::from(v)))
            }
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(e) => Err(VaultError::Keyring(e.to_string())),
        }
    }

    fn delete(&self, profile_id: &str, kind: CredentialKind) -> Result<(), VaultError> {
        match self.entry(profile_id, kind)?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(e) => Err(VaultError::Keyring(e.to_string())),
        }
    }

    fn describe(&self) -> &'static str {
        os_store_name()
    }
}

// ---------------------------------------------------------------- encrypted vault file

#[derive(Serialize, Deserialize, Default)]
struct VaultDoc {
    version: u32,
    workspace_id: String,
    /// entry name → sealed value
    entries: BTreeMap<String, Sealed>,
}

#[derive(Serialize, Deserialize, Clone)]
struct Sealed {
    nonce: String,
    ct: String,
}

pub struct FileVault {
    path: PathBuf,
    workspace_id: String,
    key: Zeroizing<[u8; 32]>,
    lock: Mutex<()>,
}

impl FileVault {
    /// `key` must be `workspace.subkey(VAULT_KEY_PURPOSE)`.
    pub fn new(dir: &Path, workspace_id: &str, key: Zeroizing<[u8; 32]>) -> Self {
        Self {
            path: dir.join(VAULT_FILE),
            workspace_id: workspace_id.to_string(),
            key,
            lock: Mutex::new(()),
        }
    }

    fn load(&self) -> Result<VaultDoc, VaultError> {
        match std::fs::read(&self.path) {
            Ok(b) => {
                let doc: VaultDoc = serde_json::from_slice(&b).map_err(|_| VaultError::Damaged)?;
                if doc.workspace_id != self.workspace_id {
                    return Err(VaultError::Damaged);
                }
                Ok(doc)
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(VaultDoc {
                version: 1,
                workspace_id: self.workspace_id.clone(),
                entries: BTreeMap::new(),
            }),
            Err(e) => Err(e.into()),
        }
    }

    fn save(&self, doc: &VaultDoc) -> Result<(), VaultError> {
        let tmp = self.path.with_extension("vault.tmp");
        std::fs::write(
            &tmp,
            serde_json::to_vec_pretty(doc).map_err(|_| VaultError::Damaged)?,
        )?;
        std::fs::rename(tmp, &self.path)?;
        Ok(())
    }
}

impl SecretStore for FileVault {
    fn put(
        &self,
        profile_id: &str,
        kind: CredentialKind,
        value: &SecretString,
    ) -> Result<(), VaultError> {
        register_secret(value.expose_secret());
        let _g = self.lock.lock().unwrap_or_else(|e| e.into_inner());
        let mut doc = self.load()?;
        let name = entry_name(&self.workspace_id, profile_id, kind);
        let (nonce, ct) =
            crypto::seal(&self.key, name.as_bytes(), value.expose_secret().as_bytes())
                .map_err(|_| VaultError::Damaged)?;
        doc.entries.insert(
            name,
            Sealed {
                nonce: B64.encode(&nonce),
                ct: B64.encode(&ct),
            },
        );
        self.save(&doc)
    }

    fn get(
        &self,
        profile_id: &str,
        kind: CredentialKind,
    ) -> Result<Option<SecretString>, VaultError> {
        let _g = self.lock.lock().unwrap_or_else(|e| e.into_inner());
        let doc = self.load()?;
        let name = entry_name(&self.workspace_id, profile_id, kind);
        let Some(s) = doc.entries.get(&name) else {
            return Ok(None);
        };
        let nonce = B64.decode(&s.nonce).map_err(|_| VaultError::Damaged)?;
        let ct = B64.decode(&s.ct).map_err(|_| VaultError::Damaged)?;
        let plain = crypto::open(&self.key, name.as_bytes(), &nonce, &ct)
            .map_err(|_| VaultError::Damaged)?;
        let text = std::str::from_utf8(&plain).map_err(|_| VaultError::Damaged)?;
        register_secret(text);
        Ok(Some(SecretString::from(text.to_string())))
    }

    fn delete(&self, profile_id: &str, kind: CredentialKind) -> Result<(), VaultError> {
        let _g = self.lock.lock().unwrap_or_else(|e| e.into_inner());
        let mut doc = self.load()?;
        if doc
            .entries
            .remove(&entry_name(&self.workspace_id, profile_id, kind))
            .is_some()
        {
            self.save(&doc)?;
        }
        Ok(())
    }

    fn describe(&self) -> &'static str {
        "the encrypted credential vault in the data folder"
    }
}

// ---------------------------------------------------------------- memory (tests)

#[derive(Default)]
pub struct MemoryStore(Mutex<BTreeMap<String, SecretString>>);

impl SecretStore for MemoryStore {
    fn put(
        &self,
        profile_id: &str,
        kind: CredentialKind,
        value: &SecretString,
    ) -> Result<(), VaultError> {
        register_secret(value.expose_secret());
        self.0
            .lock()
            .unwrap()
            .insert(entry_name("mem", profile_id, kind), value.clone());
        Ok(())
    }
    fn get(
        &self,
        profile_id: &str,
        kind: CredentialKind,
    ) -> Result<Option<SecretString>, VaultError> {
        Ok(self
            .0
            .lock()
            .unwrap()
            .get(&entry_name("mem", profile_id, kind))
            .cloned())
    }
    fn delete(&self, profile_id: &str, kind: CredentialKind) -> Result<(), VaultError> {
        self.0
            .lock()
            .unwrap()
            .remove(&entry_name("mem", profile_id, kind));
        Ok(())
    }
    fn describe(&self) -> &'static str {
        "memory (test only)"
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ecombites_oms_core::workspace::testing::new_workspace;

    const DUMMY: &str = "amzn1.oa2-cs.v1.DUMMYdummyDUMMYdummy";

    #[test]
    fn file_vault_roundtrip_encrypted_on_disk() {
        let ws = new_workspace("vault");
        let v = FileVault::new(ws.dir(), ws.id(), ws.subkey(VAULT_KEY_PURPOSE));
        let k = CredentialKind::LwaClientSecret;
        assert!(v.get("p1", k).unwrap().is_none());
        v.put("p1", k, &SecretString::from(DUMMY.to_string()))
            .unwrap();
        assert_eq!(v.get("p1", k).unwrap().unwrap().expose_secret(), DUMMY);
        assert!(v.get("p2", k).unwrap().is_none());

        let raw = std::fs::read_to_string(ws.dir().join(VAULT_FILE)).unwrap();
        assert!(
            !raw.contains("DUMMYdummy"),
            "vault file must not contain the plain secret"
        );

        // replace, then delete
        v.put(
            "p1",
            k,
            &SecretString::from("amzn1.oa2-cs.v1.second".to_string()),
        )
        .unwrap();
        assert_eq!(
            v.get("p1", k).unwrap().unwrap().expose_secret(),
            "amzn1.oa2-cs.v1.second"
        );
        v.delete_all("p1").unwrap();
        assert!(v.get("p1", k).unwrap().is_none());
    }

    #[test]
    fn file_vault_rejects_other_key_and_swapped_entries() {
        let ws = new_workspace("vault2");
        let v = FileVault::new(ws.dir(), ws.id(), ws.subkey(VAULT_KEY_PURPOSE));
        v.put(
            "p1",
            CredentialKind::RefreshToken,
            &SecretString::from("Atzr|token-one".to_string()),
        )
        .unwrap();

        // Different key (e.g. a vault copied next to another workspace's database).
        let other = new_workspace("vault3");
        let wrong = FileVault::new(ws.dir(), ws.id(), other.subkey(VAULT_KEY_PURPOSE));
        assert!(matches!(
            wrong.get("p1", CredentialKind::RefreshToken),
            Err(VaultError::Damaged)
        ));

        // An entry moved to another name fails authentication (name is the AAD).
        let path = ws.dir().join(VAULT_FILE);
        let raw = std::fs::read_to_string(&path).unwrap();
        std::fs::write(&path, raw.replace("/p1/refresh_token", "/p2/refresh_token")).unwrap();
        assert!(matches!(
            v.get("p2", CredentialKind::RefreshToken),
            Err(VaultError::Damaged)
        ));
    }

    #[test]
    fn secret_debug_is_redacted() {
        let s = SecretString::from(DUMMY.to_string());
        assert!(!format!("{s:?}").contains("DUMMY"));
    }
}
