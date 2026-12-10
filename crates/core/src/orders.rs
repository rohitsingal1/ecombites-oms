//! Working through orders you ship yourself: new → picklist → packed → ready (courier and
//! AWB) → dispatched. Also orders you type in (website, phone, shop), cancelling, and finding
//! an order by scanning its order id, AWB or invoice number.
//!
//! `orders.status` stays what the channel says; `orders.stage` is your own work on it.

use std::collections::BTreeMap;

use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};

use crate::catalog;
use crate::ledger::{self, NewLine, NewOrder, OrderStatus};
use crate::stock::{self, StockError};

#[derive(Debug, thiserror::Error)]
pub enum OrderError {
    #[error("{0}")]
    Invalid(String),
    #[error("Order not found.")]
    NotFound,
    #[error(transparent)]
    Ledger(#[from] ledger::LedgerError),
    #[error(transparent)]
    Catalog(#[from] catalog::CatalogError),
    #[error(transparent)]
    Stock(#[from] StockError),
    #[error("database error: {0}")]
    Db(#[from] rusqlite::Error),
}

type Result<T> = std::result::Result<T, OrderError>;

fn now() -> String {
    chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
}
fn new_id() -> String {
    uuid::Uuid::now_v7().to_string()
}
fn invalid<T>(m: impl Into<String>) -> Result<T> {
    Err(OrderError::Invalid(m.into()))
}
fn clean(s: &Option<String>) -> Option<String> {
    s.as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, PartialOrd, Ord)]
#[serde(rename_all = "snake_case")]
pub enum Stage {
    New,
    Picking,
    Packed,
    Ready,
    Dispatched,
    Done,
    Cancelled,
}

impl Stage {
    pub const ALL: [Stage; 7] = [
        Stage::New,
        Stage::Picking,
        Stage::Packed,
        Stage::Ready,
        Stage::Dispatched,
        Stage::Done,
        Stage::Cancelled,
    ];
    pub fn as_str(self) -> &'static str {
        match self {
            Stage::New => "new",
            Stage::Picking => "picking",
            Stage::Packed => "packed",
            Stage::Ready => "ready",
            Stage::Dispatched => "dispatched",
            Stage::Done => "done",
            Stage::Cancelled => "cancelled",
        }
    }
    pub fn parse(s: &str) -> Option<Stage> {
        Stage::ALL.into_iter().find(|x| x.as_str() == s)
    }
    fn open(self) -> bool {
        matches!(
            self,
            Stage::New | Stage::Picking | Stage::Packed | Stage::Ready
        )
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct OrderItem {
    pub line_id: String,
    pub channel_sku: String,
    pub product_id: Option<String>,
    pub product_sku: Option<String>,
    pub title: Option<String>,
    pub qty: i64,
    pub price_paise: i64,
}

#[derive(Debug, Clone, Serialize)]
pub struct OrderRow {
    pub id: String,
    pub profile_id: String,
    pub profile_name: String,
    pub channel_name: String,
    pub channel_order_id: String,
    pub order_date: String,
    pub status: String,
    pub stage: Stage,
    /// Who ships it: "seller" or "channel".
    pub fulfilment: String,
    pub payment: Option<String>,
    pub ship_by: Option<String>,
    pub buyer_name: Option<String>,
    pub ship_to_city: Option<String>,
    pub ship_to_state: Option<String>,
    pub ship_to_pincode: Option<String>,
    pub courier: Option<String>,
    pub awb: Option<String>,
    pub invoice_no: Option<String>,
    pub picklist_id: Option<String>,
    pub dispatched_on: Option<String>,
    pub notes: Option<String>,
    pub manual: bool,
    pub total_paise: i64,
    pub items: Vec<OrderItem>,
    /// Some item isn't linked to one of your products, so it can't be picked or packed.
    pub unmapped: bool,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct OrderFilter {
    pub stage: Option<Stage>,
    pub profile_id: Option<String>,
    /// Order id, AWB, invoice number, buyer name or SKU (part of it).
    pub search: Option<String>,
    /// Only orders whose ship-by date is on or before this date.
    pub ship_by_until: Option<String>,
    pub limit: Option<u32>,
}

const SELECT: &str = "SELECT o.id, o.profile_id, pr.name, m.name, o.channel_order_id, o.order_date, o.status,
        o.stage, coalesce(o.fulfilment, pr.fulfilment), o.payment, o.ship_by, o.buyer_name, o.ship_to_city,
        o.ship_to_state, o.ship_to_pincode, o.courier, o.awb, o.invoice_no, o.picklist_id, o.dispatched_on,
        o.notes, o.manual
    FROM orders o JOIN profiles pr ON pr.id = o.profile_id JOIN marketplaces m ON m.id = pr.marketplace_id";

fn row(r: &rusqlite::Row<'_>) -> rusqlite::Result<OrderRow> {
    Ok(OrderRow {
        id: r.get(0)?,
        profile_id: r.get(1)?,
        profile_name: r.get(2)?,
        channel_name: r.get(3)?,
        channel_order_id: r.get(4)?,
        order_date: r.get(5)?,
        status: r.get(6)?,
        stage: Stage::parse(&r.get::<_, String>(7)?).unwrap_or(Stage::Done),
        fulfilment: r.get(8)?,
        payment: r.get(9)?,
        ship_by: r.get(10)?,
        buyer_name: r.get(11)?,
        ship_to_city: r.get(12)?,
        ship_to_state: r.get(13)?,
        ship_to_pincode: r.get(14)?,
        courier: r.get(15)?,
        awb: r.get(16)?,
        invoice_no: r.get(17)?,
        picklist_id: r.get(18)?,
        dispatched_on: r.get(19)?,
        notes: r.get(20)?,
        manual: r.get(21)?,
        total_paise: 0,
        items: vec![],
        unmapped: false,
    })
}

fn fill_items(conn: &Connection, rows: &mut [OrderRow]) -> Result<()> {
    let mut st = conn.prepare(
        "SELECT ol.id, ol.channel_sku, li.product_id, p.sku, coalesce(p.title, li.title), ol.qty,
                ol.item_price_paise + ol.shipping_paise - ol.discount_paise
         FROM order_lines ol LEFT JOIN listings li ON li.id = ol.listing_id
         LEFT JOIN products p ON p.id = li.product_id
         WHERE ol.order_id = ?1 ORDER BY ol.line_ref",
    )?;
    for o in rows.iter_mut() {
        let items: Vec<OrderItem> = st
            .query_map([&o.id], |r| {
                Ok(OrderItem {
                    line_id: r.get(0)?,
                    channel_sku: r.get(1)?,
                    product_id: r.get(2)?,
                    product_sku: r.get(3)?,
                    title: r.get(4)?,
                    qty: r.get(5)?,
                    price_paise: r.get(6)?,
                })
            })?
            .collect::<std::result::Result<_, _>>()?;
        o.total_paise = items.iter().map(|i| i.price_paise).sum();
        o.unmapped = items.iter().any(|i| i.product_id.is_none());
        o.items = items;
    }
    Ok(())
}

pub fn list(conn: &Connection, f: &OrderFilter) -> Result<Vec<OrderRow>> {
    let search = clean(&f.search).map(|s| format!("%{}%", s.replace(['%', '_'], "")));
    let sql = format!(
        "{SELECT}
         WHERE (?1 IS NULL OR o.stage = ?1) AND (?2 IS NULL OR o.profile_id = ?2)
           AND (?3 IS NULL OR o.channel_order_id LIKE ?3 OR o.awb LIKE ?3 OR o.invoice_no LIKE ?3
                OR o.buyer_name LIKE ?3
                OR EXISTS (SELECT 1 FROM order_lines x LEFT JOIN listings xl ON xl.id = x.listing_id
                           LEFT JOIN products xp ON xp.id = xl.product_id
                           WHERE x.order_id = o.id AND (x.channel_sku LIKE ?3 OR xp.sku LIKE ?3)))
           AND (?4 IS NULL OR (o.ship_by IS NOT NULL AND o.ship_by <= ?4))
         ORDER BY CASE WHEN o.stage IN {} THEN coalesce(o.ship_by, o.order_date) END,
                  o.order_date DESC, o.channel_order_id
         LIMIT ?5",
        stock::OPEN_STAGES
    );
    let mut st = conn.prepare(&sql)?;
    let mut rows: Vec<OrderRow> = st
        .query_map(
            params![
                f.stage.map(Stage::as_str),
                clean(&f.profile_id),
                search,
                clean(&f.ship_by_until),
                f.limit.unwrap_or(500).min(5000)
            ],
            row,
        )?
        .collect::<std::result::Result<_, _>>()?;
    fill_items(conn, &mut rows)?;
    Ok(rows)
}

pub fn get(conn: &Connection, id: &str) -> Result<OrderRow> {
    let mut rows: Vec<OrderRow> = conn
        .prepare(&format!("{SELECT} WHERE o.id = ?1"))?
        .query_map([id], row)?
        .collect::<std::result::Result<_, _>>()?;
    fill_items(conn, &mut rows)?;
    rows.pop().ok_or(OrderError::NotFound)
}

/// Exact match on order id, AWB or invoice number (what a barcode scanner types).
pub fn find_by_scan(conn: &Connection, text: &str) -> Result<Vec<OrderRow>> {
    let t = text.trim();
    if t.is_empty() {
        return Ok(vec![]);
    }
    let mut rows: Vec<OrderRow> = conn
        .prepare(&format!(
            "{SELECT} WHERE o.channel_order_id = ?1 COLLATE NOCASE OR o.awb = ?1 COLLATE NOCASE
                OR o.invoice_no = ?1 COLLATE NOCASE ORDER BY o.order_date DESC LIMIT 20"
        ))?
        .query_map([t], row)?
        .collect::<std::result::Result<_, _>>()?;
    fill_items(conn, &mut rows)?;
    Ok(rows)
}

#[derive(Debug, Clone, Default, Serialize, PartialEq)]
pub struct StageCounts {
    pub new: i64,
    pub picking: i64,
    pub packed: i64,
    pub ready: i64,
    /// Open orders whose ship-by date has passed.
    pub late: i64,
    /// Open orders to ship today.
    pub due_today: i64,
    /// Open orders with an item not linked to your products.
    pub unmapped: i64,
    pub dispatched_today: i64,
}

pub fn counts(conn: &Connection, today: &str) -> Result<StageCounts> {
    let mut c = StageCounts::default();
    let mut st = conn.prepare(&format!(
        "SELECT stage, count(*), sum(ship_by < ?1), sum(ship_by = ?1) FROM orders
         WHERE stage IN {} GROUP BY stage",
        stock::OPEN_STAGES
    ))?;
    let rows = st.query_map([today], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, i64>(1)?,
            r.get::<_, Option<i64>>(2)?.unwrap_or(0),
            r.get::<_, Option<i64>>(3)?.unwrap_or(0),
        ))
    })?;
    for x in rows {
        let (stage, n, late, due) = x?;
        match stage.as_str() {
            "new" => c.new = n,
            "picking" => c.picking = n,
            "packed" => c.packed = n,
            "ready" => c.ready = n,
            _ => {}
        }
        c.late += late;
        c.due_today += due;
    }
    c.unmapped = conn.query_row(
        &format!(
            "SELECT count(DISTINCT o.id) FROM orders o JOIN order_lines ol ON ol.order_id = o.id
             LEFT JOIN listings li ON li.id = ol.listing_id
             WHERE o.stage IN {} AND li.product_id IS NULL",
            stock::OPEN_STAGES
        ),
        [],
        |r| r.get(0),
    )?;
    c.dispatched_today = conn.query_row(
        "SELECT count(*) FROM orders WHERE stage = 'dispatched' AND dispatched_on = ?1",
        [today],
        |r| r.get(0),
    )?;
    Ok(c)
}

// ------------------------------------------------------------------ orders you type in

#[derive(Debug, Clone)]
pub struct ManualLine {
    pub product_id: String,
    pub qty: i64,
    /// Price for the whole line, including GST.
    pub price_paise: i64,
}

#[derive(Debug, Clone)]
pub struct ManualOrder {
    pub profile_id: String,
    /// Leave empty to number it automatically (M-YYYYMMDD-001).
    pub channel_order_id: Option<String>,
    pub order_date: String,
    pub payment: Option<String>,
    pub buyer_name: Option<String>,
    pub ship_to_city: Option<String>,
    pub ship_to_state: Option<String>,
    pub ship_to_pincode: Option<String>,
    pub ship_by: Option<String>,
    pub shipping_paise: i64,
    pub notes: Option<String>,
    pub lines: Vec<ManualLine>,
}

/// An order from your website, phone, WhatsApp or shop. Its items are your own SKUs.
pub fn create_manual(conn: &Connection, m: &ManualOrder) -> Result<String> {
    if m.lines.is_empty() {
        return invalid("Add at least one product.");
    }
    if m.lines.iter().any(|l| l.qty <= 0) {
        return invalid("Every product needs a quantity above 0.");
    }
    if let Some(p) = &m.payment {
        if p != "prepaid" && p != "cod" {
            return invalid("Payment must be prepaid or cash on delivery.");
        }
    }
    if let Some(pin) = clean(&m.ship_to_pincode) {
        if pin.len() != 6 || !pin.bytes().all(|b| b.is_ascii_digit()) {
            return invalid("A PIN code has 6 digits.");
        }
    }
    let tx = crate::db::atomic(conn)?;
    let oid = match clean(&m.channel_order_id) {
        Some(id) => id,
        None => next_manual_id(&tx, &m.profile_id, &m.order_date)?,
    };
    let exists: bool = tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM orders WHERE profile_id = ?1 AND channel_order_id = ?2)",
        params![m.profile_id, oid],
        |r| r.get(0),
    )?;
    if exists {
        return invalid(format!("Order {oid} already exists for this account."));
    }
    let mut lines = Vec::new();
    for (i, l) in m.lines.iter().enumerate() {
        let p = catalog::get_product(&tx, &l.product_id)?;
        lines.push(NewLine {
            line_ref: format!("{}", i + 1),
            channel_sku: p.sku.clone(),
            title: Some(p.title.clone()),
            qty: l.qty,
            item_price_paise: l.price_paise,
            shipping_paise: if i == 0 { m.shipping_paise } else { 0 },
            ..Default::default()
        });
    }
    let order_id = ledger::upsert_order(
        &tx,
        &m.profile_id,
        None,
        &NewOrder {
            channel_order_id: oid,
            order_date: m.order_date.clone(),
            status: OrderStatus::Pending,
            fulfilment: Some(crate::channels::Fulfilment::Seller),
            warehouse_code: None,
            ship_to_state: clean(&m.ship_to_state),
            ship_to_pincode: clean(&m.ship_to_pincode),
            buyer_gstin: None,
            invoice_no: None,
            lines,
        },
    )?;
    // The listing for each SKU on this account points at the product it was typed from.
    for l in &m.lines {
        let sku: String = tx.query_row(
            "SELECT sku FROM products WHERE id = ?1",
            [&l.product_id],
            |r| r.get(0),
        )?;
        tx.execute(
            "UPDATE listings SET product_id = ?3 WHERE profile_id = ?1 AND channel_sku = ?2 AND product_id IS NULL",
            params![m.profile_id, sku, l.product_id],
        )?;
    }
    tx.execute(
        "UPDATE orders SET manual = 1, stage = 'new', payment = ?2, buyer_name = ?3, ship_to_city = ?4,
            ship_by = ?5, notes = ?6 WHERE id = ?1",
        params![
            order_id,
            m.payment,
            clean(&m.buyer_name),
            clean(&m.ship_to_city),
            clean(&m.ship_by),
            clean(&m.notes)
        ],
    )?;
    tx.commit()?;
    Ok(order_id)
}

