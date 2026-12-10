//! "Access from anywhere": switch the browser access and its Cloudflare tunnel on and off,
//! and keep the desktop window's own lock separate from browser logins.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use ecombites_oms_app::{qr_svg, AppError, Status};
use ecombites_oms_web::tunnel::{Tunnel, TunnelState};
use ecombites_oms_web::{serve, Assets, Running, Server};
use serde::Serialize;
use tauri::{Manager, State};

use crate::Shared;

/// The desktop window is unlocked (by its own password/code), separate from the data being
/// open for a browser login.
#[derive(Default)]
pub struct DesktopGate(AtomicBool);

impl DesktopGate {
    pub fn open(&self) -> bool {
        self.0.load(Ordering::SeqCst)
    }
    pub fn set(&self, v: bool) {
        self.0.store(v, Ordering::SeqCst)
    }
    /// What the desktop window should show.
    pub fn status(&self, mut s: Status) -> Status {
        if s.needs_code || !self.open() {
            s.unlocked = false;
        }
        s
    }
    /// After a desktop unlock step: the window is open only when nothing more is asked.
    pub fn after_unlock(&self, s: Status) -> Status {
        self.set(s.unlocked && !s.needs_code);
        self.status(s)
    }
}

struct Live {
    server: Running,
    tunnel: Tunnel,
}

#[derive(Default)]
pub struct WebAccess(tokio::sync::Mutex<Option<Live>>);

#[derive(Serialize)]
pub struct WebAccessInfo {
    pub on: bool,
    /// "starting" | "on" | "failed" (only when on)
    pub state: Option<String>,
    pub url: Option<String>,
    pub qr_svg: Option<String>,
    pub message: Option<String>,
    pub browsers: usize,
    /// The tunnel program is part of this copy.
    pub available: bool,
}

fn tunnel_bin() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let name = if cfg!(windows) {
        "ecombites-tunnel.exe"
    } else {
        "ecombites-tunnel"
    };
    Some(exe.parent()?.join(name))
}

/// Remembered across restarts (not secret: just "it was on").
fn flag_file(handle: &tauri::AppHandle) -> Option<PathBuf> {
    handle
        .path()
        .app_data_dir()
        .ok()
        .map(|d| d.join("web-access.on"))
}

fn assets(handle: &tauri::AppHandle) -> Assets {
    let h = handle.clone();
    Arc::new(move |p: &str| {
        h.asset_resolver()
            .get(p.to_string())
            .map(|a| (a.bytes, a.mime_type))
    })
}

async fn start(handle: &tauri::AppHandle, app: Shared) -> Result<(), AppError> {
    let web = handle.state::<WebAccess>();
    let mut live = web.0.lock().await;
    if live.is_some() {
        return Ok(());
    }
    let bin = tunnel_bin().filter(|b| b.is_file()).ok_or_else(|| {
        AppError("This copy of the app doesn't include the tunnel program.".into())
    })?;
    let version = handle.package_info().version.to_string();
    let server = serve(Server::new(app, assets(handle), version)).await?;
    let tunnel = Tunnel::start(&bin, server.port).map_err(AppError)?;
    *live = Some(Live { server, tunnel });
    tracing::info!("access from anywhere on");
    Ok(())
}

/// Switch off: stop the tunnel and the server, log out every browser.
pub async fn stop(handle: &tauri::AppHandle) {
    let web = handle.state::<WebAccess>();
    if web.0.lock().await.take().is_some() {
        tracing::info!("access from anywhere off");
    }
    if let Some(f) = flag_file(handle) {
        let _ = std::fs::remove_file(f);
    }
}

/// Quitting or updating: stop the tunnel but remember it was on, so it comes back next start.
pub async fn stop_for_exit(handle: &tauri::AppHandle) {
    handle.state::<WebAccess>().0.lock().await.take();
}

/// At start-up: switch back on if it was on (the data stays locked until someone logs in).
pub fn resume(handle: &tauri::AppHandle, app: Shared) {
    if !flag_file(handle).is_some_and(|f| f.is_file()) {
        return;
    }
    let h = handle.clone();
    tauri::async_runtime::spawn(async move {
        if let Err(e) = start(&h, app).await {
            tracing::warn!("access from anywhere not resumed: {e}");
        }
    });
}

#[tauri::command]
pub async fn web_access(handle: tauri::AppHandle) -> Result<WebAccessInfo, AppError> {
    let web = handle.state::<WebAccess>();
    let live = web.0.lock().await;
    let available = tunnel_bin().is_some_and(|b| b.is_file());
    let Some(l) = live.as_ref() else {
        return Ok(WebAccessInfo {
            on: false,
            state: None,
            url: None,
            qr_svg: None,
            message: None,
            browsers: 0,
            available,
        });
    };
    let (state, url, message) = match l.tunnel.state() {
        TunnelState::Starting => ("starting", None, None),
        TunnelState::On { url } => ("on", Some(url), None),
        TunnelState::Failed { message } => ("failed", None, Some(message)),
    };
    Ok(WebAccessInfo {
        on: true,
        state: Some(state.into()),
        qr_svg: url.as_deref().map(qr_svg).transpose()?,
        url,
        message,
        browsers: l.server.server.logged_in(),
        available,
    })
}

/// Switch on (needs two-step login) or off. Desktop only.
#[tauri::command]
pub async fn set_web_access(
    handle: tauri::AppHandle,
    app: State<'_, Shared>,
    on: bool,
) -> Result<WebAccessInfo, AppError> {
    if on {
        if !app.two_factor_status()?.enabled {
            return Err(AppError(
                "Switch on two-step login first: browser logins always ask for a code.".into(),
            ));
        }
        stop(&handle).await;
        start(&handle, app.inner().clone()).await?;
        if let Some(f) = flag_file(&handle) {
            let _ = std::fs::write(f, b"on\n");
        }
    } else {
        stop(&handle).await;
    }
    web_access(handle).await
}
