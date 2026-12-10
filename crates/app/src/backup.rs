//! Encrypted backup and restore of the whole workspace, channel keys included.

use std::path::Path;

use ecombites_oms_core::backup::{self, BackupInfo, BackupSecret};
use ecombites_oms_core::profiles;
use ecombites_oms_core::workspace::{SecretBackend, Workspace};
use secrecy::{ExposeSecret, SecretString};
use serde::Serialize;
use zeroize::Zeroizing;

use crate::{App, AppError, Session, Status};

from_err!(backup::BackupError, std::io::Error);

#[derive(Debug, Serialize)]
pub struct RestoreOutcome {
    pub status: Status,
    /// Where the data that was replaced now lives, if there was any.
    pub previous_folder: Option<String>,
    pub accounts: usize,
    /// Keys that could not be put into the secret store; the seller must re-enter them.
    pub keys_not_restored: usize,
}

impl App {
    /// Write an encrypted backup to `path` (via a temporary file, so a failed write never
    /// leaves half a backup under the real name).
    pub fn write_backup(&self, path: &Path, password: SecretString) -> Result<(), AppError> {
        let kdf = self.kdf;
        let bytes = self.with_session(|s| {
            let mut secrets = Vec::new();
            for p in profiles::list(&s.ws.conn)? {
                for c in p.credentials.iter().filter(|c| c.hint.is_some()) {
                    if let Some(v) = s.secrets.get(&p.id, c.kind)? {
                        secrets.push(BackupSecret {
                            profile_id: p.id.clone(),
                            kind: c.kind,
                            value: Zeroizing::new(v.expose_secret().to_string()),
                        });
                    }
                }
            }
            Ok(backup::seal(
                &s.ws,
                &secrets,
                password.expose_secret(),
                kdf,
            )?)
        })?;
        let tmp = path.with_extension("ecbackup.part");
        std::fs::write(&tmp, &bytes)
            .map_err(|e| AppError(format!("Could not write the backup: {e}")))?;
        std::fs::rename(&tmp, path)
            .map_err(|e| AppError(format!("Could not write the backup: {e}")))?;
        tracing::info!("backup written ({} KB)", bytes.len() / 1024);
        Ok(())
    }

    /// What a backup file is, without its password.
    pub fn backup_info(&self, path: &Path) -> Result<BackupInfo, AppError> {
        let bytes =
            std::fs::read(path).map_err(|e| AppError(format!("Could not read that file: {e}")))?;
        Ok(backup::info(&bytes)?)
    }

    /// Replace (or create) the workspace from a backup, protected from now on by
    /// `app_password`. Nothing is deleted: an existing data folder is renamed
    /// `workspace-replaced-<date-time>` next to it. Also the way back in after forgetting the
    /// app password. Call `lock()` first so in-memory tokens are dropped.
    pub fn restore_backup(
        &self,
        path: &Path,
        backup_password: SecretString,
        app_password: SecretString,
    ) -> Result<RestoreOutcome, AppError> {
        let bytes =
            std::fs::read(path).map_err(|e| AppError(format!("Could not read that file: {e}")))?;
        let opened = backup::open(&bytes, backup_password.expose_secret())?;
        let backend = if (self.keyring_probe)() {
            SecretBackend::OsKeyring
        } else {
            SecretBackend::VaultFile
        };

        // 1. Build the restored workspace beside the real one and check it opens.
        let staging = self.data_dir.join("workspace-restoring");
        if staging.exists() {
            // Only ever our own leftover from an interrupted restore.
            std::fs::remove_dir_all(&staging)?;
        }
        let (ws, secrets) =
            opened.into_workspace(&staging, app_password.expose_secret(), backend, self.kdf)?;
        drop(ws);

        // 2. Swap folders. The old one is kept, never deleted.
        self.guard().take();
        let live = self.ws_dir();
        let mut previous = None;
        if live.exists() {
            let ts = chrono::Local::now().format("%Y%m%d-%H%M%S");
            let aside = self.data_dir.join(format!("workspace-replaced-{ts}"));
            std::fs::rename(&live, &aside)?;
            previous = Some(aside.display().to_string());
        }
        std::fs::rename(&staging, &live)?;

        // 3. Open it and put the channel keys into this computer's secret store.
        let ws = Workspace::open(&live, app_password.expose_secret())?;
        let store = (self.stores)(&ws);
        let mut failed = 0;
        for s in &secrets {
            if store
                .put(
                    &s.profile_id,
                    s.kind,
                    &SecretString::from(s.value.to_string()),
                )
                .is_err()
            {
                failed += 1;
            }
        }
        let accounts = profiles::list(&ws.conn)?.len();
        self.open_session(Session { ws, secrets: store })?;
        tracing::info!("restored a backup: {accounts} account(s), {failed} key(s) not restored");
        Ok(RestoreOutcome {
            status: self.status(),
            previous_folder: previous,
            accounts,
            keys_not_restored: failed,
        })
    }
}
