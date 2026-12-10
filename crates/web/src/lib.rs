//! "Access from anywhere": the same screens in a web browser, served by the desktop app.
//!
//! - The server listens on 127.0.0.1 only (a random port). Nothing on the local network or the
//!   internet can reach it directly; the Cloudflare tunnel ([`tunnel`]) connects to it from the
//!   same computer and gives it a public `https://….trycloudflare.com` address.
//! - Login needs the app password **and** a two-step code, every time. Five wrong logins block
//!   new logins for a minute, then longer each time (up to an hour).
//! - A login is a random token in an `HttpOnly; Secure; SameSite=Strict` cookie; only its
//!   SHA-256 is kept. It ends after 30 minutes without use, after 12 hours in any case, when
//!   the seller logs out, when the app is locked on the main computer, or when web access is
//!   switched off.
//! - Every API call must carry the `X-Ecombites: 1` header (a cross-site page can't send it
//!   without a CORS preflight, which is refused), on top of the SameSite cookie.
//! - The screens are the desktop app's own files (served from the app bundle), with a strict
//!   Content-Security-Policy.

pub mod commands;
pub mod tunnel;

use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use axum::body::Body;
use axum::extract::{Path, State};
use axum::http::{header, HeaderMap, HeaderValue, Request, StatusCode};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use ecombites_oms_app::{App, AppError};
use secrecy::SecretString;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use tokio::sync::oneshot;

use crate::commands::{Commands, Ctx, DESKTOP_ONLY};

const COOKIE: &str = "oms_session";
const IDLE: Duration = Duration::from_secs(30 * 60);
const MAX_AGE: Duration = Duration::from_secs(12 * 60 * 60);
const FREE_TRIES: u32 = 5;
const CSRF_HEADER: &str = "x-ecombites";
const CSP: &str = "default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; \
                   img-src 'self' data:; connect-src 'self'; frame-ancestors 'none'; \
                   base-uri 'none'; form-action 'self'; object-src 'none'";

/// Reads one of the app's own UI files: path without the leading `/` → (bytes, mime type).
pub type Assets = Arc<dyn Fn(&str) -> Option<(Vec<u8>, String)> + Send + Sync>;

struct WebSession {
    created: Instant,
    seen: Instant,
}

#[derive(Default)]
struct Limiter {
    fails: u32,
    blocked_until: Option<Instant>,
}

pub struct Server {
    ctx: Arc<Ctx>,
    commands: Commands,
    assets: Assets,
    sessions: Mutex<HashMap<[u8; 32], WebSession>>,
    limiter: Mutex<Limiter>,
}

fn hash(token: &str) -> [u8; 32] {
    Sha256::digest(token.as_bytes()).into()
}

fn new_token() -> Result<String, AppError> {
    let b: [u8; 32] = ecombites_oms_core::crypto::random_bytes()
        .map_err(|e| AppError(format!("internal error: {e}")))?;
    Ok(b.iter().map(|x| format!("{x:02x}")).collect())
}

fn cookie_token(h: &HeaderMap) -> Option<String> {
    h.get_all(header::COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(';'))
        .filter_map(|kv| kv.trim().split_once('='))
        .find(|(k, _)| *k == COOKIE)
        .map(|(_, v)| v.to_string())
}

/// Errors go to the browser as one JSON string, like the desktop's.
fn err(status: StatusCode, msg: impl Into<String>) -> Response {
    (status, Json(Value::String(msg.into()))).into_response()
}

impl Server {
    pub fn new(app: Arc<App>, assets: Assets, version: String) -> Arc<Self> {
        Arc::new(Server {
            ctx: Arc::new(Ctx { app, version }),
            commands: commands::all(),
            assets,
            sessions: Mutex::new(HashMap::new()),
            limiter: Mutex::new(Limiter::default()),
        })
    }

    fn sessions(&self) -> std::sync::MutexGuard<'_, HashMap<[u8; 32], WebSession>> {
        self.sessions.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Valid login for this request? Refreshes its idle timer.
    fn check(&self, h: &HeaderMap) -> bool {
        let Some(t) = cookie_token(h) else {
            return false;
        };
        let now = Instant::now();
        let mut s = self.sessions();
        s.retain(|_, v| now - v.seen < IDLE && now - v.created < MAX_AGE);
        match s.get_mut(&hash(&t)) {
            Some(v) => {
                v.seen = now;
                true
            }
            None => false,
        }
    }

