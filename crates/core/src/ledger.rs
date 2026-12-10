//! The common ledger. Every channel connector and file importer ends here: it describes
//! orders, money movements and returns with these types, and this module stores them
//! idempotently and links them together. Nothing below this line knows which channel the
//! data came from.

use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};

use crate::catalog;
use crate::channels::Fulfilment;

#[derive(Debug, thiserror::Error)]
pub enum LedgerError {
    #[error("This file was already imported on {0}.")]
    DuplicateFile(String),
    #[error("{0}")]
    Invalid(String),
    #[error(transparent)]
    Catalog(#[from] catalog::CatalogError),
    #[error("database error: {0}")]
    Db(#[from] rusqlite::Error),
}

type Result<T> = std::result::Result<T, LedgerError>;

fn now() -> String {
    chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
}
fn new_id() -> String {
    uuid::Uuid::now_v7().to_string()
}
fn check_date(d: &str) -> Result<()> {
    chrono::NaiveDate::parse_from_str(d, "%Y-%m-%d")
        .map(|_| ())
        .map_err(|_| LedgerError::Invalid(format!("\"{d}\" is not a date like 2026-04-01")))
}

/// What a money movement is, in channel-neutral terms. Sign of the amount: + to you, − from you.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Event {
    /// Item price paid by the buyer (incl. GST).
    Sale,
    /// Shipping charged to the buyer.
    ShippingIncome,
    /// Promotions / discounts you fund (negative).
    Promotion,
    /// Referral fee / commission.
    Commission,
    /// Fixed or closing fee per item.
    FixedFee,
    /// Weight handling, pick & pack, shipping fee charged by the channel.
    ShippingFee,
    /// Payment collection / gateway fee.
    CollectionFee,
    /// Storage and other channel fees.
    StorageFee,
    OtherFee,
    /// GST on channel fees (input credit for you).
    FeeGst,
    /// Money returned to the buyer (negative).
    Refund,
    /// Fees on a return (reverse shipping etc.).
    ReturnFee,
    /// Channel paid you for lost/damaged stock or a claim.
    Reimbursement,
    /// GST TCS withheld by the channel (negative).
    Tcs,
    /// Income-tax TDS (194-O) withheld by the channel (negative).
    Tds,
    AdSpend,
    Adjustment,
    /// Money sent to your bank. Not income or expense; used to tie out settlements.
    Payout,
}

impl Event {
    pub const ALL: [Event; 18] = [
        Event::Sale,
        Event::ShippingIncome,
        Event::Promotion,
        Event::Commission,
        Event::FixedFee,
        Event::ShippingFee,
        Event::CollectionFee,
        Event::StorageFee,
        Event::OtherFee,
        Event::FeeGst,
        Event::Refund,
        Event::ReturnFee,
        Event::Reimbursement,
        Event::Tcs,
        Event::Tds,
        Event::AdSpend,
        Event::Adjustment,
        Event::Payout,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Event::Sale => "sale",
            Event::ShippingIncome => "shipping_income",
            Event::Promotion => "promotion",
            Event::Commission => "commission",
            Event::FixedFee => "fixed_fee",
            Event::ShippingFee => "shipping_fee",
            Event::CollectionFee => "collection_fee",
            Event::StorageFee => "storage_fee",
            Event::OtherFee => "other_fee",
            Event::FeeGst => "fee_gst",
            Event::Refund => "refund",
            Event::ReturnFee => "return_fee",
            Event::Reimbursement => "reimbursement",
            Event::Tcs => "tcs",
            Event::Tds => "tds",
            Event::AdSpend => "ad_spend",
            Event::Adjustment => "adjustment",
            Event::Payout => "payout",
        }
    }

    pub fn parse(s: &str) -> Option<Event> {
        Self::ALL.into_iter().find(|e| e.as_str() == s)
    }
}

// ------------------------------------------------------------------ sources

#[derive(Debug, Clone)]
pub struct NewSource<'a> {
    pub profile_id: Option<&'a str>,
    pub kind: &'a str, // file | api | manual
    pub label: &'a str,
    pub sha256: Option<&'a str>,
    pub report_type: Option<&'a str>,
}

