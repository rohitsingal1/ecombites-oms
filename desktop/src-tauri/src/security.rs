//! Two-step login commands, and the in-app update (download, check signature, install,
//! restart). The update only runs when the seller presses "Update now".

use ecombites_oms_app::{AppError, Status, TwoFactorSetup};
use ecombites_oms_core::twofa::TwoFactorStatus;
use serde::Serialize;
use tauri::{Emitter, State};
use tauri_plugin_updater::UpdaterExt;

use crate::{off_main, Shared};

// ------------------------------------------------------------------ two-step login

#[tauri::command]
pub async fn verify_code(
    app: State<'_, Shared>,
    gate: State<'_, crate::web::DesktopGate>,
    code: String,
) -> Result<Status, AppError> {
    let s = off_main(&app, move |a| a.verify_code(&code)).await?;
    Ok(gate.after_unlock(s))
}

#[tauri::command]
pub fn two_factor_status(app: State<'_, Shared>) -> Result<TwoFactorStatus, AppError> {
    app.two_factor_status()
}

#[tauri::command]
pub fn begin_two_factor(app: State<'_, Shared>) -> Result<TwoFactorSetup, AppError> {
    app.begin_two_factor()
}

#[tauri::command]
pub fn confirm_two_factor(app: State<'_, Shared>, code: String) -> Result<Vec<String>, AppError> {
    app.confirm_two_factor(&code)
}

#[tauri::command]
pub async fn disable_two_factor(
    handle: tauri::AppHandle,
    app: State<'_, Shared>,
    code: String,
) -> Result<TwoFactorStatus, AppError> {
    let st = app.disable_two_factor(&code)?;
    // Browser logins need a code, so access from anywhere goes off with it.
    crate::web::stop(&handle).await;
    Ok(st)
}

// ------------------------------------------------------------------ in-app update

#[derive(Serialize)]
pub struct AvailableUpdate {
    pub version: String,
    pub notes: Option<String>,
}

#[derive(Clone, Serialize)]
struct Progress {
    done: u64,
    total: Option<u64>,
}

fn update_err(e: impl std::fmt::Display) -> AppError {
    AppError(format!(
        "Could not update inside the app ({e}). Download the new version from apps.ecombites.com instead."
    ))
}

/// Builds without the owner's update key (local test builds) can't update themselves.
fn signed_build(handle: &tauri::AppHandle) -> bool {
    handle
        .config()
        .plugins
        .0
        .get("updater")
        .and_then(|u| u.get("pubkey"))
        .and_then(|k| k.as_str())
        .is_some_and(|k| !k.trim().is_empty())
}

/// Is there a newer version this copy can install by itself?
#[tauri::command]
pub async fn find_update(handle: tauri::AppHandle) -> Result<Option<AvailableUpdate>, AppError> {
    if !signed_build(&handle) {
        return Ok(None);
    }
    let found = handle
        .updater()
        .map_err(update_err)?
        .check()
        .await
        .map_err(update_err)?;
    Ok(found.map(|u| AvailableUpdate {
        version: u.version.clone(),
        notes: u.body.clone(),
    }))
}

/// Download, check the signature, install over this version and restart. Progress goes to
/// the window as `update-progress` events. The app is locked before installing.
#[tauri::command]
pub async fn install_update(
    handle: tauri::AppHandle,
    app: State<'_, Shared>,
) -> Result<(), AppError> {
    if !signed_build(&handle) {
        return Err(update_err("this copy was built without the update key"));
    }
    let update = handle
        .updater()
        .map_err(update_err)?
        .check()
        .await
        .map_err(update_err)?
        .ok_or_else(|| AppError("You already have the newest version.".into()))?;
    tracing::info!(
        "installing update {} (from {})",
        update.version,
        update.current_version
    );
    let mut done = 0u64;
    let h = handle.clone();
    let bytes = update
        .download(
            move |chunk, total| {
                done += chunk as u64;
                let _ = h.emit("update-progress", Progress { done, total });
            },
            || {},
        )
        .await
        .map_err(update_err)?;
    crate::web::stop_for_exit(&handle).await;
    // Lock (keys out of memory) before the installer takes over; install() checks the
    // signature against the public key built into this copy first.
    app.lock().await;
    update.install(bytes).map_err(update_err)?;
    // Windows: the installer closes and reopens the app itself. Elsewhere: restart now.
    handle.restart();
}
