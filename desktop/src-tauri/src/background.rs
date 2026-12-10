//! Running in the background: the automatic sync loop, the tray icon (Open · Sync now ·
//! Pause sync · Quit), hiding the window instead of quitting, and "start with the computer".
//!
//! The sync itself is `App::auto_sync_tick` (crates/app); this only drives it every few
//! seconds and shows its state in the tray.

use std::time::Duration;

use ecombites_oms_app::{unix_now, AppError};
use tauri::menu::{Menu, MenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Manager, State};
use tauri_plugin_autostart::ManagerExt;

use crate::Shared;

/// How often the loop looks for due work. Short, so a stock change goes out ~20 s later.
const TICK: Duration = Duration::from_secs(5);

/// The tray, if this desktop has one. Without it, closing the window quits as before.
pub struct Tray {
    icon: TrayIcon,
    pause: MenuItem<tauri::Wry>,
}

/// Show the main window (from the tray, or when the app is started a second time).
pub fn show(handle: &AppHandle) {
    if let Some(w) = handle.get_webview_window("main") {
        let _ = w.show();
        let _ = w.unminimize();
        let _ = w.set_focus();
    }
}

/// Make the tray icon. Fails quietly on desktops without a tray.
pub fn tray(handle: &AppHandle) {
    match build_tray(handle) {
        Ok(t) => {
            handle.manage(t);
        }
        Err(e) => tracing::info!("no tray icon on this desktop: {e}"),
    }
}

fn build_tray(handle: &AppHandle) -> tauri::Result<Tray> {
    let open = MenuItem::with_id(handle, "open", "Open ecombites OMS", true, None::<&str>)?;
    let sync = MenuItem::with_id(handle, "sync", "Sync now", true, None::<&str>)?;
    let pause = MenuItem::with_id(handle, "pause", "Pause sync", true, None::<&str>)?;
    let quit = MenuItem::with_id(handle, "quit", "Quit", true, None::<&str>)?;
    let menu = Menu::with_items(handle, &[&open, &sync, &pause, &quit])?;
    let mut b = TrayIconBuilder::with_id("main")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .tooltip("ecombites OMS")
        .on_menu_event(|h, e| match e.id().as_ref() {
            "open" => show(h),
            "sync" => sync_now(h),
            "pause" => toggle_pause(h),
            "quit" => {
                let h = h.clone();
                tauri::async_runtime::spawn(async move { crate::exit(&h).await });
            }
            _ => {}
        })
        .on_tray_icon_event(|t, e| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = e
            {
                show(t.app_handle());
            }
        });
    if let Some(i) = handle.default_window_icon() {
        b = b.icon(i.clone());
    }
    Ok(Tray {
        icon: b.build(handle)?,
        pause,
    })
}

fn sync_now(h: &AppHandle) {
    let app = h.state::<Shared>().inner().clone();
    if !app.status().unlocked {
        show(h); // the data is locked: the window asks for the password
        return;
    }
    app.sync_all_soon(unix_now());
}

fn toggle_pause(h: &AppHandle) {
    let app = h.state::<Shared>().inner().clone();
    let paused = !app.auto_sync_paused();
    let _ = app.pause_auto_sync(paused, unix_now());
    refresh(h, &app);
}

/// Tray texts from the current state.
fn refresh(h: &AppHandle, app: &Shared) {
    let Some(tray) = h.try_state::<Tray>() else {
        return;
    };
    let paused = app.auto_sync_paused();
    let _ = tray
        .pause
        .set_text(if paused { "Resume sync" } else { "Pause sync" });
    let tip = if !app.status().unlocked {
        "ecombites OMS: locked. Unlock to sync.".to_string()
    } else if paused {
        "ecombites OMS: sync paused".to_string()
    } else {
        match app.auto_sync_status(unix_now()) {
            Ok(s) if s.accounts == 0 => "ecombites OMS".to_string(),
            Ok(s) if s.syncing => "ecombites OMS: syncing…".to_string(),
            Ok(s) if s.problem.is_some() => {
                "ecombites OMS: sync problem. Open the app.".to_string()
            }
            Ok(s) => match s.last_ok_ago_secs {
                Some(t) if t < 90 => "ecombites OMS: synced just now".to_string(),
                Some(t) => format!("ecombites OMS: synced {} min ago", t / 60),
                None => "ecombites OMS: waiting to sync".to_string(),
            },
            Err(_) => "ecombites OMS".to_string(),
        }
    };
    let _ = tray.icon.set_tooltip(Some(tip));
}

/// The loop: runs for the life of the app; does nothing while locked or paused.
pub fn start(handle: &AppHandle, app: Shared) {
    let handle = handle.clone();
    tauri::async_runtime::spawn(async move {
        loop {
            tokio::time::sleep(TICK).await;
            let n = app.auto_sync_tick(unix_now()).await;
            if n > 0 {
                tracing::info!("automatic sync: {n} run(s)");
            }
            refresh(&handle, &app);
        }
    });
}

// ------------------------------------------------------------------ commands

/// Close button: hide to the tray and keep syncing. False if there is no tray (the window
/// should then quit as before).
#[tauri::command]
pub fn hide_window(handle: AppHandle) -> bool {
    if handle.try_state::<Tray>().is_none() {
        return false;
    }
    match handle.get_webview_window("main") {
        Some(w) => w.hide().is_ok(),
        None => false,
    }
}

#[tauri::command]
pub fn autostart(handle: AppHandle) -> Result<bool, AppError> {
    handle
        .autolaunch()
        .is_enabled()
        .map_err(|e| AppError(format!("Couldn't read the start-up setting: {e}")))
}

#[tauri::command]
pub fn set_autostart(handle: AppHandle, on: bool) -> Result<bool, AppError> {
    let a = handle.autolaunch();
    let r = if on { a.enable() } else { a.disable() };
    r.map_err(|e| AppError(format!("Couldn't change the start-up setting: {e}")))?;
    a.is_enabled()
        .map_err(|e| AppError(format!("Couldn't read the start-up setting: {e}")))
}

#[tauri::command]
pub fn auto_sync_status(
    app: State<'_, Shared>,
) -> Result<ecombites_oms_app::AutoSyncStatus, AppError> {
    app.auto_sync_status(unix_now())
}

#[tauri::command]
pub fn set_auto_sync(
    handle: AppHandle,
    app: State<'_, Shared>,
    settings: ecombites_oms_core::autosync::AutoSettings,
) -> Result<ecombites_oms_app::AutoSyncStatus, AppError> {
    let s = app.set_auto_sync(settings, unix_now())?;
    refresh(&handle, app.inner());
    Ok(s)
}

#[tauri::command]
pub fn pause_auto_sync(
    handle: AppHandle,
    app: State<'_, Shared>,
    paused: bool,
) -> Result<ecombites_oms_app::AutoSyncStatus, AppError> {
    let s = app.pause_auto_sync(paused, unix_now())?;
    refresh(&handle, app.inner());
    Ok(s)
}
