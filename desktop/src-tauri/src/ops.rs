//! Commands for day-to-day operations: dashboard, orders, picklists, stock, purchases,
//! channel stock quantities and returns. Each is a thin call into `crates/app`.

use ecombites_oms_app::{AppError, ScanResult, SyncReport};
use ecombites_oms_core::dashboard::Dashboard;
use ecombites_oms_core::forms::{
    ListingSyncForm, ManualOrderForm, ManualReturnForm, OrderEditForm, PurchaseForm, ReceiveForm,
    StockCountForm, StockRuleForm,
};
use ecombites_oms_core::orders::{OrderFilter, OrderRow, Picklist};
use ecombites_oms_core::returns::{Received, ReturnFilter, ReturnRow};
use ecombites_oms_core::stock::{Purchase, PushLine, StockLedger, StockRow, StockRule};
use ecombites_oms_core::sync::SyncState;
use ecombites_oms_core::update::{Notice, UpdateSettings};
use tauri::State;

use crate::{off_main, Shared};

#[tauri::command]
pub async fn dashboard(app: State<'_, Shared>) -> Result<Dashboard, AppError> {
    off_main(&app, |a| a.dashboard()).await
}

// ------------------------------------------------------------------ orders

#[tauri::command]
pub async fn orders(
    app: State<'_, Shared>,
    filter: OrderFilter,
) -> Result<Vec<OrderRow>, AppError> {
    off_main(&app, move |a| a.orders(&filter)).await
}

#[tauri::command]
pub fn order(app: State<'_, Shared>, id: String) -> Result<OrderRow, AppError> {
    app.order(&id)
}

#[tauri::command]
pub fn scan(app: State<'_, Shared>, text: String) -> Result<ScanResult, AppError> {
    app.scan(&text)
}

#[tauri::command]
pub fn create_manual_order(
    app: State<'_, Shared>,
    form: ManualOrderForm,
) -> Result<OrderRow, AppError> {
    app.create_manual_order(&form)
}

#[tauri::command]
pub fn edit_order(
    app: State<'_, Shared>,
    id: String,
    form: OrderEditForm,
) -> Result<OrderRow, AppError> {
    app.edit_order(&id, &form)
}

#[tauri::command]
pub fn create_picklist(
    app: State<'_, Shared>,
    order_ids: Vec<String>,
    warehouse_id: Option<String>,
) -> Result<Picklist, AppError> {
    app.create_picklist(&order_ids, warehouse_id.as_deref())
}

#[tauri::command]
pub fn picklists(app: State<'_, Shared>, include_closed: bool) -> Result<Vec<Picklist>, AppError> {
    app.picklists(include_closed)
}

#[tauri::command]
pub fn picklist(app: State<'_, Shared>, id: String) -> Result<Picklist, AppError> {
    app.picklist(&id)
}

#[tauri::command]
pub fn cancel_picklist(app: State<'_, Shared>, id: String) -> Result<(), AppError> {
    app.cancel_picklist(&id)
}

#[tauri::command]
pub fn pack_order(
    app: State<'_, Shared>,
    id: String,
    scanned: Vec<String>,
) -> Result<OrderRow, AppError> {
    app.pack_order(&id, &scanned)
}

#[tauri::command]
pub fn set_shipment(
    app: State<'_, Shared>,
    id: String,
    courier: String,
    awb: String,
) -> Result<OrderRow, AppError> {
    app.set_shipment(&id, &courier, &awb)
}

#[tauri::command]
pub fn dispatch_orders(app: State<'_, Shared>, ids: Vec<String>) -> Result<usize, AppError> {
    app.dispatch_orders(&ids, None)
}

#[tauri::command]
pub fn cancel_order(
    app: State<'_, Shared>,
    id: String,
    reason: Option<String>,
) -> Result<(), AppError> {
    app.cancel_order(&id, reason.as_deref())
}

#[tauri::command]
pub fn mark_delivered(app: State<'_, Shared>, id: String) -> Result<(), AppError> {
    app.mark_delivered(&id)
}

// ------------------------------------------------------------------ stock

#[tauri::command]
pub async fn stock(
    app: State<'_, Shared>,
    warehouse_id: Option<String>,
) -> Result<Vec<StockRow>, AppError> {
    off_main(&app, move |a| a.stock(warehouse_id.as_deref())).await
}

#[tauri::command]
pub fn count_stock(app: State<'_, Shared>, form: StockCountForm) -> Result<i64, AppError> {
    app.count_stock(&form)
}

#[tauri::command]
pub fn transfer_stock(
    app: State<'_, Shared>,
    product_id: String,
    from: String,
    to: String,
    qty: String,
) -> Result<(), AppError> {
    app.transfer_stock(&product_id, &from, &to, &qty)
}