    fn end(&self, h: &HeaderMap) {
        if let Some(t) = cookie_token(h) {
            self.sessions().remove(&hash(&t));
        }
    }

    /// How many browsers are logged in now.
    pub fn logged_in(&self) -> usize {
        let now = Instant::now();
        let mut s = self.sessions();
        s.retain(|_, v| now - v.seen < IDLE && now - v.created < MAX_AGE);
        s.len()
    }

    pub fn end_all(&self) {
        self.sessions().clear();
    }

    /// Seconds until a new login is allowed, if logins are blocked.
    fn blocked_for(&self) -> Option<u64> {
        let l = self.limiter.lock().unwrap_or_else(|e| e.into_inner());
        l.blocked_until
            .and_then(|u| u.checked_duration_since(Instant::now()))
            .map(|d| d.as_secs().max(1))
    }

    fn login_failed(&self) {
        let mut l = self.limiter.lock().unwrap_or_else(|e| e.into_inner());
        l.fails += 1;
        if l.fails >= FREE_TRIES {
            let wait = 60u64 << (l.fails - FREE_TRIES).min(6);
            l.blocked_until = Some(Instant::now() + Duration::from_secs(wait.min(3600)));
        }
    }

    fn login_ok(&self) {
        *self.limiter.lock().unwrap_or_else(|e| e.into_inner()) = Limiter::default();
    }
}

pub fn router(server: Arc<Server>) -> Router {
    Router::new()
        .route("/api/me", get(me))
        .route("/api/login", post(login))
        .route("/api/logout", post(logout))
        .route("/api/call/{cmd}", post(call))
        .fallback(get(asset))
        .layer(middleware::from_fn(security_headers))
        .with_state(server)
}

async fn security_headers(req: Request<Body>, next: Next) -> Response {
    let api = req.uri().path().starts_with("/api/");
    let mut res = next.run(req).await;
    let h = res.headers_mut();
    h.insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static(CSP),
    );
    h.insert(header::X_FRAME_OPTIONS, HeaderValue::from_static("DENY"));
    h.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    h.insert(
        header::REFERRER_POLICY,
        HeaderValue::from_static("no-referrer"),
    );
    h.insert(
        header::STRICT_TRANSPORT_SECURITY,
        HeaderValue::from_static("max-age=31536000"),
    );
    if api {
        h.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    }
    res
}

#[derive(Serialize)]
struct Me {
    logged_in: bool,
    version: String,
}

async fn me(State(s): State<Arc<Server>>, h: HeaderMap) -> Json<Me> {
    let logged_in = s.check(&h) && s.ctx.app.is_open();
    Json(Me {
        logged_in,
        version: s.ctx.version.clone(),
    })
}

#[derive(Deserialize)]
struct LoginForm {
    password: String,
    code: String,
}

async fn login(State(s): State<Arc<Server>>, h: HeaderMap, Json(f): Json<LoginForm>) -> Response {
    if h.get(CSRF_HEADER).is_none() {
        return err(StatusCode::FORBIDDEN, "Not allowed.");
    }
    if let Some(secs) = s.blocked_for() {
        return err(
            StatusCode::TOO_MANY_REQUESTS,
            format!(
                "Too many wrong logins. Try again in {} minute(s).",
                secs.div_ceil(60)
            ),
        );
    }
    let app = s.ctx.app.clone();
    let pw = SecretString::from(f.password);
    let code = f.code;
    let res = tokio::task::spawn_blocking(move || app.web_login(pw, &code)).await;
    match res {
        Ok(Ok(())) => {
            let token = match new_token() {
                Ok(t) => t,
                Err(e) => return err(StatusCode::INTERNAL_SERVER_ERROR, e.0),
            };
            let now = Instant::now();
            s.sessions().insert(
                hash(&token),
                WebSession {
                    created: now,
                    seen: now,
                },
            );
            s.login_ok();
            tracing::info!("browser login");
            let cookie = format!(
                "{COOKIE}={token}; Path=/; HttpOnly; Secure; SameSite=Strict; Max-Age={}",
                MAX_AGE.as_secs()
            );
            let mut res = Json(Value::Bool(true)).into_response();
            if let Ok(v) = HeaderValue::from_str(&cookie) {
                res.headers_mut().insert(header::SET_COOKIE, v);
            }
            res
        }
        Ok(Err(e)) => {
            s.login_failed();
            tracing::warn!("browser login refused");
            err(StatusCode::UNAUTHORIZED, e.0)
        }
        Err(e) => err(
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("internal error: {e}"),
        ),
    }
}