/// Register where data came from. The same file (by SHA-256) is refused the second time.
pub fn add_source(conn: &Connection, s: &NewSource<'_>) -> Result<String> {
    if let Some(sha) = s.sha256 {
        if let Some(when) = conn
            .query_row(
                "SELECT imported_at FROM sources WHERE sha256 = ?1",
                [sha],
                |r| r.get::<_, String>(0),
            )
            .optional()?
        {
            return Err(LedgerError::DuplicateFile(when[..10].to_string()));
        }
    }
    let id = new_id();
    conn.execute(
        "INSERT INTO sources (id, profile_id, kind, label, sha256, report_type, imported_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![
            id,
            s.profile_id,
            s.kind,
            s.label,
            s.sha256,
            s.report_type,
            now()
        ],
    )?;
    Ok(id)
}

// ------------------------------------------------------------------ orders

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OrderStatus {
    Pending,
    Shipped,
    Delivered,
    Cancelled,
    Returned,
}

impl OrderStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            OrderStatus::Pending => "pending",
            OrderStatus::Shipped => "shipped",
            OrderStatus::Delivered => "delivered",
            OrderStatus::Cancelled => "cancelled",
            OrderStatus::Returned => "returned",
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct NewLine {
    /// The channel's order-item id; use the SKU if the channel has none.
    pub line_ref: String,
    pub channel_sku: String,
    pub channel_item_id: Option<String>,
    pub title: Option<String>,
    pub qty: i64,
    pub item_price_paise: i64,
    pub shipping_paise: i64,
    pub discount_paise: i64,
}

#[derive(Debug, Clone)]
pub struct NewOrder {
    pub channel_order_id: String,
    pub order_date: String,
    pub status: OrderStatus,
    pub fulfilment: Option<Fulfilment>,
    /// Channel fulfilment centre code (e.g. FBA "BLR7"); created as a warehouse if new.
    pub warehouse_code: Option<String>,
    pub ship_to_state: Option<String>,
    pub ship_to_pincode: Option<String>,
    pub buyer_gstin: Option<String>,
    pub invoice_no: Option<String>,
    pub lines: Vec<NewLine>,
}

/// Insert or update an order and its lines. Re-sending the same order updates it in place.
/// A later "pending" never overwrites a more advanced status.
pub fn upsert_order(
    conn: &Connection,
    profile_id: &str,
    source_id: Option<&str>,
    o: &NewOrder,
) -> Result<String> {
    check_date(&o.order_date)?;
    let oid = o.channel_order_id.trim();
    if oid.is_empty() || o.lines.is_empty() {
        return Err(LedgerError::Invalid(
            "An order needs an order id and at least one item.".into(),
        ));
    }
    if o.lines.iter().any(|l| l.qty <= 0) {
        return Err(LedgerError::Invalid(format!(
            "Order {oid} has an item with quantity 0."
        )));
    }
    let tx = crate::db::atomic(conn)?;
    let wh = match o.warehouse_code.as_deref().filter(|c| !c.trim().is_empty()) {
        Some(code) => Some(catalog::channel_warehouse(&tx, profile_id, code)?),
        None => None,
    };
    let ts = now();
    tx.execute(
        "INSERT INTO orders (id, profile_id, channel_order_id, order_date, status, fulfilment, warehouse_id,
            ship_to_state, ship_to_pincode, buyer_gstin, invoice_no, source_id, created_at, updated_at, stage)
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?13,
            -- First seen: the channel ships it, or it's already history -> nothing for you to do.
            CASE WHEN ?5 = 'cancelled' THEN 'cancelled'
                 WHEN ?5 <> 'pending' THEN 'done'
                 WHEN coalesce(?6, (SELECT fulfilment FROM profiles WHERE id = ?2)) = 'channel' THEN 'done'
                 ELSE 'new' END)
         ON CONFLICT(profile_id, channel_order_id) DO UPDATE SET
            status = CASE WHEN excluded.status = 'pending' THEN orders.status ELSE excluded.status END,
            -- Seen again: the channel cancelled it before you dispatched, or says it has left.
            stage = CASE
                WHEN orders.stage IN ('new', 'picking', 'packed', 'ready') AND excluded.status = 'cancelled'
                    THEN 'cancelled'
                WHEN orders.stage IN ('new', 'picking', 'packed', 'ready')
                     AND excluded.status IN ('shipped', 'delivered', 'returned')
                    THEN 'dispatched'
                ELSE orders.stage END,
            fulfilment = coalesce(excluded.fulfilment, orders.fulfilment),
            warehouse_id = coalesce(excluded.warehouse_id, orders.warehouse_id),
            ship_to_state = coalesce(excluded.ship_to_state, orders.ship_to_state),
            ship_to_pincode = coalesce(excluded.ship_to_pincode, orders.ship_to_pincode),
            buyer_gstin = coalesce(excluded.buyer_gstin, orders.buyer_gstin),
            invoice_no = coalesce(excluded.invoice_no, orders.invoice_no),
            updated_at = excluded.updated_at",
        params![new_id(), profile_id, oid, o.order_date, o.status.as_str(), o.fulfilment.map(Fulfilment::as_str),
            wh, o.ship_to_state, o.ship_to_pincode, o.buyer_gstin, o.invoice_no, source_id, ts],
    )?;
    let order_id: String = tx.query_row(
        "SELECT id FROM orders WHERE profile_id = ?1 AND channel_order_id = ?2",
        params![profile_id, oid],
        |r| r.get(0),
    )?;
    for l in &o.lines {
        let listing = catalog::upsert_listing(
            &tx,
            profile_id,
            &l.channel_sku,
            l.channel_item_id.as_deref(),
            l.title.as_deref(),
        )?;
        let line_ref = if l.line_ref.trim().is_empty() {
            l.channel_sku.trim()
        } else {
            l.line_ref.trim()
        };
        tx.execute(
            "INSERT INTO order_lines (id, order_id, line_ref, listing_id, channel_sku, qty, item_price_paise,
                shipping_paise, discount_paise)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9)
             ON CONFLICT(order_id, line_ref) DO UPDATE SET listing_id = excluded.listing_id,
                qty = excluded.qty, item_price_paise = excluded.item_price_paise,
                shipping_paise = excluded.shipping_paise, discount_paise = excluded.discount_paise",
            params![new_id(), order_id, line_ref, listing, l.channel_sku.trim(), l.qty, l.item_price_paise,
                l.shipping_paise, l.discount_paise],
        )?;
    }
    link(&tx, profile_id)?;
    tx.commit()?;
    Ok(order_id)
}

