//! Every command the screens use, answered for a browser. Mirrors the desktop commands in
//! `desktop/src-tauri` (argument names in camelCase, like Tauri sends them). Anything that only
//! makes sense at the main computer (file pickers, backups, app password, switching two-step
//! login or web access, installing updates, quitting) is refused with a plain sentence.
//!
//! The list is checked against the desktop commands by a test, so a new desktop command can't
//! be forgotten here.

use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use ecombites_oms_app::{unix_now, App, AppError};
use ecombites_oms_core::autosync::AutoSettings;
use ecombites_oms_core::catalog::ListingState;
use ecombites_oms_core::channels;
use ecombites_oms_core::credentials::CredentialKind;
use ecombites_oms_core::forms::{
    ClaimForm, CommissionForm, ListingSyncForm, ManualOrderForm, ManualReturnForm, OrderEditForm,
    ProductForm, PurchaseForm, ReceiveForm, ReconSettingsForm, ShippingForm, StockCountForm,
    StockRuleForm, TaxGroupForm,
};
use ecombites_oms_core::orders::OrderFilter;
use ecombites_oms_core::profiles::ProfileInput;
use ecombites_oms_core::recon::ProblemStatus;
use ecombites_oms_core::returns::ReturnFilter;
use ecombites_oms_core::Paise;
use secrecy::SecretString;
use serde::de::DeserializeOwned;
use serde::Serialize;
use serde_json::Value;

/// What a command needs: the app and this copy's version.
pub struct Ctx {
    pub app: Arc<App>,
    pub version: String,
}

type Fut = Pin<Box<dyn Future<Output = Result<Value, AppError>> + Send>>;
type Handler = Box<dyn Fn(Arc<Ctx>, Value) -> Fut + Send + Sync>;
pub type Commands = HashMap<&'static str, Handler>;

/// Commands that stay on the main computer.
pub const DESKTOP_ONLY: &[&str] = &[
    "create_password",
    "unlock",
    "change_password",
    "create_backup",
    "pick_backup_file",
    "restore_backup",
    "quit_app",
    "verify_code",
    "begin_two_factor",
    "confirm_two_factor",
    "disable_two_factor",
    "install_update",
    "web_access",
    "set_web_access",
    "autostart",
    "set_autostart",
    "hide_window",
];

fn parse<T: DeserializeOwned>(args: Value) -> Result<T, AppError> {
    let args = if args.is_null() {
        Value::Object(Default::default())
    } else {
        args
    };
    serde_json::from_value(args).map_err(|e| AppError(format!("bad request: {e}")))
}

fn reply<T: Serialize>(v: T) -> Result<Value, AppError> {
    serde_json::to_value(v).map_err(|e| AppError(format!("internal error: {e}")))
}

/// A command that does database work: runs on a blocking thread.
macro_rules! call {
    ($m:ident, $name:literal, |$a:ident $(, $arg:ident : $ty:ty)*| $body:expr) => {
        $m.insert(
            $name,
            Box::new(move |ctx: Arc<Ctx>, args: Value| -> Fut {
                Box::pin(async move {
                    #[derive(serde::Deserialize)]
                    #[serde(rename_all = "camelCase")]
                    struct Args {
                        $($arg: $ty,)*
                    }
                    let Args { $($arg,)* } = parse::<Args>(args)?;
                    let out = tokio::task::spawn_blocking(move || {
                        let $a: &App = &ctx.app;
                        $body
                    })
                    .await
                    .map_err(|e| AppError(format!("internal error: {e}")))?;
                    reply(out?)
                })
            }) as Handler,
        );
    };
}

/// A command that talks to a channel or the site: awaited directly.
macro_rules! call_async {
    ($m:ident, $name:literal, |$a:ident $(, $arg:ident : $ty:ty)*| $body:expr) => {
        $m.insert(
            $name,
            Box::new(move |ctx: Arc<Ctx>, args: Value| -> Fut {
                Box::pin(async move {
                    #[derive(serde::Deserialize)]
                    #[serde(rename_all = "camelCase")]
                    struct Args {
                        $($arg: $ty,)*
                    }
                    let Args { $($arg,)* } = parse::<Args>(args)?;
                    let $a: &App = &ctx.app;
                    reply($body?)
                })
            }) as Handler,
        );
    };
}

