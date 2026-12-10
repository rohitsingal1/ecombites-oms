//! Stock: a ledger of movements per product and warehouse (never a stored count), stock that
//! open orders have blocked, buffers, combos made of parts, purchases, stock-takes, and the
//! quantity each channel listing should show.
//!
//! - Only your own warehouses hold stock here. Channel fulfilment centres (FBA etc.) are the
//!   channel's business; their listings are left out of stock sync.
//! - Combos have no stock of their own: a combo's stock is how many complete sets its parts
//!   make, and selling or returning a combo moves its parts.
//! - Damaged ("bad") stock is counted but never sold or offered to channels.

use std::collections::{BTreeMap, HashMap};

use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};

#[derive(Debug, thiserror::Error)]
pub enum StockError {
    #[error("{0}")]
    Invalid(String),
    #[error("Not found.")]
    NotFound,
    #[error("database error: {0}")]
    Db(#[from] rusqlite::Error),
}

type Result<T> = std::result::Result<T, StockError>;

fn now() -> String {
    chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
}
fn new_id() -> String {
    uuid::Uuid::now_v7().to_string()
}
fn check_date(d: &str) -> Result<()> {
    chrono::NaiveDate::parse_from_str(d, "%Y-%m-%d")
        .map(|_| ())
        .map_err(|_| StockError::Invalid(format!("\"{d}\" is not a date like 2026-04-01")))
}
fn invalid<T>(m: impl Into<String>) -> Result<T> {
    Err(StockError::Invalid(m.into()))
}

/// Orders in these stages still need stock from your shelf.
pub(crate) const OPEN_STAGES: &str = "('new', 'picking', 'packed', 'ready')";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MoveKind {
    Opening,
    Purchase,
    Sale,
    SaleReversed,
    Return,
    Adjust,
    Transfer,
    WriteOff,
}

impl MoveKind {
    pub fn as_str(self) -> &'static str {
        match self {
            MoveKind::Opening => "opening",
            MoveKind::Purchase => "purchase",
            MoveKind::Sale => "sale",
            MoveKind::SaleReversed => "sale_reversed",
            MoveKind::Return => "return",
            MoveKind::Adjust => "adjust",
            MoveKind::Transfer => "transfer",
            MoveKind::WriteOff => "write_off",
        }
    }
    pub fn parse(s: &str) -> Option<MoveKind> {
        [
            MoveKind::Opening,
            MoveKind::Purchase,
            MoveKind::Sale,
            MoveKind::SaleReversed,
            MoveKind::Return,
            MoveKind::Adjust,
            MoveKind::Transfer,
            MoveKind::WriteOff,
        ]
        .into_iter()
        .find(|k| k.as_str() == s)
    }
    pub fn label(self) -> &'static str {
        match self {
            MoveKind::Opening => "Opening stock",
            MoveKind::Purchase => "Purchase",
            MoveKind::Sale => "Sold (dispatched)",
            MoveKind::SaleReversed => "Sale reversed",
            MoveKind::Return => "Return received",
            MoveKind::Adjust => "Stock count correction",
            MoveKind::Transfer => "Transfer",
            MoveKind::WriteOff => "Written off",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Condition {
    Good,
    Bad,
}

impl Condition {
    pub fn as_str(self) -> &'static str {
        match self {
            Condition::Good => "good",
            Condition::Bad => "bad",
        }
    }
}

/// How a product's stock is offered to its channel listings.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum SyncMode {
    /// Every listing shows all available stock (the usual choice: first order wins).
    #[default]
    Full,
    /// Available stock is shared out by each listing's percentage.
    Split,
    /// Each listing shows a number you set (never more than available).
    Manual,
    /// Don't change this product's quantity on any channel.
    Off,
}

impl SyncMode {
    pub fn as_str(self) -> &'static str {
        match self {
            SyncMode::Full => "full",
            SyncMode::Split => "split",
            SyncMode::Manual => "manual",
            SyncMode::Off => "off",
        }
    }
    pub fn parse(s: &str) -> Option<SyncMode> {
        match s {
            "full" => Some(SyncMode::Full),
            "split" => Some(SyncMode::Split),
            "manual" => Some(SyncMode::Manual),
            "off" => Some(SyncMode::Off),
            _ => None,
        }
    }
}

// ------------------------------------------------------------------ helpers

/// The first own warehouse you added: where orders without a warehouse are packed and
/// returns without one are put back.
pub fn default_warehouse(conn: &Connection) -> Result<Option<String>> {
    Ok(conn
        .query_row(
            "SELECT id FROM warehouses WHERE kind = 'own' ORDER BY created_at, id LIMIT 1",
            [],
            |r| r.get(0),
        )
        .optional()?)
}

fn own_warehouse(conn: &Connection, id: &str) -> Result<()> {
    let kind: Option<String> = conn
        .query_row("SELECT kind FROM warehouses WHERE id = ?1", [id], |r| {
            r.get(0)
        })
        .optional()?;
    match kind.as_deref() {
        Some("own") => Ok(()),
        Some(_) => invalid("Stock can only be kept in your own warehouses, not a channel's."),
        None => Err(StockError::NotFound),
    }
}

