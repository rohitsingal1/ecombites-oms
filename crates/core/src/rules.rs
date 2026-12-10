//! Fee rules the seller enters (or imports) per storefront, and the engine that turns them
//! into the fee each order line SHOULD have been charged. Rates change often and differ by
//! seller, so the app ships no rates of its own.

use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};

use crate::catalog::{CatalogError, Product};
use crate::channels::Fulfilment;

type Result<T> = std::result::Result<T, CatalogError>;

fn bad(m: &str) -> CatalogError {
    CatalogError::Invalid(m.into())
}

fn check_dates(from: &str, to: Option<&str>) -> Result<()> {
    let ok = |d: &str| chrono::NaiveDate::parse_from_str(d, "%Y-%m-%d").is_ok();
    if !ok(from) || to.is_some_and(|t| !ok(t)) {
        return Err(bad("Dates must be like 2026-04-01."));
    }
    if to.is_some_and(|t| t < from) {
        return Err(bad("The end date is before the start date."));
    }
    Ok(())
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CommissionRule {
    #[serde(default)]
    pub id: String,
    pub marketplace_id: String,
    /// None = default for every category on this storefront.
    pub category_id: Option<String>,
    pub fulfilment: Option<Fulfilment>,
    #[serde(default)]
    pub price_from_paise: i64,
    pub price_to_paise: Option<i64>,
    pub commission_bp: u32,
    #[serde(default)]
    pub fixed_fee_paise: i64,
    pub valid_from: String,
    pub valid_to: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ShippingRule {
    #[serde(default)]
    pub id: String,
    pub marketplace_id: String,
    pub fulfilment: Option<Fulfilment>,
    pub zone: Option<Zone>,
    #[serde(default)]
    pub weight_from_g: i64,
    /// Exclusive.
    pub weight_to_g: Option<i64>,
    pub base_fee_paise: i64,
    /// Each started step above `weight_from_g` adds `step_fee_paise`. None = flat.
    pub step_g: Option<i64>,
    #[serde(default)]
    pub step_fee_paise: i64,
    pub valid_from: String,
    pub valid_to: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Zone {
    Local,
    Regional,
    National,
}

impl Zone {
    fn as_str(self) -> &'static str {
        match self {
            Zone::Local => "local",
            Zone::Regional => "regional",
            Zone::National => "national",
        }
    }
    fn parse(s: &str) -> Option<Zone> {
        match s {
            "local" => Some(Zone::Local),
            "regional" => Some(Zone::Regional),
            "national" => Some(Zone::National),
            _ => None,
        }
    }

    /// Rough zone from where the parcel left and where it went: same first three PIN digits
    /// (same sorting district) = local; same state = regional; else national. Channels use
    /// their own zone maps, so treat a zone-based expectation as approximate.
    pub fn estimate(
        from_pin: Option<&str>,
        from_state: Option<&str>,
        to_pin: Option<&str>,
        to_state: Option<&str>,
    ) -> Option<Zone> {
        let pin3 = |p: Option<&str>| {
            p.map(str::trim)
                .filter(|p| p.len() == 6)
                .map(|p| p[..3].to_string())
        };
        if let (Some(a), Some(b)) = (pin3(from_pin), pin3(to_pin)) {
            if a == b {
                return Some(Zone::Local);
            }
        }
        match (from_state, to_state) {
            (Some(a), Some(b)) if a.eq_ignore_ascii_case(b) => Some(Zone::Regional),
            (Some(_), Some(_)) => Some(Zone::National),
            _ => None,
        }
    }
}

fn opt_f(f: Option<Fulfilment>) -> Option<&'static str> {
    f.map(Fulfilment::as_str)
}

pub fn add_commission_rule(conn: &Connection, r: &CommissionRule) -> Result<String> {
    check_dates(&r.valid_from, r.valid_to.as_deref())?;
    if r.commission_bp > 10_000 || r.fixed_fee_paise < 0 || r.price_from_paise < 0 {
        return Err(bad("Commission must be 0–100% and fees can't be negative."));
    }
    if r.price_to_paise.is_some_and(|t| t < r.price_from_paise) {
        return Err(bad("The price band ends before it starts."));
    }
    let id = uuid::Uuid::now_v7().to_string();
    conn.execute(
        "INSERT INTO commission_rules (id, marketplace_id, category_id, fulfilment, price_from_paise,
            price_to_paise, commission_bp, fixed_fee_paise, valid_from, valid_to)
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10)",
        params![id, r.marketplace_id, r.category_id, opt_f(r.fulfilment), r.price_from_paise,
            r.price_to_paise, r.commission_bp, r.fixed_fee_paise, r.valid_from, r.valid_to],
    )?;
    Ok(id)
}

