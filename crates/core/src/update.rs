//! The once-a-day update check and the notices shown at the top of the app.
//!
//! The update check is the app's only call home. It sends a random install id (made once,
//! not linked to the seller), the app version and the operating system, so ecombites can
//! count how many copies are in use. Nothing else is sent, ever. The seller can switch it off.

use rusqlite::{params, Connection, OptionalExtension};
use serde::Serialize;

/// Where the app asks for the latest version (the public site's release list).
pub const CHECK_URL: &str = "https://apps.ecombites.com/check";
/// The public site: all ecombites apps, downloads, community.
pub const SITE_URL: &str = "https://apps.ecombites.com/";
/// Page with all versions and downloads, opened from the "new version" notice.
pub const VERSIONS_URL: &str = "https://apps.ecombites.com/versions.html";
/// The seller community (WhatsApp), shown on the login screen and in Settings → About.
pub const COMMUNITY_URL: &str = "https://chat.whatsapp.com/JXnb4ZMEYtU5R2rZ6OZtVe";

const K_ID: &str = "install_id";
const K_ON: &str = "update_check";
const K_LATEST: &str = "update_latest";
const K_AT: &str = "update_checked_at";

fn get(conn: &Connection, k: &str) -> rusqlite::Result<Option<String>> {
    conn.query_row("SELECT value FROM settings WHERE key = ?1", [k], |r| {
        r.get(0)
    })
    .optional()
}

fn put(conn: &Connection, k: &str, v: &str) -> rusqlite::Result<()> {
    conn.execute(
        "INSERT INTO settings (key, value) VALUES (?1, ?2)
         ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        params![k, v],
    )?;
    Ok(())
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct UpdateSettings {
    pub enabled: bool,
    pub latest: Option<String>,
    pub checked_at: Option<String>,
}

pub fn settings(conn: &Connection) -> rusqlite::Result<UpdateSettings> {
    Ok(UpdateSettings {
        enabled: get(conn, K_ON)?.as_deref() != Some("off"),
        latest: get(conn, K_LATEST)?,
        checked_at: get(conn, K_AT)?,
    })
}

pub fn set_enabled(conn: &Connection, on: bool) -> rusqlite::Result<()> {
    put(conn, K_ON, if on { "on" } else { "off" })
}

/// The random id for this copy, made on first use.
pub fn install_id(conn: &Connection) -> rusqlite::Result<String> {
    if let Some(id) = get(conn, K_ID)? {
        return Ok(id);
    }
    let id = uuid::Uuid::new_v4().to_string();
    put(conn, K_ID, &id)?;
    Ok(id)
}

/// True when a check is due (on, and not checked in the last 20 hours).
pub fn due(conn: &Connection, now: chrono::DateTime<chrono::Utc>) -> rusqlite::Result<bool> {
    let s = settings(conn)?;
    if !s.enabled {
        return Ok(false);
    }
    Ok(
        match s
            .checked_at
            .and_then(|t| chrono::DateTime::parse_from_rfc3339(&t).ok())
        {
            Some(t) => now.signed_duration_since(t) > chrono::Duration::hours(20),
            None => true,
        },
    )
}

pub fn record_check(conn: &Connection, latest: Option<&str>) -> rusqlite::Result<()> {
    put(
        conn,
        K_AT,
        &chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
    )?;
    if let Some(v) = latest {
        put(conn, K_LATEST, v)?;
    }
    Ok(())
}

/// "1.10.0" > "1.9.2". Anything after '-' or '+' is ignored; unparsable parts count as 0.
pub fn is_newer(latest: &str, current: &str) -> bool {
    fn parts(v: &str) -> Vec<u64> {
        v.trim()
            .trim_start_matches('v')
            .split(['-', '+'])
            .next()
            .unwrap_or("")
            .split('.')
            .map(|p| p.parse().unwrap_or(0))
            .collect()
    }
    let (a, b) = (parts(latest), parts(current));
    let n = a.len().max(b.len());
    for i in 0..n {
        let (x, y) = (
            a.get(i).copied().unwrap_or(0),
            b.get(i).copied().unwrap_or(0),
        );
        if x != y {
            return x > y;
        }
    }
    false
}

// ------------------------------------------------------------------ notices

#[derive(Debug, Clone, Copy, Serialize, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum Level {
    Bad,
    Warn,
    Info,
}

/// One line in the bar at the top of the app. `go` names the screen that fixes it.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Notice {
    pub id: String,
    pub level: Level,
    pub text: String,
    pub go: &'static str,
}

