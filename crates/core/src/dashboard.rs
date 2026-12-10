//! One summary for the home screen: what needs doing today, across every channel.

use rusqlite::Connection;
use serde::Serialize;

use crate::orders::{self, StageCounts};
use crate::recon;
use crate::returns::{self, ReturnCounts};
use crate::stock;

#[derive(Debug, Clone, Serialize)]
pub struct Dashboard {
    pub today: String,
    pub orders: StageCounts,
    pub returns: ReturnCounts,
    pub low_stock: i64,
    pub out_of_stock: i64,
    /// Listings whose channel quantity is out of date or failed to update.
    pub stock_to_push: i64,
    pub push_failed: i64,
    pub unmapped_listings: i64,
    pub open_problems: i64,
    pub open_problem_paise: i64,
    pub claims_follow_up_due: i64,
    pub claims_waiting_paise: i64,
    /// Orders and order value in the last 7 days, by channel account.
    pub week: Vec<WeekRow>,
}

#[derive(Debug, Clone, Serialize)]
pub struct WeekRow {
    pub profile_name: String,
    pub orders: i64,
    pub value_paise: i64,
}

#[derive(Debug, thiserror::Error)]
pub enum DashboardError {
    #[error(transparent)]
    Orders(#[from] orders::OrderError),
    #[error(transparent)]
    Returns(#[from] returns::ReturnError),
    #[error(transparent)]
    Stock(#[from] stock::StockError),
    #[error(transparent)]
    Recon(#[from] recon::ReconError),
    #[error("database error: {0}")]
    Db(#[from] rusqlite::Error),
}

pub fn build(conn: &Connection, today: &str) -> Result<Dashboard, DashboardError> {
    let settings = recon::load_settings(conn)?;
    let levels = stock::levels(conn, None)?;
    let tracked: Vec<_> = levels.iter().filter(|r| r.active && !r.is_combo).collect();
    let has_stock_data: bool =
        conn.query_row("SELECT EXISTS(SELECT 1 FROM stock_moves)", [], |r| r.get(0))?;
    let plan = stock::push_plan(conn)?;
    let week_start = chrono::NaiveDate::parse_from_str(today, "%Y-%m-%d")
        .map(|d| {
            (d - chrono::Duration::days(6))
                .format("%Y-%m-%d")
                .to_string()
        })
        .unwrap_or_else(|_| today.to_string());
    let mut st = conn.prepare(
        "SELECT pr.name, count(DISTINCT o.id),
                coalesce(sum(ol.item_price_paise + ol.shipping_paise - ol.discount_paise), 0)
         FROM orders o JOIN profiles pr ON pr.id = o.profile_id
         LEFT JOIN order_lines ol ON ol.order_id = o.id
         WHERE o.order_date BETWEEN ?1 AND ?2 AND o.stage <> 'cancelled'
         GROUP BY pr.id ORDER BY 3 DESC",
    )?;
    let week = st
        .query_map([&week_start, &today.to_string()], |r| {
            Ok(WeekRow {
                profile_name: r.get(0)?,
                orders: r.get(1)?,
                value_paise: r.get(2)?,
            })
        })?
        .collect::<Result<_, _>>()?;
    let (open_problems, open_problem_paise): (i64, i64) = conn.query_row(
        "SELECT count(*), coalesce(sum(amount_paise), 0) FROM problems WHERE status = 'open'",
        [],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    let (claims_follow_up_due, claims_waiting_paise): (i64, i64) = conn.query_row(
        "SELECT coalesce(sum(follow_up_on IS NOT NULL AND follow_up_on <= ?1), 0),
                coalesce(sum(max(expected_paise - recovered_paise, 0)), 0)
         FROM claims WHERE status IN ('draft', 'submitted', 'approved')",
        [today],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    Ok(Dashboard {
        today: today.to_string(),
        orders: orders::counts(conn, today)?,
        returns: returns::counts(conn, today, settings.return_wait_days)?,
        low_stock: tracked.iter().filter(|r| r.low).count() as i64,
        out_of_stock: if has_stock_data {
            tracked.iter().filter(|r| r.available == 0).count() as i64
        } else {
            0
        },
        stock_to_push: plan.iter().filter(|p| p.changed).count() as i64,
        push_failed: plan.iter().filter(|p| p.push_error.is_some()).count() as i64,
        unmapped_listings: conn.query_row(
            "SELECT count(*) FROM listings WHERE product_id IS NULL AND ignored = 0",
            [],
            |r| r.get(0),
        )?,
        open_problems,
        open_problem_paise,
        claims_follow_up_due,
        claims_waiting_paise,
        week,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::workspace::testing::new_workspace;

    #[test]
    fn empty_workspace_has_a_quiet_dashboard() {
        let ws = new_workspace("dash");
        let d = build(&ws.conn, "2026-12-06").unwrap();
        assert_eq!(d.orders, StageCounts::default());
        assert_eq!((d.low_stock, d.out_of_stock, d.open_problems), (0, 0, 0));
        assert!(d.week.is_empty());
    }
}
