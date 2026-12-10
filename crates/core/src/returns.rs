//! Returns at your warehouse: record a return (or find the one a channel told us about),
//! receive it with good and damaged counts, put good units back on the shelf and keep damaged
//! ones aside. Anything missing or damaged shows up in the money check as a possible claim.

use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};

use crate::ledger::{self, NewReturn, ReturnKind, ReturnStatus};
use crate::stock::{self, Condition, MoveKind, NewMove, StockError};

#[derive(Debug, thiserror::Error)]
pub enum ReturnError {
    #[error("{0}")]
    Invalid(String),
    #[error("Return not found.")]
    NotFound,
    #[error(transparent)]
    Ledger(#[from] ledger::LedgerError),
    #[error(transparent)]
    Stock(#[from] StockError),
    #[error("database error: {0}")]
    Db(#[from] rusqlite::Error),
}

type Result<T> = std::result::Result<T, ReturnError>;

fn invalid<T>(m: impl Into<String>) -> Result<T> {
    Err(ReturnError::Invalid(m.into()))
}
fn check_date(d: &str) -> Result<()> {
    chrono::NaiveDate::parse_from_str(d, "%Y-%m-%d")
        .map(|_| ())
        .map_err(|_| ReturnError::Invalid(format!("\"{d}\" is not a date like 2026-04-01")))
}
fn clean(s: Option<&str>) -> Option<String> {
    s.map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

#[derive(Debug, Clone, Serialize)]
pub struct ReturnRow {
    pub id: String,
    pub profile_id: String,
    pub profile_name: String,
    pub channel_order_id: String,
    pub order_id: Option<String>,
    pub order_line_id: Option<String>,
    pub channel_sku: Option<String>,
    pub product_id: Option<String>,
    pub product_sku: Option<String>,
    pub title: Option<String>,
    /// "customer" (buyer sent it back) or "undelivered" (came back from the courier).
    pub kind: String,
    /// "expected", "received" or "lost".
    pub status: String,
    pub qty: i64,
    pub good_qty: i64,
    pub bad_qty: i64,
    pub initiated_on: String,
    pub received_on: Option<String>,
    pub reason: Option<String>,
    pub warehouse_id: Option<String>,
    pub awb: Option<String>,
    pub action: Option<String>,
    pub notes: Option<String>,
    /// Who shipped the order: returns of channel-shipped orders go back to the channel's
    /// warehouse, not yours.
    pub fulfilment: String,
}

const SELECT: &str = "SELECT r.id, r.profile_id, pr.name, r.channel_order_id, o.id, r.order_line_id,
        coalesce(ol.channel_sku, r.line_ref), li.product_id, p.sku, coalesce(p.title, li.title), r.kind, r.status,
        r.qty, r.good_qty, r.bad_qty, r.initiated_on, r.received_on, r.reason, r.warehouse_id, r.awb, r.action,
        r.notes, coalesce(o.fulfilment, pr.fulfilment)
    FROM returns r JOIN profiles pr ON pr.id = r.profile_id
    LEFT JOIN orders o ON o.profile_id = r.profile_id AND o.channel_order_id = r.channel_order_id
    LEFT JOIN order_lines ol ON ol.id = r.order_line_id
    LEFT JOIN listings li ON li.id = ol.listing_id
    LEFT JOIN products p ON p.id = li.product_id";

fn row(r: &rusqlite::Row<'_>) -> rusqlite::Result<ReturnRow> {
    Ok(ReturnRow {
        id: r.get(0)?,
        profile_id: r.get(1)?,
        profile_name: r.get(2)?,
        channel_order_id: r.get(3)?,
        order_id: r.get(4)?,
        order_line_id: r.get(5)?,
        channel_sku: r.get(6)?,
        product_id: r.get(7)?,
        product_sku: r.get(8)?,
        title: r.get(9)?,
        kind: r.get(10)?,
        status: r.get(11)?,
        qty: r.get(12)?,
        good_qty: r.get(13)?,
        bad_qty: r.get(14)?,
        initiated_on: r.get(15)?,
        received_on: r.get(16)?,
        reason: r.get(17)?,
        warehouse_id: r.get(18)?,
        awb: r.get(19)?,
        action: r.get(20)?,
        notes: r.get(21)?,
        fulfilment: r.get(22)?,
    })
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct ReturnFilter {
    pub status: Option<String>,
    pub profile_id: Option<String>,
    pub search: Option<String>,
}

pub fn list(conn: &Connection, f: &ReturnFilter) -> Result<Vec<ReturnRow>> {
    let search = clean(f.search.as_deref()).map(|s| format!("%{}%", s.replace(['%', '_'], "")));
    let mut st = conn.prepare(&format!(
        "{SELECT} WHERE (?1 IS NULL OR r.status = ?1) AND (?2 IS NULL OR r.profile_id = ?2)
           AND (?3 IS NULL OR r.channel_order_id LIKE ?3 OR r.awb LIKE ?3 OR r.channel_return_id LIKE ?3
                OR ol.channel_sku LIKE ?3 OR p.sku LIKE ?3)
         ORDER BY CASE r.status WHEN 'expected' THEN 0 ELSE 1 END, r.initiated_on DESC LIMIT 1000"
    ))?;
    let rows = st.query_map(
        params![
            clean(f.status.as_deref()),
            clean(f.profile_id.as_deref()),
            search
        ],
        row,
    )?;
    Ok(rows.collect::<std::result::Result<_, _>>()?)
}

pub fn get(conn: &Connection, id: &str) -> Result<ReturnRow> {
    conn.query_row(&format!("{SELECT} WHERE r.id = ?1"), [id], row)
        .optional()?
        .ok_or(ReturnError::NotFound)
}

/// Returns matching a scanned order id, AWB (return or forward) or return id.
pub fn find_by_scan(conn: &Connection, text: &str) -> Result<Vec<ReturnRow>> {
    let t = text.trim();
    if t.is_empty() {
        return Ok(vec![]);
    }
    let mut st = conn.prepare(&format!(
        "{SELECT} WHERE r.channel_order_id = ?1 COLLATE NOCASE OR r.awb = ?1 COLLATE NOCASE
            OR r.channel_return_id = ?1 COLLATE NOCASE OR o.awb = ?1 COLLATE NOCASE
         ORDER BY r.initiated_on DESC LIMIT 50"
    ))?;
    let rows = st.query_map([t], row)?;
    Ok(rows.collect::<std::result::Result<_, _>>()?)
}

#[derive(Debug, Clone, Default, Serialize, PartialEq)]
pub struct ReturnCounts {
    pub expected: i64,
    /// Expected for longer than the money check's return wait.
    pub overdue: i64,
    pub received_this_month: i64,
    pub damaged_open: i64,
}

pub fn counts(conn: &Connection, today: &str, wait_days: i64) -> Result<ReturnCounts> {
    let cutoff = chrono::NaiveDate::parse_from_str(today, "%Y-%m-%d")
        .map(|d| {
            (d - chrono::Duration::days(wait_days))
                .format("%Y-%m-%d")
                .to_string()
        })
        .map_err(|_| ReturnError::Invalid("bad date".into()))?;
    let month = &today[..7.min(today.len())];
    Ok(conn.query_row(
        "SELECT coalesce(sum(status = 'expected'), 0),
                coalesce(sum(status = 'expected' AND initiated_on < ?1), 0),
                coalesce(sum(status = 'received' AND substr(received_on, 1, 7) = ?2), 0),
                coalesce(sum(bad_qty > 0 AND coalesce(action, '') <> 'done'), 0)
         FROM returns",
        params![cutoff, month],
        |r| {
            Ok(ReturnCounts {
                expected: r.get(0)?,
                overdue: r.get(1)?,
                received_this_month: r.get(2)?,
                damaged_open: r.get(3)?,
            })
        },
    )?)
}

// ------------------------------------------------------------------ recording

#[derive(Debug, Clone)]
pub struct NewManualReturn {
    pub order_id: String,
    pub order_line_id: String,
    pub qty: i64,
    pub kind: ReturnKind,
    pub initiated_on: String,
    pub reason: Option<String>,
    pub awb: Option<String>,
}

/// Record a return the channel hasn't told us about yet (or one from your own website).
pub fn create_manual(conn: &Connection, m: &NewManualReturn) -> Result<String> {
    check_date(&m.initiated_on)?;
    let (profile_id, channel_order_id, line_ref, line_qty): (String, String, String, i64) = conn
        .query_row(
            "SELECT o.profile_id, o.channel_order_id, ol.line_ref, ol.qty FROM order_lines ol
             JOIN orders o ON o.id = ol.order_id WHERE ol.id = ?1 AND o.id = ?2",
            params![m.order_line_id, m.order_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .optional()?
        .ok_or_else(|| ReturnError::Invalid("That item isn't part of the order.".into()))?;
    let already: i64 = conn.query_row(
        "SELECT coalesce(sum(qty), 0) FROM returns WHERE order_line_id = ?1 AND status <> 'lost'",
        [&m.order_line_id],
        |r| r.get(0),
    )?;
    if m.qty <= 0 || m.qty + already > line_qty {
        return invalid(format!(
            "The order had {line_qty} of this item and {already} already came back; enter at most {}.",
            (line_qty - already).max(0)
        ));
    }
    let tx = crate::db::atomic(conn)?;
    let key = format!("manual:{}", uuid::Uuid::now_v7());
    let id = ledger::upsert_return(
        &tx,
        &profile_id,
        None,
        &NewReturn {
            channel_order_id,
            line_ref: Some(line_ref),
            channel_return_id: None,
            kind: m.kind,
            status: ReturnStatus::Expected,
            qty: m.qty,
            good_qty: 0,
            bad_qty: 0,
            initiated_on: m.initiated_on.clone(),
            received_on: None,
            reason: clean(m.reason.as_deref()),
            row_key: key,
        },
    )?;
    tx.execute(
        "UPDATE returns SET manual = 1, awb = ?2, order_line_id = ?3 WHERE id = ?1",
        params![id, clean(m.awb.as_deref()), m.order_line_id],
    )?;
    tx.commit()?;
    Ok(id)
}

#[derive(Debug, Clone)]
pub struct Receive {
    pub good: i64,
    pub bad: i64,
    pub received_on: String,
    /// Your warehouse; empty = the first one you added.
    pub warehouse_id: Option<String>,
    pub notes: Option<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Received {
    pub missing: i64,
    pub action: String,
}

/// The parcel arrived: count good and damaged units. Good units go back on the shelf,
/// damaged ones are kept aside. Receiving again corrects the earlier count.
pub fn receive(conn: &Connection, id: &str, r: &Receive) -> Result<Received> {
    check_date(&r.received_on)?;
    let ret = get(conn, id)?;
    if ret.status == "lost" {
        return invalid("This return is marked lost. Reopen it first if it turned up.");
    }
    if r.good < 0 || r.bad < 0 || r.good + r.bad > ret.qty {
        return invalid(format!(
            "{} unit(s) were returned; good + damaged can't be more than that.",
            ret.qty
        ));
    }
    if r.good + r.bad == 0 {
        return invalid("Enter how many came back good or damaged (or mark the return lost).");
    }
    let missing = ret.qty - r.good - r.bad;
    let action = if missing > 0 || r.bad > 0 {
        if missing > 0 {
            "claim"
        } else {
            "damaged"
        }
    } else {
        "restocked"
    };
    let tx = crate::db::atomic(conn)?;
    // Channel-shipped orders come back to the channel's warehouse: no stock moves of yours.
    let mut wh = None;
    if ret.fulfilment == "seller" {
        let w = match clean(r.warehouse_id.as_deref()) {
            Some(w) => w,
            None => stock::default_warehouse(&tx)?.ok_or_else(|| {
                ReturnError::Invalid("Add your warehouse first (Catalogue → Warehouses).".into())
            })?,
        };
        let Some(product) = ret.product_id.clone() else {
            return invalid(
                "This item isn't linked to one of your products, so it can't go back on the shelf. \
                 Link it in Catalogue → Listings first.",
            );
        };
        // Replace any earlier count for this return.
        tx.execute("DELETE FROM stock_moves WHERE return_id = ?1", [id])?;
        for (part, per) in stock::expand(&tx, &product)? {
            for (n, cond) in [(r.good, Condition::Good), (r.bad, Condition::Bad)] {
                if n == 0 {
                    continue;
                }
                let mut m = NewMove::new(&part, &w, n * per, MoveKind::Return, &r.received_on);
                m.condition = cond;
                m.return_id = Some(id.to_string());
                m.order_id = ret.order_id.clone();
                m.row_key = Some(format!("return:{id}:{part}:{}", cond.as_str()));
                stock::add_move(&tx, &m)?;
            }
        }
        wh = Some(w);
    }
    tx.execute(
        "UPDATE returns SET status = 'received', good_qty = ?2, bad_qty = ?3, received_on = ?4,
            warehouse_id = coalesce(?5, warehouse_id), action = ?6,
            notes = coalesce(?7, notes) WHERE id = ?1",
        params![
            id,
            r.good,
            r.bad,
            r.received_on,
            wh,
            action,
            clean(r.notes.as_deref())
        ],
    )?;
    // Every unit of every line back → the order counts as returned.
    if let Some(oid) = &ret.order_id {
        tx.execute(
            "UPDATE orders SET status = 'returned', updated_at = ?2 WHERE id = ?1
               AND NOT EXISTS (SELECT 1 FROM order_lines ol WHERE ol.order_id = ?1 AND ol.qty >
                   (SELECT coalesce(sum(r.good_qty + r.bad_qty), 0) FROM returns r
                    WHERE r.order_line_id = ol.id AND r.status = 'received'))",
            params![oid, chrono::Utc::now().to_rfc3339()],
        )?;
    }
    tx.commit()?;
    Ok(Received {
        missing,
        action: action.into(),
    })
}

/// The courier or channel lost it. The money check raises it as a claim.
pub fn mark_lost(conn: &Connection, id: &str, notes: Option<&str>) -> Result<()> {
    let ret = get(conn, id)?;
    if ret.status != "expected" {
        return invalid("Only a return still on its way can be marked lost.");
    }
    conn.execute(
        "UPDATE returns SET status = 'lost', action = 'claim', notes = coalesce(?2, notes) WHERE id = ?1",
        params![id, clean(notes)],
    )?;
    Ok(())
}

/// Undo "lost" (it turned up after all).
pub fn reopen(conn: &Connection, id: &str) -> Result<()> {
    let n = conn.execute(
        "UPDATE returns SET status = 'expected', action = NULL WHERE id = ?1 AND status = 'lost'",
        [id],
    )?;
    if n == 0 {
        return invalid("Only a return marked lost can be reopened.");
    }
    Ok(())
}

/// Damaged units dealt with (claimed, repaired or thrown away): stop flagging this return.
pub fn close(conn: &Connection, id: &str) -> Result<()> {
    let n = conn.execute(
        "UPDATE returns SET action = 'done' WHERE id = ?1 AND status = 'received'",
        [id],
    )?;
    if n == 0 {
        return invalid("Receive the return first.");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::{self, ProductInput};
    use crate::channels::Fulfilment;
    use crate::orders::{self, ManualLine, ManualOrder};
    use crate::profiles::{self, ProfileInput};
    use crate::workspace::testing::new_workspace;

    #[test]
    fn record_receive_restock_and_lost() {
        let ws = new_workspace("returns");
        let c = &ws.conn;
        let wh = catalog::add_own_warehouse(c, "Main", None, None).unwrap();
        let site = profiles::save(
            c,
            None,
            &ProfileInput::new("Website", "woocommerce", Fulfilment::Seller),
        )
        .unwrap();
        let shoe = catalog::save_product(
            c,
            None,
            &ProductInput {
                sku: "SHOE-9".into(),
                title: "Shoe".into(),
                ..Default::default()
            },
        )
        .unwrap();
        stock::count_stock(c, &shoe, &wh, 5, "2026-12-01", None).unwrap();
        let oid = orders::create_manual(
            c,
            &ManualOrder {
                profile_id: site.clone(),
                channel_order_id: Some("W-100".into()),
                order_date: "2026-12-01".into(),
                payment: Some("prepaid".into()),
                buyer_name: None,
                ship_to_city: None,
                ship_to_state: None,
                ship_to_pincode: None,
                ship_by: None,
                shipping_paise: 0,
                notes: None,
                lines: vec![ManualLine {
                    product_id: shoe.clone(),
                    qty: 3,
                    price_paise: 300000,
                }],
            },
        )
        .unwrap();
        orders::pack(c, &oid, &[]).unwrap();
        orders::dispatch(c, std::slice::from_ref(&oid), "2026-12-02").unwrap();
        assert_eq!(stock::on_hand(c, &shoe, &wh).unwrap(), (2, 0));

        let line = orders::get(c, &oid).unwrap().items[0].line_id.clone();
        let mk = |qty| NewManualReturn {
            order_id: oid.clone(),
            order_line_id: line.clone(),
            qty,
            kind: ReturnKind::Customer,
            initiated_on: "2026-12-04".into(),
            reason: Some("size".into()),
            awb: Some("RET1".into()),
        };
        assert!(create_manual(c, &mk(4)).is_err(), "more than was sold");
        let r = create_manual(c, &mk(3)).unwrap();
        assert!(
            create_manual(c, &mk(1)).is_err(),
            "all 3 already coming back"
        );
        assert_eq!(find_by_scan(c, "ret1").unwrap()[0].id, r);
        assert_eq!(counts(c, "2026-12-05", 45).unwrap().expected, 1);

        assert!(receive(
            c,
            &r,
            &Receive {
                good: 3,
                bad: 1,
                received_on: "2026-12-08".into(),
                warehouse_id: None,
                notes: None
            }
        )
        .is_err());
        let got = receive(
            c,
            &r,
            &Receive {
                good: 1,
                bad: 1,
                received_on: "2026-12-08".into(),
                warehouse_id: None,
                notes: None,
            },
        )
        .unwrap();
        assert_eq!(
            got,
            Received {
                missing: 1,
                action: "claim".into()
            }
        );
        assert_eq!(stock::on_hand(c, &shoe, &wh).unwrap(), (3, 1));
        // Recount replaces, doesn't add.
        let got = receive(
            c,
            &r,
            &Receive {
                good: 3,
                bad: 0,
                received_on: "2026-12-08".into(),
                warehouse_id: None,
                notes: None,
            },
        )
        .unwrap();
        assert_eq!(got.action, "restocked");
        assert_eq!(stock::on_hand(c, &shoe, &wh).unwrap(), (5, 0));
        assert_eq!(orders::get(c, &oid).unwrap().status, "returned");
        assert!(mark_lost(c, &r, None).is_err());
        close(c, &r).unwrap();

        // A second order's return goes missing.
        let o2 = orders::create_manual(
            c,
            &ManualOrder {
                profile_id: site,
                channel_order_id: Some("W-101".into()),
                order_date: "2026-12-01".into(),
                payment: None,
                buyer_name: None,
                ship_to_city: None,
                ship_to_state: None,
                ship_to_pincode: None,
                ship_by: None,
                shipping_paise: 0,
                notes: None,
                lines: vec![ManualLine {
                    product_id: shoe,
                    qty: 1,
                    price_paise: 100000,
                }],
            },
        )
        .unwrap();
        let l2 = orders::get(c, &o2).unwrap().items[0].line_id.clone();
        let r2 = create_manual(
            c,
            &NewManualReturn {
                order_id: o2,
                order_line_id: l2,
                qty: 1,
                kind: ReturnKind::Undelivered,
                initiated_on: "2026-10-01".into(),
                reason: None,
                awb: None,
            },
        )
        .unwrap();
        assert_eq!(counts(c, "2026-12-05", 45).unwrap().overdue, 1);
        mark_lost(c, &r2, Some("courier says delivered")).unwrap();
        assert_eq!(get(c, &r2).unwrap().status, "lost");
        reopen(c, &r2).unwrap();
        assert_eq!(
            list(
                c,
                &ReturnFilter {
                    status: Some("expected".into()),
                    ..Default::default()
                }
            )
            .unwrap()
            .len(),
            1
        );
    }
}
