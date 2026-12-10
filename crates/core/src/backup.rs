//! Encrypted backups: one `.ecbackup` file holding the whole workspace (the encrypted database
//! and the key that opens it) plus every channel key from the secret store, sealed with a
//! backup password the seller chooses (Argon2id → XChaCha20-Poly1305).
//!
//! File layout:
//! ```text
//! ECOMBITES-OMS-BACKUP\n
//! {"version":1,"created_at":...,"app_version":...,"kdf":{...},"salt":"hex","nonce":"hex"}\n
//! <ciphertext>
//! ```
//! The first two lines are readable without the password (to show what the file is) and are
//! authenticated as associated data, so they can't be altered. The ciphertext holds a JSON
//! line (master key, secrets) followed by the database bytes.
//!
//! Without the backup password the file reveals nothing but its creation date and app version.

use std::path::Path;

use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

use crate::credentials::CredentialKind;
use crate::crypto::{self, CryptoError, KdfParams, MasterKey};
use crate::workspace::{SecretBackend, Workspace, WorkspaceError, MIN_PASSWORD_CHARS};

const MAGIC: &[u8] = b"ECOMBITES-OMS-BACKUP\n";
pub const VERSION: u32 = 1;
pub const EXTENSION: &str = "ecbackup";

#[derive(Debug, thiserror::Error)]
pub enum BackupError {
    #[error("This isn't an ecombites OMS backup file.")]
    NotABackup,
    #[error("This backup was made by a newer version of ecombites OMS. Update the app first.")]
    TooNew,
    #[error("That backup password is not correct (or the file is damaged).")]
    WrongPassword,
    #[error("The backup password must be at least {MIN_PASSWORD_CHARS} characters.")]
    WeakPassword,
    #[error(transparent)]
    Workspace(#[from] WorkspaceError),
    #[error("Could not read or write the backup file: {0}")]
    Io(#[from] std::io::Error),
    #[error("encryption failed: {0}")]
    Crypto(#[from] CryptoError),
}

/// Shown before asking for the password.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct BackupInfo {
    pub version: u32,
    pub created_at: String,
    pub app_version: String,
}

#[derive(Serialize, Deserialize)]
struct Header {
    #[serde(flatten)]
    info: BackupInfo,
    kdf: KdfParams,
    salt: String,
    nonce: String,
}

/// One saved credential, in plain text only inside the encrypted payload and in memory.
pub struct BackupSecret {
    pub profile_id: String,
    pub kind: CredentialKind,
    pub value: Zeroizing<String>,
}

#[derive(Serialize, Deserialize)]
struct WireSecret {
    profile_id: String,
    kind: CredentialKind,
    value: String,
}

#[derive(Serialize, Deserialize)]
struct Inner {
    master_key: String,
    secrets: Vec<WireSecret>,
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn unhex(s: &str) -> Option<Vec<u8>> {
    if s.len() % 2 != 0 {
        return None;
    }
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(s.get(i..i + 2)?, 16).ok())
        .collect()
}

/// Build the backup file's bytes.
pub fn seal(
    ws: &Workspace,
    secrets: &[BackupSecret],
    password: &str,
    kdf: KdfParams,
) -> Result<Vec<u8>, BackupError> {
    if password.chars().count() < MIN_PASSWORD_CHARS {
        return Err(BackupError::WeakPassword);
    }
    let (db, master) = ws.backup_parts()?;
    let inner = Inner {
        master_key: hex(master.expose_bytes().as_ref()),
        secrets: secrets
            .iter()
            .map(|s| WireSecret {
                profile_id: s.profile_id.clone(),
                kind: s.kind,
                value: s.value.to_string(),
            })
            .collect(),
    };
    let mut plain = Zeroizing::new(serde_json::to_vec(&inner).expect("plain data serialises"));
    drop(inner);
    plain.push(b'\n');
    plain.extend_from_slice(&db);

    let salt: [u8; 16] = crypto::random_bytes()?;
    let key = crypto::derive(password, &salt, kdf)?;
    // The nonce is part of the authenticated header, so pick it first.
    let nonce: [u8; 24] = crypto::random_bytes()?;
    let header = Header {
        info: BackupInfo {
            version: VERSION,
            created_at: chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
            app_version: env!("CARGO_PKG_VERSION").to_string(),
        },
        kdf,
        salt: hex(&salt),
        nonce: hex(&nonce),
    };
    let mut out = MAGIC.to_vec();
    out.extend_from_slice(&serde_json::to_vec(&header).expect("header serialises"));
    out.push(b'\n');
    let ct = crypto::seal_with_nonce(&key, &out, &nonce, &plain)?;
    out.extend_from_slice(&ct);
    Ok(out)
}

fn split(bytes: &[u8]) -> Result<(Header, &[u8], &[u8]), BackupError> {
    let rest = bytes.strip_prefix(MAGIC).ok_or(BackupError::NotABackup)?;
    let nl = rest
        .iter()
        .position(|b| *b == b'\n')
        .ok_or(BackupError::NotABackup)?;
    let header: Header =
        serde_json::from_slice(&rest[..nl]).map_err(|_| BackupError::NotABackup)?;
    if header.info.version > VERSION {
        return Err(BackupError::TooNew);
    }
    let aad_len = MAGIC.len() + nl + 1;
    Ok((header, &bytes[..aad_len], &bytes[aad_len..]))
}

/// What the file is, without the password.
pub fn info(bytes: &[u8]) -> Result<BackupInfo, BackupError> {
    Ok(split(bytes)?.0.info)
}

/// Decrypted backup, ready to become a workspace.
pub struct Opened {
    pub info: BackupInfo,
    master: MasterKey,
    db: Zeroizing<Vec<u8>>,
    pub secrets: Vec<BackupSecret>,
}

pub fn open(bytes: &[u8], password: &str) -> Result<Opened, BackupError> {
    let (header, aad, ct) = split(bytes)?;
    let salt = unhex(&header.salt).ok_or(BackupError::NotABackup)?;
    let nonce = unhex(&header.nonce).ok_or(BackupError::NotABackup)?;
    let key = crypto::derive(password, &salt, header.kdf)?;
    let plain = crypto::open(&key, aad, &nonce, ct).map_err(|_| BackupError::WrongPassword)?;
    let nl = plain
        .iter()
        .position(|b| *b == b'\n')
        .ok_or(BackupError::NotABackup)?;
    let inner: Inner = serde_json::from_slice(&plain[..nl]).map_err(|_| BackupError::NotABackup)?;
    let master = unhex(&inner.master_key)
        .as_deref()
        .and_then(MasterKey::from_bytes)
        .ok_or(BackupError::NotABackup)?;
    let secrets = inner
        .secrets
        .into_iter()
        .map(|s| BackupSecret {
            profile_id: s.profile_id,
            kind: s.kind,
            value: Zeroizing::new(s.value),
        })
        .collect();
    Ok(Opened {
        info: header.info,
        master,
        db: Zeroizing::new(plain[nl + 1..].to_vec()),
        secrets,
    })
}

impl Opened {
    /// Write the backup out as a new workspace in `dir` (which must not exist yet), locked by
    /// `app_password`. The caller then puts `secrets` into the new workspace's secret store.
    pub fn into_workspace(
        self,
        dir: &Path,
        app_password: &str,
        backend: SecretBackend,
        kdf: KdfParams,
    ) -> Result<(Workspace, Vec<BackupSecret>), BackupError> {
        let ws =
            Workspace::create_from_backup(dir, app_password, backend, kdf, self.master, &self.db)?;
        Ok((ws, self.secrets))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::channels::Fulfilment;
    use crate::profiles::{self, ProfileInput};
    use crate::workspace::testing::{new_workspace, temp_dir};

    const SECRET: &str = "Atzr|DUMMYbackupRefreshToken";

    #[test]
    fn roundtrip_wrong_password_and_tamper() {
        let ws = new_workspace("bk");
        let pid = profiles::save(
            &ws.conn,
            None,
            &ProfileInput::new("Main", "amazon.in", Fulfilment::Channel),
        )
        .unwrap();
        let secrets = vec![BackupSecret {
            profile_id: pid.clone(),
            kind: CredentialKind::RefreshToken,
            value: Zeroizing::new(SECRET.into()),
        }];
        assert!(matches!(
            seal(&ws, &secrets, "short", KdfParams::TEST),
            Err(BackupError::WeakPassword)
        ));
        let file = seal(&ws, &secrets, "backup-pass-1", KdfParams::TEST).unwrap();

        // Nothing readable inside.
        for needle in [SECRET.as_bytes(), b"DUMMYbackup", b"Main", b"SQLite format"] {
            assert!(
                !file.windows(needle.len()).any(|w| w == needle),
                "{:?} visible",
                String::from_utf8_lossy(needle)
            );
        }
        assert_eq!(info(&file).unwrap().version, 1);
        assert!(matches!(info(b"hello"), Err(BackupError::NotABackup)));
        assert!(matches!(
            open(&file, "wrong-password"),
            Err(BackupError::WrongPassword)
        ));

        // Changing the readable header breaks authentication.
        let mut tampered = file.clone();
        let i = MAGIC.len() + 5;
        tampered[i] ^= 1;
        assert!(open(&tampered, "backup-pass-1").is_err());
        let mut tampered = file.clone();
        let last = tampered.len() - 1;
        tampered[last] ^= 1;
        assert!(matches!(
            open(&tampered, "backup-pass-1"),
            Err(BackupError::WrongPassword)
        ));

        // Restore into a fresh folder with a different app password.
        let opened = open(&file, "backup-pass-1").unwrap();
        let dir = temp_dir("bk-restore").join("workspace");
        let (restored, secrets) = opened
            .into_workspace(
                &dir,
                "new-app-password",
                SecretBackend::VaultFile,
                KdfParams::TEST,
            )
            .unwrap();
        assert_ne!(
            restored.id(),
            ws.id(),
            "a restored workspace gets its own id"
        );
        assert_eq!(profiles::get(&restored.conn, &pid).unwrap().name, "Main");
        assert_eq!(secrets.len(), 1);
        assert_eq!(secrets[0].value.as_str(), SECRET);
        drop(restored);
        assert!(Workspace::open(&dir, "new-app-password").is_ok());
        assert!(
            Workspace::open(&dir, "password-1").is_err(),
            "the old app password does not open it"
        );
    }
}
