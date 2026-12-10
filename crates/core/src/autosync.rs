//! Automatic sync: the seller's choices (how often, peak season) and the timing rules.
//! Pure logic and two settings rows; the loop that runs it lives in `crates/app`.
//!
//! Timing, per channel account:
//! - after a failed run: wait longer each time (1, 2, 5, 15, then 30 minutes);
//! - peak season: every minute;
//! - a fixed choice (2/5/15/30 minutes): that;
//! - Auto: busy (orders came in on the last run) every 1–2 minutes, quiet (no orders for an
//!   hour) every 15 minutes, otherwise every 5 minutes.
//!
//! Never faster than the channel allows ([`channel_floor_secs`]).

use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};

const K_EVERY: &str = "sync_every";
const K_PEAK: &str = "sync_peak";

/// How often to check for new orders.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Every {
    /// Faster when busy, slower when quiet (recommended).
    Auto,
    Min2,
    Min5,
    Min15,
    Min30,
}

impl Every {
    fn key(self) -> &'static str {
        match self {
            Every::Auto => "auto",
            Every::Min2 => "2",
            Every::Min5 => "5",
            Every::Min15 => "15",
            Every::Min30 => "30",
        }
    }
    fn parse(s: &str) -> Every {
        match s {
            "2" => Every::Min2,
            "5" => Every::Min5,
            "15" => Every::Min15,
            "30" => Every::Min30,
            _ => Every::Auto,
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub struct AutoSettings {
    pub every: Every,
    /// Peak season: check every minute all day.
    pub peak: bool,
}

impl Default for AutoSettings {
    fn default() -> Self {
        AutoSettings {
            every: Every::Auto,
            peak: false,
        }
    }
}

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

pub fn settings(conn: &Connection) -> rusqlite::Result<AutoSettings> {
    Ok(AutoSettings {
        every: get(conn, K_EVERY)?
            .as_deref()
            .map(Every::parse)
            .unwrap_or(Every::Auto),
        peak: get(conn, K_PEAK)?.as_deref() == Some("on"),
    })
}

pub fn save(conn: &Connection, s: AutoSettings) -> rusqlite::Result<()> {
    put(conn, K_EVERY, s.every.key())?;
    put(conn, K_PEAK, if s.peak { "on" } else { "off" })
}

/// Channels the app can sync by itself today.
pub fn supported(channel: &str) -> bool {
    channel == "woocommerce"
}

/// Fastest allowed check, in seconds, so a seller's API access is never blocked.
/// WooCommerce runs on the seller's own site and publishes no fixed limit; once a minute is
/// gentle on small shared hosting. Add each channel's official limit when its sync is built.
pub fn channel_floor_secs(channel: &str) -> u64 {
    match channel {
        "woocommerce" => 60,
        _ => 300,
    }
}

/// After stock changes, how long to wait before sending it, so several changes go together.
pub const STOCK_SETTLE_SECS: u64 = 20;

/// How one account has been doing, for [`next_delay_secs`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct History {
    /// Failed runs in a row (0 after a good run).
    pub failures: u32,
    /// Orders that came in or changed on the last good run.
    pub last_orders: usize,
    /// Seconds since the last run that brought orders (None: none seen yet).
    pub since_orders_secs: Option<u64>,
}

const BACKOFF_MIN: [u64; 5] = [1, 2, 5, 15, 30];

/// Seconds until the next check for one account.
pub fn next_delay_secs(s: AutoSettings, h: History, channel: &str) -> u64 {
    let min = |m: u64| m * 60;
    let wanted = if h.failures > 0 {
        let i = (h.failures as usize - 1).min(BACKOFF_MIN.len() - 1);
        min(BACKOFF_MIN[i])
    } else if s.peak {
        min(1)
    } else {
        match s.every {
            Every::Min2 => min(2),
            Every::Min5 => min(5),
            Every::Min15 => min(15),
            Every::Min30 => min(30),
            Every::Auto => {
                if h.last_orders >= 3 {
                    min(1)
                } else if h.last_orders >= 1 {
                    min(2)
                } else if h.since_orders_secs.is_none_or(|t| t >= 3600) {
                    min(15)
                } else {
                    min(5)
                }
            }
        }
    };
    wanted.max(channel_floor_secs(channel))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::workspace::testing::new_workspace;

    fn h(failures: u32, last_orders: usize, since: Option<u64>) -> History {
        History {
            failures,
            last_orders,
            since_orders_secs: since,
        }
    }

    #[test]
    fn settings_default_and_round_trip() {
        let ws = new_workspace("autosync");
        assert_eq!(settings(&ws.conn).unwrap(), AutoSettings::default());
        let s = AutoSettings {
            every: Every::Min15,
            peak: true,
        };
        save(&ws.conn, s).unwrap();
        assert_eq!(settings(&ws.conn).unwrap(), s);
    }

    #[test]
    fn auto_speeds_up_when_busy_and_slows_when_quiet() {
        let a = AutoSettings::default();
        let w = "woocommerce";
        assert_eq!(next_delay_secs(a, h(0, 5, Some(0)), w), 60);
        assert_eq!(next_delay_secs(a, h(0, 1, Some(0)), w), 120);
        assert_eq!(next_delay_secs(a, h(0, 0, Some(600)), w), 300);
        assert_eq!(next_delay_secs(a, h(0, 0, Some(3600)), w), 900);
        assert_eq!(next_delay_secs(a, h(0, 0, None), w), 900);
    }

    #[test]
    fn peak_fixed_and_backoff() {
        let w = "woocommerce";
        let peak = AutoSettings {
            every: Every::Min30,
            peak: true,
        };
        assert_eq!(next_delay_secs(peak, h(0, 0, None), w), 60);
        let fixed = AutoSettings {
            every: Every::Min15,
            peak: false,
        };
        assert_eq!(next_delay_secs(fixed, h(0, 9, Some(0)), w), 900);
        // Errors wait longer each time, even in peak season, up to 30 minutes.
        let waits: Vec<u64> = (1..=7)
            .map(|f| next_delay_secs(peak, h(f, 0, None), w))
            .collect();
        assert_eq!(waits, vec![60, 120, 300, 900, 1800, 1800, 1800]);
    }

    #[test]
    fn never_faster_than_the_channel_allows() {
        let peak = AutoSettings {
            every: Every::Auto,
            peak: true,
        };
        assert_eq!(next_delay_secs(peak, h(0, 0, None), "amazon"), 300);
        assert!(supported("woocommerce") && !supported("amazon"));
    }
}