fn next_manual_id(conn: &Connection, profile_id: &str, date: &str) -> Result<String> {
    let prefix = format!("M-{}-", date.replace('-', ""));
    let n: i64 = conn.query_row(
        "SELECT count(*) FROM orders WHERE profile_id = ?1 AND channel_order_id LIKE ?2 || '%'",
        params![profile_id, prefix],
        |r| r.get(0),
    )?;
    Ok(format!("{prefix}{:03}", n + 1))
}

/// Details a connector learned about the buyer; fills only what is still empty, so the
/// seller's own edits are never overwritten by a later sync.
pub fn fill_contact(
    conn: &Connection,
    order_id: &str,
    payment: Option<&str>,
    buyer_name: Option<&str>,
    city: Option<&str>,
) -> Result<()> {
    conn.execute(
        "UPDATE orders SET payment = coalesce(payment, ?2), buyer_name = coalesce(buyer_name, ?3),
            ship_to_city = coalesce(ship_to_city, ?4) WHERE id = ?1",
        params![order_id, payment, buyer_name, city],
    )?;
    Ok(())
}

/// Ship-by date, buyer and notes can be corrected on any order still open.
#[derive(Debug, Clone, Default)]
pub struct OrderEdit {
    pub ship_by: Option<String>,
    pub payment: Option<String>,
    pub buyer_name: Option<String>,
    pub notes: Option<String>,
}