// ------------------------------------------------------------------ money

#[derive(Debug, Clone)]
pub struct NewEntry {
    pub posted_on: String,
    pub event: Event,
    pub amount_paise: i64,
    pub channel_order_id: Option<String>,
    /// Order-item id or channel SKU, to tie the money to one line.
    pub line_ref: Option<String>,
    pub settlement_ref: Option<String>,
    pub description: Option<String>,
    /// Stable key from the source (e.g. settlement id + row number, or the channel's
    /// transaction id). The same key twice is skipped.
    pub row_key: String,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct ImportCount {
    pub added: usize,
    pub skipped: usize,
}

pub fn add_entries(
    conn: &Connection,
    profile_id: &str,
    source_id: Option<&str>,
    entries: &[NewEntry],
) -> Result<ImportCount> {
    let tx = crate::db::atomic(conn)?;
    let mut n = ImportCount::default();
    {
        let mut st = tx.prepare(
            "INSERT OR IGNORE INTO ledger_entries (id, profile_id, posted_on, event, amount_paise,
                channel_order_id, line_ref, settlement_ref, description, source_id, row_key)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11)",
        )?;
        for e in entries {
            check_date(&e.posted_on)?;
            if e.row_key.trim().is_empty() {
                return Err(LedgerError::Invalid("A ledger row has no key.".into()));
            }
            let key = format!("{profile_id}:{}", e.row_key.trim());
            let added = st.execute(params![
                new_id(),
                profile_id,
                e.posted_on,
                e.event.as_str(),
                e.amount_paise,
                e.channel_order_id.as_deref().map(str::trim),
                e.line_ref.as_deref().map(str::trim),
                e.settlement_ref,
                e.description,
                source_id,
                key
            ])?;
            if added == 1 {
                n.added += 1
            } else {
                n.skipped += 1
            }
        }
    }
    link(&tx, profile_id)?;
    tx.commit()?;
    Ok(n)
}

