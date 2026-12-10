//! ecombites OMS desktop shell. Thin wrappers over `ecombites_oms_app::App`.
//! Secrets come in from the UI once (when typed) and never go back out: the UI only ever
//! receives masked hints.

use ecombites_oms_amazon::SpApiClient;
use ecombites_oms_app::{
    App, AppError, CatalogData, RestoreOutcome, RulesData, SavedCredential, Status, TestOutcome,
};
use ecombites_oms_core::backup::BackupInfo;
use ecombites_oms_core::catalog::{Category, Listing, ListingState, Product, TaxGroup};
use ecombites_oms_core::channels::{self, ChannelSpec};
use ecombites_oms_core::checklist;
use ecombites_oms_core::credentials::CredentialKind;
use ecombites_oms_core::forms::{
    ClaimForm, CommissionForm, ProductForm, ReconSettingsForm, ShippingForm, TaxGroupForm,
};
use ecombites_oms_core::profiles::{Marketplace, Profile, ProfileInput};
use ecombites_oms_core::recon::{Claim, Problem, ProblemStatus, ReconSettings, RunSummary};
use ecombites_oms_core::{logging, Paise};
use secrecy::SecretString;
use serde::Serialize;
use tauri::{Manager, State};
use tauri_plugin_dialog::DialogExt;
use tauri_plugin_opener::OpenerExt;

/// Automatic sync loop, tray icon, hide on close, start with the computer.
mod background;
/// Shared so slow work (Argon2id password hardening, keychain probing) can run on a
/// background thread instead of blocking the window.
mod ops;
/// Two-step login and the in-app update.
mod security;
/// Access from anywhere (browser + Cloudflare tunnel).
mod web;

pub(crate) type Shared = std::sync::Arc<App>;

/// Run blocking work off the main thread so the window keeps repainting.
pub(crate) async fn off_main<T: Send + 'static>(
    app: &Shared,
    f: impl FnOnce(&App) -> Result<T, AppError> + Send + 'static,
) -> Result<T, AppError> {
    let app = app.clone();
    tauri::async_runtime::spawn_blocking(move || f(&app))
        .await
        .map_err(|e| AppError(format!("internal error: {e}")))?
}

#[derive(Serialize)]
struct AppInfo {
    name: &'static str,
    version: &'static str,
}

#[tauri::command]
fn app_info() -> AppInfo {
    AppInfo {
        name: "ecombites OMS",
        version: env!("CARGO_PKG_VERSION"),
    }
}

/// Indian digit grouping, e.g. 10000000 paise → "1,00,000.00".
#[tauri::command]
fn format_inr(paise: i64) -> String {
    Paise(paise).format_indian()
}

#[tauri::command]
fn status(app: State<'_, Shared>, gate: State<'_, web::DesktopGate>) -> Status {
    gate.status(app.status())
}

#[tauri::command]
async fn create_password(
    app: State<'_, Shared>,
    gate: State<'_, web::DesktopGate>,
    password: String,
) -> Result<Status, AppError> {
    let pw = SecretString::from(password);
    let s = off_main(&app, move |a| a.create(pw)).await?;
    Ok(gate.after_unlock(s))
}

#[tauri::command]
async fn unlock(
    app: State<'_, Shared>,
    gate: State<'_, web::DesktopGate>,
    password: String,
) -> Result<Status, AppError> {
    let pw = SecretString::from(password);
    let s = off_main(&app, move |a| a.unlock(pw)).await?;
    Ok(gate.after_unlock(s))
}

#[tauri::command]
async fn lock(app: State<'_, Shared>, gate: State<'_, web::DesktopGate>) -> Result<(), AppError> {
    // Locks the data for everyone: browsers logged in from elsewhere must log in again.
    gate.set(false);
    app.lock().await;
    Ok(())
}

#[tauri::command]
async fn change_password(app: State<'_, Shared>, old: String, new: String) -> Result<(), AppError> {
    let (old, new) = (SecretString::from(old), SecretString::from(new));
    off_main(&app, move |a| a.change_password(old, new)).await
}

#[tauri::command]
fn list_marketplaces(app: State<'_, Shared>) -> Result<Vec<Marketplace>, AppError> {
    app.list_marketplaces()
}

#[tauri::command]
fn list_profiles(app: State<'_, Shared>) -> Result<Vec<Profile>, AppError> {
    app.list_profiles()
}

#[tauri::command]
fn get_profile(app: State<'_, Shared>, id: String) -> Result<Profile, AppError> {
    app.get_profile(&id)
}

