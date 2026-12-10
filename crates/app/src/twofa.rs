//! Two-step login: switching it on and off, and the code asked after the app password.

use std::sync::MutexGuard;

use ecombites_oms_core::twofa::{self, TwoFactorError, TwoFactorStatus};
use ecombites_oms_core::workspace::{Workspace, WorkspaceError};
use qrcode::render::svg;
use qrcode::QrCode;
use secrecy::{ExposeSecret, SecretString};
use serde::Serialize;

use crate::{App, AppError, Session, Status, Waiting};

/// After this many wrong codes the password has to be typed again.
const MAX_WRONG_CODES: u32 = 5;

impl From<TwoFactorError> for AppError {
    fn from(e: TwoFactorError) -> Self {
        AppError(e.to_string())
    }
}

#[derive(Debug, Serialize)]
pub struct TwoFactorSetup {
    /// The key in groups of four, for typing into the phone by hand.
    pub secret: String,
    /// QR code of the `otpauth://` link, as an SVG image.
    pub qr_svg: String,
}

/// A QR code of `text` as an SVG image (black on white).
pub fn qr_svg(text: &str) -> Result<String, AppError> {
    let qr = QrCode::new(text.as_bytes())
        .map_err(|e| AppError(format!("Could not make the QR code: {e}")))?;
    Ok(qr
        .render::<svg::Color>()
        .min_dimensions(200, 200)
        .quiet_zone(true)
        .dark_color(svg::Color("#000000"))
        .light_color(svg::Color("#ffffff"))
        .build())
}

fn now() -> i64 {
    chrono::Utc::now().timestamp()
}

fn key(s: &Session) -> zeroize::Zeroizing<[u8; 32]> {
    s.ws.subkey(twofa::KEY_PURPOSE)
}

impl App {
    pub(crate) fn waiting_guard(&self) -> MutexGuard<'_, Option<Waiting>> {
        self.waiting.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The password was right: start the session, or wait for the code if two-step is on.
    pub(crate) fn open_session(&self, session: Session) -> Result<(), AppError> {
        if twofa::enabled(&session.ws.conn)? {
            // A browser login may be using the open data: leave it open until the code is
            // right (the desktop window shows its lock screen meanwhile).
            *self.waiting_guard() = Some(Waiting {
                session,
                wrong_codes: 0,
            });
            tracing::info!("password accepted; waiting for the two-step code");
        } else {
            self.waiting_guard().take();
            *self.guard() = Some(session);
            tracing::info!("unlocked");
        }
        Ok(())
    }

    /// The 6-digit code (or a recovery code) after the password.
    pub fn verify_code(&self, code: &str) -> Result<Status, AppError> {
        let mut w = self.waiting_guard();
        let waiting = w
            .as_mut()
            .ok_or_else(|| AppError("Enter your app password first.".into()))?;
        let s = &waiting.session;
        match twofa::verify(&s.ws.conn, &key(s), code, now()) {
            Ok(()) => {
                let session = w.take().expect("checked above").session;
                drop(w);
                *self.guard() = Some(session);
                tracing::info!("unlocked (two-step code accepted)");
                Ok(self.status())
            }
            Err(TwoFactorError::WrongCode) => {
                waiting.wrong_codes += 1;
                if waiting.wrong_codes >= MAX_WRONG_CODES {
                    w.take();
                    tracing::warn!("too many wrong two-step codes; password needed again");
                    Err(AppError(
                        "Too many wrong codes. Enter your app password again.".into(),
                    ))
                } else {
                    Err(TwoFactorError::WrongCode.into())
                }
            }
            Err(e) => Err(e.into()),
        }
    }

    pub fn two_factor_status(&self) -> Result<TwoFactorStatus, AppError> {
        self.with_session(|s| Ok(twofa::status(&s.ws.conn)?))
    }

    /// Step 1 of switching on: a new key as a QR code (and as text).
    pub fn begin_two_factor(&self) -> Result<TwoFactorSetup, AppError> {
        self.with_session(|s| {
            if twofa::enabled(&s.ws.conn)? {
                return Err(AppError("Two-step login is already on.".into()));
            }
            let setup = twofa::begin(&s.ws.conn, &key(s))?;
            Ok(TwoFactorSetup {
                secret: setup.secret,
                qr_svg: qr_svg(&setup.uri)?,
            })
        })
    }

    /// Step 2: the first code from the phone. Returns the one-time recovery codes.
    pub fn confirm_two_factor(&self, code: &str) -> Result<Vec<String>, AppError> {
        self.with_session(|s| {
            let codes = twofa::confirm(&s.ws.conn, &key(s), code, now())?;
            tracing::info!("two-step login switched on");
            Ok(codes)
        })
    }

    /// Switching off needs a current code (or a recovery code).
    pub fn disable_two_factor(&self, code: &str) -> Result<TwoFactorStatus, AppError> {
        self.with_session(|s| {
            twofa::verify(&s.ws.conn, &key(s), code, now())?;
            twofa::disable(&s.ws.conn)?;
            tracing::info!("two-step login switched off");
            Ok(twofa::status(&s.ws.conn)?)
        })
    }

    /// Login from a browser ("Access from anywhere"): the app password and a two-step code,
    /// always both. Works whether or not the app is unlocked on the main computer; if it was
    /// locked, the data is opened for the browser (the desktop window stays on its lock screen).
    /// Never touches a desktop login that is waiting for its code.
    pub fn web_login(&self, password: SecretString, code: &str) -> Result<(), AppError> {
        const WRONG: &str = "That password or code is not correct.";
        let ws =
            Workspace::open(&self.ws_dir(), password.expose_secret()).map_err(|e| match e {
                WorkspaceError::Crypto(_) => AppError(WRONG.into()),
                other => other.into(),
            })?;
        if !twofa::enabled(&ws.conn)? {
            return Err(AppError(
                "Switch on two-step login on the main computer first.".into(),
            ));
        }
        let mut g = self.guard();
        // Check the code against the open session if there is one (same database either way).
        let check = |s_ws: &Workspace| {
            twofa::verify(&s_ws.conn, &s_ws.subkey(twofa::KEY_PURPOSE), code, now())
        };
        let result = match g.as_ref() {
            Some(s) => check(&s.ws),
            None => check(&ws),
        };
        match result {
            Ok(()) => {}
            Err(TwoFactorError::WrongCode) => return Err(AppError(WRONG.into())),
            Err(e) => return Err(e.into()),
        }
        if g.is_none() {
            let secrets = (self.stores)(&ws);
            *g = Some(Session { ws, secrets });
            tracing::info!("opened for a browser login");
        }
        Ok(())
    }

    /// Whether the data is open (by the desktop or a browser login).
    pub fn is_open(&self) -> bool {
        self.guard().is_some()
    }
}