// ------------------------------------------------------------------ returns

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReturnKind {
    /// The buyer sent it back.
    Customer,
    /// Never delivered (RTO): came back from the courier.
    Undelivered,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReturnStatus {
    Expected,
    Received,
    Lost,
}

#[derive(Debug, Clone)]
pub struct NewReturn {
    pub channel_order_id: String,
    pub line_ref: Option<String>,
    pub channel_return_id: Option<String>,
    pub kind: ReturnKind,
    pub status: ReturnStatus,
    pub qty: i64,
    pub good_qty: i64,
    pub bad_qty: i64,
    pub initiated_on: String,
    pub received_on: Option<String>,
    pub reason: Option<String>,
    pub row_key: String,
}

/// Insert or update a return. Later information (received, good/bad quantity) replaces earlier.
pub fn upsert_return(
    conn: &Connection,
    profile_id: &str,
    source_id: Option<&str>,
    r: &NewReturn,
) -> Result<String> {
    check_date(&r.initiated_on)?;
    if let Some(d) = &r.received_on {
        check_date(d)?;
    }
    if r.qty <= 0 || r.good_qty < 0 || r.bad_qty < 0 || r.good_qty + r.bad_qty > r.qty {
        return Err(LedgerError::Invalid(format!(
            "Return for order {} has impossible quantities.",
            r.channel_order_id
        )));
    }
    let key = format!("{profile_id}:{}", r.row_key.trim());
    let kind = match r.kind {
        ReturnKind::Customer => "customer",
        ReturnKind::Undelivered => "undelivered",
    };
    let status = match r.status {
        ReturnStatus::Expected => "expected",
        ReturnStatus::Received => "received",
        ReturnStatus::Lost => "lost",
    };
    let tx = crate::db::atomic(conn)?;
    tx.execute(
        "INSERT INTO returns (id, profile_id, channel_order_id, line_ref, channel_return_id, kind, status, qty,
            good_qty, bad_qty, initiated_on, received_on, reason, source_id, row_key)
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15)
         ON CONFLICT(row_key) DO UPDATE SET status = excluded.status, good_qty = excluded.good_qty,
            bad_qty = excluded.bad_qty, received_on = coalesce(excluded.received_on, returns.received_on),
            reason = coalesce(excluded.reason, returns.reason)",
        params![new_id(), profile_id, r.channel_order_id.trim(), r.line_ref, r.channel_return_id, kind, status,
            r.qty, r.good_qty, r.bad_qty, r.initiated_on, r.received_on, r.reason, source_id, key],
    )?;
    let id: String = tx.query_row("SELECT id FROM returns WHERE row_key = ?1", [&key], |r| {
        r.get(0)
    })?;
    link(&tx, profile_id)?;
    tx.commit()?;
    Ok(id)
}

// ------------------------------------------------------------------ linking

/// Tie money and returns to orders and lines, whichever arrived first. A row matches a line
/// by order-item id or SKU; if the order has a single line, order-level rows go to it.
pub fn link(conn: &Connection, profile_id: &str) -> Result<()> {
    conn.execute(
        "UPDATE ledger_entries SET order_id = (SELECT o.id FROM orders o
            WHERE o.profile_id = ledger_entries.profile_id AND o.channel_order_id = ledger_entries.channel_order_id)
         WHERE profile_id = ?1 AND order_id IS NULL AND channel_order_id IS NOT NULL",
        [profile_id],
    )?;
    for table in ["ledger_entries", "returns"] {
        let order = if table == "returns" {
            "(SELECT o.id FROM orders o WHERE o.profile_id = t.profile_id AND o.channel_order_id = t.channel_order_id)"
        } else {
            "t.order_id"
        };
        conn.execute(
            &format!(
                "UPDATE {table} AS t SET order_line_id = coalesce(
                    (SELECT l.id FROM order_lines l WHERE l.order_id = {order} AND l.line_ref = t.line_ref),
                    (SELECT l.id FROM order_lines l WHERE l.order_id = {order} AND l.channel_sku = t.line_ref LIMIT 1),
                    (SELECT l.id FROM order_lines l WHERE l.order_id = {order}
                        AND (SELECT count(*) FROM order_lines x WHERE x.order_id = {order}) = 1))
                 WHERE t.profile_id = ?1 AND t.order_line_id IS NULL"
            ),
            [profile_id],
        )?;
    }
    Ok(())
}

