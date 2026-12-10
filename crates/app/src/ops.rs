//! Day-to-day operations for the screens: dashboard, orders and picklists, stock and
//! purchases, channel stock quantities, and returns. Thin: checks the app is unlocked,
//! parses the typed form (core::forms) and calls core.

use ecombites_oms_core::dashboard::{self, Dashboard};
use ecombites_oms_core::forms::{
    ListingSyncForm, ManualOrderForm, ManualReturnForm, OrderEditForm, PurchaseForm, ReceiveForm,
    StockCountForm, StockRuleForm,
};
use ecombites_oms_core::orders::{self, OrderFilter, OrderRow, Picklist};
use ecombites_oms_core::recon;
use ecombites_oms_core::returns::{self, Received, ReturnFilter, ReturnRow};
use ecombites_oms_core::stock::{self, Purchase, PushLine, StockLedger, StockRow, StockRule};
use serde::Serialize;

use crate::{App, AppError};

/// What a scan (order id, AWB, invoice or return id) found.
#[derive(Debug, Serialize)]
pub struct ScanResult {
    pub orders: Vec<OrderRow>,
    pub returns: Vec<ReturnRow>,
}

impl App {
    pub fn dashboard(&self) -> Result<Dashboard, AppError> {
        self.with_session(|s| Ok(dashboard::build(&s.ws.conn, &recon::today())?))
    }

    // -------------------------------------------------------------- orders

    pub fn orders(&self, filter: &OrderFilter) -> Result<Vec<OrderRow>, AppError> {
        self.with_session(|s| Ok(orders::list(&s.ws.conn, filter)?))
    }

    pub fn order(&self, id: &str) -> Result<OrderRow, AppError> {
        self.with_session(|s| Ok(orders::get(&s.ws.conn, id)?))
    }

    pub fn scan(&self, text: &str) -> Result<ScanResult, AppError> {
        self.with_session(|s| {
            Ok(ScanResult {
                orders: orders::find_by_scan(&s.ws.conn, text)?,
                returns: returns::find_by_scan(&s.ws.conn, text)?,
            })
        })
    }

    pub fn create_manual_order(&self, form: &ManualOrderForm) -> Result<OrderRow, AppError> {
        let m = form.parse()?;
        self.with_session(|s| {
            let id = orders::create_manual(&s.ws.conn, &m)?;
            Ok(orders::get(&s.ws.conn, &id)?)
        })
    }

    pub fn edit_order(&self, id: &str, form: &OrderEditForm) -> Result<OrderRow, AppError> {
        let e = form.parse()?;
        self.with_session(|s| {
            orders::edit(&s.ws.conn, id, &e)?;
            Ok(orders::get(&s.ws.conn, id)?)
        })
    }

    pub fn create_picklist(
        &self,
        order_ids: &[String],
        warehouse_id: Option<&str>,
    ) -> Result<Picklist, AppError> {
        self.with_session(|s| {
            let id = orders::create_picklist(&s.ws.conn, order_ids, warehouse_id)?;
            Ok(orders::picklist(&s.ws.conn, &id)?)
        })
    }

    pub fn picklists(&self, include_closed: bool) -> Result<Vec<Picklist>, AppError> {
        self.with_session(|s| Ok(orders::list_picklists(&s.ws.conn, include_closed)?))
    }

    pub fn picklist(&self, id: &str) -> Result<Picklist, AppError> {
        self.with_session(|s| Ok(orders::picklist(&s.ws.conn, id)?))
    }

    pub fn cancel_picklist(&self, id: &str) -> Result<(), AppError> {
        self.with_session(|s| Ok(orders::cancel_picklist(&s.ws.conn, id)?))
    }

    pub fn pack_order(&self, id: &str, scanned: &[String]) -> Result<OrderRow, AppError> {
        self.with_session(|s| {
            orders::pack(&s.ws.conn, id, scanned)?;
            Ok(orders::get(&s.ws.conn, id)?)
        })
    }

    pub fn set_shipment(&self, id: &str, courier: &str, awb: &str) -> Result<OrderRow, AppError> {
        self.with_session(|s| {
            orders::set_shipment(&s.ws.conn, id, courier, awb)?;
            Ok(orders::get(&s.ws.conn, id)?)
        })
    }

    pub fn dispatch_orders(&self, ids: &[String], on: Option<&str>) -> Result<usize, AppError> {
        let on = on.map(str::to_string).unwrap_or_else(recon::today);
        self.with_session(|s| Ok(orders::dispatch(&s.ws.conn, ids, &on)?))
    }

    pub fn cancel_order(&self, id: &str, reason: Option<&str>) -> Result<(), AppError> {
        self.with_session(|s| Ok(orders::cancel(&s.ws.conn, id, reason)?))
    }

    pub fn mark_delivered(&self, id: &str) -> Result<(), AppError> {
        self.with_session(|s| Ok(orders::mark_delivered(&s.ws.conn, id)?))
    }

    // -------------------------------------------------------------- stock

    pub fn stock(&self, warehouse_id: Option<&str>) -> Result<Vec<StockRow>, AppError> {
        self.with_session(|s| Ok(stock::levels(&s.ws.conn, warehouse_id)?))
    }