pub fn edit(conn: &Connection, id: &str, e: &OrderEdit) -> Result<()> {
    if let Some(p) = clean(&e.payment) {
        if p != "prepaid" && p != "cod" {
            return invalid("Payment must be prepaid or cash on delivery.");
        }
    }
    let n = conn.execute(
        "UPDATE orders SET ship_by = ?2, payment = ?3, buyer_name = ?4, notes = ?5, updated_at = ?6 WHERE id = ?1",
        params![id, clean(&e.ship_by), clean(&e.payment), clean(&e.buyer_name), clean(&e.notes), now()],
    )?;
    if n == 0 {
        return Err(OrderError::NotFound);
    }
    Ok(())
}

// ------------------------------------------------------------------ picking

fn load(conn: &Connection, id: &str) -> Result<OrderRow> {
    get(conn, id)
}

fn require(o: &OrderRow, allowed: &[Stage], doing: &str) -> Result<()> {
    if o.fulfilment == "channel" {
        return invalid(format!(
            "Order {} is shipped by {}, not by you.",
            o.channel_order_id, o.channel_name
        ));
    }
    if !allowed.contains(&o.stage) {
        return invalid(format!(
            "Order {} can't be {doing} now (it is {}).",
            o.channel_order_id,
            stage_words(o.stage)
        ));
    }
    Ok(())
}