pub fn add_shipping_rule(conn: &Connection, r: &ShippingRule) -> Result<String> {
    check_dates(&r.valid_from, r.valid_to.as_deref())?;
    if r.base_fee_paise < 0
        || r.step_fee_paise < 0
        || r.weight_from_g < 0
        || r.step_g.is_some_and(|s| s <= 0)
    {
        return Err(bad("Weights, steps and fees must be positive."));
    }
    if r.weight_to_g.is_some_and(|t| t <= r.weight_from_g) {
        return Err(bad("The weight band ends before it starts."));
    }
    let id = uuid::Uuid::now_v7().to_string();
    conn.execute(
        "INSERT INTO shipping_rules (id, marketplace_id, fulfilment, zone, weight_from_g, weight_to_g,
            base_fee_paise, step_g, step_fee_paise, valid_from, valid_to)
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11)",
        params![id, r.marketplace_id, opt_f(r.fulfilment), r.zone.map(Zone::as_str), r.weight_from_g,
            r.weight_to_g, r.base_fee_paise, r.step_g, r.step_fee_paise, r.valid_from, r.valid_to],
    )?;
    Ok(id)
}

pub fn delete_rule(conn: &Connection, id: &str) -> Result<()> {
    let n = conn.execute("DELETE FROM commission_rules WHERE id = ?1", [id])?
        + conn.execute("DELETE FROM shipping_rules WHERE id = ?1", [id])?;
    if n == 0 {
        return Err(CatalogError::NotFound);
    }
    Ok(())
}

pub fn list_commission_rules(
    conn: &Connection,
    marketplace_id: Option<&str>,
) -> Result<Vec<CommissionRule>> {
    let mut st = conn.prepare(
        "SELECT id, marketplace_id, category_id, fulfilment, price_from_paise, price_to_paise,
            commission_bp, fixed_fee_paise, valid_from, valid_to
         FROM commission_rules WHERE (?1 IS NULL OR marketplace_id = ?1)
         ORDER BY marketplace_id, category_id IS NULL, category_id, price_from_paise, valid_from",
    )?;
    let rows = st.query_map([marketplace_id], |r| {
        Ok(CommissionRule {
            id: r.get(0)?,
            marketplace_id: r.get(1)?,
            category_id: r.get(2)?,
            fulfilment: r
                .get::<_, Option<String>>(3)?
                .as_deref()
                .and_then(Fulfilment::parse),
            price_from_paise: r.get(4)?,
            price_to_paise: r.get(5)?,
            commission_bp: r.get(6)?,
            fixed_fee_paise: r.get(7)?,
            valid_from: r.get(8)?,
            valid_to: r.get(9)?,
        })
    })?;
    Ok(rows.collect::<std::result::Result<_, _>>()?)
}

pub fn list_shipping_rules(
    conn: &Connection,
    marketplace_id: Option<&str>,
) -> Result<Vec<ShippingRule>> {
    let mut st = conn.prepare(
        "SELECT id, marketplace_id, fulfilment, zone, weight_from_g, weight_to_g, base_fee_paise,
            step_g, step_fee_paise, valid_from, valid_to
         FROM shipping_rules WHERE (?1 IS NULL OR marketplace_id = ?1)
         ORDER BY marketplace_id, zone, weight_from_g, valid_from",
    )?;
    let rows = st.query_map([marketplace_id], |r| {
        Ok(ShippingRule {
            id: r.get(0)?,
            marketplace_id: r.get(1)?,
            fulfilment: r
                .get::<_, Option<String>>(2)?
                .as_deref()
                .and_then(Fulfilment::parse),
            zone: r
                .get::<_, Option<String>>(3)?
                .as_deref()
                .and_then(Zone::parse),
            weight_from_g: r.get(4)?,
            weight_to_g: r.get(5)?,
            base_fee_paise: r.get(6)?,
            step_g: r.get(7)?,
            step_fee_paise: r.get(8)?,
            valid_from: r.get(9)?,
            valid_to: r.get(10)?,
        })
    })?;
    Ok(rows.collect::<std::result::Result<_, _>>()?)
}

// ------------------------------------------------------------------ the engine

/// What one order line should have cost in channel fees. Each part is None when no rule
/// (or no product data) covers it, so reconciliation can skip what it can't judge.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct ExpectedFees {
    pub commission_paise: Option<i64>,
    pub fixed_fee_paise: Option<i64>,
    pub shipping_fee_paise: Option<i64>,
    /// Plain-language working, shown next to a problem.
    pub working: Vec<String>,
}