    /// Returns the change made.
    pub fn count_stock(&self, form: &StockCountForm) -> Result<i64, AppError> {
        let (p, w, n, d, note) = form.parse()?;
        self.with_session(|s| {
            Ok(stock::count_stock(
                &s.ws.conn,
                &p,
                &w,
                n,
                &d,
                note.as_deref(),
            )?)
        })
    }

    pub fn transfer_stock(
        &self,
        product_id: &str,
        from: &str,
        to: &str,
        qty: &str,
    ) -> Result<(), AppError> {
        let q = ecombites_oms_core::forms::qty("Quantity", qty)?;
        self.with_session(|s| {
            Ok(stock::transfer(
                &s.ws.conn,
                product_id,
                from,
                to,
                q,
                &recon::today(),
            )?)
        })
    }

    pub fn write_off_bad(
        &self,
        product_id: &str,
        warehouse_id: &str,
        qty: &str,
        note: &str,
    ) -> Result<(), AppError> {
        let q = ecombites_oms_core::forms::qty("Quantity", qty)?;
        let note = Some(note.trim()).filter(|n| !n.is_empty());
        self.with_session(|s| {
            Ok(stock::write_off_bad(
                &s.ws.conn,
                product_id,
                warehouse_id,
                q,
                &recon::today(),
                note,
            )?)
        })
    }

    pub fn stock_ledger(
        &self,
        product_id: &str,
        warehouse_id: Option<&str>,
        from: &str,
        to: &str,
    ) -> Result<StockLedger, AppError> {
        let from = ecombites_oms_core::forms::date("From", from)?;
        let to = ecombites_oms_core::forms::date("To", to)?;
        self.with_session(|s| {
            Ok(stock::ledger(
                &s.ws.conn,
                product_id,
                warehouse_id,
                &from,
                &to,
            )?)
        })
    }

    pub fn stock_rule(&self, product_id: &str) -> Result<StockRule, AppError> {
        self.with_session(|s| Ok(stock::get_rule(&s.ws.conn, product_id)?))
    }

    pub fn set_stock_rule(&self, product_id: &str, form: &StockRuleForm) -> Result<(), AppError> {
        let r = form.parse()?;
        self.with_session(|s| Ok(stock::set_rule(&s.ws.conn, product_id, &r)?))
    }

    pub fn add_purchase(&self, form: &PurchaseForm) -> Result<(), AppError> {
        let p = form.parse()?;
        self.with_session(|s| {
            stock::add_purchase(&s.ws.conn, &p)?;
            Ok(())
        })
    }

    pub fn purchases(&self) -> Result<Vec<Purchase>, AppError> {
        self.with_session(|s| Ok(stock::list_purchases(&s.ws.conn)?))
    }

    pub fn push_plan(&self) -> Result<Vec<PushLine>, AppError> {
        self.with_session(|s| Ok(stock::push_plan(&s.ws.conn)?))
    }

    pub fn set_listing_sync(
        &self,
        listing_id: &str,
        form: &ListingSyncForm,
    ) -> Result<(), AppError> {
        let l = form.parse()?;
        self.with_session(|s| Ok(stock::set_listing_sync(&s.ws.conn, listing_id, &l)?))
    }

    /// The seller updated these quantities on the channel themselves (e.g. by the channel's
    /// own stock file), so remember them as sent.
    pub fn mark_stock_updated(&self, listing_ids: &[String]) -> Result<usize, AppError> {
        self.with_session(|s| {
            let plan = stock::push_plan(&s.ws.conn)?;
            let mut n = 0;
            for p in plan.iter().filter(|p| listing_ids.contains(&p.listing_id)) {
                stock::mark_pushed(&s.ws.conn, &p.listing_id, p.qty, None)?;
                n += 1;
            }
            Ok(n)
        })
    }

    // -------------------------------------------------------------- returns

    pub fn returns(&self, filter: &ReturnFilter) -> Result<Vec<ReturnRow>, AppError> {
        self.with_session(|s| Ok(returns::list(&s.ws.conn, filter)?))
    }

    pub fn create_manual_return(&self, form: &ManualReturnForm) -> Result<ReturnRow, AppError> {
        let m = form.parse()?;
        self.with_session(|s| {
            let id = returns::create_manual(&s.ws.conn, &m)?;
            Ok(returns::get(&s.ws.conn, &id)?)
        })
    }

    pub fn receive_return(&self, id: &str, form: &ReceiveForm) -> Result<Received, AppError> {
        let r = form.parse()?;
        self.with_session(|s| Ok(returns::receive(&s.ws.conn, id, &r)?))
    }

    pub fn mark_return_lost(&self, id: &str, notes: &str) -> Result<(), AppError> {
        let n = Some(notes.trim()).filter(|n| !n.is_empty());
        self.with_session(|s| Ok(returns::mark_lost(&s.ws.conn, id, n)?))
    }

    pub fn reopen_return(&self, id: &str) -> Result<(), AppError> {
        self.with_session(|s| Ok(returns::reopen(&s.ws.conn, id)?))
    }

    pub fn close_return(&self, id: &str) -> Result<(), AppError> {
        self.with_session(|s| Ok(returns::close(&s.ws.conn, id)?))
    }
}
