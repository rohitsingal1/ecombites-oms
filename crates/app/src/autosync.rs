//! Automatic sync while the app is unlocked: each channel account that brings in orders or
//! sends stock is synced on its own timer (`core::autosync` decides how often), and changed
//! stock goes out about 20 seconds after it changes.
//!
//! The shell calls [`App::auto_sync_tick`] every few seconds with the wall-clock time. The
//! wall clock (not a monotonic one) lets a tick notice that the computer slept, and sync
//! straight away after waking. Nothing runs while the app is locked: the data is encrypted.

use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard};

use ecombites_oms_core::autosync::{self, AutoSettings, History};
use ecombites_oms_core::profiles::{self, AccountStatus};
use ecombites_oms_core::stock;
use serde::Serialize;

use crate::sync::Feeds;
use crate::{App, AppError};

/// Wall-clock Unix seconds, for the `now` arguments below.
pub fn unix_now() -> u64 {
    chrono::Utc::now().timestamp().max(0) as u64
}

/// A gap this long between ticks means the computer was asleep (or the app was frozen).
const WOKE_AFTER_SECS: u64 = 120;

#[derive(Debug, Clone)]
struct Account {
    name: String,
    channel: String,
    sends_stock: bool,
    next_at: u64,
    history: History,
    last_orders_at: Option<u64>,
    problem: Option<String>,
}

#[derive(Debug, Default)]
struct State {
    paused: bool,
    /// Sync now from the tray: every account checks on the next tick, even when paused.
    force: bool,
    syncing: bool,
    accounts: HashMap<String, Account>,
    last_tick: Option<u64>,
    last_changes: Option<u64>,
    stock_waiting_since: Option<u64>,
    last_ok_at: Option<u64>,
}

/// Lives inside [`App`]; shared by the desktop window and browsers.
#[derive(Default)]
pub(crate) struct AutoSync {
    /// Held for the whole of any sync run (manual or automatic): never two at once.
    pub(crate) running: tokio::sync::Mutex<()>,
    state: Mutex<State>,
}

impl AutoSync {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// What the top bar and Settings show.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct AutoSyncStatus {
    pub settings: AutoSettings,
    /// Channel accounts synced automatically right now.
    pub accounts: usize,
    pub paused: bool,
    pub syncing: bool,
    /// Seconds since the last run that went well.
    pub last_ok_ago_secs: Option<u64>,
    /// Seconds until the next check (soonest account).
    pub next_in_secs: Option<u64>,
    /// The first account with a problem, in words ("My website: ...").
    pub problem: Option<String>,
}

fn db(e: impl std::fmt::Display) -> AppError {
    AppError(format!("Could not read the sync settings: {e}"))
}

/// One account's eligibility, read from the database.
struct Eligible {
    id: String,
    name: String,
    channel: String,
    sends_stock: bool,
}

impl App {
    pub fn auto_sync_status(&self, now: u64) -> Result<AutoSyncStatus, AppError> {
        let settings = self.with_session(|s| autosync::settings(&s.ws.conn).map_err(db))?;
        let st = self.autosync.state();
        Ok(AutoSyncStatus {
            settings,
            accounts: st.accounts.len(),
            paused: st.paused,
            syncing: st.syncing,
            last_ok_ago_secs: st.last_ok_at.map(|t| now.saturating_sub(t)),
            next_in_secs: st
                .accounts
                .values()
                .map(|a| a.next_at.saturating_sub(now))
                .min(),
            problem: st
                .accounts
                .values()
                .filter_map(|a| a.problem.as_ref().map(|p| format!("{}: {p}", a.name)))
                .min(),
        })
    }

    /// Save how often to sync. Every account checks again now, with the new timing.
    pub fn set_auto_sync(
        &self,
        settings: AutoSettings,
        now: u64,
    ) -> Result<AutoSyncStatus, AppError> {
        self.with_session(|s| autosync::save(&s.ws.conn, settings).map_err(db))?;
        for a in self.autosync.state().accounts.values_mut() {
            a.next_at = now;
        }
        self.auto_sync_status(now)
    }

    /// Pause or resume automatic sync until the app quits. Sync now still works.
    pub fn pause_auto_sync(&self, paused: bool, now: u64) -> Result<AutoSyncStatus, AppError> {
        {
            let mut st = self.autosync.state();
            st.paused = paused;
            if !paused {
                for a in st.accounts.values_mut() {
                    a.next_at = now;
                }
            }
        }
        self.auto_sync_status(now)
    }

    /// Every account checks on the next tick (the tray's Sync now), even when paused.
    pub fn sync_all_soon(&self, now: u64) {
        let mut st = self.autosync.state();
        st.force = true;
        for a in st.accounts.values_mut() {
            a.next_at = now;
        }
    }

    /// Paused from the tray or Settings (works while locked too).
    pub fn auto_sync_paused(&self) -> bool {
        self.autosync.state().paused
    }