/// (is_combo, active) for a product.
fn product_flags(conn: &Connection, id: &str) -> Result<(bool, bool)> {
    conn.query_row(
        "SELECT is_combo, active FROM products WHERE id = ?1",
        [id],
        |r| Ok((r.get::<_, bool>(0)?, r.get::<_, bool>(1)?)),
    )
    .optional()?
    .ok_or(StockError::NotFound)
}

/// What one unit of a product is made of, in stock terms: itself, or a combo's parts.
pub(crate) fn expand(conn: &Connection, product_id: &str) -> Result<Vec<(String, i64)>> {
    let (combo, _) = product_flags(conn, product_id)?;
    if !combo {
        return Ok(vec![(product_id.to_string(), 1)]);
    }
    let mut st = conn.prepare(
        "SELECT component_id, qty FROM product_components WHERE combo_id = ?1 ORDER BY component_id",
    )?;
    let parts: Vec<(String, i64)> = st
        .query_map([product_id], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<std::result::Result<_, _>>()?;
    if parts.is_empty() {
        return invalid("This combo has no parts yet. Add its parts in the catalogue first.");
    }
    Ok(parts)
}

// ------------------------------------------------------------------ moves

#[derive(Debug, Clone)]
pub struct NewMove {
    pub product_id: String,
    pub warehouse_id: String,
    pub qty: i64,
    pub condition: Condition,
    pub kind: MoveKind,
    pub moved_on: String,
    pub note: Option<String>,
    pub unit_cost_paise: Option<i64>,
    pub order_id: Option<String>,
    pub return_id: Option<String>,
    pub purchase_id: Option<String>,
    /// Set for automatic moves so doing the same thing twice changes nothing.
    pub row_key: Option<String>,
}

impl NewMove {
    pub fn new(
        product_id: &str,
        warehouse_id: &str,
        qty: i64,
        kind: MoveKind,
        moved_on: &str,
    ) -> Self {
        NewMove {
            product_id: product_id.into(),
            warehouse_id: warehouse_id.into(),
            qty,
            condition: Condition::Good,
            kind,
            moved_on: moved_on.into(),
            note: None,
            unit_cost_paise: None,
            order_id: None,
            return_id: None,
            purchase_id: None,
            row_key: None,
        }
    }
}

/// Record a movement of a single (non-combo) product. Returns false if its row key was
/// already recorded.
pub fn add_move(conn: &Connection, m: &NewMove) -> Result<bool> {
    check_date(&m.moved_on)?;
    if m.qty == 0 {
        return invalid("Enter a quantity other than 0.");
    }
    let (combo, _) = product_flags(conn, &m.product_id)?;
    if combo {
        return invalid("A combo has no stock of its own. Add or remove stock of its parts.");
    }
    own_warehouse(conn, &m.warehouse_id)?;
    let n = conn.execute(
        "INSERT OR IGNORE INTO stock_moves (id, product_id, warehouse_id, qty, condition, kind, moved_on,
            order_id, return_id, purchase_id, unit_cost_paise, note, row_key, created_at)
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14)",
        params![
            new_id(),
            m.product_id,
            m.warehouse_id,
            m.qty,
            m.condition.as_str(),
            m.kind.as_str(),
            m.moved_on,
            m.order_id,
            m.return_id,
            m.purchase_id,
            m.unit_cost_paise,
            m.note.as_deref().map(str::trim).filter(|s| !s.is_empty()),
            m.row_key,
            now()
        ],
    )?;
    Ok(n == 1)
}

/// Units on the shelf (good, bad) for one product in one warehouse.
pub fn on_hand(conn: &Connection, product_id: &str, warehouse_id: &str) -> Result<(i64, i64)> {
    Ok(conn.query_row(
        "SELECT coalesce(sum(CASE WHEN condition = 'good' THEN qty END), 0),
                coalesce(sum(CASE WHEN condition = 'bad' THEN qty END), 0)
         FROM stock_moves WHERE product_id = ?1 AND warehouse_id = ?2",
        params![product_id, warehouse_id],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?)
}

/// Stock-take: you counted `counted` good units; record the difference.
/// Returns the change made (0 if the count already matched).
pub fn count_stock(
    conn: &Connection,
    product_id: &str,
    warehouse_id: &str,
    counted: i64,
    on: &str,
    note: Option<&str>,
) -> Result<i64> {
    if counted < 0 {
        return invalid("The counted quantity can't be negative.");
    }
    own_warehouse(conn, warehouse_id)?;
    let (good, _) = on_hand(conn, product_id, warehouse_id)?;
    let diff = counted - good;
    if diff != 0 {
        let kind = if good == 0 && !has_moves(conn, product_id, warehouse_id)? {
            MoveKind::Opening
        } else {
            MoveKind::Adjust
        };
        let mut m = NewMove::new(product_id, warehouse_id, diff, kind, on);
        m.note = note.map(str::to_string);
        add_move(conn, &m)?;
    }
    Ok(diff)
}

fn has_moves(conn: &Connection, product_id: &str, warehouse_id: &str) -> Result<bool> {
    Ok(conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM stock_moves WHERE product_id = ?1 AND warehouse_id = ?2)",
        params![product_id, warehouse_id],
        |r| r.get(0),
    )?)
}