async fn logout(State(s): State<Arc<Server>>, h: HeaderMap) -> Response {
    s.end(&h);
    let mut res = Json(Value::Bool(true)).into_response();
    res.headers_mut().insert(
        header::SET_COOKIE,
        HeaderValue::from_static(
            "oms_session=; Path=/; HttpOnly; Secure; SameSite=Strict; Max-Age=0",
        ),
    );
    res
}

async fn call(
    State(s): State<Arc<Server>>,
    Path(cmd): Path<String>,
    h: HeaderMap,
    body: Option<Json<Value>>,
) -> Response {
    if h.get(CSRF_HEADER).is_none() {
        return err(StatusCode::FORBIDDEN, "Not allowed.");
    }
    if !s.check(&h) {
        return err(StatusCode::UNAUTHORIZED, "Please log in.");
    }
    if !s.ctx.app.is_open() {
        s.end(&h);
        return err(
            StatusCode::UNAUTHORIZED,
            "The app was locked on the main computer. Log in again.",
        );
    }
    let args = body.map(|Json(v)| v).unwrap_or(Value::Null);
    match cmd.as_str() {
        // The browser's "Lock" logs this browser out; the main computer stays as it is.
        "lock" | "quit_app" => {
            s.end(&h);
            return Json(Value::Null).into_response();
        }
        "status" => {
            let mut st = serde_json::to_value(s.ctx.app.status()).unwrap_or(Value::Null);
            st["unlocked"] = Value::Bool(true);
            st["needs_code"] = Value::Bool(false);
            return Json(st).into_response();
        }
        c if DESKTOP_ONLY.contains(&c) => {
            return err(
                StatusCode::BAD_REQUEST,
                "This can only be done on the main computer.",
            )
        }
        _ => {}
    }
    let Some(f) = s.commands.get(cmd.as_str()) else {
        return err(StatusCode::NOT_FOUND, format!("Unknown action {cmd}."));
    };
    match f(s.ctx.clone(), args).await {
        Ok(v) => Json(v).into_response(),
        Err(e) => err(StatusCode::BAD_REQUEST, e.0),
    }
}

async fn asset(State(s): State<Arc<Server>>, req: Request<Body>) -> Response {
    let path = req.uri().path().trim_start_matches('/');
    let path = if path.is_empty() { "index.html" } else { path };
    if path.contains("..") {
        return StatusCode::NOT_FOUND.into_response();
    }
    match (s.assets)(path) {
        Some((bytes, mime)) => {
            let mut res = Response::new(Body::from(bytes));
            if let Ok(v) = HeaderValue::from_str(&mime) {
                res.headers_mut().insert(header::CONTENT_TYPE, v);
            }
            res
        }
        None => StatusCode::NOT_FOUND.into_response(),
    }
}

/// A running web server (127.0.0.1 only). Dropping it stops the server.
pub struct Running {
    pub port: u16,
    pub server: Arc<Server>,
    stop: Option<oneshot::Sender<()>>,
}

impl Drop for Running {
    fn drop(&mut self) {
        self.server.end_all();
        if let Some(s) = self.stop.take() {
            let _ = s.send(());
        }
    }
}

/// Start serving on a free port of 127.0.0.1.
pub async fn serve(server: Arc<Server>) -> Result<Running, AppError> {
    let listener = tokio::net::TcpListener::bind(SocketAddr::from(([127, 0, 0, 1], 0)))
        .await
        .map_err(|e| AppError(format!("Could not start the web server: {e}")))?;
    let port = listener
        .local_addr()
        .map_err(|e| AppError(format!("Could not start the web server: {e}")))?
        .port();
    let (tx, rx) = oneshot::channel::<()>();
    let app = router(server.clone());
    tokio::spawn(async move {
        let r = axum::serve(listener, app)
            .with_graceful_shutdown(async {
                let _ = rx.await;
            })
            .await;
        if let Err(e) = r {
            tracing::warn!("web server stopped: {e}");
        }
    });
    tracing::info!("web server on 127.0.0.1:{port}");
    Ok(Running {
        port,
        server,
        stop: Some(tx),
    })
}

#[cfg(test)]
mod tests;
