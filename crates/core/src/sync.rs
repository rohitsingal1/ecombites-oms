//! Bookkeeping for automatic channel sync: where each feed got to and how the last run went.
//! The network calls live in the connector crates; this only stores and reports.

use rusqlite::{params, Connection, OptionalExtension};
use serde::Serialize;

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct SyncState {
    pub profile_id: String,
    pub feed: String,
    pub cursor: Option<String>,
    pub last_run_at: Option<String>,
    pub last_ok: Option<bool>,
    pub last_message: Option<String>,
}

pub fn get(conn: &Connection, profile_id: &str, feed: &str) -> rusqlite::Result<Option<SyncState>> {
    conn.query_row(
        "SELECT profile_id, feed, cursor, last_run_at, last_ok, last_message FROM sync_state
         WHERE profile_id = ?1 AND feed = ?2",
        params![profile_id, feed],
        |r| {
            Ok(SyncState {
                profile_id: r.get(0)?,
                feed: r.get(1)?,
                cursor: r.get(2)?,
                last_run_at: r.get(3)?,
                last_ok: r.get(4)?,
                last_message: r.get(5)?,
            })
        },
    )
    .optional()
}

pub fn list(conn: &Connection) -> rusqlite::Result<Vec<SyncState>> {
    let mut st = conn.prepare(
        "SELECT profile_id, feed, cursor, last_run_at, last_ok, last_message FROM sync_state ORDER BY profile_id, feed",
    )?;
    let rows = st.query_map([], |r| {
        Ok(SyncState {
            profile_id: r.get(0)?,
            feed: r.get(1)?,
            cursor: r.get(2)?,
            last_run_at: r.get(3)?,
            last_ok: r.get(4)?,
            last_message: r.get(5)?,
        })
    })?;
    rows.collect()
}

/// Record a run. `cursor` None keeps the previous cursor (a failed run doesn't move it).
pub fn record(
    conn: &Connection,
    profile_id: &str,
    feed: &str,
    cursor: Option<&str>,
    ok: bool,
    message: &str,
) -> rusqlite::Result<()> {
    conn.execute(
        "INSERT INTO sync_state (profile_id, feed, cursor, last_run_at, last_ok, last_message)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)
         ON CONFLICT(profile_id, feed) DO UPDATE SET cursor = coalesce(excluded.cursor, sync_state.cursor),
            last_run_at = excluded.last_run_at, last_ok = excluded.last_ok, last_message = excluded.last_message",
        params![
            profile_id,
            feed,
            cursor,
            chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
            ok,
            message
        ],
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::channels::Fulfilment;
    use crate::profiles::{self, ProfileInput};
    use crate::workspace::testing::new_workspace;

    #[test]
    fn failed_run_keeps_the_cursor() {
        let ws = new_workspace("sync");
        let p = profiles::save(
            &ws.conn,
            None,
            &ProfileInput::new("Site", "woocommerce", Fulfilment::Seller),
        )
        .unwrap();
        assert!(get(&ws.conn, &p, "orders").unwrap().is_none());
        record(
            &ws.conn,
            &p,
            "orders",
            Some("2026-12-01T00:00:00"),
            true,
            "3 orders",
        )
        .unwrap();
        record(&ws.conn, &p, "orders", None, false, "offline").unwrap();
        let s = get(&ws.conn, &p, "orders").unwrap().unwrap();
        assert_eq!(
            (s.cursor.as_deref(), s.last_ok),
            (Some("2026-12-01T00:00:00"), Some(false))
        );
        assert_eq!(list(&ws.conn).unwrap().len(), 1);
    }
}