pub struct LineFacts<'a> {
    pub marketplace_id: &'a str,
    pub fulfilment: Fulfilment,
    pub order_date: &'a str,
    pub qty: i64,
    /// What the buyer paid for the line (all units), incl. GST.
    pub item_price_paise: i64,
    pub product: Option<&'a Product>,
    pub zone: Option<Zone>,
    pub volumetric_divisor: i64,
}

fn in_dates(from: &str, to: Option<&str>, d: &str) -> bool {
    from <= d && to.is_none_or(|t| d <= t)
}

/// Percent of paise, rounded half up, from basis points.
pub fn bp_of(amount_paise: i64, bp: u32) -> i64 {
    (amount_paise * bp as i64 + 5_000).div_euclid(10_000)
}

/// 1250 bp → "12.5", 1000 → "10". Integer maths only.
pub fn percent(bp: u32) -> String {
    let (w, f) = (bp / 100, bp % 100);
    match f {
        0 => w.to_string(),
        f if f % 10 == 0 => format!("{w}.{}", f / 10),
        f => format!("{w}.{f:02}"),
    }
}

fn rupees(p: i64) -> String {
    format!("₹{}", crate::Paise(p).format_indian())
}

pub fn expected_fees(
    commission: &[CommissionRule],
    shipping: &[ShippingRule],
    f: &LineFacts<'_>,
) -> ExpectedFees {
    let mut out = ExpectedFees::default();
    let qty = f.qty.max(1);
    let unit_price = f.item_price_paise / qty;
    let category = f.product.and_then(|p| p.category_id.as_deref());

    // Most specific commission rule: own category beats default; exact fulfilment beats any;
    // newest start date wins among equals.
    let best = commission
        .iter()
        .filter(|r| r.marketplace_id == f.marketplace_id)
        .filter(|r| r.category_id.is_none() || r.category_id.as_deref() == category)
        .filter(|r| r.fulfilment.is_none_or(|x| x == f.fulfilment))
        .filter(|r| {
            r.price_from_paise <= unit_price && r.price_to_paise.is_none_or(|t| unit_price <= t)
        })
        .filter(|r| in_dates(&r.valid_from, r.valid_to.as_deref(), f.order_date))
        .max_by(|a, b| {
            (
                a.category_id.is_some(),
                a.fulfilment.is_some(),
                &a.valid_from,
            )
                .cmp(&(
                    b.category_id.is_some(),
                    b.fulfilment.is_some(),
                    &b.valid_from,
                ))
        });
    if let Some(r) = best {
        let c = bp_of(f.item_price_paise, r.commission_bp);
        out.commission_paise = Some(c);
        out.fixed_fee_paise = Some(r.fixed_fee_paise * qty);
        out.working.push(format!(
            "Commission {}% of {} = {}{}",
            percent(r.commission_bp),
            rupees(f.item_price_paise),
            rupees(c),
            if r.fixed_fee_paise > 0 {
                format!(
                    "; fixed fee {} × {qty} = {}",
                    rupees(r.fixed_fee_paise),
                    rupees(r.fixed_fee_paise * qty)
                )
            } else {
                String::new()
            }
        ));
    }

    let weight = f
        .product
        .and_then(|p| p.chargeable_weight_g(f.volumetric_divisor));
    if let Some(w) = weight {
        let rule = shipping
            .iter()
            .filter(|r| r.marketplace_id == f.marketplace_id)
            .filter(|r| r.fulfilment.is_none_or(|x| x == f.fulfilment))
            .filter(|r| r.zone.is_none() || r.zone == f.zone)
            .filter(|r| r.weight_from_g <= w && r.weight_to_g.is_none_or(|t| w < t))
            .filter(|r| in_dates(&r.valid_from, r.valid_to.as_deref(), f.order_date))
            .max_by(|a, b| {
                (a.zone.is_some(), a.fulfilment.is_some(), &a.valid_from).cmp(&(
                    b.zone.is_some(),
                    b.fulfilment.is_some(),
                    &b.valid_from,
                ))
            });
        if let Some(r) = rule {
            let steps = match r.step_g {
                Some(s) if w > r.weight_from_g => (w - r.weight_from_g + s - 1) / s,
                _ => 0,
            };
            let unit = r.base_fee_paise + steps * r.step_fee_paise;
            out.shipping_fee_paise = Some(unit * qty);
            out.working.push(format!(
                "Shipping/handling for {w} g{} = {} × {qty} = {}",
                r.zone
                    .map(|z| format!(" ({} zone)", z.as_str()))
                    .unwrap_or_default(),
                rupees(unit),
                rupees(unit * qty)
            ));
        }
    }
    out
}