/// Everything that needs the seller's attention right now, most serious first.
pub fn notices(conn: &Connection, current_version: &str) -> rusqlite::Result<Vec<Notice>> {
    let mut out = Vec::new();

    let mut st = conn.prepare(
        "SELECT id, name, status, last_test_ok FROM profiles
         WHERE status != 'paused' AND (status = 'broken' OR last_test_ok = 0) ORDER BY name",
    )?;
    let broken = st.query_map([], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, String>(2)?,
        ))
    })?;
    for b in broken {
        let (id, name, status) = b?;
        out.push(Notice {
            id: format!("account:{id}"),
            level: Level::Bad,
            text: if status == "broken" {
                format!("{name}: the keys stopped working. Open the account and enter new keys.")
            } else {
                format!("{name}: the last connection test failed. Check the account's settings.")
            },
            go: "profiles",
        });
    }

    let mut st = conn.prepare(
        "SELECT s.profile_id, p.name, s.feed, s.last_message FROM sync_state s
         JOIN profiles p ON p.id = s.profile_id
         WHERE s.last_ok = 0 AND p.status != 'paused' ORDER BY p.name",
    )?;
    let failed = st.query_map([], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, String>(2)?,
            r.get::<_, Option<String>>(3)?,
        ))
    })?;
    for f in failed {
        let (pid, name, feed, msg) = f?;
        let what = if feed == "orders" { "Orders" } else { "Stock" };
        out.push(Notice {
            id: format!("sync:{pid}:{feed}"),
            level: Level::Warn,
            text: format!(
                "{name}: {what} sync failed{}",
                msg.map(|m| format!(" — {m}")).unwrap_or_default()
            ),
            go: if feed == "orders" {
                "profiles"
            } else {
                "channelStock"
            },
        });
    }

    let push_errors: i64 = conn.query_row(
        "SELECT count(*) FROM listings WHERE push_error IS NOT NULL AND ignored = 0",
        [],
        |r| r.get(0),
    )?;
    if push_errors > 0 {
        out.push(Notice {
            id: "push-errors".into(),
            level: Level::Warn,
            text: format!(
                "{push_errors} listing(s) couldn't get their stock quantity. See Channel stock."
            ),
            go: "channelStock",
        });
    }

    if let Some(latest) = settings(conn)?.latest {
        if is_newer(&latest, current_version) {
            out.push(Notice {
                id: format!("update:{latest}"),
                level: Level::Info,
                text: format!(
                    "Version {latest} is available (you have {current_version}). It's free."
                ),
                go: "update",
            });
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::channels::Fulfilment;
    use crate::profiles::{self, ProfileInput};
    use crate::workspace::testing::new_workspace;

    #[test]
    fn versions_compare() {
        assert!(is_newer("0.2.0", "0.1.9"));
        assert!(is_newer("1.10.0", "1.9.2"));
        assert!(is_newer("v1.0.1", "1.0"));
        assert!(!is_newer("1.0.0", "1.0.0"));
        assert!(!is_newer("1.0.0-beta", "1.0.0"));
        assert!(!is_newer("0.9", "1.0"));
    }

    #[test]
    fn settings_id_and_notices() {
        let ws = new_workspace("update");
        let c = &ws.conn;
        let now = chrono::Utc::now();
        assert!(settings(c).unwrap().enabled);
        assert!(due(c, now).unwrap());
        let id = install_id(c).unwrap();
        assert_eq!(install_id(c).unwrap(), id, "made once");
        record_check(c, Some("0.2.0")).unwrap();
        assert!(!due(c, now).unwrap(), "checked just now");
        set_enabled(c, false).unwrap();
        assert!(
            !due(c, now + chrono::Duration::days(2)).unwrap(),
            "switched off"
        );

        let p = profiles::save(
            c,
            None,
            &ProfileInput::new("Site", "woocommerce", Fulfilment::Seller),
        )
        .unwrap();
        crate::sync::record(c, &p, "stock", None, false, "offline").unwrap();
        c.execute("UPDATE profiles SET status = 'broken'", [])
            .unwrap();
        let n = notices(c, "0.1.0").unwrap();
        let levels: Vec<Level> = n.iter().map(|x| x.level).collect();
        assert_eq!(levels, vec![Level::Bad, Level::Warn, Level::Info], "{n:?}");
        assert!(n[2].text.contains("0.2.0"));
        assert!(notices(c, "0.2.0")
            .unwrap()
            .iter()
            .all(|x| x.level != Level::Info));
    }
}
