//! The workspace is the app's data folder: `header.json` (key slots, settings readable before
//! unlocking) and the SQLCipher database `oms.db`. One app password unlocks everything in it.
//! Copying the folder to another machine gives nothing readable without the password.

use std::path::{Path, PathBuf};

use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

use crate::crypto::{CryptoError, KdfParams, KeySlots, MasterKey};
use crate::storage::{self, StorageError};

pub const FORMAT_VERSION: u32 = 1;
pub const MIN_PASSWORD_CHARS: usize = 8;
const HEADER: &str = "header.json";
const DB: &str = "oms.db";

#[derive(Debug, thiserror::Error)]
pub enum WorkspaceError {
    #[error("the app password must be at least {MIN_PASSWORD_CHARS} characters")]
    WeakPassword,
    #[error("the data folder is already set up")]
    Exists,
    #[error("the data folder has not been set up yet")]
    NotSetUp,
    #[error(
        "the data was created by a newer version of ecombites OMS (format {0}); update the app"
    )]
    FormatTooNew(u32),
    #[error(transparent)]
    Crypto(#[from] CryptoError),
    #[error(transparent)]
    Storage(#[from] StorageError),
    #[error("could not read or write the data folder: {0}")]
    Io(#[from] std::io::Error),
    #[error("the data folder's header file is damaged: {0}")]
    Header(#[from] serde_json::Error),
    #[error("database error: {0}")]
    Db(#[from] rusqlite::Error),
}

/// Where credential secrets are kept for this workspace.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SecretBackend {
    /// Windows Credential Manager, macOS Keychain or Linux Secret Service.
    OsKeyring,
    /// `credentials.vault` in the data folder, encrypted with a key derived from the app password.
    VaultFile,
}

#[derive(Serialize, Deserialize)]
struct Header {
    format_version: u32,
    workspace_id: String,
    secret_backend: SecretBackend,
    slots: KeySlots,
}

pub struct Workspace {
    dir: PathBuf,
    header: Header,
    master: MasterKey,
    pub conn: Connection,
}

impl std::fmt::Debug for Workspace {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Workspace")
            .field("dir", &self.dir)
            .field("workspace_id", &self.header.workspace_id)
            .finish_non_exhaustive()
    }
}

/// Facts readable without the password (to decide which screen to show).
#[derive(Debug, Clone, Serialize)]
pub struct WorkspaceInfo {
    pub workspace_id: String,
    pub secret_backend: SecretBackend,
}

fn check_password(p: &str) -> Result<(), WorkspaceError> {
    if p.chars().count() < MIN_PASSWORD_CHARS {
        return Err(WorkspaceError::WeakPassword);
    }
    Ok(())
}

impl Workspace {
    pub fn exists(dir: &Path) -> bool {
        dir.join(HEADER).is_file()
    }

    pub fn peek(dir: &Path) -> Option<WorkspaceInfo> {
        let h: Header = serde_json::from_slice(&std::fs::read(dir.join(HEADER)).ok()?).ok()?;
        Some(WorkspaceInfo {
            workspace_id: h.workspace_id,
            secret_backend: h.secret_backend,
        })
    }

    pub fn create(
        dir: &Path,
        password: &str,
        backend: SecretBackend,
        kdf: KdfParams,
    ) -> Result<Workspace, WorkspaceError> {
        check_password(password)?;
        storage::location::check_location(dir).map_err(StorageError::from)?;
        if Self::exists(dir) {
            return Err(WorkspaceError::Exists);
        }
        std::fs::create_dir_all(dir)?;
        let master = MasterKey::generate()?;
        let mut slots = KeySlots::default();
        slots.add(&master, password, "app password", kdf)?;
        let header = Header {
            format_version: FORMAT_VERSION,
            workspace_id: uuid::Uuid::now_v7().to_string(),
            secret_backend: backend,
            slots,
        };
        let conn = storage::open(&dir.join(DB), &master)?;
        let ws = Workspace {
            dir: dir.to_path_buf(),
            header,
            master,
            conn,
        };
        ws.write_header()?;
        Ok(ws)
    }

    pub fn open(dir: &Path, password: &str) -> Result<Workspace, WorkspaceError> {
        storage::location::check_location(dir).map_err(StorageError::from)?;
        let hdr = dir.join(HEADER);
        if !hdr.is_file() {
            return Err(WorkspaceError::NotSetUp);
        }
        let header: Header = serde_json::from_slice(&std::fs::read(hdr)?)?;
        if header.format_version > FORMAT_VERSION {
            return Err(WorkspaceError::FormatTooNew(header.format_version));
        }
        let master = header.slots.open(password)?;
        let conn = storage::open(&dir.join(DB), &master)?;
        Ok(Workspace {
            dir: dir.to_path_buf(),
            header,
            master,
            conn,
        })
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    pub fn id(&self) -> &str {
        &self.header.workspace_id
    }

    pub fn secret_backend(&self) -> SecretBackend {
        self.header.secret_backend
    }

    pub fn set_secret_backend(&mut self, b: SecretBackend) -> Result<(), WorkspaceError> {
        self.header.secret_backend = b;
        self.write_header()
    }

    /// A key for one purpose, derived from the master key. Zeroized on drop.
    pub fn subkey(&self, purpose: &str) -> Zeroizing<[u8; 32]> {
        self.master.subkey(purpose)
    }

    /// Replace the app password. The master key (and so the data) stays the same.
    pub fn change_password(
        &mut self,
        old: &str,
        new: &str,
        kdf: KdfParams,
    ) -> Result<(), WorkspaceError> {
        check_password(new)?;
        // Prove the old password, and find which slots it opens.
        self.header.slots.open(old)?;
        let old_ids: Vec<String> = self
            .header
            .slots
            .slots
            .iter()
            .filter(|s| s.unwrap(old).is_ok())
            .map(|s| s.id.clone())
            .collect();
        self.header
            .slots
            .add(&self.master, new, "app password", kdf)?;
        for id in old_ids {
            self.header.slots.remove(&id)?;
        }
        self.write_header()
    }

    /// Create a workspace from a restored backup: the backup's master key (so its database
    /// opens) under a new app password, and a new workspace id. The database is opened (and
    /// migrated if it came from an older version) before returning, so a bad backup fails
    /// here, before anything else is touched.
    pub(crate) fn create_from_backup(
        dir: &Path,
        password: &str,
        backend: SecretBackend,
        kdf: KdfParams,
        master: MasterKey,
        db: &[u8],
    ) -> Result<Workspace, WorkspaceError> {
        check_password(password)?;
        storage::location::check_location(dir).map_err(StorageError::from)?;
        if Self::exists(dir) {
            return Err(WorkspaceError::Exists);
        }
        std::fs::create_dir_all(dir)?;
        std::fs::write(dir.join(DB), db)?;
        let mut slots = KeySlots::default();
        slots.add(&master, password, "app password", kdf)?;
        let header = Header {
            format_version: FORMAT_VERSION,
            workspace_id: uuid::Uuid::now_v7().to_string(),
            secret_backend: backend,
            slots,
        };
        let conn = storage::open(&dir.join(DB), &master)?;
        storage::integrity_check(&conn)?;
        let ws = Workspace {
            dir: dir.to_path_buf(),
            header,
            master,
            conn,
        };
        ws.write_header()?;
        Ok(ws)
    }

    /// The encrypted database file's bytes (after folding the write-ahead log into it) and
    /// the master key that opens it. For sealing into a backup only.
    pub(crate) fn backup_parts(&self) -> Result<(Vec<u8>, &MasterKey), WorkspaceError> {
        self.conn
            .query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()))?;
        Ok((std::fs::read(self.dir.join(DB))?, &self.master))
    }

    pub fn integrity_check(&self) -> Result<(), WorkspaceError> {
        Ok(storage::integrity_check(&self.conn)?)
    }

    /// Write atomically: temp file then rename.
    fn write_header(&self) -> Result<(), WorkspaceError> {
        let tmp = self.dir.join("header.json.tmp");
        std::fs::write(&tmp, serde_json::to_vec_pretty(&self.header)?)?;
        std::fs::rename(tmp, self.dir.join(HEADER))?;
        Ok(())
    }
}

/// Test helpers shared with other crates' tests.
pub mod testing {
    use super::*;

    pub fn temp_dir(tag: &str) -> PathBuf {
        let b: [u8; 6] = crate::crypto::random_bytes().unwrap();
        let n: String = b.iter().map(|x| format!("{x:02x}")).collect();
        std::env::temp_dir().join(format!("ecombites-oms-test-{tag}-{n}"))
    }

    pub fn new_workspace(tag: &str) -> Workspace {
        Workspace::create(
            &temp_dir(tag),
            "password-1",
            SecretBackend::VaultFile,
            KdfParams::TEST,
        )
        .unwrap()
    }
}

#[cfg(test)]
mod tests {
    use super::testing::*;
    use super::*;

    #[test]
    fn create_lock_unlock_change_password() {
        let dir = temp_dir("ws");
        assert!(!Workspace::exists(&dir));
        let mut ws = Workspace::create(
            &dir,
            "password-1",
            SecretBackend::OsKeyring,
            KdfParams::TEST,
        )
        .unwrap();
        ws.integrity_check().unwrap();
        let id = ws.id().to_string();
        assert!(matches!(
            Workspace::create(
                &dir,
                "password-1",
                SecretBackend::OsKeyring,
                KdfParams::TEST
            ),
            Err(WorkspaceError::Exists)
        ));
        ws.change_password("password-1", "password-2", KdfParams::TEST)
            .unwrap();
        drop(ws);

        assert!(matches!(
            Workspace::open(&dir, "password-1"),
            Err(WorkspaceError::Crypto(CryptoError::WrongPassword))
        ));
        let ws = Workspace::open(&dir, "password-2").unwrap();
        assert_eq!(ws.id(), id);
        assert_eq!(ws.secret_backend(), SecretBackend::OsKeyring);
        let info = Workspace::peek(&dir).unwrap();
        assert_eq!(info.workspace_id, id);
    }

    #[test]
    fn weak_password_rejected() {
        assert!(matches!(
            Workspace::create(
                &temp_dir("weak"),
                "short",
                SecretBackend::VaultFile,
                KdfParams::TEST
            ),
            Err(WorkspaceError::WeakPassword)
        ));
        let mut ws = new_workspace("weak2");
        assert!(matches!(
            ws.change_password("password-1", "short", KdfParams::TEST),
            Err(WorkspaceError::WeakPassword)
        ));
        assert!(ws
            .change_password("wrong-pass", "password-9", KdfParams::TEST)
            .is_err());
    }

    #[test]
    fn db_file_is_not_plaintext() {
        let ws = new_workspace("enc");
        ws.conn
            .execute(
                "INSERT INTO settings (key, value) VALUES ('shop', 'Very Secret Traders')",
                [],
            )
            .unwrap();
        let dir = ws.dir().to_path_buf();
        drop(ws);
        let mut bytes = std::fs::read(dir.join(DB)).unwrap();
        if let Ok(wal) = std::fs::read(dir.join("oms.db-wal")) {
            bytes.extend(wal);
        }
        assert!(!bytes.starts_with(b"SQLite format 3"));
        assert!(!bytes.windows(19).any(|w| w == b"Very Secret Traders"));
    }

    #[test]
    fn copied_folder_unreadable_without_password() {
        let ws = new_workspace("copy");
        let dir = ws.dir().to_path_buf();
        drop(ws);
        let conn = Connection::open(dir.join(DB)).unwrap();
        assert!(conn
            .query_row("SELECT count(*) FROM sqlite_master", [], |r| r
                .get::<_, i64>(0))
            .is_err());
    }
}