/// Move good stock between two of your warehouses.
pub fn transfer(
    conn: &Connection,
    product_id: &str,
    from: &str,
    to: &str,
    qty: i64,
    on: &str,
) -> Result<()> {
    if qty <= 0 {
        return invalid("Enter how many units to move.");
    }
    if from == to {
        return invalid("Choose two different warehouses.");
    }
    let (good, _) = on_hand(conn, product_id, from)?;
    if good < qty {
        return invalid(format!("Only {good} good unit(s) there to move."));
    }
    let tx = crate::db::atomic(conn)?;
    let mut out = NewMove::new(product_id, from, -qty, MoveKind::Transfer, on);
    out.note = Some("moved out".into());
    add_move(&tx, &out)?;
    let mut inn = NewMove::new(product_id, to, qty, MoveKind::Transfer, on);
    inn.note = Some("moved in".into());
    add_move(&tx, &inn)?;
    tx.commit()?;
    Ok(())
}

/// Throw away (or send back) damaged units.
pub fn write_off_bad(
    conn: &Connection,
    product_id: &str,
    warehouse_id: &str,
    qty: i64,
    on: &str,
    note: Option<&str>,
) -> Result<()> {
    if qty <= 0 {
        return invalid("Enter how many damaged units to write off.");
    }
    let (_, bad) = on_hand(conn, product_id, warehouse_id)?;
    if bad < qty {
        return invalid(format!("Only {bad} damaged unit(s) there."));
    }
    let mut m = NewMove::new(product_id, warehouse_id, -qty, MoveKind::WriteOff, on);
    m.condition = Condition::Bad;
    m.note = note.map(str::to_string);
    add_move(conn, &m)?;
    Ok(())
}

// ------------------------------------------------------------------ purchases

#[derive(Debug, Clone)]
pub struct PurchaseLine {
    pub product_id: String,
    pub qty: i64,
    pub unit_cost_paise: Option<i64>,
}

#[derive(Debug, Clone)]
pub struct PurchaseInput {
    pub vendor: String,
    pub bill_no: Option<String>,
    pub bill_date: String,
    pub warehouse_id: String,
    pub notes: Option<String>,
    pub lines: Vec<PurchaseLine>,
}

/// Stock coming in from a supplier. Also updates each product's last purchase price.
pub fn add_purchase(conn: &Connection, p: &PurchaseInput) -> Result<String> {
    check_date(&p.bill_date)?;
    let vendor = p.vendor.trim();
    if vendor.is_empty() {
        return invalid("Enter the supplier's name.");
    }
    if p.lines.is_empty() {
        return invalid("Add at least one product.");
    }
    if p.lines.iter().any(|l| l.qty <= 0) {
        return invalid("Every product needs a quantity above 0.");
    }
    own_warehouse(conn, &p.warehouse_id)?;
    let tx = crate::db::atomic(conn)?;
    let id = new_id();
    tx.execute(
        "INSERT INTO purchases (id, vendor, bill_no, bill_date, warehouse_id, notes, created_at)
         VALUES (?1,?2,?3,?4,?5,?6,?7)",
        params![
            id,
            vendor,
            p.bill_no
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty()),
            p.bill_date,
            p.warehouse_id,
            p.notes.as_deref().map(str::trim).filter(|s| !s.is_empty()),
            now()
        ],
    )?;
    for l in &p.lines {
        let mut m = NewMove::new(
            &l.product_id,
            &p.warehouse_id,
            l.qty,
            MoveKind::Purchase,
            &p.bill_date,
        );
        m.unit_cost_paise = l.unit_cost_paise;
        m.purchase_id = Some(id.clone());
        add_move(&tx, &m)?;
        if let Some(c) = l.unit_cost_paise {
            tx.execute(
                "UPDATE products SET cost_paise = ?2, updated_at = ?3 WHERE id = ?1",
                params![l.product_id, c, now()],
            )?;
        }
    }
    tx.commit()?;
    Ok(id)
}

#[derive(Debug, Clone, Serialize)]
pub struct Purchase {
    pub id: String,
    pub vendor: String,
    pub bill_no: Option<String>,
    pub bill_date: String,
    pub warehouse_name: String,
    pub items: i64,
    pub units: i64,
    pub total_paise: i64,
}

pub fn list_purchases(conn: &Connection) -> Result<Vec<Purchase>> {
    let mut st = conn.prepare(
        "SELECT p.id, p.vendor, p.bill_no, p.bill_date, w.name, count(m.id), coalesce(sum(m.qty), 0),
                coalesce(sum(m.qty * coalesce(m.unit_cost_paise, 0)), 0)
         FROM purchases p JOIN warehouses w ON w.id = p.warehouse_id
         LEFT JOIN stock_moves m ON m.purchase_id = p.id
         GROUP BY p.id ORDER BY p.bill_date DESC, p.created_at DESC",
    )?;
    let rows = st.query_map([], |r| {
        Ok(Purchase {
            id: r.get(0)?,
            vendor: r.get(1)?,
            bill_no: r.get(2)?,
            bill_date: r.get(3)?,
            warehouse_name: r.get(4)?,
            items: r.get(5)?,
            units: r.get(6)?,
            total_paise: r.get(7)?,
        })
    })?;
    Ok(rows.collect::<std::result::Result<_, _>>()?)
}

