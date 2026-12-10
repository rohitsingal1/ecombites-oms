//! Application services: app password, channel accounts, credentials, connection tests,
//! setup checklist.
//! The desktop shell is a thin wrapper over [`App`]; the UI never touches the database or
//! secrets directly, and secrets never travel back to the UI.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};

use ecombites_oms_amazon::{ApiError, LwaCredentials, Region, SpApiClient, TaxReportAccess};
use ecombites_oms_channels::Clients;
use ecombites_oms_core::channels::{self, ChannelSpec};
use ecombites_oms_core::checklist;
use ecombites_oms_core::credentials::{self, CredentialKind};
use ecombites_oms_core::crypto::KdfParams;
use ecombites_oms_core::logging;
use ecombites_oms_core::profiles::{self, Marketplace, Profile, ProfileInput};
use ecombites_oms_core::workspace::{SecretBackend, Workspace};
use ecombites_oms_vault::{FileVault, KeyringStore, SecretStore, VAULT_KEY_PURPOSE};
use secrecy::{ExposeSecret, SecretString};
use serde::Serialize;

pub use ecombites_oms_amazon::ConnectionReport;

/// Errors cross to the UI as one plain sentence.
#[derive(Debug)]
pub struct AppError(pub String);

impl std::fmt::Display for AppError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl Serialize for AppError {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&self.0)
    }
}

macro_rules! from_err {
    ($($t:ty),*) => {$(
        impl From<$t> for AppError {
            fn from(e: $t) -> Self { AppError(e.to_string()) }
        }
    )*};
}
from_err!(
    ecombites_oms_core::workspace::WorkspaceError,
    ecombites_oms_core::profiles::ProfileError,
    ecombites_oms_vault::VaultError,
    ecombites_oms_core::catalog::CatalogError,
    ecombites_oms_core::forms::FormError,
    ecombites_oms_core::recon::ReconError,
    ecombites_oms_core::orders::OrderError,
    ecombites_oms_core::returns::ReturnError,
    ecombites_oms_core::stock::StockError,
    ecombites_oms_core::dashboard::DashboardError,
    ApiError
);

fn locked() -> AppError {
    AppError("The app is locked. Enter your app password first.".into())
}

pub type StoreFactory = Box<dyn Fn(&Workspace) -> Arc<dyn SecretStore> + Send + Sync>;

/// Real stores: OS keychain or the encrypted vault file, as recorded in the workspace header.
pub fn default_store_factory() -> StoreFactory {
    Box::new(|ws: &Workspace| -> Arc<dyn SecretStore> {
        match ws.secret_backend() {
            SecretBackend::OsKeyring => Arc::new(KeyringStore::new(ws.id())),
            SecretBackend::VaultFile => Arc::new(FileVault::new(
                ws.dir(),
                ws.id(),
                ws.subkey(VAULT_KEY_PURPOSE),
            )),
        }
    })
}

struct Session {
    ws: Workspace,
    secrets: Arc<dyn SecretStore>,
}

/// Opened with the right password, waiting for the two-step code (not usable yet).
struct Waiting {
    session: Session,
    wrong_codes: u32,
}

pub struct App {
    data_dir: PathBuf,
    session: Mutex<Option<Session>>,
    waiting: Mutex<Option<Waiting>>,
    api: SpApiClient,
    others: Clients,
    stores: StoreFactory,
    keyring_probe: fn() -> bool,
    kdf: KdfParams,
    autosync: autosync::AutoSync,
}

