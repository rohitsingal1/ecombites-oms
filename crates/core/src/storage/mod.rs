//! SQLCipher connection, migrations, integrity check.

pub mod location;

use std::path::Path;

use rusqlite::Connection;

use crate::crypto::MasterKey;

#[derive(Debug, thiserror::Error)]
pub enum StorageError {
    #[error(transparent)]
    Location(#[from] location::LocationError),
    #[error("database error: {0}")]
    Db(#[from] rusqlite::Error),
    #[error("cannot decrypt the database (wrong key or damaged file)")]
    Decrypt,
    #[error("integrity check failed: {0}")]
    Integrity(String),
    #[error(
        "the data was created by a newer version of ecombites OMS (schema {0}); update the app"
    )]
    TooNew(u32),
}

struct Migration {
    version: u32,
    sql: &'static str,
}

const MIGRATIONS: &[Migration] = &[
    Migration {
        version: 1,
        sql: include_str!("../../migrations/0001_init.sql"),
    },
    Migration {
        version: 2,
        sql: include_str!("../../migrations/0002_multichannel.sql"),
    },
    Migration {
        version: 3,
        sql: include_str!("../../migrations/0003_operations.sql"),
    },
    Migration {
        version: 4,
        sql: include_str!("../../migrations/0004_sync_state.sql"),
    },
];

pub fn latest_version() -> u32 {
    MIGRATIONS.last().map_or(0, |m| m.version)
}

/// Open (or create) an encrypted database after checking its location, then migrate.
pub fn open(path: &Path, key: &MasterKey) -> Result<Connection, StorageError> {
    location::check_location(path)?;
    let conn = Connection::open(path)?;
    {
        let pragma = key.sqlcipher_pragma_value();
        conn.pragma_update(None, "key", pragma.as_str())?;
    }
    // Any read fails if the key is wrong.
    conn.query_row("SELECT count(*) FROM sqlite_master", [], |r| {
        r.get::<_, i64>(0)
    })
    .map_err(|_| StorageError::Decrypt)?;
    conn.pragma_update(None, "foreign_keys", true)?;
    conn.pragma_update(None, "journal_mode", "WAL")?;
    migrate(&conn)?;
    Ok(conn)
}

fn migrate(conn: &Connection) -> Result<(), StorageError> {
    let current: u32 = conn.pragma_query_value(None, "user_version", |r| r.get(0))?;
    if current > latest_version() {
        return Err(StorageError::TooNew(current));
    }
    for m in MIGRATIONS.iter().filter(|m| m.version > current) {
        let tx = conn.unchecked_transaction()?;
        tx.execute_batch(m.sql)?;
        tx.pragma_update(None, "user_version", m.version)?;
        tx.commit()?;
    }
    Ok(())
}

/// Run SQLite's integrity and foreign-key checks.
pub fn integrity_check(conn: &Connection) -> Result<(), StorageError> {
    let r: String = conn.query_row("PRAGMA integrity_check", [], |r| r.get(0))?;
    if r != "ok" {
        return Err(StorageError::Integrity(r));
    }
    let fk: Option<String> = conn
        .query_row("PRAGMA foreign_key_check", [], |r| r.get(0))
        .ok();
    if let Some(t) = fk {
        return Err(StorageError::Integrity(format!(
            "foreign key violation in {t}"
        )));
    }
    Ok(())
}