#[tauri::command]
fn save_profile(
    app: State<'_, Shared>,
    id: Option<String>,
    input: ProfileInput,
) -> Result<Profile, AppError> {
    app.save_profile(id.as_deref(), &input)
}

#[tauri::command]
async fn delete_profile(app: State<'_, Shared>, id: String) -> Result<(), AppError> {
    app.delete_profile(&id).await
}

#[tauri::command]
async fn set_credential(
    app: State<'_, Shared>,
    profile_id: String,
    kind: CredentialKind,
    value: String,
) -> Result<SavedCredential, AppError> {
    app.set_credential(&profile_id, kind, SecretString::from(value))
        .await
}

#[tauri::command]
async fn clear_credential(
    app: State<'_, Shared>,
    profile_id: String,
    kind: CredentialKind,
) -> Result<(), AppError> {
    app.clear_credential(&profile_id, kind).await
}

#[tauri::command]
async fn test_connection(
    app: State<'_, Shared>,
    profile_id: String,
) -> Result<TestOutcome, AppError> {
    app.test_connection(&profile_id).await
}

#[tauri::command]
fn list_channels(app: State<'_, Shared>) -> Vec<&'static ChannelSpec> {
    app.list_channels()
}

#[tauri::command]
fn setup_checklist(app: State<'_, Shared>) -> Result<Vec<checklist::Item>, AppError> {
    app.checklist()
}

// ------------------------------------------------------------------ catalogue

#[tauri::command]
fn catalog(app: State<'_, Shared>) -> Result<CatalogData, AppError> {
    app.catalog()
}

#[tauri::command]
fn save_product(
    app: State<'_, Shared>,
    id: Option<String>,
    form: ProductForm,
) -> Result<Product, AppError> {
    app.save_product(id.as_deref(), &form)
}

#[tauri::command]
fn set_product_active(app: State<'_, Shared>, id: String, active: bool) -> Result<(), AppError> {
    app.set_product_active(&id, active)
}

#[tauri::command]
fn add_category(app: State<'_, Shared>, name: String) -> Result<Category, AppError> {
    app.add_category(&name)
}

#[tauri::command]
fn delete_category(app: State<'_, Shared>, id: String) -> Result<(), AppError> {
    app.delete_category(&id)
}

#[tauri::command]
fn add_tax_group(app: State<'_, Shared>, form: TaxGroupForm) -> Result<TaxGroup, AppError> {
    app.add_tax_group(&form)
}

#[tauri::command]
fn delete_tax_group(app: State<'_, Shared>, id: String) -> Result<(), AppError> {
    app.delete_tax_group(&id)
}

#[tauri::command]
fn add_warehouse(
    app: State<'_, Shared>,
    name: String,
    state_code: String,
    pincode: String,
) -> Result<(), AppError> {
    app.add_warehouse(&name, &state_code, &pincode)
}

#[tauri::command]
fn listings(
    app: State<'_, Shared>,
    profile_id: Option<String>,
    state: Option<ListingState>,
) -> Result<Vec<Listing>, AppError> {
    app.listings(profile_id.as_deref(), state)
}

#[tauri::command]
fn map_listing(
    app: State<'_, Shared>,
    listing_id: String,
    product_id: Option<String>,
) -> Result<(), AppError> {
    app.map_listing(&listing_id, product_id.as_deref())
}

#[tauri::command]
fn ignore_listing(app: State<'_, Shared>, listing_id: String) -> Result<(), AppError> {
    app.ignore_listing(&listing_id)
}

// ------------------------------------------------------------------ fee rules

#[tauri::command]
fn fee_rules(app: State<'_, Shared>, marketplace_id: String) -> Result<RulesData, AppError> {
    app.rules(&marketplace_id)
}

#[tauri::command]
fn add_commission_rule(app: State<'_, Shared>, form: CommissionForm) -> Result<(), AppError> {
    app.add_commission_rule(&form)
}

#[tauri::command]
fn add_shipping_rule(app: State<'_, Shared>, form: ShippingForm) -> Result<(), AppError> {
    app.add_shipping_rule(&form)
}

#[tauri::command]
fn delete_rule(app: State<'_, Shared>, id: String) -> Result<(), AppError> {
    app.delete_rule(&id)
}

// ------------------------------------------------------------------ money check and claims

#[tauri::command]
async fn run_money_check(app: State<'_, Shared>) -> Result<RunSummary, AppError> {
    // Can take a while on a big ledger: keep the window responsive.
    off_main(&app, |a| a.run_money_check()).await
}

#[tauri::command]
fn problems(
    app: State<'_, Shared>,
    status: Option<ProblemStatus>,
) -> Result<Vec<Problem>, AppError> {
    app.problems(status)
}

#[tauri::command]
fn dismiss_problems(app: State<'_, Shared>, ids: Vec<String>) -> Result<(), AppError> {
    app.dismiss_problems(&ids)
}

#[tauri::command]
fn reopen_problem(app: State<'_, Shared>, id: String) -> Result<(), AppError> {
    app.reopen_problem(&id)
}

#[tauri::command]
fn create_claim(
    app: State<'_, Shared>,
    problem_ids: Vec<String>,
    title: Option<String>,
) -> Result<Claim, AppError> {
    app.create_claim(&problem_ids, title.as_deref())
}

#[tauri::command]
fn claims(app: State<'_, Shared>) -> Result<Vec<Claim>, AppError> {
    app.claims()
}

#[tauri::command]
fn update_claim(app: State<'_, Shared>, id: String, form: ClaimForm) -> Result<Claim, AppError> {
    app.update_claim(&id, &form)
}

#[tauri::command]
fn recon_settings(app: State<'_, Shared>) -> Result<ReconSettings, AppError> {
    app.recon_settings()
}

#[tauri::command]
fn save_recon_settings(
    app: State<'_, Shared>,
    form: ReconSettingsForm,
) -> Result<ReconSettings, AppError> {
    app.save_recon_settings(&form)
}

// ------------------------------------------------------------------ backup and restore

/// Ask where to save, then write the encrypted backup. None if the seller cancelled.
#[tauri::command]
async fn create_backup(
    handle: tauri::AppHandle,
    app: State<'_, Shared>,
    password: String,
) -> Result<Option<String>, AppError> {
    let pw = SecretString::from(password);
    let name = format!(
        "ecombites-oms-backup-{}.ecbackup",
        ecombites_oms_core::recon::today()
    );
    // The native dialog blocks, so it must not run on the main thread.
    let picked = tauri::async_runtime::spawn_blocking(move || {
        handle
            .dialog()
            .file()
            .set_title("Save the encrypted backup")
            .set_file_name(name)
            .add_filter("ecombites OMS backup", &["ecbackup"])
            .blocking_save_file()
    })
    .await
    .map_err(|e| AppError(format!("internal error: {e}")))?;
    let Some(picked) = picked else {
        return Ok(None);
    };
    let path = picked
        .into_path()
        .map_err(|e| AppError(format!("That location can't be used: {e}")))?;
    let shown = path.display().to_string();
    off_main(&app, move |a| a.write_backup(&path, pw)).await?;
    Ok(Some(shown))
}

#[derive(Serialize)]
struct PickedBackup {
    path: String,
    info: BackupInfo,
}

/// Ask which backup file to restore, and say what it is. None if the seller cancelled.
#[tauri::command]
async fn pick_backup_file(
    handle: tauri::AppHandle,
    app: State<'_, Shared>,
) -> Result<Option<PickedBackup>, AppError> {
    let picked = tauri::async_runtime::spawn_blocking(move || {
        handle
            .dialog()
            .file()
            .set_title("Choose a backup to restore")
            .add_filter("ecombites OMS backup", &["ecbackup"])
            .blocking_pick_file()
    })
    .await
    .map_err(|e| AppError(format!("internal error: {e}")))?;
    let Some(picked) = picked else {
        return Ok(None);
    };
    let path = picked
        .into_path()
        .map_err(|e| AppError(format!("That file can't be opened: {e}")))?;
    let info = app.backup_info(&path)?;
    Ok(Some(PickedBackup {
        path: path.display().to_string(),
        info,
    }))
}

#[tauri::command]
async fn restore_backup(
    app: State<'_, Shared>,
    gate: State<'_, web::DesktopGate>,
    path: String,
    backup_password: String,
    app_password: String,
) -> Result<RestoreOutcome, AppError> {
    let (bp, ap) = (
        SecretString::from(backup_password),
        SecretString::from(app_password),
    );
    gate.set(false);
    app.lock().await;
    let mut out = off_main(&app, move |a| {
        a.restore_backup(std::path::Path::new(&path), bp, ap)
    })
    .await?;
    out.status = gate.after_unlock(out.status);
    Ok(out)
}

/// Opens one of the official pages listed in the channel registry. The UI can only ask for
/// these by id, never pass a URL.
#[tauri::command]
fn open_help(handle: tauri::AppHandle, topic: String) -> Result<(), AppError> {
    let url = channels::help_url(&topic)
        .ok_or_else(|| AppError(format!("unknown help topic {topic}")))?;
    handle
        .opener()
        .open_url(url, None::<&str>)
        .map_err(|e| AppError(format!("Could not open your web browser: {e}")))
}

/// Lock (keys and tokens dropped from memory) and exit.
#[tauri::command]
async fn quit_app(handle: tauri::AppHandle) -> Result<(), AppError> {
    exit(&handle).await;
    Ok(())
}

/// Stop web access, lock, exit (Quit in the app or the tray).
pub(crate) async fn exit(handle: &tauri::AppHandle) {
    web::stop_for_exit(handle).await;
    handle.state::<Shared>().lock().await;
    handle.exit(0);
}

pub fn run() {
    tauri::Builder::default()
        // First: a second start shows the running app instead of opening the data twice.
        .plugin(tauri_plugin_single_instance::init(|h, _args, _cwd| {
            background::show(h)
        }))
        .plugin(tauri_plugin_autostart::init(
            tauri_plugin_autostart::MacosLauncher::LaunchAgent,
            None,
        ))
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .manage(web::DesktopGate::default())
        .manage(web::WebAccess::default())
        .setup(|app| {
            let dir = app
                .path()
                .app_data_dir()
                .map_err(|_| "cannot determine the application data folder")?;
            logging::init(Some(&dir.join("logs")));
            tracing::info!("ecombites OMS {} starting", env!("CARGO_PKG_VERSION"));
            let shared: Shared = std::sync::Arc::new(App::new(&dir, SpApiClient::new()));
            app.manage::<Shared>(shared.clone());
            web::resume(app.handle(), shared.clone());
            background::tray(app.handle());
            background::start(app.handle(), shared);
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            app_info,
            format_inr,
            status,
            create_password,
            unlock,
            lock,
            change_password,
            list_marketplaces,
            list_profiles,
            get_profile,
            save_profile,
            delete_profile,
            set_credential,
            clear_credential,
            test_connection,
            list_channels,
            setup_checklist,
            catalog,
            save_product,
            set_product_active,
            add_category,
            delete_category,
            add_tax_group,
            delete_tax_group,
            add_warehouse,
            listings,
            map_listing,
            ignore_listing,
            fee_rules,
            add_commission_rule,
            add_shipping_rule,
            delete_rule,
            run_money_check,
            problems,
            dismiss_problems,
            reopen_problem,
            create_claim,
            claims,
            update_claim,
            recon_settings,
            save_recon_settings,
            create_backup,
            pick_backup_file,
            restore_backup,
            ops::dashboard,
            ops::orders,
            ops::order,
            ops::scan,
            ops::create_manual_order,
            ops::edit_order,
            ops::create_picklist,
            ops::picklists,
            ops::picklist,
            ops::cancel_picklist,
            ops::pack_order,
            ops::set_shipment,
            ops::dispatch_orders,
            ops::cancel_order,
            ops::mark_delivered,
            ops::stock,
            ops::count_stock,
            ops::transfer_stock,
            ops::write_off_bad,
            ops::stock_ledger,
            ops::stock_rule,
            ops::set_stock_rule,
            ops::add_purchase,
            ops::purchases,
            ops::push_plan,
            ops::set_listing_sync,
            ops::mark_stock_updated,
            ops::sync_account,
            ops::sync_states,
            ops::app_version,
            ops::notices,
            ops::update_settings,
            ops::set_update_check,
            ops::check_for_update,
            security::verify_code,
            security::two_factor_status,
            security::begin_two_factor,
            security::confirm_two_factor,
            security::disable_two_factor,
            security::find_update,
            security::install_update,
            web::web_access,
            web::set_web_access,
            ops::returns,
            ops::create_manual_return,
            ops::receive_return,
            ops::mark_return_lost,
            ops::reopen_return,
            ops::close_return,
            background::hide_window,
            background::autostart,
            background::set_autostart,
            background::auto_sync_status,
            background::set_auto_sync,
            background::pause_auto_sync,
            open_help,
            quit_app
        ])
        .run(tauri::generate_context!())
        .expect("error while running ecombites OMS");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_and_names() {
        assert_eq!(format_inr(10_000_000), "1,00,000.00");
        assert_eq!(app_info().name, "ecombites OMS");
    }

    #[test]
    fn help_links_are_https_and_official() {
        const OFFICIAL: [&str; 7] = [
            ".amazon.com/",
            "sellercentral.amazon.in/",
            "seller.flipkart.com/",
            "shopify.dev/",
            "woocommerce.com/",
            "supplier.meesho.com/",
            "advertising.amazon.com/",
        ];
        for c in channels::all() {
            for l in c.links {
                assert!(l.url.starts_with("https://"), "{}", l.url);
                assert!(
                    OFFICIAL.iter().any(|d| l.url.contains(d)),
                    "unexpected host: {}",
                    l.url
                );
            }
        }
    }
}