    /// Run whatever is due. `now` = Unix seconds. Returns how many runs were made.
    pub async fn auto_sync_tick(&self, now: u64) -> usize {
        let woke = {
            let mut st = self.autosync.state();
            let woke = st
                .last_tick
                .is_some_and(|t| now.saturating_sub(t) > WOKE_AFTER_SECS);
            st.last_tick = Some(now);
            if st.paused && !st.force {
                return 0;
            }
            woke || std::mem::take(&mut st.force)
        };
        // Locked: forget the timers, so unlocking starts with a fresh check.
        let Ok((settings, eligible, changes)) = self.with_session(|s| {
            let c = &s.ws.conn;
            let settings = autosync::settings(c).map_err(db)?;
            let eligible: Vec<Eligible> = profiles::list(c)?
                .into_iter()
                .filter(|p| {
                    p.status == AccountStatus::Active
                        && autosync::supported(&p.marketplace.channel)
                        && (p.sync_orders || p.sync_inventory)
                })
                .map(|p| Eligible {
                    id: p.id,
                    name: p.name,
                    channel: p.marketplace.channel,
                    sends_stock: p.sync_inventory,
                })
                .collect();
            Ok((settings, eligible, c.total_changes()))
        }) else {
            let mut st = self.autosync.state();
            st.accounts.clear();
            st.last_changes = None;
            st.stock_waiting_since = None;
            return 0;
        };

        // Bring the account list up to date; new accounts (and all, after waking) check now.
        let due: Vec<(String, String)> = {
            let mut st = self.autosync.state();
            st.accounts
                .retain(|id, _| eligible.iter().any(|e| &e.id == id));
            for e in &eligible {
                let a = st.accounts.entry(e.id.clone()).or_insert_with(|| Account {
                    name: e.name.clone(),
                    channel: e.channel.clone(),
                    sends_stock: e.sends_stock,
                    next_at: now,
                    history: History::default(),
                    last_orders_at: None,
                    problem: None,
                });
                a.name.clone_from(&e.name);
                a.sends_stock = e.sends_stock;
                if woke {
                    a.next_at = now;
                }
            }
            let mut due: Vec<_> = st
                .accounts
                .iter()
                .filter(|(_, a)| a.next_at <= now)
                .map(|(id, a)| (id.clone(), a.channel.clone()))
                .collect();
            due.sort();
            due
        };

        let mut runs = 0;
        // A manual Sync now is running: try again on the next tick.
        let Ok(_one) = self.autosync.running.try_lock() else {
            return 0;
        };
        if !due.is_empty() {
            self.autosync.state().syncing = true;
            for (id, channel) in &due {
                let r = self.sync_feeds(id, Feeds::FULL).await;
                runs += 1;
                self.after_run(id, channel, settings, &r, now);
            }
            self.autosync.state().syncing = false;
        }

        // Quick stock send: something was written since the last look, and quantities that
        // haven't failed before now differ from what a channel shows.
        let changes = if runs > 0 {
            self.with_session(|s| Ok(s.ws.conn.total_changes()))
                .unwrap_or(changes)
        } else {
            changes
        };
        let check_stock = {
            let mut st = self.autosync.state();
            let changed = st.last_changes != Some(changes);
            st.last_changes = Some(changes);
            changed || st.stock_waiting_since.is_some()
        };
        if check_stock {
            let senders: Vec<String> = {
                let st = self.autosync.state();
                st.accounts
                    .iter()
                    .filter(|(_, a)| a.sends_stock && a.problem.is_none())
                    .map(|(id, _)| id.clone())
                    .collect()
            };
            let waiting: Vec<String> = self
                .with_session(|s| {
                    let mut ids: Vec<String> = stock::push_plan(&s.ws.conn)?
                        .into_iter()
                        .filter(|l| {
                            l.changed && l.push_error.is_none() && senders.contains(&l.profile_id)
                        })
                        .map(|l| l.profile_id)
                        .collect();
                    ids.sort();
                    ids.dedup();
                    Ok(ids)
                })
                .unwrap_or_default();
            let send_now = {
                let mut st = self.autosync.state();
                if waiting.is_empty() {
                    st.stock_waiting_since = None;
                    false
                } else {
                    let since = *st.stock_waiting_since.get_or_insert(now);
                    now.saturating_sub(since) >= autosync::STOCK_SETTLE_SECS
                }
            };
            if send_now {
                self.autosync.state().syncing = true;
                for id in &waiting {
                    match self.sync_feeds(id, Feeds::QUICK_STOCK).await {
                        Ok(r) if !r.failed() => self.autosync.state().last_ok_at = Some(now),
                        Ok(r) => {
                            tracing::info!("quick stock send: {} problem(s)", r.problems.len())
                        }
                        Err(e) => tracing::info!("quick stock send skipped: {e}"),
                    }
                    runs += 1;
                }
                let mut st = self.autosync.state();
                st.syncing = false;
                st.stock_waiting_since = None;
            }
        }
        // Writes made by these runs show up as "changed" on the next tick: that only costs
        // one more look at the stock plan, and catches stock that changed for other accounts.
        runs
    }

    fn after_run(
        &self,
        id: &str,
        channel: &str,
        settings: AutoSettings,
        r: &Result<crate::SyncReport, AppError>,
        now: u64,
    ) {
        let mut st = self.autosync.state();
        let mut ok_at = None;
        if let Some(a) = st.accounts.get_mut(id) {
            match r {
                Ok(rep) if !rep.failed() => {
                    a.history.failures = 0;
                    a.history.last_orders = rep.fresh_orders;
                    if rep.fresh_orders > 0 {
                        a.last_orders_at = Some(now);
                    }
                    a.problem = None;
                    ok_at = Some(now);
                }
                Ok(rep) => {
                    a.history.failures += 1;
                    a.problem = rep.problems.first().cloned();
                }
                Err(e) => {
                    a.history.failures += 1;
                    a.problem = Some(e.0.clone());
                }
            }
            a.history.since_orders_secs = a.last_orders_at.map(|t| now.saturating_sub(t));
            a.next_at = now + autosync::next_delay_secs(settings, a.history, channel);
        }
        if let Some(t) = ok_at {
            st.last_ok_at = Some(t);
        }
        // Refused keys: the account is now "broken" and leaves the list on the next tick.
        if matches!(r, Ok(rep) if rep.keys_refused) {
            st.accounts.remove(id);
        }
    }
}