/// Totals by event for one order line (or one order when line is None).
pub fn totals_by_event(conn: &Connection, order_line_id: &str) -> Result<Vec<(Event, i64)>> {
    let mut st = conn.prepare(
        "SELECT event, sum(amount_paise) FROM ledger_entries WHERE order_line_id = ?1 GROUP BY event",
    )?;
    let rows = st.query_map([order_line_id], |r| {
        Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?))
    })?;
    let mut out = Vec::new();
    for r in rows {
        let (e, v) = r?;
        if let Some(e) = Event::parse(&e) {
            out.push((e, v));
        }
    }
    Ok(out)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::profiles::{self, ProfileInput};
    use crate::workspace::testing::new_workspace;

    pub fn entry(
        key: &str,
        order: &str,
        line: Option<&str>,
        event: Event,
        amount: i64,
    ) -> NewEntry {
        NewEntry {
            posted_on: "2026-05-20".into(),
            event,
            amount_paise: amount,
            channel_order_id: Some(order.into()),
            line_ref: line.map(str::to_string),
            settlement_ref: Some("S1".into()),
            description: None,
            row_key: key.into(),
        }
    }

    pub fn order(id: &str, lines: &[(&str, &str, i64, i64)]) -> NewOrder {
        NewOrder {
            channel_order_id: id.into(),
            order_date: "2026-05-10".into(),
            status: OrderStatus::Shipped,
            fulfilment: Some(Fulfilment::Channel),
            warehouse_code: Some("BLR7".into()),
            ship_to_state: Some("KA".into()),
            ship_to_pincode: None,
            buyer_gstin: None,
            invoice_no: None,
            lines: lines
                .iter()
                .map(|(r, sku, qty, price)| NewLine {
                    line_ref: r.to_string(),
                    channel_sku: sku.to_string(),
                    qty: *qty,
                    item_price_paise: *price,
                    ..Default::default()
                })
                .collect(),
        }
    }

    #[test]
    fn money_before_order_links_later_and_reimport_is_idempotent() {
        let ws = new_workspace("ledger");
        let c = &ws.conn;
        let p = profiles::save(
            c,
            None,
            &ProfileInput::new("A", "amazon.in", Fulfilment::Channel),
        )
        .unwrap();

        // Settlement arrives first.
        let rows = [
            entry("S1:1", "402-1", Some("SKU-A"), Event::Sale, 50_000),
            entry("S1:2", "402-1", Some("SKU-A"), Event::Commission, -5_000),
            entry("S1:3", "402-1", None, Event::ShippingFee, -6_300),
        ];
        assert_eq!(
            add_entries(c, &p, None, &rows).unwrap(),
            ImportCount {
                added: 3,
                skipped: 0
            }
        );
        assert_eq!(
            add_entries(c, &p, None, &rows).unwrap(),
            ImportCount {
                added: 0,
                skipped: 3
            }
        );

        let oid = upsert_order(
            c,
            &p,
            None,
            &order("402-1", &[("item-1", "SKU-A", 1, 50_000)]),
        )
        .unwrap();
        let line: String = c
            .query_row(
                "SELECT id FROM order_lines WHERE order_id = ?1",
                [&oid],
                |r| r.get(0),
            )
            .unwrap();
        let t = totals_by_event(c, &line).unwrap();
        assert_eq!(
            t.len(),
            3,
            "all three rows linked to the single line: {t:?}"
        );

        // Re-sending the order with an older status keeps the newer one; warehouse auto-created.
        let mut again = order("402-1", &[("item-1", "SKU-A", 1, 50_000)]);
        again.status = OrderStatus::Pending;
        assert_eq!(upsert_order(c, &p, None, &again).unwrap(), oid);
        let (status, wh): (String, Option<String>) = c
            .query_row(
                "SELECT status, warehouse_id FROM orders WHERE id = ?1",
                [&oid],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!(status, "shipped");
        assert!(wh.is_some());

        // Unknown SKU became an unmapped listing.
        let l = catalog::list_listings(c, Some(&p), Some(catalog::ListingState::Unmapped)).unwrap();
        assert_eq!(l.len(), 1);

        // Same file twice is refused.
        let s = NewSource {
            profile_id: Some(&p),
            kind: "file",
            label: "x.txt",
            sha256: Some("abc"),
            report_type: None,
        };
        add_source(c, &s).unwrap();
        assert!(matches!(
            add_source(c, &s),
            Err(LedgerError::DuplicateFile(_))
        ));

        // Returns link by SKU on multi-line orders.
        upsert_order(
            c,
            &p,
            None,
            &order("402-2", &[("i1", "SKU-A", 1, 100), ("i2", "SKU-B", 1, 100)]),
        )
        .unwrap();
        let r = upsert_return(
            c,
            &p,
            None,
            &NewReturn {
                channel_order_id: "402-2".into(),
                line_ref: Some("SKU-B".into()),
                channel_return_id: None,
                kind: ReturnKind::Customer,
                status: ReturnStatus::Expected,
                qty: 1,
                good_qty: 0,
                bad_qty: 0,
                initiated_on: "2026-05-15".into(),
                received_on: None,
                reason: None,
                row_key: "R1".into(),
            },
        )
        .unwrap();
        let sku: String = c.query_row("SELECT l.channel_sku FROM returns r JOIN order_lines l ON l.id = r.order_line_id WHERE r.id = ?1", [&r], |x| x.get(0)).unwrap();
        assert_eq!(sku, "SKU-B");
    }
}
