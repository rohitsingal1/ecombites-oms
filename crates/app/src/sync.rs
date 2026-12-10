//! Sync for channels whose API we support: read new and changed orders into the common
//! ledger, then send changed stock quantities. Runs when the seller presses Sync now, and on
//! its own while the app is unlocked (`autosync`).
//! Secrets are read under the lock, the lock is released for the network calls, and the
//! results are written back afterwards.

use ecombites_oms_channels::WooError;
use ecombites_oms_core::credentials::CredentialKind;
use ecombites_oms_core::sync::{self, SyncState};
use ecombites_oms_core::{ledger, orders, profiles, stock};
use secrecy::SecretString;
use serde::Serialize;

use crate::{App, AppError};

/// What a sync run did, in numbers the seller can check.
#[derive(Debug, Default, Serialize, PartialEq)]
pub struct SyncReport {
    pub orders_read: usize,
    pub orders_saved: usize,
    /// Unpaid or failed orders the channel sent; nothing to pack.
    pub orders_skipped: usize,
    pub stock_sent: usize,
    pub stock_failed: usize,
    /// Plain-language problems, one per line.
    pub problems: Vec<String>,
    /// Orders that came in or changed since the last run (how busy the shop is).
    #[serde(skip)]
    pub fresh_orders: usize,
    /// The channel refused the keys: the account is marked broken and automatic sync stops
    /// for it until a connection test succeeds.
    #[serde(skip)]
    pub keys_refused: bool,
}

impl SyncReport {
    /// Something went wrong (counts as a failed run for the automatic timing).
    pub fn failed(&self) -> bool {
        !self.problems.is_empty()
    }
}

/// What one run does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Feeds {
    /// Read new and changed orders (if the account brings in orders).
    pub orders: bool,
    /// Send changed stock (if the account sends stock).
    pub stock: bool,
    /// Only quantities that changed and didn't fail last time (the quick send after a stock
    /// change; failed ones are retried by the next full run).
    pub only_clean: bool,
}

impl Feeds {
    pub const FULL: Feeds = Feeds {
        orders: true,
        stock: true,
        only_clean: false,
    };
    pub const QUICK_STOCK: Feeds = Feeds {
        orders: false,
        stock: true,
        only_clean: true,
    };
}

impl App {
    pub fn sync_states(&self) -> Result<Vec<SyncState>, AppError> {
        self.with_session(|s| sync::list(&s.ws.conn).map_err(db))
    }

    /// Read orders and send stock for one channel account.
    pub async fn sync_account(&self, profile_id: &str) -> Result<SyncReport, AppError> {
        let _one = self.autosync.running.lock().await; // never two syncs at once
        self.sync_feeds(profile_id, Feeds::FULL).await
    }

    pub(crate) async fn sync_feeds(
        &self,
        profile_id: &str,
        feeds: Feeds,
    ) -> Result<SyncReport, AppError> {
        let channel =
            self.with_session(|s| Ok(profiles::get(&s.ws.conn, profile_id)?.marketplace.channel))?;
        match channel.as_str() {
            "woocommerce" => self.sync_woocommerce(profile_id, feeds).await,
            _ => Err(AppError(
                "Automatic sync for this channel is not available yet. Use its report files, and copy stock quantities from Channel stock.".into(),
            )),
        }
    }