// ------------------------------------------------------------------ rules

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct StockRule {
    pub buffer: i64,
    pub low_at: Option<i64>,
    pub sync_mode: SyncMode,
}

pub fn set_rule(conn: &Connection, product_id: &str, r: &StockRule) -> Result<()> {
    if r.buffer < 0 || r.low_at.is_some_and(|x| x < 0) {
        return invalid("Quantities can't be negative.");
    }
    product_flags(conn, product_id)?;
    conn.execute(
        "INSERT INTO stock_rules (product_id, buffer, low_at, sync_mode) VALUES (?1,?2,?3,?4)
         ON CONFLICT(product_id) DO UPDATE SET buffer = excluded.buffer, low_at = excluded.low_at,
            sync_mode = excluded.sync_mode",
        params![product_id, r.buffer, r.low_at, r.sync_mode.as_str()],
    )?;
    Ok(())
}

pub fn get_rule(conn: &Connection, product_id: &str) -> Result<StockRule> {
    Ok(conn
        .query_row(
            "SELECT buffer, low_at, sync_mode FROM stock_rules WHERE product_id = ?1",
            [product_id],
            |r| {
                Ok(StockRule {
                    buffer: r.get(0)?,
                    low_at: r.get(1)?,
                    sync_mode: SyncMode::parse(&r.get::<_, String>(2)?).unwrap_or_default(),
                })
            },
        )
        .optional()?
        .unwrap_or_default())
}

// ------------------------------------------------------------------ levels

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct StockRow {
    pub product_id: String,
    pub sku: String,
    pub title: String,
    pub is_combo: bool,
    pub active: bool,
    /// Good units on your shelves (for a combo: complete sets its parts make).
    pub good: i64,
    /// Damaged units kept aside.
    pub bad: i64,
    /// Needed for open orders not yet dispatched.
    pub blocked: i64,
    pub buffer: i64,
    /// What can still be sold: good − blocked − buffer, never below 0.
    pub available: i64,
    pub low_at: Option<i64>,
    pub low: bool,
    pub sync_mode: SyncMode,
}

struct Base {
    sku: String,
    title: String,
    combo: bool,
    active: bool,
    rule: StockRule,
}

/// Stock of every product, in one warehouse or (None) across all your own warehouses.
pub fn levels(conn: &Connection, warehouse_id: Option<&str>) -> Result<Vec<StockRow>> {
    let default_wh = default_warehouse(conn)?;

    let mut base: BTreeMap<String, Base> = BTreeMap::new();
    {
        let mut st = conn.prepare(
            "SELECT p.id, p.sku, p.title, p.is_combo, p.active, coalesce(r.buffer, 0), r.low_at,
                    coalesce(r.sync_mode, 'full')
             FROM products p LEFT JOIN stock_rules r ON r.product_id = p.id",
        )?;
        let rows = st.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                Base {
                    sku: r.get(1)?,
                    title: r.get(2)?,
                    combo: r.get(3)?,
                    active: r.get(4)?,
                    rule: StockRule {
                        buffer: r.get(5)?,
                        low_at: r.get(6)?,
                        sync_mode: SyncMode::parse(&r.get::<_, String>(7)?).unwrap_or_default(),
                    },
                },
            ))
        })?;
        for row in rows {
            let (id, b) = row?;
            base.insert(id, b);
        }
    }

    let mut parts: HashMap<String, Vec<(String, i64)>> = HashMap::new();
    {
        let mut st = conn.prepare("SELECT combo_id, component_id, qty FROM product_components")?;
        let rows = st.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get(1)?, r.get(2)?)))?;
        for row in rows {
            let (c, p, q) = row?;
            parts.entry(c).or_default().push((p, q));
        }
    }

    let mut good: HashMap<String, i64> = HashMap::new();
    let mut bad: HashMap<String, i64> = HashMap::new();
    {
        let mut st = conn.prepare(
            "SELECT m.product_id, m.condition, sum(m.qty) FROM stock_moves m
             JOIN warehouses w ON w.id = m.warehouse_id
             WHERE w.kind = 'own' AND (?1 IS NULL OR m.warehouse_id = ?1)
             GROUP BY m.product_id, m.condition",
        )?;
        let rows = st.query_map([warehouse_id], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, i64>(2)?,
            ))
        })?;
        for row in rows {
            let (p, c, q) = row?;
            if c == "good" {
                good.insert(p, q)
            } else {
                bad.insert(p, q)
            };
        }
    }

    // Open seller-shipped orders, each at its own warehouse (or the default one).
    let mut blocked: HashMap<String, i64> = HashMap::new();
    {
        let sql = format!(
            "SELECT li.product_id, sum(ol.qty),
                    CASE WHEN w.kind = 'own' THEN o.warehouse_id END
             FROM orders o JOIN profiles pr ON pr.id = o.profile_id
             JOIN order_lines ol ON ol.order_id = o.id
             JOIN listings li ON li.id = ol.listing_id
             LEFT JOIN warehouses w ON w.id = o.warehouse_id
             WHERE o.stage IN {OPEN_STAGES} AND coalesce(o.fulfilment, pr.fulfilment) = 'seller'
               AND li.product_id IS NOT NULL
             GROUP BY li.product_id, 3"
        );
        let mut st = conn.prepare(&sql)?;
        let rows = st.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, i64>(1)?,
                r.get::<_, Option<String>>(2)?,
            ))
        })?;
        for row in rows {
            let (p, q, wh) = row?;
            let wh = wh.or_else(|| default_wh.clone());
            if warehouse_id.is_some() && wh.as_deref() != warehouse_id {
                continue;
            }
            match parts.get(&p) {
                Some(ps) if base.get(&p).is_some_and(|b| b.combo) => {
                    for (c, n) in ps {
                        *blocked.entry(c.clone()).or_default() += q * n;
                    }
                }
                _ => *blocked.entry(p).or_default() += q,
            }
        }
    }

    let single = |id: &str, b: &Base| -> (i64, i64, i64, i64) {
        let g = good.get(id).copied().unwrap_or(0);
        let bl = blocked.get(id).copied().unwrap_or(0);
        let avail = (g - bl - b.rule.buffer).max(0);
        (g, bad.get(id).copied().unwrap_or(0), bl, avail)
    };

    let mut out = Vec::with_capacity(base.len());
    for (id, b) in &base {
        let (g, bd, bl, avail) = if b.combo {
            let ps = parts.get(id).map(Vec::as_slice).unwrap_or(&[]);
            if ps.is_empty() {
                (0, 0, 0, 0)
            } else {
                let mut sets = i64::MAX;
                let mut sellable = i64::MAX;
                for (c, n) in ps {
                    let Some(cb) = base.get(c) else { continue };
                    let (cg, _, _, ca) = single(c, cb);
                    sets = sets.min(cg.max(0) / n);
                    sellable = sellable.min(ca / n);
                }
                let sets = if sets == i64::MAX { 0 } else { sets };
                let sellable = if sellable == i64::MAX { 0 } else { sellable };
                (sets, 0, 0, (sellable - b.rule.buffer).max(0))
            }
        } else {
            single(id, b)
        };
        out.push(StockRow {
            product_id: id.clone(),
            sku: b.sku.clone(),
            title: b.title.clone(),
            is_combo: b.combo,
            active: b.active,
            good: g,
            bad: bd,
            blocked: bl,
            buffer: b.rule.buffer,
            available: avail,
            low_at: b.rule.low_at,
            low: b.rule.low_at.is_some_and(|l| avail <= l),
            sync_mode: b.rule.sync_mode,
        });
    }
    out.sort_by(|a, b| a.sku.to_lowercase().cmp(&b.sku.to_lowercase()));
    Ok(out)
}

