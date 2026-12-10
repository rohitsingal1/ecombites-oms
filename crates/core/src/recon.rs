//! Reconciliation, written once for every channel: compare what each order line should have
//! cost and earned with what the ledger shows, raise typed problems for money you're owed,
//! and track claims until the money is back.

use std::collections::HashSet;

use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};

use crate::catalog::{self, Product};
use crate::channels::Fulfilment;
use crate::ledger::{self, Event};
use crate::rules::{self, LineFacts, Zone};
use crate::Paise;

#[derive(Debug, thiserror::Error)]
pub enum ReconError {
    #[error("{0}")]
    Invalid(String),
    #[error("Not found.")]
    NotFound,
    #[error(transparent)]
    Catalog(#[from] catalog::CatalogError),
    #[error(transparent)]
    Ledger(#[from] ledger::LedgerError),
    #[error("database error: {0}")]
    Db(#[from] rusqlite::Error),
}

type Result<T> = std::result::Result<T, ReconError>;

/// Today's date on this computer, yyyy-mm-dd.
pub fn today() -> String {
    chrono::Local::now().format("%Y-%m-%d").to_string()
}

fn now() -> String {
    chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
}
fn rupees(p: i64) -> String {
    format!("₹{}", Paise(p).format_indian())
}

// ------------------------------------------------------------------ settings

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ReconSettings {
    /// Ignore differences up to this amount per line.
    pub threshold_paise: i64,
    /// Days after the order date before a missing payment is a problem.
    pub payment_wait_days: i64,
    /// Days after a return starts before "not received" is a problem.
    pub return_wait_days: i64,
}

impl Default for ReconSettings {
    fn default() -> Self {
        ReconSettings {
            threshold_paise: 100,
            payment_wait_days: 30,
            return_wait_days: 45,
        }
    }
}

const KEYS: [&str; 3] = [
    "recon.threshold_paise",
    "recon.payment_wait_days",
    "recon.return_wait_days",
];

pub fn load_settings(conn: &Connection) -> Result<ReconSettings> {
    let get = |k: &str| -> Result<Option<i64>> {
        Ok(conn
            .query_row("SELECT value FROM settings WHERE key = ?1", [k], |r| {
                r.get::<_, String>(0)
            })
            .optional()?
            .and_then(|v| v.parse().ok()))
    };
    let d = ReconSettings::default();
    Ok(ReconSettings {
        threshold_paise: get(KEYS[0])?.unwrap_or(d.threshold_paise),
        payment_wait_days: get(KEYS[1])?.unwrap_or(d.payment_wait_days),
        return_wait_days: get(KEYS[2])?.unwrap_or(d.return_wait_days),
    })
}

pub fn save_settings(conn: &Connection, s: &ReconSettings) -> Result<()> {
    if s.threshold_paise < 0
        || !(1..=365).contains(&s.payment_wait_days)
        || !(1..=365).contains(&s.return_wait_days)
    {
        return Err(ReconError::Invalid(
            "The limit can't be negative and waiting days must be 1–365.".into(),
        ));
    }
    for (k, v) in KEYS
        .iter()
        .zip([s.threshold_paise, s.payment_wait_days, s.return_wait_days])
    {
        conn.execute(
            "INSERT INTO settings (key, value) VALUES (?1, ?2) ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![k, v.to_string()],
        )?;
    }
    Ok(())
}

// ------------------------------------------------------------------ problems

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProblemKind {
    CommissionOvercharged,
    FixedFeeOvercharged,
    ShippingFeeOvercharged,
    PaymentMissing,
    ReturnNotReceived,
    ReturnDamaged,
    ReturnLost,
    RefundWithoutReturn,
}

impl ProblemKind {
    pub const ALL: [ProblemKind; 8] = [
        ProblemKind::CommissionOvercharged,
        ProblemKind::FixedFeeOvercharged,
        ProblemKind::ShippingFeeOvercharged,
        ProblemKind::PaymentMissing,
        ProblemKind::ReturnNotReceived,
        ProblemKind::ReturnDamaged,
        ProblemKind::ReturnLost,
        ProblemKind::RefundWithoutReturn,
    ];
    pub fn as_str(self) -> &'static str {
        match self {
            ProblemKind::CommissionOvercharged => "commission_overcharged",
            ProblemKind::FixedFeeOvercharged => "fixed_fee_overcharged",
            ProblemKind::ShippingFeeOvercharged => "shipping_fee_overcharged",
            ProblemKind::PaymentMissing => "payment_missing",
            ProblemKind::ReturnNotReceived => "return_not_received",
            ProblemKind::ReturnDamaged => "return_damaged",
            ProblemKind::ReturnLost => "return_lost",
            ProblemKind::RefundWithoutReturn => "refund_without_return",
        }
    }
    pub fn parse(s: &str) -> Option<ProblemKind> {
        Self::ALL.into_iter().find(|k| k.as_str() == s)
    }
    /// Plain-language name for lists.
    pub fn title(self) -> &'static str {
        match self {
            ProblemKind::CommissionOvercharged => "Commission higher than your rate",
            ProblemKind::FixedFeeOvercharged => "Fixed/closing fee higher than your rate",
            ProblemKind::ShippingFeeOvercharged => "Weight/shipping fee higher than expected",
            ProblemKind::PaymentMissing => "Order not paid",
            ProblemKind::ReturnNotReceived => "Return not received back",
            ProblemKind::ReturnDamaged => "Return came back damaged",
            ProblemKind::ReturnLost => "Return lost",
            ProblemKind::RefundWithoutReturn => "Buyer refunded, no return",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProblemStatus {
    Open,
    Claimed,
    Resolved,
    Dismissed,
}

impl ProblemStatus {
    fn as_str(self) -> &'static str {
        match self {
            ProblemStatus::Open => "open",
            ProblemStatus::Claimed => "claimed",
            ProblemStatus::Resolved => "resolved",
            ProblemStatus::Dismissed => "dismissed",
        }
    }
    fn parse(s: &str) -> ProblemStatus {
        match s {
            "claimed" => ProblemStatus::Claimed,
            "resolved" => ProblemStatus::Resolved,
            "dismissed" => ProblemStatus::Dismissed,
            _ => ProblemStatus::Open,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct Problem {
    pub id: String,
    pub profile_id: String,
    pub kind: ProblemKind,
    pub title: &'static str,
    pub channel_order_id: Option<String>,
    pub channel_sku: Option<String>,
    pub expected_paise: i64,
    pub actual_paise: i64,
    pub amount_paise: i64,
    pub explanation: String,
    pub status: ProblemStatus,
    pub claim_id: Option<String>,
    pub detected_on: String,
}

struct Found {
    key: String,
    kind: ProblemKind,
    order_id: Option<String>,
    order_line_id: Option<String>,
    return_id: Option<String>,
    expected: i64,
    actual: i64,
    amount: i64,
    explanation: String,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct RunSummary {
    pub lines_checked: usize,
    pub lines_skipped: usize,
    pub problems_open: usize,
    pub new_problems: usize,
    pub cleared: usize,
    pub open_amount_paise: i64,
}

struct LineRow {
    line_id: String,
    order_id: String,
    channel_order_id: String,
    channel_sku: String,
    order_date: String,
    status: String,
    fulfilment: Fulfilment,
    qty: i64,
    price: i64,
    product_id: Option<String>,
    marketplace_id: String,
    divisor: i64,
    wh_pin: Option<String>,
    wh_state: Option<String>,
    to_pin: Option<String>,
    to_state: Option<String>,
}

/// Re-check every order line and return of one account (or all accounts) as of `today`.
/// Problems already claimed, resolved or dismissed are left alone; open ones that no longer
/// hold (e.g. the payment arrived) are removed.
pub fn run(conn: &Connection, profile_id: Option<&str>, today: &str) -> Result<RunSummary> {
    let settings = load_settings(conn)?;
    let (com, ship) = rules::load_all(conn)?;
    let today_d = chrono::NaiveDate::parse_from_str(today, "%Y-%m-%d")
        .map_err(|_| ReconError::Invalid("bad date".into()))?;
    let days_since = |d: &str| {
        chrono::NaiveDate::parse_from_str(d, "%Y-%m-%d")
            .map(|x| (today_d - x).num_days())
            .unwrap_or(0)
    };
    let mut found: Vec<Found> = Vec::new();
    let mut summary = RunSummary::default();

    let lines: Vec<LineRow> = {
        let mut st = conn.prepare(
            "SELECT l.id, o.id, o.channel_order_id, l.channel_sku, o.order_date, o.status,
                coalesce(o.fulfilment, p.fulfilment), l.qty, l.item_price_paise, li.product_id,
                p.marketplace_id, m.volumetric_divisor, w.pincode, w.state_code, o.ship_to_pincode, o.ship_to_state
             FROM order_lines l
             JOIN orders o ON o.id = l.order_id
             JOIN profiles p ON p.id = o.profile_id
             JOIN marketplaces m ON m.id = p.marketplace_id
             LEFT JOIN listings li ON li.id = l.listing_id AND li.ignored = 0
             LEFT JOIN warehouses w ON w.id = o.warehouse_id
             WHERE (?1 IS NULL OR o.profile_id = ?1)",
        )?;
        let rows = st.query_map([profile_id], |r| {
            Ok(LineRow {
                line_id: r.get(0)?,
                order_id: r.get(1)?,
                channel_order_id: r.get(2)?,
                channel_sku: r.get(3)?,
                order_date: r.get(4)?,
                status: r.get(5)?,
                fulfilment: Fulfilment::parse(&r.get::<_, String>(6)?)
                    .unwrap_or(Fulfilment::Seller),
                qty: r.get(7)?,
                price: r.get(8)?,
                product_id: r.get(9)?,
                marketplace_id: r.get(10)?,
                divisor: r.get(11)?,
                wh_pin: r.get(12)?,
                wh_state: r.get(13)?,
                to_pin: r.get(14)?,
                to_state: r.get(15)?,
            })
        })?;
        rows.collect::<std::result::Result<_, _>>()?
    };

    let mut product_cache: std::collections::HashMap<String, Product> = Default::default();
    for l in &lines {
        let totals = ledger::totals_by_event(conn, &l.line_id)?;
        let total = |e: Event| {
            totals
                .iter()
                .filter(|(x, _)| *x == e)
                .map(|(_, v)| *v)
                .sum::<i64>()
        };
        let has = |e: Event| totals.iter().any(|(x, _)| *x == e);

        // 1. Unpaid: shipped/delivered, old enough, and no sale money at all.
        if matches!(l.status.as_str(), "shipped" | "delivered")
            && !has(Event::Sale)
            && days_since(&l.order_date) > settings.payment_wait_days
        {
            found.push(Found {
                key: format!("payment_missing:{}", l.line_id),
                kind: ProblemKind::PaymentMissing,
                order_id: Some(l.order_id.clone()),
                order_line_id: Some(l.line_id.clone()),
                return_id: None,
                expected: l.price,
                actual: 0,
                amount: l.price,
                explanation: format!(
                    "Order {} ({}) was shipped on or after {} but no payment for it has been seen in {} days.",
                    l.channel_order_id, l.channel_sku, l.order_date, settings.payment_wait_days
                ),
            });
        }

        // 2. Fees vs your rates. Refunded lines are skipped: channels reverse part of the fees
        //    on returns, which would look like a mismatch.
        let product = match &l.product_id {
            Some(pid) => {
                if !product_cache.contains_key(pid) {
                    product_cache.insert(pid.clone(), catalog::get_product(conn, pid)?);
                }
                product_cache.get(pid)
            }
            None => None,
        };
        if product.is_none() || has(Event::Refund) || totals.is_empty() {
            summary.lines_skipped += 1;
            continue;
        }
        summary.lines_checked += 1;
        let zone = Zone::estimate(
            l.wh_pin.as_deref(),
            l.wh_state.as_deref(),
            l.to_pin.as_deref(),
            l.to_state.as_deref(),
        );
        let exp = rules::expected_fees(
            &com,
            &ship,
            &LineFacts {
                marketplace_id: &l.marketplace_id,
                fulfilment: l.fulfilment,
                order_date: &l.order_date,
                qty: l.qty,
                item_price_paise: l.price,
                product,
                zone,
                volumetric_divisor: l.divisor,
            },
        );
        for (kind, event, expected) in [
            (
                ProblemKind::CommissionOvercharged,
                Event::Commission,
                exp.commission_paise,
            ),
            (
                ProblemKind::FixedFeeOvercharged,
                Event::FixedFee,
                exp.fixed_fee_paise,
            ),
            (
                ProblemKind::ShippingFeeOvercharged,
                Event::ShippingFee,
                exp.shipping_fee_paise,
            ),
        ] {
            let Some(expected) = expected else { continue };
            if !has(event) {
                continue; // not charged (yet); nothing to judge
            }
            let charged = -total(event);
            let over = charged - expected;
            if over > settings.threshold_paise {
                found.push(Found {
                    key: format!("{}:{}", kind.as_str(), l.line_id),
                    kind,
                    order_id: Some(l.order_id.clone()),
                    order_line_id: Some(l.line_id.clone()),
                    return_id: None,
                    expected,
                    actual: charged,
                    amount: over,
                    explanation: format!(
                        "Order {} ({}): charged {}, expected {} → {} too much. {}",
                        l.channel_order_id,
                        l.channel_sku,
                        rupees(charged),
                        rupees(expected),
                        rupees(over),
                        exp.working.join(". ")
                    ),
                });
            }
        }
    }

    // 3. Returns and refunds.
    struct Ret {
        id: String,
        line_id: Option<String>,
        order_id: Option<String>,
        channel_order_id: String,
        status: String,
        qty: i64,
        bad: i64,
        initiated: String,
        line_qty: Option<i64>,
        line_price: Option<i64>,
    }
    let rets: Vec<Ret> = {
        let mut st = conn.prepare(
            "SELECT r.id, r.order_line_id, l.order_id, r.channel_order_id, r.status, r.qty, r.bad_qty,
                r.initiated_on, l.qty, l.item_price_paise
             FROM returns r LEFT JOIN order_lines l ON l.id = r.order_line_id
             WHERE (?1 IS NULL OR r.profile_id = ?1)",
        )?;
        let rows = st.query_map([profile_id], |r| {
            Ok(Ret {
                id: r.get(0)?,
                line_id: r.get(1)?,
                order_id: r.get(2)?,
                channel_order_id: r.get(3)?,
                status: r.get(4)?,
                qty: r.get(5)?,
                bad: r.get(6)?,
                initiated: r.get(7)?,
                line_qty: r.get(8)?,
                line_price: r.get(9)?,
            })
        })?;
        rows.collect::<std::result::Result<_, _>>()?
    };
    let reimbursed = |line: &Option<String>| -> Result<i64> {
        Ok(match line {
            Some(l) => conn.query_row(
                "SELECT coalesce(sum(amount_paise), 0) FROM ledger_entries WHERE order_line_id = ?1 AND event = 'reimbursement'",
                [l],
                |r| r.get(0),
            )?,
            None => 0,
        })
    };
    let value_of = |qty: i64, line_qty: Option<i64>, price: Option<i64>| match (line_qty, price) {
        (Some(lq), Some(p)) if lq > 0 => p * qty / lq,
        _ => 0,
    };
    for r in &rets {
        let paid_back = reimbursed(&r.line_id)?;
        let (kind, units, why) = match r.status.as_str() {
            "expected" if days_since(&r.initiated) > settings.return_wait_days => (
                ProblemKind::ReturnNotReceived,
                r.qty,
                format!(
                    "started on {} and not received back after {} days",
                    r.initiated, settings.return_wait_days
                ),
            ),
            "lost" => (ProblemKind::ReturnLost, r.qty, "marked lost".to_string()),
            "received" if r.bad > 0 => (
                ProblemKind::ReturnDamaged,
                r.bad,
                format!("{} unit(s) came back damaged", r.bad),
            ),
            _ => continue,
        };
        let value = value_of(units, r.line_qty, r.line_price);
        let owed = value - paid_back;
        if owed > settings.threshold_paise || (value == 0 && paid_back == 0) {
            found.push(Found {
                key: format!("{}:{}", kind.as_str(), r.id),
                kind,
                order_id: r.order_id.clone(),
                order_line_id: r.line_id.clone(),
                return_id: Some(r.id.clone()),
                expected: value,
                actual: paid_back,
                amount: owed.max(0),
                explanation: format!(
                    "Return for order {}: {}. Item value {}, reimbursed so far {}.",
                    r.channel_order_id,
                    why,
                    rupees(value),
                    rupees(paid_back)
                ),
            });
        }
    }

    // Refund with no return record at all, old enough, not reimbursed.
    {
        let mut st = conn.prepare(
            "SELECT e.order_line_id, l.order_id, o.channel_order_id, min(e.posted_on), -sum(e.amount_paise)
             FROM ledger_entries e
             JOIN order_lines l ON l.id = e.order_line_id JOIN orders o ON o.id = l.order_id
             WHERE e.event = 'refund' AND (?1 IS NULL OR e.profile_id = ?1)
               AND NOT EXISTS (SELECT 1 FROM returns r WHERE r.order_line_id = e.order_line_id)
             GROUP BY e.order_line_id",
        )?;
        let rows: Vec<(String, String, String, String, i64)> = st
            .query_map([profile_id], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
            })?
            .collect::<std::result::Result<_, _>>()?;
        for (line, order, coid, first, refunded) in rows {
            if days_since(&first) <= settings.return_wait_days {
                continue;
            }
            let paid_back = reimbursed(&Some(line.clone()))?;
            let owed = refunded - paid_back;
            if owed > settings.threshold_paise {
                found.push(Found {
                    key: format!("refund_without_return:{line}"),
                    kind: ProblemKind::RefundWithoutReturn,
                    order_id: Some(order),
                    order_line_id: Some(line),
                    return_id: None,
                    expected: refunded,
                    actual: paid_back,
                    amount: owed,
                    explanation: format!(
                        "Order {coid}: the buyer was refunded {} on {first}, but no return has been recorded after {} days.",
                        rupees(refunded), settings.return_wait_days
                    ),
                });
            }
        }
    }

    // Store: upsert found problems, drop open ones that no longer hold.
    let ts = now();
    let tx = conn.unchecked_transaction()?;
    let mut keys = HashSet::new();
    for f in &found {
        keys.insert(f.key.clone());
        let pid: String = match (&f.order_id, &f.return_id) {
            (Some(o), _) => {
                tx.query_row("SELECT profile_id FROM orders WHERE id = ?1", [o], |r| {
                    r.get(0)
                })?
            }
            (None, Some(r)) => {
                tx.query_row("SELECT profile_id FROM returns WHERE id = ?1", [r], |x| {
                    x.get(0)
                })?
            }
            _ => continue,
        };
        let existed: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM problems WHERE problem_key = ?1)",
            [&f.key],
            |r| r.get(0),
        )?;
        if !existed {
            summary.new_problems += 1;
        }
        tx.execute(
            "INSERT INTO problems (id, problem_key, profile_id, kind, order_id, order_line_id, return_id,
                expected_paise, actual_paise, amount_paise, explanation, detected_on, updated_at)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13)
             ON CONFLICT(problem_key) DO UPDATE SET expected_paise = excluded.expected_paise,
                actual_paise = excluded.actual_paise, amount_paise = excluded.amount_paise,
                explanation = excluded.explanation, updated_at = excluded.updated_at",
            params![uuid::Uuid::now_v7().to_string(), f.key, pid, f.kind.as_str(), f.order_id, f.order_line_id,
                f.return_id, f.expected, f.actual, f.amount, f.explanation, today, ts],
        )?;
    }
    let open: Vec<(String, String)> = {
        let mut st = tx.prepare("SELECT id, problem_key FROM problems WHERE status = 'open' AND (?1 IS NULL OR profile_id = ?1)")?;
        let rows = st.query_map([profile_id], |r| Ok((r.get(0)?, r.get(1)?)))?;
        rows.collect::<std::result::Result<_, _>>()?
    };
    for (id, key) in open {
        if !keys.contains(&key) {
            tx.execute("DELETE FROM problems WHERE id = ?1", [&id])?;
            summary.cleared += 1;
        }
    }
    tx.commit()?;
    let (n, amt): (i64, i64) = conn.query_row(
        "SELECT count(*), coalesce(sum(amount_paise), 0) FROM problems WHERE status = 'open' AND (?1 IS NULL OR profile_id = ?1)",
        [profile_id],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    summary.problems_open = n as usize;
    summary.open_amount_paise = amt;
    Ok(summary)
}

pub fn list_problems(
    conn: &Connection,
    profile_id: Option<&str>,
    status: Option<ProblemStatus>,
) -> Result<Vec<Problem>> {
    let mut st = conn.prepare(
        "SELECT pr.id, pr.profile_id, pr.kind, o.channel_order_id, l.channel_sku, pr.expected_paise,
            pr.actual_paise, pr.amount_paise, pr.explanation, pr.status, pr.claim_id, pr.detected_on
         FROM problems pr
         LEFT JOIN orders o ON o.id = pr.order_id
         LEFT JOIN order_lines l ON l.id = pr.order_line_id
         WHERE (?1 IS NULL OR pr.profile_id = ?1) AND (?2 IS NULL OR pr.status = ?2)
         ORDER BY pr.amount_paise DESC",
    )?;
    let rows = st.query_map(
        params![profile_id, status.map(ProblemStatus::as_str)],
        |r| {
            let kind =
                ProblemKind::parse(&r.get::<_, String>(2)?).unwrap_or(ProblemKind::PaymentMissing);
            Ok(Problem {
                id: r.get(0)?,
                profile_id: r.get(1)?,
                kind,
                title: kind.title(),
                channel_order_id: r.get(3)?,
                channel_sku: r.get(4)?,
                expected_paise: r.get(5)?,
                actual_paise: r.get(6)?,
                amount_paise: r.get(7)?,
                explanation: r.get(8)?,
                status: ProblemStatus::parse(&r.get::<_, String>(9)?),
                claim_id: r.get(10)?,
                detected_on: r.get(11)?,
            })
        },
    )?;
    Ok(rows.collect::<std::result::Result<_, _>>()?)
}

/// Not worth claiming (or already handled outside the app). Stays dismissed on re-runs.
pub fn dismiss_problem(conn: &Connection, id: &str) -> Result<()> {
    let n = conn.execute(
        "UPDATE problems SET status = 'dismissed', updated_at = ?2 WHERE id = ?1 AND status = 'open'",
        params![id, now()],
    )?;
    if n == 0 {
        return Err(ReconError::Invalid(
            "Only open problems can be dismissed.".into(),
        ));
    }
    Ok(())
}

/// Undo a dismissal.
pub fn reopen_problem(conn: &Connection, id: &str) -> Result<()> {
    let n = conn.execute(
        "UPDATE problems SET status = 'open', updated_at = ?2 WHERE id = ?1 AND status = 'dismissed'",
        params![id, now()],
    )?;
    if n == 0 {
        return Err(ReconError::Invalid(
            "Only dismissed problems can be reopened.".into(),
        ));
    }
    Ok(())
}

// ------------------------------------------------------------------ claims

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ClaimStatus {
    Draft,
    Submitted,
    Approved,
    Rejected,
    Paid,
}

impl ClaimStatus {
    fn as_str(self) -> &'static str {
        match self {
            ClaimStatus::Draft => "draft",
            ClaimStatus::Submitted => "submitted",
            ClaimStatus::Approved => "approved",
            ClaimStatus::Rejected => "rejected",
            ClaimStatus::Paid => "paid",
        }
    }
    fn parse(s: &str) -> ClaimStatus {
        match s {
            "submitted" => ClaimStatus::Submitted,
            "approved" => ClaimStatus::Approved,
            "rejected" => ClaimStatus::Rejected,
            "paid" => ClaimStatus::Paid,
            _ => ClaimStatus::Draft,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct Claim {
    pub id: String,
    pub profile_id: String,
    pub title: String,
    pub details: String,
    pub case_ref: Option<String>,
    pub status: ClaimStatus,
    pub expected_paise: i64,
    pub recovered_paise: i64,
    pub submitted_on: Option<String>,
    pub follow_up_on: Option<String>,
    pub problem_ids: Vec<String>,
}

/// Open a claim for one or more open problems of the same account. The claim text lists
/// each problem's explanation, ready to paste into the channel's support form.
pub fn create_claim(
    conn: &Connection,
    problem_ids: &[String],
    title: Option<&str>,
) -> Result<Claim> {
    if problem_ids.is_empty() {
        return Err(ReconError::Invalid(
            "Choose at least one problem to claim.".into(),
        ));
    }
    let mut profile: Option<String> = None;
    let mut total = 0;
    let mut lines = Vec::new();
    let mut first_kind = None;
    for id in problem_ids {
        let (pid, status, amount, expl, kind): (String, String, i64, String, String) = conn
            .query_row(
                "SELECT profile_id, status, amount_paise, explanation, kind FROM problems WHERE id = ?1",
                [id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
            )
            .optional()?
            .ok_or(ReconError::NotFound)?;
        if status != "open" {
            return Err(ReconError::Invalid(
                "Only open problems can be put in a new claim.".into(),
            ));
        }
        if profile.as_ref().is_some_and(|p| *p != pid) {
            return Err(ReconError::Invalid(
                "A claim can only cover one channel account.".into(),
            ));
        }
        profile = Some(pid);
        first_kind.get_or_insert(kind);
        total += amount;
        lines.push(format!("- {expl}"));
    }
    let profile = profile.expect("at least one problem");
    let title = title
        .map(str::trim)
        .filter(|t| !t.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| {
            let k = first_kind
                .as_deref()
                .and_then(ProblemKind::parse)
                .map_or("Claim", |k| k.title());
            if problem_ids.len() == 1 {
                k.to_string()
            } else {
                format!("{k} and others ({} orders)", problem_ids.len())
            }
        });
    let details = format!("{}\n\nTotal claimed: {}", lines.join("\n"), rupees(total));
    let id = uuid::Uuid::now_v7().to_string();
    let ts = now();
    let tx = conn.unchecked_transaction()?;
    tx.execute(
        "INSERT INTO claims (id, profile_id, title, details, expected_paise, created_at, updated_at)
         VALUES (?1,?2,?3,?4,?5,?6,?6)",
        params![id, profile, title, details, total, ts],
    )?;
    for pid in problem_ids {
        tx.execute(
            "UPDATE problems SET status = 'claimed', claim_id = ?2, updated_at = ?3 WHERE id = ?1",
            params![pid, id, ts],
        )?;
    }
    tx.commit()?;
    get_claim(conn, &id)
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct ClaimUpdate {
    pub status: Option<ClaimStatus>,
    /// Some("") clears it.
    pub case_ref: Option<String>,
    pub recovered_paise: Option<i64>,
    pub submitted_on: Option<String>,
    /// Some("") clears it.
    pub follow_up_on: Option<String>,
}

fn replace_opt(new: &Option<String>, old: Option<String>) -> Option<String> {
    match new.as_deref().map(str::trim) {
        Some("") => None,
        Some(v) => Some(v.to_string()),
        None => old,
    }
}

/// Move a claim along. Approved/paid resolves its problems; rejected sends them back to open
/// (dismiss them if you won't try again).
pub fn update_claim(conn: &Connection, id: &str, u: &ClaimUpdate) -> Result<Claim> {
    let c = get_claim(conn, id)?;
    if u.recovered_paise.is_some_and(|v| v < 0) {
        return Err(ReconError::Invalid(
            "The recovered amount can't be negative.".into(),
        ));
    }
    let status = u.status.unwrap_or(c.status);
    let submitted_on = u
        .submitted_on
        .clone()
        .or(c.submitted_on)
        .or_else(|| (status == ClaimStatus::Submitted).then(|| now()[..10].to_string()));
    let ts = now();
    let tx = conn.unchecked_transaction()?;
    tx.execute(
        "UPDATE claims SET status = ?2, case_ref = ?3, recovered_paise = ?4, submitted_on = ?5,
            follow_up_on = ?6, updated_at = ?7 WHERE id = ?1",
        params![
            id,
            status.as_str(),
            replace_opt(&u.case_ref, c.case_ref),
            u.recovered_paise.unwrap_or(c.recovered_paise),
            submitted_on,
            replace_opt(&u.follow_up_on, c.follow_up_on),
            ts
        ],
    )?;
    match status {
        ClaimStatus::Approved | ClaimStatus::Paid => {
            tx.execute(
                "UPDATE problems SET status = 'resolved', updated_at = ?2 WHERE claim_id = ?1",
                params![id, ts],
            )?;
        }
        ClaimStatus::Rejected => {
            tx.execute("UPDATE problems SET status = 'open', claim_id = NULL, updated_at = ?2 WHERE claim_id = ?1", params![id, ts])?;
        }
        _ => {}
    }
    tx.commit()?;
    get_claim(conn, id)
}

pub fn get_claim(conn: &Connection, id: &str) -> Result<Claim> {
    let mut c = conn
        .query_row(
            "SELECT id, profile_id, title, details, case_ref, status, expected_paise, recovered_paise,
                submitted_on, follow_up_on FROM claims WHERE id = ?1",
            [id],
            |r| {
                Ok(Claim {
                    id: r.get(0)?,
                    profile_id: r.get(1)?,
                    title: r.get(2)?,
                    details: r.get(3)?,
                    case_ref: r.get(4)?,
                    status: ClaimStatus::parse(&r.get::<_, String>(5)?),
                    expected_paise: r.get(6)?,
                    recovered_paise: r.get(7)?,
                    submitted_on: r.get(8)?,
                    follow_up_on: r.get(9)?,
                    problem_ids: Vec::new(),
                })
            },
        )
        .optional()?
        .ok_or(ReconError::NotFound)?;
    let mut st = conn.prepare("SELECT id FROM problems WHERE claim_id = ?1")?;
    c.problem_ids = st
        .query_map([id], |r| r.get(0))?
        .collect::<std::result::Result<_, _>>()?;
    Ok(c)
}

pub fn list_claims(conn: &Connection, profile_id: Option<&str>) -> Result<Vec<Claim>> {
    let ids: Vec<String> = {
        let mut st = conn.prepare(
            "SELECT id FROM claims WHERE (?1 IS NULL OR profile_id = ?1) ORDER BY created_at DESC",
        )?;
        let rows = st.query_map([profile_id], |r| r.get(0))?;
        rows.collect::<std::result::Result<_, _>>()?
    };
    ids.iter().map(|id| get_claim(conn, id)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::ProductInput;
    use crate::ledger::tests::{entry, order};
    use crate::ledger::{NewReturn, ReturnKind, ReturnStatus};
    use crate::profiles::{self, ProfileInput};
    use crate::rules::{CommissionRule, ShippingRule};
    use crate::workspace::testing::new_workspace;

    #[test]
    fn end_to_end_problems_and_claims() {
        let ws = new_workspace("recon");
        let c = &ws.conn;
        let p = profiles::save(
            c,
            None,
            &ProfileInput::new("FBA", "amazon.in", Fulfilment::Channel),
        )
        .unwrap();
        let cat = catalog::add_category(c, "Shirts").unwrap();
        catalog::save_product(
            c,
            None,
            &ProductInput {
                sku: "SKU-A".into(),
                category_id: Some(cat.id.clone()),
                weight_g: Some(400),
                ..Default::default()
            },
        )
        .unwrap();
        rules::add_commission_rule(
            c,
            &CommissionRule {
                id: String::new(),
                marketplace_id: "amazon.in".into(),
                category_id: Some(cat.id.clone()),
                fulfilment: None,
                price_from_paise: 0,
                price_to_paise: None,
                commission_bp: 1_000,
                fixed_fee_paise: 0,
                valid_from: "2026-01-01".into(),
                valid_to: None,
            },
        )
        .unwrap();
        rules::add_shipping_rule(
            c,
            &ShippingRule {
                id: String::new(),
                marketplace_id: "amazon.in".into(),
                fulfilment: None,
                zone: None,
                weight_from_g: 0,
                weight_to_g: Some(500),
                base_fee_paise: 3_900,
                step_g: None,
                step_fee_paise: 0,
                valid_from: "2026-01-01".into(),
                valid_to: None,
            },
        )
        .unwrap();

        // Order 1: correct commission, weight fee ₹63 instead of ₹39.
        ledger::upsert_order(c, &p, None, &order("O-1", &[("i1", "SKU-A", 1, 50_000)])).unwrap();
        ledger::add_entries(
            c,
            &p,
            None,
            &[
                entry("1", "O-1", None, Event::Sale, 50_000),
                entry("2", "O-1", None, Event::Commission, -5_000),
                entry("3", "O-1", None, Event::ShippingFee, -6_300),
            ],
        )
        .unwrap();
        // Order 2: never paid. Order 3: unmapped SKU, can't be judged.
        ledger::upsert_order(c, &p, None, &order("O-2", &[("i1", "SKU-A", 1, 40_000)])).unwrap();
        ledger::upsert_order(c, &p, None, &order("O-3", &[("i1", "UNKNOWN", 1, 40_000)])).unwrap();
        ledger::add_entries(c, &p, None, &[entry("7", "O-3", None, Event::Sale, 40_000)]).unwrap();
        // Order 4: returned, never came back.
        ledger::upsert_order(c, &p, None, &order("O-4", &[("i1", "SKU-A", 2, 80_000)])).unwrap();
        ledger::add_entries(
            c,
            &p,
            None,
            &[
                entry("4", "O-4", None, Event::Sale, 80_000),
                entry("5", "O-4", None, Event::Refund, -40_000),
            ],
        )
        .unwrap();
        ledger::upsert_return(
            c,
            &p,
            None,
            &NewReturn {
                channel_order_id: "O-4".into(),
                line_ref: None,
                channel_return_id: None,
                kind: ReturnKind::Customer,
                status: ReturnStatus::Expected,
                qty: 1,
                good_qty: 0,
                bad_qty: 0,
                initiated_on: "2026-05-15".into(),
                received_on: None,
                reason: None,
                row_key: "R-4".into(),
            },
        )
        .unwrap();

        let s = run(c, Some(&p), "2026-08-01").unwrap();
        let probs = list_problems(c, Some(&p), Some(ProblemStatus::Open)).unwrap();
        let kinds: HashSet<_> = probs.iter().map(|x| x.kind).collect();
        assert_eq!(
            kinds,
            HashSet::from([
                ProblemKind::ShippingFeeOvercharged,
                ProblemKind::PaymentMissing,
                ProblemKind::ReturnNotReceived,
            ]),
            "{probs:#?}"
        );
        let fee = probs
            .iter()
            .find(|x| x.kind == ProblemKind::ShippingFeeOvercharged)
            .unwrap();
        assert_eq!(
            (fee.actual_paise, fee.expected_paise, fee.amount_paise),
            (6_300, 3_900, 2_400)
        );
        let ret = probs
            .iter()
            .find(|x| x.kind == ProblemKind::ReturnNotReceived)
            .unwrap();
        assert_eq!(ret.amount_paise, 40_000, "one of two units");
        assert_eq!(s.new_problems, 3);
        assert_eq!(s.open_amount_paise, 2_400 + 40_000 + 40_000);

        // Re-run: no duplicates. Payment arrives: that problem clears itself.
        assert_eq!(run(c, Some(&p), "2026-08-01").unwrap().new_problems, 0);
        ledger::add_entries(c, &p, None, &[entry("6", "O-2", None, Event::Sale, 40_000)]).unwrap();
        let s = run(c, Some(&p), "2026-08-02").unwrap();
        assert_eq!((s.cleared, s.problems_open), (1, 2));

        // Claim the fee problem, then the channel pays: resolved, and stays so on re-run.
        let claim = create_claim(c, std::slice::from_ref(&fee.id), None).unwrap();
        assert_eq!(claim.expected_paise, 2_400);
        assert!(
            claim.details.contains("₹24.00 too much"),
            "{}",
            claim.details
        );
        assert!(
            create_claim(c, std::slice::from_ref(&fee.id), None).is_err(),
            "already claimed"
        );
        let claim = update_claim(
            c,
            &claim.id,
            &ClaimUpdate {
                status: Some(ClaimStatus::Submitted),
                case_ref: Some("CASE-1".into()),
                ..Default::default()
            },
        )
        .unwrap();
        assert!(claim.submitted_on.is_some());
        update_claim(
            c,
            &claim.id,
            &ClaimUpdate {
                status: Some(ClaimStatus::Paid),
                recovered_paise: Some(2_400),
                ..Default::default()
            },
        )
        .unwrap();
        run(c, Some(&p), "2026-08-03").unwrap();
        assert_eq!(
            list_problems(c, Some(&p), Some(ProblemStatus::Resolved))
                .unwrap()
                .len(),
            1
        );

        // Dismissed stays dismissed; can be reopened; claimed ones can't be dismissed.
        assert!(dismiss_problem(c, &fee.id).is_err());
        dismiss_problem(c, &ret.id).unwrap();
        reopen_problem(c, &ret.id).unwrap();
        dismiss_problem(c, &ret.id).unwrap();
        let s = run(c, Some(&p), "2026-08-04").unwrap();
        assert_eq!(s.problems_open, 0);

        let mut st = load_settings(c).unwrap();
        st.threshold_paise = 5_000;
        save_settings(c, &st).unwrap();
        assert_eq!(load_settings(c).unwrap().threshold_paise, 5_000);
        assert!(save_settings(
            c,
            &ReconSettings {
                payment_wait_days: 0,
                ..st
            }
        )
        .is_err());
    }
}