pub fn stage_words(s: Stage) -> &'static str {
    match s {
        Stage::New => "new",
        Stage::Picking => "on a picklist",
        Stage::Packed => "packed",
        Stage::Ready => "ready to ship",
        Stage::Dispatched => "dispatched",
        Stage::Done => "complete",
        Stage::Cancelled => "cancelled",
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct PickItem {
    pub product_id: String,
    pub sku: String,
    pub title: String,
    pub qty: i64,
    /// Good units on the shelf in the picklist's warehouse.
    pub on_shelf: i64,
}

#[derive(Debug, Clone, Serialize)]
pub struct Picklist {
    pub id: String,
    pub name: String,
    pub warehouse_id: String,
    pub warehouse_name: String,
    pub status: String,
    pub created_at: String,
    pub orders: Vec<String>,
    pub orders_left: i64,
    pub items: Vec<PickItem>,
}

/// Put new orders on one picklist: one list per warehouse of everything to take off the
/// shelves, combos broken into their parts.
pub fn create_picklist(
    conn: &Connection,
    order_ids: &[String],
    warehouse_id: Option<&str>,
) -> Result<String> {
    if order_ids.is_empty() {
        return invalid("Choose at least one order.");
    }
    let wh = match warehouse_id {
        Some(w) => w.to_string(),
        None => stock::default_warehouse(conn)?.ok_or_else(|| {
            OrderError::Invalid("Add your warehouse first (Catalogue → Warehouses).".into())
        })?,
    };
    let tx = crate::db::atomic(conn)?;
    for id in order_ids {
        let o = load(&tx, id)?;
        require(&o, &[Stage::New], "put on a picklist")?;
        if o.unmapped {
            return invalid(format!(
                "Order {} has an item not linked to your products. Link it in Catalogue → Listings first.",
                o.channel_order_id
            ));
        }
    }
    let id = new_id();
    let n: i64 = tx.query_row("SELECT count(*) FROM picklists", [], |r| r.get(0))?;
    let name = format!("Picklist {} · {}", n + 1, crate::recon::today());
    tx.execute(
        "INSERT INTO picklists (id, name, warehouse_id, created_at) VALUES (?1,?2,?3,?4)",
        params![id, name, wh, now()],
    )?;
    for oid in order_ids {
        tx.execute(
            "UPDATE orders SET stage = 'picking', picklist_id = ?2, updated_at = ?3,
                warehouse_id = CASE WHEN (SELECT kind FROM warehouses WHERE id = orders.warehouse_id) = 'own'
                                    THEN warehouse_id ELSE ?4 END
             WHERE id = ?1",
            params![oid, id, now(), wh],
        )?;
    }
    tx.commit()?;
    Ok(id)
}

pub fn picklist(conn: &Connection, id: &str) -> Result<Picklist> {
    let (name, wh, wh_name, status, created_at): (String, String, String, String, String) = conn
        .query_row(
            "SELECT p.name, p.warehouse_id, w.name, p.status, p.created_at FROM picklists p
             JOIN warehouses w ON w.id = p.warehouse_id WHERE p.id = ?1",
            [id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
        )
        .optional()?
        .ok_or(OrderError::NotFound)?;
    let mut st = conn.prepare(
        "SELECT o.channel_order_id, o.stage FROM orders o WHERE o.picklist_id = ?1 ORDER BY o.channel_order_id",
    )?;
    let os: Vec<(String, String)> = st
        .query_map([id], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<std::result::Result<_, _>>()?;
    let mut need: BTreeMap<String, i64> = BTreeMap::new();
    let mut st = conn.prepare(
        "SELECT li.product_id, sum(ol.qty) FROM orders o JOIN order_lines ol ON ol.order_id = o.id
         JOIN listings li ON li.id = ol.listing_id
         WHERE o.picklist_id = ?1 AND o.stage = 'picking' AND li.product_id IS NOT NULL GROUP BY li.product_id",
    )?;
    let rows: Vec<(String, i64)> = st
        .query_map([id], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<std::result::Result<_, _>>()?;
    for (pid, q) in rows {
        for (part, per) in stock::expand(conn, &pid)? {
            *need.entry(part).or_default() += q * per;
        }
    }
    let mut items = Vec::new();
    for (pid, qty) in need {
        let p = catalog::get_product(conn, &pid)?;
        let (good, _) = stock::on_hand(conn, &pid, &wh)?;
        items.push(PickItem {
            product_id: pid,
            sku: p.sku,
            title: p.title,
            qty,
            on_shelf: good,
        });
    }
    items.sort_by(|a, b| a.sku.to_lowercase().cmp(&b.sku.to_lowercase()));
    Ok(Picklist {
        id: id.to_string(),
        name,
        warehouse_id: wh,
        warehouse_name: wh_name,
        status,
        created_at,
        orders_left: os.iter().filter(|(_, s)| s == "picking").count() as i64,
        orders: os.into_iter().map(|(o, _)| o).collect(),
        items,
    })
}

pub fn list_picklists(conn: &Connection, include_closed: bool) -> Result<Vec<Picklist>> {
    let ids: Vec<String> = conn
        .prepare("SELECT id FROM picklists WHERE (?1 OR status = 'open') ORDER BY created_at DESC LIMIT 200")?
        .query_map([include_closed], |r| r.get(0))?
        .collect::<std::result::Result<_, _>>()?;
    ids.iter().map(|id| picklist(conn, id)).collect()
}

/// Give up on a picklist: orders not packed yet go back to New.
pub fn cancel_picklist(conn: &Connection, id: &str) -> Result<()> {
    let tx = crate::db::atomic(conn)?;
    tx.execute(
        "UPDATE orders SET stage = 'new', picklist_id = NULL, updated_at = ?2 WHERE picklist_id = ?1 AND stage = 'picking'",
        params![id, now()],
    )?;
    let n = tx.execute(
        "UPDATE picklists SET status = 'cancelled', closed_at = ?2 WHERE id = ?1 AND status = 'open'",
        params![id, now()],
    )?;
    if n == 0 {
        return invalid("That picklist is already closed.");
    }
    tx.commit()?;
    Ok(())
}

fn close_finished_picklists(conn: &Connection) -> Result<()> {
    conn.execute(
        "UPDATE picklists SET status = 'done', closed_at = ?1 WHERE status = 'open'
           AND NOT EXISTS (SELECT 1 FROM orders o WHERE o.picklist_id = picklists.id AND o.stage = 'picking')",
        [now()],
    )?;
    Ok(())
}

// ------------------------------------------------------------------ packing

/// Mark an order packed. If `scanned` is not empty it must hold exactly the order's items
/// (product SKUs or channel SKUs, one entry per unit, any case); combos may be scanned as the
/// combo or as its parts.
pub fn pack(conn: &Connection, id: &str, scanned: &[String]) -> Result<()> {
    let o = load(conn, id)?;
    require(&o, &[Stage::New, Stage::Picking], "packed")?;
    if o.unmapped {
        return invalid(format!(
            "Order {} has an item not linked to your products. Link it in Catalogue → Listings first.",
            o.channel_order_id
        ));
    }
    if !scanned.is_empty() {
        check_scan(conn, &o, scanned)?;
    }
    let tx = crate::db::atomic(conn)?;
    tx.execute(
        "UPDATE orders SET stage = CASE WHEN awb IS NOT NULL THEN 'ready' ELSE 'packed' END,
            packed_at = ?2, updated_at = ?2 WHERE id = ?1",
        params![id, now()],
    )?;
    close_finished_picklists(&tx)?;
    tx.commit()?;
    Ok(())
}

fn check_scan(conn: &Connection, o: &OrderRow, scanned: &[String]) -> Result<()> {
    // What the order needs, as both whole products and parts.
    let mut need_whole: BTreeMap<String, i64> = BTreeMap::new();
    let mut need_parts: BTreeMap<String, i64> = BTreeMap::new();
    let mut names: BTreeMap<String, String> = BTreeMap::new();
    for it in &o.items {
        let pid = it.product_id.clone().unwrap_or_default();
        *need_whole.entry(pid.clone()).or_default() += it.qty;
        for (part, per) in stock::expand(conn, &pid)? {
            *need_parts.entry(part).or_default() += it.qty * per;
        }
    }
    let mut lookup: BTreeMap<String, String> = BTreeMap::new();
    for pid in need_whole.keys().chain(need_parts.keys()) {
        let p = catalog::get_product(conn, pid)?;
        lookup.insert(p.sku.to_lowercase(), pid.clone());
        names.insert(pid.clone(), p.sku);
    }
    for it in &o.items {
        if let Some(pid) = &it.product_id {
            lookup.insert(it.channel_sku.to_lowercase(), pid.clone());
        }
    }
    let mut got: BTreeMap<String, i64> = BTreeMap::new();
    let mut unknown = Vec::new();
    for s in scanned {
        match lookup.get(&s.trim().to_lowercase()) {
            Some(pid) => *got.entry(pid.clone()).or_default() += 1,
            None => unknown.push(s.trim().to_string()),
        }
    }
    if !unknown.is_empty() {
        return invalid(format!("Not in this order: {}.", unknown.join(", ")));
    }
    // Scanned combos count as their parts.
    let mut got_parts: BTreeMap<String, i64> = BTreeMap::new();
    for (pid, n) in &got {
        for (part, per) in stock::expand(conn, pid)? {
            *got_parts.entry(part).or_default() += n * per;
        }
    }
    if got_parts == need_parts {
        return Ok(());
    }
    let mut diffs = Vec::new();
    for (pid, want) in &need_parts {
        let have = got_parts.get(pid).copied().unwrap_or(0);
        if have != *want {
            diffs.push(format!(
                "{} needs {want}, scanned {have}",
                names.get(pid).cloned().unwrap_or_default()
            ));
        }
    }
    for (pid, have) in &got_parts {
        if !need_parts.contains_key(pid) {
            diffs.push(format!(
                "{} scanned {have} but not needed",
                names.get(pid).cloned().unwrap_or_default()
            ));
        }
    }
    invalid(format!(
        "The box doesn't match the order: {}.",
        diffs.join("; ")
    ))
}

// ------------------------------------------------------------------ shipping

/// Courier and AWB (tracking number). A packed order becomes ready to ship.
pub fn set_shipment(conn: &Connection, id: &str, courier: &str, awb: &str) -> Result<()> {
    let o = load(conn, id)?;
    require(
        &o,
        &[Stage::New, Stage::Picking, Stage::Packed, Stage::Ready],
        "given a courier",
    )?;
    let (courier, awb) = (courier.trim(), awb.trim());
    if awb.is_empty() {
        return invalid("Enter the AWB / tracking number.");
    }
    if awb.len() > 40 || awb.chars().any(char::is_whitespace) {
        return invalid("An AWB has no spaces and is at most 40 characters.");
    }
    let taken: Option<String> = conn
        .query_row(
            "SELECT channel_order_id FROM orders WHERE awb = ?1 COLLATE NOCASE AND id <> ?2 AND stage <> 'cancelled'",
            params![awb, id],
            |r| r.get(0),
        )
        .optional()?;
    if let Some(other) = taken {
        return invalid(format!("AWB {awb} is already used by order {other}."));
    }
    conn.execute(
        "UPDATE orders SET courier = ?2, awb = ?3, updated_at = ?4,
            stage = CASE WHEN stage = 'packed' THEN 'ready' ELSE stage END WHERE id = ?1",
        params![id, (!courier.is_empty()).then_some(courier), awb, now()],
    )?;
    Ok(())
}

/// Handed to the courier. Takes the items off your shelf. Returns how many orders were
/// dispatched; orders not packed yet are refused with the reason.
pub fn dispatch(conn: &Connection, ids: &[String], on: &str) -> Result<usize> {
    if chrono::NaiveDate::parse_from_str(on, "%Y-%m-%d").is_err() {
        return invalid(format!("\"{on}\" is not a date like 2026-04-01"));
    }
    if ids.is_empty() {
        return invalid("Choose at least one order.");
    }
    let tx = crate::db::atomic(conn)?;
    for id in ids {
        let o = load(&tx, id)?;
        require(&o, &[Stage::Packed, Stage::Ready], "dispatched")?;
        tx.execute(
            "UPDATE orders SET stage = 'dispatched', dispatched_on = ?2, updated_at = ?3,
                status = CASE WHEN status = 'pending' THEN 'shipped' ELSE status END WHERE id = ?1",
            params![id, on, now()],
        )?;
    }
    stock::post_sales(&tx)?;
    tx.commit()?;
    Ok(ids.len())
}

/// Cancel an order you haven't dispatched. Its stock is free again at once.
pub fn cancel(conn: &Connection, id: &str, reason: Option<&str>) -> Result<()> {
    let o = load(conn, id)?;
    if !o.stage.open() {
        return invalid(format!(
            "Order {} is {}; it can't be cancelled here. If it comes back, record a return.",
            o.channel_order_id,
            stage_words(o.stage)
        ));
    }
    let tx = crate::db::atomic(conn)?;
    let note = reason.map(str::trim).filter(|s| !s.is_empty());
    tx.execute(
        "UPDATE orders SET stage = 'cancelled', status = 'cancelled', updated_at = ?2,
            notes = CASE WHEN ?3 IS NULL THEN notes ELSE trim(coalesce(notes || char(10), '') || 'Cancelled: ' || ?3) END
         WHERE id = ?1",
        params![id, now(), note],
    )?;
    close_finished_picklists(&tx)?;
    tx.commit()?;
    Ok(())
}

/// Delivered (for orders where nothing else will tell us).
pub fn mark_delivered(conn: &Connection, id: &str) -> Result<()> {
    let o = load(conn, id)?;
    require(&o, &[Stage::Dispatched], "marked delivered")?;
    conn.execute(
        "UPDATE orders SET status = 'delivered', stage = 'done', updated_at = ?2 WHERE id = ?1",
        params![id, now()],
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::ProductInput;
    use crate::channels::Fulfilment;
    use crate::profiles::{self, ProfileInput};
    use crate::stock::{self, levels};
    use crate::workspace::testing::new_workspace;

    fn setup(c: &Connection) -> (String, String, String, String) {
        let wh = catalog::add_own_warehouse(c, "Main", Some("29"), Some("560001")).unwrap();
        let site = profiles::save(
            c,
            None,
            &ProfileInput::new("Website", "woocommerce", Fulfilment::Seller),
        )
        .unwrap();
        let cup = catalog::save_product(
            c,
            None,
            &ProductInput {
                sku: "CUP".into(),
                title: "Cup".into(),
                ..Default::default()
            },
        )
        .unwrap();
        let saucer = catalog::save_product(
            c,
            None,
            &ProductInput {
                sku: "SAUCER".into(),
                title: "Saucer".into(),
                ..Default::default()
            },
        )
        .unwrap();
        stock::count_stock(c, &cup, &wh, 10, "2026-12-01", None).unwrap();
        stock::count_stock(c, &saucer, &wh, 4, "2026-12-01", None).unwrap();
        (wh, site, cup, saucer)
    }

    fn manual(site: &str, lines: Vec<ManualLine>) -> ManualOrder {
        ManualOrder {
            profile_id: site.into(),
            channel_order_id: None,
            order_date: "2026-12-05".into(),
            payment: Some("cod".into()),
            buyer_name: Some("Test Buyer".into()),
            ship_to_city: Some("Pune".into()),
            ship_to_state: None,
            ship_to_pincode: Some("411001".into()),
            ship_by: Some("2026-12-06".into()),
            shipping_paise: 5000,
            notes: None,
            lines,
        }
    }

    #[test]
    fn manual_order_through_picklist_pack_ship_dispatch() {
        let ws = new_workspace("orders-flow");
        let c = &ws.conn;
        let (wh, site, cup, saucer) = setup(c);
        let combo = catalog::save_product(
            c,
            None,
            &ProductInput {
                sku: "CUP-SET".into(),
                title: "Cup and saucer".into(),
                components: vec![(cup.clone(), 1), (saucer.clone(), 1)],
                ..Default::default()
            },
        )
        .unwrap();

        let o1 = create_manual(
            c,
            &manual(
                &site,
                vec![
                    ManualLine {
                        product_id: cup.clone(),
                        qty: 2,
                        price_paise: 40000,
                    },
                    ManualLine {
                        product_id: combo.clone(),
                        qty: 1,
                        price_paise: 35000,
                    },
                ],
            ),
        )
        .unwrap();
        let o = get(c, &o1).unwrap();
        assert_eq!(o.channel_order_id, "M-20261205-001");
        assert_eq!(
            (o.stage, o.total_paise, o.unmapped),
            (Stage::New, 80000, false)
        );
        assert!(create_manual(c, &manual(&site, vec![])).is_err());

        // Open orders block stock: 2 cups + 1 set (cup + saucer).
        let lv = levels(c, None).unwrap();
        let get_lv = |sku: &str| lv.iter().find(|r| r.sku == sku).unwrap().clone();
        assert_eq!((get_lv("CUP").blocked, get_lv("CUP").available), (3, 7));
        assert_eq!(get_lv("SAUCER").available, 3);
        assert_eq!(get_lv("CUP-SET").available, 3);

        let counts_now = counts(c, "2026-12-06").unwrap();
        assert_eq!((counts_now.new, counts_now.due_today), (1, 1));

        let pl = create_picklist(c, std::slice::from_ref(&o1), None).unwrap();
        let p = picklist(c, &pl).unwrap();
        assert_eq!(
            p.items
                .iter()
                .map(|i| (i.sku.as_str(), i.qty))
                .collect::<Vec<_>>(),
            vec![("CUP", 3), ("SAUCER", 1)]
        );
        assert!(
            create_picklist(c, std::slice::from_ref(&o1), None).is_err(),
            "already picking"
        );

        // Scan check: wrong box refused, right box (combo scanned as parts) accepted.
        let wrong = vec!["cup".to_string(), "CUP".into()];
        assert!(pack(c, &o1, &wrong)
            .unwrap_err()
            .to_string()
            .contains("CUP needs 3, scanned 2"));
        assert!(pack(c, &o1, &["MUG".to_string()])
            .unwrap_err()
            .to_string()
            .contains("Not in this order"));
        let right: Vec<String> = ["CUP", "CUP", "CUP", "SAUCER"].map(String::from).to_vec();
        pack(c, &o1, &right).unwrap();
        assert_eq!(get(c, &o1).unwrap().stage, Stage::Packed);
        assert_eq!(picklist(c, &pl).unwrap().status, "done");

        assert!(dispatch(c, std::slice::from_ref(&o1), "2026-12-06").is_ok());
        let lv = levels(c, Some(&wh)).unwrap();
        let cups = lv.iter().find(|r| r.sku == "CUP").unwrap();
        assert_eq!((cups.good, cups.blocked), (7, 0));
        // Dispatching again changes nothing.
        assert!(dispatch(c, std::slice::from_ref(&o1), "2026-12-06").is_err());
        assert_eq!(stock::post_sales(c).unwrap(), 0);
        mark_delivered(c, &o1).unwrap();
        assert_eq!(get(c, &o1).unwrap().status, "delivered");
    }

    #[test]
    fn awb_scan_cancel_and_imported_orders() {
        let ws = new_workspace("orders-awb");
        let c = &ws.conn;
        let (_wh, site, cup, _) = setup(c);
        let a = create_manual(
            c,
            &manual(
                &site,
                vec![ManualLine {
                    product_id: cup.clone(),
                    qty: 1,
                    price_paise: 100,
                }],
            ),
        )
        .unwrap();
        let b = create_manual(
            c,
            &manual(
                &site,
                vec![ManualLine {
                    product_id: cup.clone(),
                    qty: 1,
                    price_paise: 100,
                }],
            ),
        )
        .unwrap();
        set_shipment(c, &a, "Delhivery", "AWB123").unwrap();
        assert!(set_shipment(c, &b, "Delhivery", "awb123")
            .unwrap_err()
            .to_string()
            .contains("already used"));
        assert!(set_shipment(c, &b, "x", "has space").is_err());
        // AWB before packing: packing makes it ready.
        pack(c, &a, &[]).unwrap();
        assert_eq!(get(c, &a).unwrap().stage, Stage::Ready);
        assert_eq!(find_by_scan(c, "awb123").unwrap()[0].id, a);
        assert_eq!(find_by_scan(c, "M-20261205-002").unwrap()[0].id, b);

        cancel(c, &b, Some("buyer changed mind")).unwrap();
        let bo = get(c, &b).unwrap();
        assert_eq!(
            (bo.stage, bo.status.as_str()),
            (Stage::Cancelled, "cancelled")
        );
        assert!(bo.notes.unwrap().contains("buyer changed mind"));
        assert!(cancel(c, &b, None).is_err());

        // Imported: first seen open → new; channel later says shipped → dispatched and stock moves.
        let mut o = crate::ledger::tests::order("IMP-1", &[("1", "CUP", 2, 50000)]);
        o.status = OrderStatus::Pending;
        o.fulfilment = Some(Fulfilment::Seller);
        o.warehouse_code = None;
        crate::ledger::upsert_order(c, &site, None, &o).unwrap();
        let imp = find_by_scan(c, "IMP-1").unwrap().remove(0);
        assert_eq!(imp.stage, Stage::New);
        o.status = OrderStatus::Shipped;
        crate::ledger::upsert_order(c, &site, None, &o).unwrap();
        assert_eq!(get(c, &imp.id).unwrap().stage, Stage::Dispatched);
        assert_eq!(stock::post_sales(c).unwrap(), 1);
        // History (first seen shipped) and channel-fulfilled orders don't touch your stock.
        let mut old = crate::ledger::tests::order("OLD-1", &[("1", "CUP", 5, 50000)]);
        old.fulfilment = Some(Fulfilment::Seller);
        old.warehouse_code = None;
        old.status = OrderStatus::Delivered;
        crate::ledger::upsert_order(c, &site, None, &old).unwrap();
        assert_eq!(find_by_scan(c, "OLD-1").unwrap()[0].stage, Stage::Done);
        let fba = profiles::save(
            c,
            None,
            &ProfileInput::new("FBA", "amazon.in", Fulfilment::Channel),
        )
        .unwrap();
        let mut f = crate::ledger::tests::order("FBA-1", &[("1", "CUP", 1, 50000)]);
        f.status = OrderStatus::Pending;
        crate::ledger::upsert_order(c, &fba, None, &f).unwrap();
        assert_eq!(find_by_scan(c, "FBA-1").unwrap()[0].stage, Stage::Done);
        assert_eq!(stock::post_sales(c).unwrap(), 0);
        let lv = levels(c, None).unwrap();
        assert_eq!(lv.iter().find(|r| r.sku == "CUP").unwrap().good, 8);
    }
}