#[derive(Debug, Serialize)]
pub struct Status {
    pub set_up: bool,
    pub unlocked: bool,
    /// The password was right; two-step login is on and waits for the 6-digit code.
    pub needs_code: bool,
    /// Where credentials are kept, in words ("macOS Keychain", ...). Known once unlocked.
    pub secret_store: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct SavedCredential {
    pub hint: String,
    pub warning: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct TestOutcome {
    pub ok: bool,
    pub headline: String,
    pub details: Vec<String>,
    pub report: Option<ConnectionReport>,
}

impl App {
    pub fn new(data_dir: &Path, api: SpApiClient) -> Self {
        Self::with_parts(
            data_dir,
            api,
            default_store_factory(),
            KeyringStore::probe,
            KdfParams::DEFAULT,
        )
    }

    pub fn with_parts(
        data_dir: &Path,
        api: SpApiClient,
        stores: StoreFactory,
        keyring_probe: fn() -> bool,
        kdf: KdfParams,
    ) -> Self {
        Self {
            data_dir: data_dir.to_path_buf(),
            session: Mutex::new(None),
            waiting: Mutex::new(None),
            api,
            others: Clients::new(),
            stores,
            keyring_probe,
            kdf,
            autosync: Default::default(),
        }
    }

    /// Use other channel endpoints (tests).
    pub fn with_channel_clients(mut self, c: Clients) -> Self {
        self.others = c;
        self
    }

    fn ws_dir(&self) -> PathBuf {
        self.data_dir.join("workspace")
    }

    fn guard(&self) -> MutexGuard<'_, Option<Session>> {
        self.session.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn with_session<T>(
        &self,
        f: impl FnOnce(&mut Session) -> Result<T, AppError>,
    ) -> Result<T, AppError> {
        let mut g = self.guard();
        let s = g.as_mut().ok_or_else(locked)?;
        f(s)
    }

    pub fn status(&self) -> Status {
        let g = self.guard();
        Status {
            set_up: Workspace::exists(&self.ws_dir()),
            unlocked: g.is_some(),
            needs_code: self.waiting_guard().is_some(),
            secret_store: g.as_ref().map(|s| s.secrets.describe().to_string()),
        }
    }

    /// First run: choose the app password. Picks the OS keychain if it works here.
    pub fn create(&self, password: SecretString) -> Result<Status, AppError> {
        let backend = if (self.keyring_probe)() {
            SecretBackend::OsKeyring
        } else {
            SecretBackend::VaultFile
        };
        let ws = Workspace::create(&self.ws_dir(), password.expose_secret(), backend, self.kdf)?;
        tracing::info!("data folder created; credentials stored in {:?}", backend);
        let secrets = (self.stores)(&ws);
        *self.guard() = Some(Session { ws, secrets });
        Ok(self.status())
    }

    pub fn unlock(&self, password: SecretString) -> Result<Status, AppError> {
        let ws =
            Workspace::open(&self.ws_dir(), password.expose_secret()).map_err(|e| match e {
                ecombites_oms_core::workspace::WorkspaceError::Crypto(_) => {
                    AppError("That password is not correct.".into())
                }
                other => other.into(),
            })?;
        let secrets = (self.stores)(&ws);
        self.open_session(Session { ws, secrets })?;
        Ok(self.status())
    }

    /// Drop the database connection and keys, forget access tokens and registered secrets.
    pub async fn lock(&self) {
        self.guard().take();
        self.waiting_guard().take();
        self.api.tokens.clear().await;
        logging::forget_secrets();
        tracing::info!("locked");
    }

    pub fn change_password(&self, old: SecretString, new: SecretString) -> Result<(), AppError> {
        let kdf = self.kdf;
        self.with_session(|s| {
            s.ws.change_password(old.expose_secret(), new.expose_secret(), kdf)
                .map_err(|e| match e {
                    ecombites_oms_core::workspace::WorkspaceError::Crypto(_) => {
                        AppError("The current password is not correct.".into())
                    }
                    other => other.into(),
                })
        })
    }

    /// Every channel the app knows, with its keys, settings and setup guide. No lock needed:
    /// it is static information.
    pub fn list_channels(&self) -> Vec<&'static ChannelSpec> {
        channels::all().iter().collect()
    }

    pub fn checklist(&self) -> Result<Vec<checklist::Item>, AppError> {
        self.with_session(|s| Ok(checklist::compute(&s.ws.conn)?))
    }

    pub fn list_marketplaces(&self) -> Result<Vec<Marketplace>, AppError> {
        self.with_session(|s| Ok(profiles::list_marketplaces(&s.ws.conn)?))
    }

    pub fn list_profiles(&self) -> Result<Vec<Profile>, AppError> {
        self.with_session(|s| Ok(profiles::list(&s.ws.conn)?))
    }

    pub fn get_profile(&self, id: &str) -> Result<Profile, AppError> {
        self.with_session(|s| Ok(profiles::get(&s.ws.conn, id)?))
    }

    pub fn save_profile(
        &self,
        id: Option<&str>,
        input: &ProfileInput,
    ) -> Result<Profile, AppError> {
        self.with_session(|s| {
            let id = profiles::save(&s.ws.conn, id, input)?;
            Ok(profiles::get(&s.ws.conn, &id)?)
        })
    }

    pub async fn delete_profile(&self, id: &str) -> Result<(), AppError> {
        self.with_session(|s| {
            s.secrets.delete_all(id)?;
            profiles::delete(&s.ws.conn, id)?;
            Ok(())
        })?;
        self.api.tokens.forget(id).await;
        Ok(())
    }

    /// Store (or replace) one secret. Only a masked hint ever comes back.
    pub async fn set_credential(
        &self,
        profile_id: &str,
        kind: CredentialKind,
        value: SecretString,
    ) -> Result<SavedCredential, AppError> {
        let clean = SecretString::from(credentials::normalize(value.expose_secret()).to_string());
        if clean.expose_secret().is_empty() {
            return Err(AppError(format!("The {} is empty.", kind.label())));
        }
        let hint = credentials::hint(clean.expose_secret());
        let warning = credentials::format_warning(kind, clean.expose_secret());
        self.with_session(|s| {
            let p = profiles::get(&s.ws.conn, profile_id)?;
            profiles::check_credential_kind(&p, kind)?;
            s.secrets.put(profile_id, kind, &clean)?;
            profiles::set_hint(&s.ws.conn, profile_id, kind, &hint)?;
            Ok(())
        })?;
        self.api.tokens.forget(profile_id).await;
        tracing::info!("saved {} for a profile", kind.label());
        Ok(SavedCredential { hint, warning })
    }

    pub async fn clear_credential(
        &self,
        profile_id: &str,
        kind: CredentialKind,
    ) -> Result<(), AppError> {
        self.with_session(|s| {
            s.secrets.delete(profile_id, kind)?;
            profiles::remove_hint(&s.ws.conn, profile_id, kind)?;
            Ok(())
        })?;
        self.api.tokens.forget(profile_id).await;
        Ok(())
    }

    /// A harmless call to the account's channel with the seller's own keys. Records the result.
    pub async fn test_connection(&self, profile_id: &str) -> Result<TestOutcome, AppError> {
        // Read what we need, then release the lock before going to the network.
        let (profile, keys) = self.with_session(|s| {
            let p = profiles::get(&s.ws.conn, profile_id)?;
            let mut keys = Vec::new();
            for c in &p.credentials {
                keys.push((c.kind, s.secrets.get(profile_id, c.kind)?));
            }
            Ok((p, keys))
        })?;
        let key = |k: CredentialKind| {
            keys.iter()
                .find(|(x, _)| *x == k)
                .and_then(|(_, v)| v.clone())
        };
        let spec = profile
            .spec()
            .ok_or_else(|| AppError("This account's channel is unknown.".into()))?;
        let missing: Vec<&str> = profile
            .credentials
            .iter()
            .filter(|c| !c.optional && key(c.kind).is_none())
            .map(|c| c.label)
            .collect();

        let outcome = if spec.api == channels::ApiSupport::FilesOnly {
            TestOutcome {
                ok: true,
                headline: format!(
                    "{} has no API to connect to. Import its report files instead.",
                    spec.name
                ),
                details: vec![],
                report: None,
            }
        } else if !missing.is_empty() {
            TestOutcome {
                ok: false,
                headline: format!("Enter the {} first.", join_and(&missing)),
                details: vec![],
                report: None,
            }
        } else {
            tracing::info!("testing connection for account {}", profile.name);
            match spec.id {
                "amazon" => self.test_amazon(&profile, &key).await,
                "flipkart" => from_check(
                    self.others
                        .flipkart_test(
                            &need(&key, CredentialKind::FlipkartAppId)?,
                            &need(&key, CredentialKind::FlipkartAppSecret)?,
                        )
                        .await,
                ),
                "shopify" => match profile.setting("shop_domain") {
                    None => fail("Enter your store's myshopify.com address first."),
                    Some(shop) => from_check(
                        self.others
                            .shopify_test(
                                shop,
                                &need(&key, CredentialKind::ShopifyClientId)?,
                                &need(&key, CredentialKind::ShopifyClientSecret)?,
                            )
                            .await,
                    ),
                },
                "woocommerce" => match profile.setting("site_url") {
                    None => fail("Enter your shop's address (https://...) first."),
                    Some(site) => from_check(
                        self.others
                            .woocommerce_test(
                                site,
                                &need(&key, CredentialKind::WooConsumerKey)?,
                                &need(&key, CredentialKind::WooConsumerSecret)?,
                            )
                            .await,
                    ),
                },
                other => fail(&format!("Connecting to {other} is not available yet.")),
            }
        };
        let _ = self.with_session(|s| {
            Ok(profiles::record_test(
                &s.ws.conn,
                profile_id,
                outcome.ok,
                &outcome.headline,
            )?)
        });
        Ok(outcome)
    }

    async fn test_amazon(
        &self,
        profile: &Profile,
        key: &impl Fn(CredentialKind) -> Option<SecretString>,
    ) -> TestOutcome {
        let Some(region) = profile
            .marketplace
            .api_region
            .as_deref()
            .and_then(Region::parse)
        else {
            return fail(&format!(
                "{} can't be reached through the Amazon SP-API.",
                profile.marketplace.name
            ));
        };
        let (Some(client_id), Some(client_secret), Some(refresh_token)) = (
            key(CredentialKind::LwaClientId),
            key(CredentialKind::LwaClientSecret),
            key(CredentialKind::RefreshToken),
        ) else {
            return fail("Enter the LWA client ID, client secret and refresh token first.");
        };
        let creds = LwaCredentials {
            client_id,
            client_secret,
            refresh_token,
        };
        let mp_id = profile
            .marketplace
            .channel_marketplace_id
            .clone()
            .unwrap_or_default();
        match self
            .api
            .test_connection(&profile.id, &creds, region, &mp_id)
            .await
        {
            Ok(r) => describe_report(profile, r),
            Err(e) => fail(&e.to_string()),
        }
    }
}

fn need(
    key: &impl Fn(CredentialKind) -> Option<SecretString>,
    k: CredentialKind,
) -> Result<SecretString, AppError> {
    key(k).ok_or_else(|| AppError(format!("Enter the {} first.", k.label())))
}

fn fail(headline: &str) -> TestOutcome {
    TestOutcome {
        ok: false,
        headline: headline.to_string(),
        details: vec![],
        report: None,
    }
}

fn from_check(c: ecombites_oms_channels::ConnectionCheck) -> TestOutcome {
    TestOutcome {
        ok: c.ok,
        headline: c.headline,
        details: c.details,
        report: None,
    }
}

/// "a", "a and b", "a, b and c".
fn join_and(items: &[&str]) -> String {
    match items {
        [] => String::new(),
        [a] => a.to_string(),
        [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
    }
}

fn describe_report(profile: &Profile, r: ConnectionReport) -> TestOutcome {
    let mp = &profile.marketplace.name;
    let active: Vec<&str> = r
        .marketplaces
        .iter()
        .filter(|m| m.participating)
        .map(|m| m.name.as_str())
        .collect();
    let mut details = Vec::new();
    let headline = if r.sells_on_expected {
        format!("Connected. Amazon confirmed this account sells on {mp}.")
    } else {
        details.push(format!(
            "This account is not active on {mp}. Check that you authorised the right seller account."
        ));
        "Connected, but not to the marketplace this profile is for.".to_string()
    };
    if !active.is_empty() {
        details.push(format!("Active marketplaces: {}.", active.join(", ")));
    }
    if r.marketplaces.iter().any(|m| m.has_suspended_listings) {
        details.push("Amazon reports suspended listings on this account.".into());
    }
    details.push(match &r.tax_reports {
        TaxReportAccess::Yes => "Your app can read the GST tax reports (MTR).".into(),
        TaxReportAccess::No => "Your app can't read the GST tax reports (MTR) yet. They need the \
             \"Tax Remittance (Restricted)\" role on your developer app. Until Amazon grants it, \
             download the MTR files from Seller Central and add them with Import files."
            .into(),
        TaxReportAccess::Unknown(why) => format!("Couldn't check access to GST tax reports: {why}"),
    });
    TestOutcome {
        ok: r.sells_on_expected,
        headline,
        details,
        report: Some(r),
    }
}

mod autosync;
mod backup;
mod catalog;
mod ops;
mod sync;
mod twofa;
mod update;
pub use autosync::{unix_now, AutoSyncStatus};
pub use backup::RestoreOutcome;
pub use catalog::{CatalogData, RulesData};
pub use ops::ScanResult;
pub use sync::SyncReport;
pub use twofa::{qr_svg, TwoFactorSetup};

#[cfg(test)]
mod tests;