// ------------------------------------------------------------------ ledger

#[derive(Debug, Clone, Serialize)]
pub struct MoveRow {
    pub moved_on: String,
    pub kind: MoveKind,
    pub kind_label: &'static str,
    pub warehouse_name: String,
    pub condition: Condition,
    pub qty: i64,
    pub balance_good: i64,
    pub reference: Option<String>,
    pub note: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct StockLedger {
    pub opening_good: i64,
    pub moves: Vec<MoveRow>,
    pub closing_good: i64,
    pub closing_bad: i64,
}

/// Opening, every movement and closing for one product between two dates (inclusive).
pub fn ledger(
    conn: &Connection,
    product_id: &str,
    warehouse_id: Option<&str>,
    from: &str,
    to: &str,
) -> Result<StockLedger> {
    check_date(from)?;
    check_date(to)?;
    if from > to {
        return invalid("The start date is after the end date.");
    }
    let opening_good: i64 = conn.query_row(
        "SELECT coalesce(sum(qty), 0) FROM stock_moves
         WHERE product_id = ?1 AND condition = 'good' AND moved_on < ?2 AND (?3 IS NULL OR warehouse_id = ?3)",
        params![product_id, from, warehouse_id],
        |r| r.get(0),
    )?;
    let opening_bad: i64 = conn.query_row(
        "SELECT coalesce(sum(qty), 0) FROM stock_moves
         WHERE product_id = ?1 AND condition = 'bad' AND moved_on < ?2 AND (?3 IS NULL OR warehouse_id = ?3)",
        params![product_id, from, warehouse_id],
        |r| r.get(0),
    )?;
    let mut st = conn.prepare(
        "SELECT m.moved_on, m.kind, w.name, m.condition, m.qty,
                coalesce(o.channel_order_id, pu.vendor || coalesce(' · ' || pu.bill_no, ''), r.channel_order_id),
                m.note
         FROM stock_moves m JOIN warehouses w ON w.id = m.warehouse_id
         LEFT JOIN orders o ON o.id = m.order_id
         LEFT JOIN purchases pu ON pu.id = m.purchase_id
         LEFT JOIN returns r ON r.id = m.return_id
         WHERE m.product_id = ?1 AND m.moved_on BETWEEN ?2 AND ?3 AND (?4 IS NULL OR m.warehouse_id = ?4)
         ORDER BY m.moved_on, m.created_at, m.id",
    )?;
    let mut bal = opening_good;
    let mut bad_bal = opening_bad;
    let mut moves = Vec::new();
    let rows = st.query_map(params![product_id, from, to, warehouse_id], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, String>(2)?,
            r.get::<_, String>(3)?,
            r.get::<_, i64>(4)?,
            r.get::<_, Option<String>>(5)?,
            r.get::<_, Option<String>>(6)?,
        ))
    })?;
    for row in rows {
        let (on, kind, wh, cond, qty, reference, note) = row?;
        let kind = MoveKind::parse(&kind).unwrap_or(MoveKind::Adjust);
        let condition = if cond == "bad" {
            Condition::Bad
        } else {
            Condition::Good
        };
        if condition == Condition::Good {
            bal += qty;
        } else {
            bad_bal += qty;
        }
        moves.push(MoveRow {
            moved_on: on,
            kind,
            kind_label: kind.label(),
            warehouse_name: wh,
            condition,
            qty,
            balance_good: bal,
            reference,
            note,
        });
    }
    Ok(StockLedger {
        opening_good,
        moves,
        closing_good: bal,
        closing_bad: bad_bal,
    })
}

