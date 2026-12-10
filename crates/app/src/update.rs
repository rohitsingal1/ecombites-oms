//! Notices for the top bar, and the once-a-day update check (the only call home: random
//! install id + version + OS, so ecombites can count copies in use; can be switched off).

use ecombites_oms_core::update::{self, Notice, UpdateSettings};

use crate::{App, AppError};

fn db(e: impl std::fmt::Display) -> AppError {
    AppError(format!("Could not read the app settings: {e}"))
}

impl App {
    pub fn notices(&self, current_version: &str) -> Result<Vec<Notice>, AppError> {
        self.with_session(|s| update::notices(&s.ws.conn, current_version).map_err(db))
    }

    pub fn update_settings(&self) -> Result<UpdateSettings, AppError> {
        self.with_session(|s| update::settings(&s.ws.conn).map_err(db))
    }

    pub fn set_update_check(&self, on: bool) -> Result<UpdateSettings, AppError> {
        self.with_session(|s| {
            update::set_enabled(&s.ws.conn, on).map_err(db)?;
            update::settings(&s.ws.conn).map_err(db)
        })
    }

    /// Ask the site for the latest version. `force` = the seller pressed "Check now"
    /// (still refused when switched off). Returns the settings after the check.
    pub async fn check_for_update(
        &self,
        current_version: &str,
        force: bool,
    ) -> Result<UpdateSettings, AppError> {
        let id = self.with_session(|s| {
            let c = &s.ws.conn;
            let st = update::settings(c).map_err(db)?;
            if !st.enabled {
                return Ok(None);
            }
            if !force && !update::due(c, chrono::Utc::now()).map_err(db)? {
                return Ok(None);
            }
            Ok(Some(update::install_id(c).map_err(db)?))
        })?;
        if let Some(id) = id {
            match self
                .others
                .latest_version(
                    update::CHECK_URL,
                    "oms",
                    &id,
                    current_version,
                    std::env::consts::OS,
                )
                .await
            {
                Ok(latest) => self.with_session(|s| {
                    update::record_check(&s.ws.conn, latest.as_deref()).map_err(db)
                })?,
                Err(e) if force => {
                    return Err(AppError(format!(
                        "Couldn't check for a new version. Check your internet connection. ({e})"
                    )))
                }
                Err(e) => tracing::info!("update check skipped: {e}"),
            }
        }
        self.update_settings()
    }
}