/// Like `call!`, with the version as `$v`.
macro_rules! call_v {
    ($m:ident, $name:literal, |$a:ident, $v:ident $(, $arg:ident : $ty:ty)*| $body:expr) => {
        $m.insert(
            $name,
            Box::new(move |ctx: Arc<Ctx>, args: Value| -> Fut {
                Box::pin(async move {
                    #[derive(serde::Deserialize)]
                    #[serde(rename_all = "camelCase")]
                    struct Args {
                        $($arg: $ty,)*
                    }
                    let Args { $($arg,)* } = parse::<Args>(args)?;
                    let $a: &App = &ctx.app;
                    let $v: &str = &ctx.version;
                    reply($body?)
                })
            }) as Handler,
        );
    };
}

pub fn all() -> Commands {
    let mut m: Commands = HashMap::new();

    // Same as the desktop.
    call!(m, "list_marketplaces", |a| a.list_marketplaces());
    call!(m, "list_profiles", |a| a.list_profiles());
    call!(m, "get_profile", |a, id: String| a.get_profile(&id));
    call!(
        m,
        "save_profile",
        |a, id: Option<String>, input: ProfileInput| a.save_profile(id.as_deref(), &input)
    );
    call_async!(m, "delete_profile", |a, id: String| a
        .delete_profile(&id)
        .await);
    call_async!(
        m,
        "clear_credential",
        |a, profile_id: String, kind: CredentialKind| a.clear_credential(&profile_id, kind).await
    );
    call_async!(m, "test_connection", |a, profile_id: String| a
        .test_connection(&profile_id)
        .await);
    call!(m, "setup_checklist", |a| a.checklist());
    call!(m, "catalog", |a| a.catalog());
    call!(
        m,
        "save_product",
        |a, id: Option<String>, form: ProductForm| a.save_product(id.as_deref(), &form)
    );
    call!(m, "set_product_active", |a, id: String, active: bool| a
        .set_product_active(&id, active));
    call!(m, "add_category", |a, name: String| a.add_category(&name));
    call!(m, "delete_category", |a, id: String| a.delete_category(&id));
    call!(m, "add_tax_group", |a, form: TaxGroupForm| a
        .add_tax_group(&form));
    call!(m, "delete_tax_group", |a, id: String| a
        .delete_tax_group(&id));
    call!(
        m,
        "add_warehouse",
        |a, name: String, state_code: String, pincode: String| a.add_warehouse(
            &name,
            &state_code,
            &pincode
        )
    );
    call!(
        m,
        "listings",
        |a, profile_id: Option<String>, state: Option<ListingState>| a
            .listings(profile_id.as_deref(), state)
    );
    call!(
        m,
        "map_listing",
        |a, listing_id: String, product_id: Option<String>| a
            .map_listing(&listing_id, product_id.as_deref())
    );
    call!(m, "ignore_listing", |a, listing_id: String| a
        .ignore_listing(&listing_id));
    call!(m, "fee_rules", |a, marketplace_id: String| a
        .rules(&marketplace_id));
    call!(m, "add_commission_rule", |a, form: CommissionForm| a
        .add_commission_rule(&form));
    call!(m, "add_shipping_rule", |a, form: ShippingForm| a
        .add_shipping_rule(&form));
    call!(m, "delete_rule", |a, id: String| a.delete_rule(&id));
    call!(m, "run_money_check", |a| a.run_money_check());
    call!(m, "problems", |a, status: Option<ProblemStatus>| a
        .problems(status));
    call!(m, "dismiss_problems", |a, ids: Vec<String>| a
        .dismiss_problems(&ids));
    call!(m, "reopen_problem", |a, id: String| a.reopen_problem(&id));
    call!(
        m,
        "create_claim",
        |a, problem_ids: Vec<String>, title: Option<String>| a
            .create_claim(&problem_ids, title.as_deref())
    );
    call!(m, "claims", |a| a.claims());
    call!(m, "update_claim", |a, id: String, form: ClaimForm| a
        .update_claim(&id, &form));
    call!(m, "recon_settings", |a| a.recon_settings());
    call!(m, "save_recon_settings", |a, form: ReconSettingsForm| a
        .save_recon_settings(&form));
    call!(m, "dashboard", |a| a.dashboard());
    call!(m, "orders", |a, filter: OrderFilter| a.orders(&filter));
    call!(m, "order", |a, id: String| a.order(&id));
    call!(m, "scan", |a, text: String| a.scan(&text));
    call!(m, "create_manual_order", |a, form: ManualOrderForm| a
        .create_manual_order(&form));
    call!(m, "edit_order", |a, id: String, form: OrderEditForm| a
        .edit_order(&id, &form));
    call!(
        m,
        "create_picklist",
        |a, order_ids: Vec<String>, warehouse_id: Option<String>| a
            .create_picklist(&order_ids, warehouse_id.as_deref())
    );
    call!(m, "picklists", |a, include_closed: bool| a
        .picklists(include_closed));
    call!(m, "picklist", |a, id: String| a.picklist(&id));
    call!(m, "cancel_picklist", |a, id: String| a.cancel_picklist(&id));
    call!(m, "pack_order", |a, id: String, scanned: Vec<String>| a
        .pack_order(&id, &scanned));
    call!(
        m,
        "set_shipment",
        |a, id: String, courier: String, awb: String| a.set_shipment(&id, &courier, &awb)
    );
    call!(
        m,
        "cancel_order",
        |a, id: String, reason: Option<String>| a.cancel_order(&id, reason.as_deref())
    );
    call!(m, "mark_delivered", |a, id: String| a.mark_delivered(&id));
    call!(m, "stock", |a, warehouse_id: Option<String>| a
        .stock(warehouse_id.as_deref()));
    call!(m, "count_stock", |a, form: StockCountForm| a
        .count_stock(&form));
    call!(
        m,
        "transfer_stock",
        |a, product_id: String, from: String, to: String, qty: String| a.transfer_stock(
            &product_id,
            &from,
            &to,
            &qty
        )
    );
    call!(
        m,
        "write_off_bad",
        |a, product_id: String, warehouse_id: String, qty: String, note: String| a.write_off_bad(
            &product_id,
            &warehouse_id,
            &qty,
            &note
        )
    );
    call!(
        m,
        "stock_ledger",
        |a, product_id: String, warehouse_id: Option<String>, from: String, to: String| a
            .stock_ledger(&product_id, warehouse_id.as_deref(), &from, &to)
    );
    call!(m, "stock_rule", |a, product_id: String| a
        .stock_rule(&product_id));
    call!(
        m,
        "set_stock_rule",
        |a, product_id: String, form: StockRuleForm| a.set_stock_rule(&product_id, &form)
    );
    call!(m, "add_purchase", |a, form: PurchaseForm| a
        .add_purchase(&form));
    call!(m, "purchases", |a| a.purchases());
    call!(m, "push_plan", |a| a.push_plan());
    call!(
        m,
        "set_listing_sync",
        |a, listing_id: String, form: ListingSyncForm| a.set_listing_sync(&listing_id, &form)
    );
    call!(m, "mark_stock_updated", |a, listing_ids: Vec<String>| a
        .mark_stock_updated(&listing_ids));
    call!(m, "returns", |a, filter: ReturnFilter| a.returns(&filter));
    call!(m, "create_manual_return", |a, form: ManualReturnForm| a
        .create_manual_return(&form));
    call!(m, "receive_return", |a, id: String, form: ReceiveForm| a
        .receive_return(&id, &form));
    call!(m, "mark_return_lost", |a, id: String, notes: String| a
        .mark_return_lost(&id, &notes));
    call!(m, "reopen_return", |a, id: String| a.reopen_return(&id));
    call!(m, "close_return", |a, id: String| a.close_return(&id));
    call_async!(m, "sync_account", |a, profile_id: String| a
        .sync_account(&profile_id)
        .await);
    call!(m, "sync_states", |a| a.sync_states());
    call!(m, "auto_sync_status", |a| a.auto_sync_status(unix_now()));
    call!(m, "set_auto_sync", |a, settings: AutoSettings| a
        .set_auto_sync(settings, unix_now()));
    call!(m, "pause_auto_sync", |a, paused: bool| a
        .pause_auto_sync(paused, unix_now()));
    call!(m, "update_settings", |a| a.update_settings());
    call!(m, "set_update_check", |a, on: bool| a.set_update_check(on));

    // Small differences from the desktop.
    call!(m, "list_channels", |a| Ok::<_, AppError>(a.list_channels()));
    call!(m, "dispatch_orders", |a, ids: Vec<String>| a
        .dispatch_orders(&ids, None));
    call_async!(
        m,
        "set_credential",
        |a, profile_id: String, kind: CredentialKind, value: String| a
            .set_credential(&profile_id, kind, SecretString::from(value))
            .await
    );
    call!(m, "two_factor_status", |a| a.two_factor_status());
    call!(m, "format_inr", |_a, paise: i64| Ok::<_, AppError>(
        Paise(paise).format_indian()
    ));
    call_v!(m, "app_info", |_a, v| Ok::<_, AppError>(
        serde_json::json!({"name": "ecombites OMS", "version": v})
    ));
    call_v!(m, "app_version", |_a, v| Ok::<_, AppError>(v.to_string()));
    call_v!(m, "notices", |a, v| a.notices(v));
    m.insert(
        "check_for_update",
        Box::new(|ctx: Arc<Ctx>, args: Value| -> Fut {
            Box::pin(async move {
                #[derive(serde::Deserialize)]
                struct Args {
                    force: bool,
                }
                let Args { force } = parse::<Args>(args)?;
                reply(ctx.app.check_for_update(&ctx.version, force).await?)
            })
        }) as Handler,
    );
    // The browser opens the page itself.
    call!(m, "open_help", |_a, topic: String| channels::help_url(
        &topic
    )
    .ok_or_else(|| AppError(format!("unknown help topic {topic}"))));
    // Updates are installed on the main computer.
    call!(m, "find_update", |_a| Ok::<_, AppError>(Value::Null));
    m
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every desktop command is either answered here, refused on purpose, or handled by the
    /// server itself (status, lock).
    #[test]
    fn covers_every_desktop_command() {
        let root = concat!(env!("CARGO_MANIFEST_DIR"), "/../../desktop/src-tauri/src/");
        let mut names = Vec::new();
        for f in ["lib.rs", "ops.rs", "security.rs", "web.rs"] {
            let Ok(src) = std::fs::read_to_string(format!("{root}{f}")) else {
                continue;
            };
            let mut next = false;
            for line in src.lines() {
                let l = line.trim();
                if l == "#[tauri::command]" {
                    next = true;
                } else if next {
                    let rest = l.split("fn ").nth(1).unwrap_or_default();
                    names.push(
                        rest.split(['(', '<'])
                            .next()
                            .unwrap_or_default()
                            .to_string(),
                    );
                    next = false;
                }
            }
        }
        assert!(names.len() > 80, "found {} commands", names.len());
        let m = all();
        let missing: Vec<_> = names
            .iter()
            .filter(|n| {
                !m.contains_key(n.as_str())
                    && !DESKTOP_ONLY.contains(&n.as_str())
                    && !["status", "lock"].contains(&n.as_str())
            })
            .collect();
        assert!(
            missing.is_empty(),
            "not answered for the browser: {missing:?}"
        );
    }
}