    async fn sync_woocommerce(
        &self,
        profile_id: &str,
        feeds: Feeds,
    ) -> Result<SyncReport, AppError> {
        let (site, key, secret, cursor, sync_orders, sync_stock) = self.with_session(|s| {
            let p = profiles::get(&s.ws.conn, profile_id)?;
            if p.status == profiles::AccountStatus::Paused {
                return Err(AppError(
                    "This account is paused. Switch it back on in Channel accounts first.".into(),
                ));
            }
            let site = p
                .setting("site_url")
                .map(str::to_string)
                .ok_or_else(|| AppError("Enter your shop's address (https://...) first.".into()))?;
            let get = |k: CredentialKind| -> Result<SecretString, AppError> {
                s.secrets
                    .get(profile_id, k)?
                    .ok_or_else(|| AppError(format!("Enter the {} first.", k.label())))
            };
            let cursor = sync::get(&s.ws.conn, profile_id, "orders")
                .map_err(db)?
                .and_then(|st| st.cursor);
            Ok((
                site,
                get(CredentialKind::WooConsumerKey)?,
                get(CredentialKind::WooConsumerSecret)?,
                cursor,
                p.sync_orders && feeds.orders,
                p.sync_inventory && feeds.stock,
            ))
        })?;
        let mut report = SyncReport::default();

        // ---- orders
        let pulled = if sync_orders {
            Some(
                self.others
                    .woocommerce_orders(&site, &key, &secret, cursor.as_deref())
                    .await,
            )
        } else {
            None // the seller switched off "bring in orders" for this account
        };
        match pulled {
            None => {}
            Some(Err(e)) => {
                let msg = e.to_string();
                report.keys_refused = matches!(e, WooError::Denied);
                let _ = self.with_session(|s| {
                    if report.keys_refused {
                        profiles::mark_broken(&s.ws.conn, profile_id, &msg)?;
                    }
                    sync::record(&s.ws.conn, profile_id, "orders", None, false, &msg).map_err(db)
                });
                report.problems.push(format!("Orders: {msg}"));
            }
            Some(Ok(list)) => {
                report.orders_read = list.len();
                report.fresh_orders = list
                    .iter()
                    .filter(|o| {
                        cursor
                            .as_deref()
                            .is_none_or(|c| o.date_modified_gmt.as_str() > c)
                    })
                    .count();
                let newest = list
                    .iter()
                    .map(|o| o.date_modified_gmt.as_str())
                    .filter(|d| !d.is_empty())
                    .max()
                    .map(str::to_string)
                    .or(cursor.clone());
                self.with_session(|s| {
                    for o in &list {
                        let Some((order, contact)) = o.to_new_order() else {
                            report.orders_skipped += 1;
                            continue;
                        };
                        match ledger::upsert_order(&s.ws.conn, profile_id, None, &order) {
                            Ok(id) => {
                                orders::fill_contact(
                                    &s.ws.conn,
                                    &id,
                                    contact.payment.as_deref(),
                                    contact.buyer_name.as_deref(),
                                    contact.city.as_deref(),
                                )?;
                                report.orders_saved += 1;
                            }
                            Err(e) => report
                                .problems
                                .push(format!("Order {}: {e}", order.channel_order_id)),
                        }
                    }
                    stock::post_sales(&s.ws.conn)?;
                    let msg = format!(
                        "{} order(s) read, {} saved",
                        report.orders_read, report.orders_saved
                    );
                    sync::record(
                        &s.ws.conn,
                        profile_id,
                        "orders",
                        newest.as_deref(),
                        true,
                        &msg,
                    )
                    .map_err(db)?;
                    Ok(())
                })?;
            }
        }

        // ---- stock (after orders, so new orders already block their units)
        if !sync_stock {
            report.problems.dedup();
            return Ok(report);
        }
        let lines: Vec<_> = self.with_session(|s| {
            Ok(stock::push_plan(&s.ws.conn)?
                .into_iter()
                .filter(|l| {
                    l.profile_id == profile_id
                        && l.changed
                        && !(feeds.only_clean && l.push_error.is_some())
                })
                .collect())
        })?;
        let mut results = Vec::new();
        for l in &lines {
            let r = self
                .others
                .woocommerce_set_stock(&site, &key, &secret, &l.channel_sku, l.qty)
                .await;
            let r = match r {
                Ok(true) => Ok(()),
                Ok(false) => Err(format!(
                    "No product with SKU {} on your shop.",
                    l.channel_sku
                )),
                Err(e) => Err(e.to_string()),
            };
            let stop = matches!(&r, Err(m) if m.starts_with("Could not reach") || m.starts_with("Your shop did not accept"));
            results.push((l.listing_id.clone(), l.qty, r));
            if stop {
                break; // the same problem would repeat for every product
            }
        }
        self.with_session(|s| {
            for (listing, qty, r) in &results {
                match r {
                    Ok(()) => {
                        stock::mark_pushed(&s.ws.conn, listing, *qty, None)?;
                        report.stock_sent += 1;
                    }
                    Err(m) => {
                        stock::mark_pushed(&s.ws.conn, listing, *qty, Some(m))?;
                        report.stock_failed += 1;
                        report.problems.push(format!("Stock: {m}"));
                    }
                }
            }
            let ok = report.stock_failed == 0;
            let msg = format!(
                "{} quantity(ies) sent, {} failed",
                report.stock_sent, report.stock_failed
            );
            if !lines.is_empty()
                || sync::get(&s.ws.conn, profile_id, "stock")
                    .map_err(db)?
                    .is_none()
            {
                sync::record(&s.ws.conn, profile_id, "stock", None, ok, &msg).map_err(db)?;
            }
            Ok(())
        })?;
        report.problems.dedup();
        Ok(report)
    }
}

fn db(e: impl std::fmt::Display) -> AppError {
    AppError(format!("Could not save the sync result: {e}"))
}