/// All rules, loaded once per reconciliation run.
pub fn load_all(conn: &Connection) -> Result<(Vec<CommissionRule>, Vec<ShippingRule>)> {
    Ok((
        list_commission_rules(conn, None)?,
        list_shipping_rules(conn, None)?,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::{self, ProductInput};
    use crate::workspace::testing::new_workspace;

    fn cr(cat: Option<&str>, bp: u32, fixed: i64, from: i64, to: Option<i64>) -> CommissionRule {
        CommissionRule {
            id: String::new(),
            marketplace_id: "amazon.in".into(),
            category_id: cat.map(str::to_string),
            fulfilment: None,
            price_from_paise: from,
            price_to_paise: to,
            commission_bp: bp,
            fixed_fee_paise: fixed,
            valid_from: "2026-01-01".into(),
            valid_to: None,
        }
    }

    #[test]
    fn picks_the_most_specific_rule_and_computes_fees() {
        let ws = new_workspace("rules");
        let c = &ws.conn;
        let cat = catalog::add_category(c, "Shirts").unwrap();
        let pid = catalog::save_product(
            c,
            None,
            &ProductInput {
                sku: "S1".into(),
                category_id: Some(cat.id.clone()),
                weight_g: Some(1_200),
                ..Default::default()
            },
        )
        .unwrap();
        let p = catalog::get_product(c, &pid).unwrap();

        add_commission_rule(c, &cr(None, 1_500, 0, 0, None)).unwrap();
        add_commission_rule(c, &cr(Some(&cat.id), 1_000, 2_000, 0, Some(50_000))).unwrap();
        add_commission_rule(c, &cr(Some(&cat.id), 1_200, 4_000, 50_001, None)).unwrap();
        add_shipping_rule(
            c,
            &ShippingRule {
                id: String::new(),
                marketplace_id: "amazon.in".into(),
                fulfilment: Some(Fulfilment::Channel),
                zone: None,
                weight_from_g: 500,
                weight_to_g: None,
                base_fee_paise: 3_900,
                step_g: Some(500),
                step_fee_paise: 1_200,
                valid_from: "2026-01-01".into(),
                valid_to: None,
            },
        )
        .unwrap();
        assert!(add_commission_rule(
            c,
            &CommissionRule {
                valid_from: "01/04/2026".into(),
                ..cr(None, 1, 0, 0, None)
            }
        )
        .is_err());

        let (com, ship) = load_all(c).unwrap();
        let facts = LineFacts {
            marketplace_id: "amazon.in",
            fulfilment: Fulfilment::Channel,
            order_date: "2026-05-10",
            qty: 2,
            item_price_paise: 80_000,
            product: Some(&p),
            zone: None,
            volumetric_divisor: 5000,
        };
        let e = expected_fees(&com, &ship, &facts);
        // ₹400 a unit → category band 1: 10% of ₹800 = ₹80; fixed ₹20 × 2.
        assert_eq!(e.commission_paise, Some(8_000));
        assert_eq!(e.fixed_fee_paise, Some(4_000));
        // 1200 g: base ₹39 + 2 started 500 g steps × ₹12 = ₹63 a unit, × 2.
        assert_eq!(e.shipping_fee_paise, Some(12_600));
        assert_eq!(e.working.len(), 2);

        // Before the rules start: nothing expected, nothing judged.
        let early = expected_fees(
            &com,
            &ship,
            &LineFacts {
                order_date: "2025-12-31",
                ..facts
            },
        );
        assert_eq!(early, ExpectedFees::default());
    }

    #[test]
    fn zones() {
        assert_eq!(
            Zone::estimate(Some("560001"), Some("29"), Some("560099"), Some("29")),
            Some(Zone::Local)
        );
        assert_eq!(
            Zone::estimate(Some("560001"), Some("29"), Some("575001"), Some("29")),
            Some(Zone::Regional)
        );
        assert_eq!(
            Zone::estimate(None, Some("29"), None, Some("07")),
            Some(Zone::National)
        );
        assert_eq!(Zone::estimate(None, None, Some("110001"), None), None);
        assert_eq!(bp_of(99_999, 1_000), 10_000);
        assert_eq!(
            (percent(1_000), percent(1_250), percent(1_205)),
            ("10".into(), "12.5".into(), "12.05".into())
        );
    }
}