// ------------------------------------------------------------------ sales leave the shelf

/// Take dispatched seller-shipped orders off the shelf (once per line and part). Orders seen
/// for the first time already shipped are history and don't move stock.
pub fn post_sales(conn: &Connection) -> Result<usize> {
    let Some(default_wh) = default_warehouse(conn)? else {
        return Ok(0);
    };
    let mut st = conn.prepare(
        "SELECT o.id, ol.id, li.product_id, ol.qty,
                CASE WHEN w.kind = 'own' THEN o.warehouse_id END, coalesce(o.dispatched_on, o.order_date)
         FROM orders o JOIN profiles pr ON pr.id = o.profile_id
         JOIN order_lines ol ON ol.order_id = o.id
         JOIN listings li ON li.id = ol.listing_id
         LEFT JOIN warehouses w ON w.id = o.warehouse_id
         WHERE o.stage = 'dispatched' AND coalesce(o.fulfilment, pr.fulfilment) = 'seller'
           AND li.product_id IS NOT NULL
           AND NOT EXISTS (SELECT 1 FROM stock_moves m WHERE m.row_key LIKE 'sale:' || ol.id || ':%')",
    )?;
    let lines: Vec<(String, String, String, i64, Option<String>, String)> = st
        .query_map([], |r| {
            Ok((
                r.get(0)?,
                r.get(1)?,
                r.get(2)?,
                r.get(3)?,
                r.get(4)?,
                r.get(5)?,
            ))
        })?
        .collect::<std::result::Result<_, _>>()?;
    let mut n = 0;
    for (order_id, line_id, product_id, qty, wh, on) in lines {
        let wh = wh.unwrap_or_else(|| default_wh.clone());
        let Ok(parts) = expand(conn, &product_id) else {
            continue;
        };
        for (part, per) in parts {
            let mut m = NewMove::new(&part, &wh, -qty * per, MoveKind::Sale, &on);
            m.order_id = Some(order_id.clone());
            m.row_key = Some(format!("sale:{line_id}:{part}"));
            if add_move(conn, &m)? {
                n += 1;
            }
        }
    }
    Ok(n)
}