#[tauri::command]
pub fn write_off_bad(
    app: State<'_, Shared>,
    product_id: String,
    warehouse_id: String,
    qty: String,
    note: String,
) -> Result<(), AppError> {
    app.write_off_bad(&product_id, &warehouse_id, &qty, &note)
}

#[tauri::command]
pub fn stock_ledger(
    app: State<'_, Shared>,
    product_id: String,
    warehouse_id: Option<String>,
    from: String,
    to: String,
) -> Result<StockLedger, AppError> {
    app.stock_ledger(&product_id, warehouse_id.as_deref(), &from, &to)
}

#[tauri::command]
pub fn stock_rule(app: State<'_, Shared>, product_id: String) -> Result<StockRule, AppError> {
    app.stock_rule(&product_id)
}

#[tauri::command]
pub fn set_stock_rule(
    app: State<'_, Shared>,
    product_id: String,
    form: StockRuleForm,
) -> Result<(), AppError> {
    app.set_stock_rule(&product_id, &form)
}

#[tauri::command]
pub fn add_purchase(app: State<'_, Shared>, form: PurchaseForm) -> Result<(), AppError> {
    app.add_purchase(&form)
}

#[tauri::command]
pub fn purchases(app: State<'_, Shared>) -> Result<Vec<Purchase>, AppError> {
    app.purchases()
}

#[tauri::command]
pub async fn push_plan(app: State<'_, Shared>) -> Result<Vec<PushLine>, AppError> {
    off_main(&app, |a| a.push_plan()).await
}

#[tauri::command]
pub fn set_listing_sync(
    app: State<'_, Shared>,
    listing_id: String,
    form: ListingSyncForm,
) -> Result<(), AppError> {
    app.set_listing_sync(&listing_id, &form)
}

#[tauri::command]
pub fn mark_stock_updated(
    app: State<'_, Shared>,
    listing_ids: Vec<String>,
) -> Result<usize, AppError> {
    app.mark_stock_updated(&listing_ids)
}

// ------------------------------------------------------------------ returns

#[tauri::command]
pub fn returns(app: State<'_, Shared>, filter: ReturnFilter) -> Result<Vec<ReturnRow>, AppError> {
    app.returns(&filter)
}

#[tauri::command]
pub fn create_manual_return(
    app: State<'_, Shared>,
    form: ManualReturnForm,
) -> Result<ReturnRow, AppError> {
    app.create_manual_return(&form)
}

#[tauri::command]
pub fn receive_return(
    app: State<'_, Shared>,
    id: String,
    form: ReceiveForm,
) -> Result<Received, AppError> {
    app.receive_return(&id, &form)
}

#[tauri::command]
pub fn mark_return_lost(app: State<'_, Shared>, id: String, notes: String) -> Result<(), AppError> {
    app.mark_return_lost(&id, &notes)
}

#[tauri::command]
pub fn reopen_return(app: State<'_, Shared>, id: String) -> Result<(), AppError> {
    app.reopen_return(&id)
}

#[tauri::command]
pub fn close_return(app: State<'_, Shared>, id: String) -> Result<(), AppError> {
    app.close_return(&id)
}

// ------------------------------------------------------------------ channel sync

/// Read new orders and send changed stock for one channel account (seller-triggered).
#[tauri::command]
pub async fn sync_account(
    app: State<'_, Shared>,
    profile_id: String,
) -> Result<SyncReport, AppError> {
    app.sync_account(&profile_id).await
}

#[tauri::command]
pub fn sync_states(app: State<'_, Shared>) -> Result<Vec<SyncState>, AppError> {
    app.sync_states()
}

// ------------------------------------------------------------------ notices and updates

fn version(handle: &tauri::AppHandle) -> String {
    handle.package_info().version.to_string()
}

#[tauri::command]
pub fn app_version(handle: tauri::AppHandle) -> String {
    version(&handle)
}

#[tauri::command]
pub fn notices(handle: tauri::AppHandle, app: State<'_, Shared>) -> Result<Vec<Notice>, AppError> {
    app.notices(&version(&handle))
}

#[tauri::command]
pub fn update_settings(app: State<'_, Shared>) -> Result<UpdateSettings, AppError> {
    app.update_settings()
}

#[tauri::command]
pub fn set_update_check(app: State<'_, Shared>, on: bool) -> Result<UpdateSettings, AppError> {
    app.set_update_check(on)
}

/// Once a day after unlock (force = false), or when the seller presses "Check now".
#[tauri::command]
pub async fn check_for_update(
    handle: tauri::AppHandle,
    app: State<'_, Shared>,
    force: bool,
) -> Result<UpdateSettings, AppError> {
    app.check_for_update(&version(&handle), force).await
}