// ------------------------------------------------------------------ channel quantities

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct PushLine {
    pub listing_id: String,
    pub profile_id: String,
    pub profile_name: String,
    pub channel_sku: String,
    pub product_id: String,
    pub product_sku: String,
    pub mode: SyncMode,
    pub available: i64,
    /// What the channel should show.
    pub qty: i64,
    pub pushed_qty: Option<i64>,
    pub pushed_at: Option<String>,
    pub push_error: Option<String>,
    /// The channel shows something else (or nothing was sent yet).
    pub changed: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct ListingSync {
    pub max_qty: Option<i64>,
    pub share_pct: Option<i64>,
    pub manual_qty: Option<i64>,
}

pub fn set_listing_sync(conn: &Connection, listing_id: &str, s: &ListingSync) -> Result<()> {
    if s.max_qty.is_some_and(|x| x < 0) || s.manual_qty.is_some_and(|x| x < 0) {
        return invalid("Quantities can't be negative.");
    }
    if s.share_pct.is_some_and(|x| !(0..=100).contains(&x)) {
        return invalid("The share must be between 0 and 100 percent.");
    }
    let n = conn.execute(
        "UPDATE listings SET max_qty = ?2, share_pct = ?3, manual_qty = ?4, updated_at = ?5 WHERE id = ?1",
        params![listing_id, s.max_qty, s.share_pct, s.manual_qty, now()],
    )?;
    if n == 0 {
        return Err(StockError::NotFound);
    }
    Ok(())
}

/// The quantity every synced listing should show now. Listings left out: ignored or
/// unmapped ones, channel-fulfilled accounts (the channel holds that stock), paused or
/// broken accounts, accounts with stock sync switched off, and products set to "off".
pub fn push_plan(conn: &Connection) -> Result<Vec<PushLine>> {
    let levels: HashMap<String, StockRow> = levels(conn, None)?
        .into_iter()
        .map(|r| (r.product_id.clone(), r))
        .collect();
    let mut st = conn.prepare(
        "SELECT li.id, li.profile_id, pr.name, li.channel_sku, li.product_id, li.max_qty, li.share_pct,
                li.manual_qty, li.pushed_qty, li.pushed_at, li.push_error
         FROM listings li JOIN profiles pr ON pr.id = li.profile_id
         JOIN products p ON p.id = li.product_id
         WHERE li.ignored = 0 AND pr.fulfilment = 'seller' AND pr.status = 'active'
           AND pr.sync_inventory = 1 AND p.active = 1
         ORDER BY li.product_id, pr.name COLLATE NOCASE, li.channel_sku",
    )?;
    struct L {
        id: String,
        profile_id: String,
        profile_name: String,
        channel_sku: String,
        product_id: String,
        max_qty: Option<i64>,
        share_pct: Option<i64>,
        manual_qty: Option<i64>,
        pushed_qty: Option<i64>,
        pushed_at: Option<String>,
        push_error: Option<String>,
    }
    let rows: Vec<L> = st
        .query_map([], |r| {
            Ok(L {
                id: r.get(0)?,
                profile_id: r.get(1)?,
                profile_name: r.get(2)?,
                channel_sku: r.get(3)?,
                product_id: r.get(4)?,
                max_qty: r.get(5)?,
                share_pct: r.get(6)?,
                manual_qty: r.get(7)?,
                pushed_qty: r.get(8)?,
                pushed_at: r.get(9)?,
                push_error: r.get(10)?,
            })
        })?
        .collect::<std::result::Result<_, _>>()?;

    let mut by_product: BTreeMap<String, Vec<L>> = BTreeMap::new();
    for l in rows {
        by_product.entry(l.product_id.clone()).or_default().push(l);
    }

    let mut out = Vec::new();
    for (pid, ls) in by_product {
        let Some(level) = levels.get(&pid) else {
            continue;
        };
        if level.sync_mode == SyncMode::Off {
            continue;
        }
        let avail = level.available;
        let qtys: Vec<i64> = match level.sync_mode {
            SyncMode::Full | SyncMode::Off => ls.iter().map(|_| avail).collect(),
            SyncMode::Manual => ls
                .iter()
                .map(|l| l.manual_qty.unwrap_or(0).min(avail))
                .collect(),
            SyncMode::Split => split(avail, &ls.iter().map(|l| l.share_pct).collect::<Vec<_>>()),
        };
        for (l, q) in ls.into_iter().zip(qtys) {
            let qty = l.max_qty.map_or(q, |m| q.min(m));
            out.push(PushLine {
                changed: l.pushed_qty != Some(qty) || l.push_error.is_some(),
                listing_id: l.id,
                profile_id: l.profile_id,
                profile_name: l.profile_name,
                channel_sku: l.channel_sku,
                product_id: pid.clone(),
                product_sku: level.sku.clone(),
                mode: level.sync_mode,
                available: avail,
                qty,
                pushed_qty: l.pushed_qty,
                pushed_at: l.pushed_at,
                push_error: l.push_error,
            });
        }
    }
    Ok(out)
}

/// Share `avail` by percentage. Listings without a percentage share what the others leave
/// equally. Rounds down, then hands leftover units to the biggest shares, so the total never
/// exceeds what is available.
fn split(avail: i64, pcts: &[Option<i64>]) -> Vec<i64> {
    if pcts.is_empty() {
        return vec![];
    }
    let set: i64 = pcts.iter().flatten().sum::<i64>().min(100);
    let unset = pcts.iter().filter(|p| p.is_none()).count() as i64;
    // Work in hundredths of a percent to keep integer maths.
    let each_unset = if unset > 0 {
        (100 - set).max(0) * 100 / unset
    } else {
        0
    };
    let weights: Vec<i64> = pcts
        .iter()
        .map(|p| p.map_or(each_unset, |x| x * 100))
        .collect();
    let mut q: Vec<i64> = weights.iter().map(|w| avail * w / 10_000).collect();
    let total_weight: i64 = weights.iter().sum();
    let target = if total_weight >= 10_000 {
        avail
    } else {
        avail * total_weight / 10_000
    };
    let mut left = target - q.iter().sum::<i64>();
    let mut order: Vec<usize> = (0..q.len()).collect();
    order.sort_by_key(|&i| std::cmp::Reverse(weights[i]));
    let mut i = 0;
    while left > 0 && !order.is_empty() {
        let k = order[i % order.len()];
        if weights[k] > 0 {
            q[k] += 1;
            left -= 1;
        }
        i += 1;
        if i > order.len() * 2 && weights.iter().all(|w| *w == 0) {
            break;
        }
    }
    q
}

/// Record what was sent to a channel (or why it failed).
pub fn mark_pushed(
    conn: &Connection,
    listing_id: &str,
    qty: i64,
    error: Option<&str>,
) -> Result<()> {
    match error {
        None => conn.execute(
            "UPDATE listings SET pushed_qty = ?2, pushed_at = ?3, push_error = NULL WHERE id = ?1",
            params![listing_id, qty, now()],
        )?,
        Some(e) => conn.execute(
            "UPDATE listings SET push_error = ?2 WHERE id = ?1",
            params![listing_id, e],
        )?,
    };
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::{self, ProductInput};
    use crate::workspace::testing::new_workspace;

    pub(crate) fn product(conn: &Connection, sku: &str) -> String {
        catalog::save_product(
            conn,
            None,
            &ProductInput {
                sku: sku.into(),
                title: sku.into(),
                ..Default::default()
            },
        )
        .unwrap()
    }

    #[test]
    fn moves_counts_transfers_and_write_offs() {
        let ws = new_workspace("stock-moves");
        let c = &ws.conn;
        let a = catalog::add_own_warehouse(c, "Main", None, None).unwrap();
        let b = catalog::add_own_warehouse(c, "Shop", None, None).unwrap();
        let p = product(c, "TSHIRT-RED-M");

        assert_eq!(
            count_stock(c, &p, &a, 10, "2026-12-01", Some("first count")).unwrap(),
            10
        );
        assert_eq!(count_stock(c, &p, &a, 8, "2026-12-02", None).unwrap(), -2);
        transfer(c, &p, &a, &b, 3, "2026-12-03").unwrap();
        assert!(transfer(c, &p, &a, &b, 99, "2026-12-03").is_err());
        assert_eq!(on_hand(c, &p, &a).unwrap(), (5, 0));
        assert_eq!(on_hand(c, &p, &b).unwrap(), (3, 0));

        let mut bad = NewMove::new(&p, &a, 2, MoveKind::Return, "2026-12-04");
        bad.condition = Condition::Bad;
        add_move(c, &bad).unwrap();
        assert!(write_off_bad(c, &p, &a, 3, "2026-12-05", None).is_err());
        write_off_bad(c, &p, &a, 1, "2026-12-05", Some("torn")).unwrap();

        let all = levels(c, None).unwrap();
        assert_eq!((all[0].good, all[0].bad, all[0].available), (8, 1, 8));
        let main = levels(c, Some(&a)).unwrap();
        assert_eq!(main[0].good, 5);

        let l = ledger(c, &p, Some(&a), "2026-12-02", "2026-12-31").unwrap();
        assert_eq!(l.opening_good, 10);
        assert_eq!(l.closing_good, 5);
        assert_eq!(l.closing_bad, 1);
        assert_eq!(l.moves[0].kind, MoveKind::Adjust);

        // A channel's fulfilment centre can't hold your stock.
        let pid = crate::profiles::save(
            c,
            None,
            &crate::profiles::ProfileInput::new(
                "FBA",
                "amazon.in",
                crate::channels::Fulfilment::Channel,
            ),
        )
        .unwrap();
        let fc = catalog::channel_warehouse(c, &pid, "BLR7").unwrap();
        assert!(count_stock(c, &p, &fc, 1, "2026-12-01", None).is_err());
    }

    #[test]
    fn purchases_update_cost_and_combos_follow_parts() {
        let ws = new_workspace("stock-purchase");
        let c = &ws.conn;
        let wh = catalog::add_own_warehouse(c, "Main", None, None).unwrap();
        let mug = product(c, "MUG");
        let lid = product(c, "LID");
        let combo = catalog::save_product(
            c,
            None,
            &ProductInput {
                sku: "MUG-SET".into(),
                title: "Mug with 2 lids".into(),
                components: vec![(mug.clone(), 1), (lid.clone(), 2)],
                ..Default::default()
            },
        )
        .unwrap();
        add_purchase(
            c,
            &PurchaseInput {
                vendor: "Ceramics Co".into(),
                bill_no: Some("B-1".into()),
                bill_date: "2026-12-01".into(),
                warehouse_id: wh.clone(),
                notes: None,
                lines: vec![
                    PurchaseLine {
                        product_id: mug.clone(),
                        qty: 5,
                        unit_cost_paise: Some(12000),
                    },
                    PurchaseLine {
                        product_id: lid.clone(),
                        qty: 7,
                        unit_cost_paise: None,
                    },
                ],
            },
        )
        .unwrap();
        assert_eq!(
            catalog::get_product(c, &mug).unwrap().cost_paise,
            Some(12000)
        );
        let ps = list_purchases(c).unwrap();
        assert_eq!((ps[0].units, ps[0].total_paise), (12, 60000));

        let lv = levels(c, None).unwrap();
        let set = lv.iter().find(|r| r.product_id == combo).unwrap();
        assert_eq!((set.good, set.available), (3, 3), "7 lids make 3 sets");
        assert!(add_move(
            c,
            &NewMove::new(&combo, &wh, 1, MoveKind::Adjust, "2026-12-01")
        )
        .is_err());

        set_rule(
            c,
            &lid,
            &StockRule {
                buffer: 2,
                low_at: Some(5),
                sync_mode: SyncMode::Full,
            },
        )
        .unwrap();
        let lv = levels(c, None).unwrap();
        let l = lv.iter().find(|r| r.product_id == lid).unwrap();
        assert_eq!((l.available, l.low), (5, true));
        assert_eq!(
            lv.iter().find(|r| r.product_id == combo).unwrap().available,
            2
        );
    }

    #[test]
    fn split_never_exceeds_available() {
        assert_eq!(split(10, &[Some(50), Some(50)]), vec![5, 5]);
        assert_eq!(split(7, &[Some(50), Some(50)]).iter().sum::<i64>(), 7);
        assert_eq!(split(10, &[Some(60), None, None]), vec![6, 2, 2]);
        assert_eq!(split(10, &[Some(30)]), vec![3]);
        assert_eq!(split(0, &[None, None]), vec![0, 0]);
        assert_eq!(split(5, &[Some(0), Some(0)]), vec![0, 0]);
        assert_eq!(split(9, &[None, None]).iter().sum::<i64>(), 9);
    }
}
