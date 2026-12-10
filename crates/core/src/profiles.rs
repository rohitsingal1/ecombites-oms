//! Channel accounts ("profiles"): one seller account on one storefront (Amazon.in, Flipkart,
//! a Shopify store...), with that channel's settings and the masked hints of its credentials.

use std::collections::BTreeMap;

use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};

use crate::channels::{self, ChannelSpec, Fulfilment};
use crate::credentials::CredentialKind;

#[derive(Debug, thiserror::Error)]
pub enum ProfileError {
    #[error("The account name must be 1 to 60 characters.")]
    BadName,
    #[error("An account named \"{0}\" already exists.")]
    DuplicateName(String),
    #[error("Unknown marketplace \"{0}\".")]
    UnknownMarketplace(String),
    #[error("{0} doesn't offer that fulfilment option.")]
    BadFulfilment(String),
    #[error("{0}")]
    BadSetting(String),
    #[error("An account can't be moved to another channel. Add a new account instead.")]
    ChannelChange,
    #[error("{0} doesn't use a {1}.")]
    WrongCredential(String, &'static str),
    #[error("Account not found.")]
    NotFound,
    #[error("database error: {0}")]
    Db(#[from] rusqlite::Error),
}

#[derive(Debug, Clone, Serialize)]
pub struct Marketplace {
    pub id: String,
    pub channel: String,
    pub name: String,
    pub country_code: String,
    pub currency: String,
    pub channel_marketplace_id: Option<String>,
    pub api_region: Option<String>,
}

impl Marketplace {
    pub fn spec(&self) -> Option<&'static ChannelSpec> {
        channels::get(&self.channel)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AccountStatus {
    Active,
    Paused,
    /// Keys stopped working; set by failed syncs, cleared by a successful test.
    Broken,
}

impl AccountStatus {
    fn parse(s: &str) -> AccountStatus {
        match s {
            "paused" => AccountStatus::Paused,
            "broken" => AccountStatus::Broken,
            _ => AccountStatus::Active,
        }
    }
}

fn yes() -> bool {
    true
}

#[derive(Debug, Clone, Deserialize)]
pub struct ProfileInput {
    pub name: String,
    pub marketplace_id: String,
    #[serde(default = "default_fulfilment")]
    pub fulfilment: Fulfilment,
    #[serde(default)]
    pub settings: BTreeMap<String, String>,
    #[serde(default = "yes")]
    pub sync_orders: bool,
    #[serde(default = "yes")]
    pub sync_payments: bool,
    #[serde(default)]
    pub sync_inventory: bool,
    #[serde(default)]
    pub paused: bool,
    #[serde(default)]
    pub invoice_prefix: Option<String>,
    #[serde(default)]
    pub credit_note_prefix: Option<String>,
}

fn default_fulfilment() -> Fulfilment {
    Fulfilment::Seller
}

impl ProfileInput {
    /// A minimal input; handy for tests and first-time creation.
    pub fn new(name: &str, marketplace_id: &str, fulfilment: Fulfilment) -> Self {
        ProfileInput {
            name: name.into(),
            marketplace_id: marketplace_id.into(),
            fulfilment,
            settings: BTreeMap::new(),
            sync_orders: true,
            sync_payments: true,
            sync_inventory: false,
            paused: false,
            invoice_prefix: None,
            credit_note_prefix: None,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct CredentialHint {
    pub kind: CredentialKind,
    pub label: &'static str,
    pub optional: bool,
    /// e.g. "••••3f9a", or None if not saved.
    pub hint: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Profile {
    pub id: String,
    pub name: String,
    pub marketplace: Marketplace,
    pub channel_name: &'static str,
    pub fulfilment: Fulfilment,
    pub status: AccountStatus,
    pub sync_orders: bool,
    pub sync_payments: bool,
    pub sync_inventory: bool,
    pub settings: BTreeMap<String, String>,
    pub invoice_prefix: Option<String>,
    pub credit_note_prefix: Option<String>,
    pub last_test_at: Option<String>,
    pub last_test_ok: Option<bool>,
    pub last_test_message: Option<String>,
    /// Only the credentials this account's channel uses.
    pub credentials: Vec<CredentialHint>,
}

impl Profile {
    pub fn spec(&self) -> Option<&'static ChannelSpec> {
        self.marketplace.spec()
    }

    /// All required keys are saved (true for channels without an API).
    pub fn has_required_credentials(&self) -> bool {
        self.credentials
            .iter()
            .all(|c| c.optional || c.hint.is_some())
    }

    pub fn setting(&self, key: &str) -> Option<&str> {
        self.settings
            .get(key)
            .map(String::as_str)
            .filter(|s| !s.is_empty())
    }
}

fn now() -> String {
    chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
}

fn row_to_marketplace(r: &rusqlite::Row<'_>, at: usize) -> rusqlite::Result<Marketplace> {
    Ok(Marketplace {
        id: r.get(at)?,
        channel: r.get(at + 1)?,
        name: r.get(at + 2)?,
        country_code: r.get(at + 3)?,
        currency: r.get(at + 4)?,
        channel_marketplace_id: r.get(at + 5)?,
        api_region: r.get(at + 6)?,
    })
}

/// Storefronts whose channel this version of the app knows, sorted by name.
pub fn list_marketplaces(conn: &Connection) -> Result<Vec<Marketplace>, ProfileError> {
    let mut st = conn.prepare(
        "SELECT id, channel, name, country_code, currency, channel_marketplace_id, api_region
         FROM marketplaces ORDER BY name",
    )?;
    let rows = st.query_map([], |r| row_to_marketplace(r, 0))?;
    let all: Vec<Marketplace> = rows.collect::<Result<_, _>>()?;
    Ok(all.into_iter().filter(|m| m.spec().is_some()).collect())
}

fn marketplace(conn: &Connection, id: &str) -> Result<Marketplace, ProfileError> {
    conn.query_row(
        "SELECT id, channel, name, country_code, currency, channel_marketplace_id, api_region
         FROM marketplaces WHERE id = ?1",
        [id],
        |r| row_to_marketplace(r, 0),
    )
    .optional()?
    .filter(|m| m.spec().is_some())
    .ok_or_else(|| ProfileError::UnknownMarketplace(id.to_string()))
}

fn hints_for(
    conn: &Connection,
    profile_id: &str,
    spec: Option<&ChannelSpec>,
) -> Result<Vec<CredentialHint>, ProfileError> {
    let mut st = conn.prepare("SELECT kind, hint FROM credential_hints WHERE profile_id = ?1")?;
    let saved: Vec<(String, String)> = st
        .query_map([profile_id], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<Result<_, _>>()?;
    Ok(spec
        .map(|s| s.credentials)
        .unwrap_or(&[])
        .iter()
        .map(|f| CredentialHint {
            kind: f.kind,
            label: f.label,
            optional: f.optional,
            hint: saved
                .iter()
                .find(|(s, _)| s == f.kind.as_str())
                .map(|(_, h)| h.clone()),
        })
        .collect())
}

const SELECT: &str = "SELECT p.id, p.name, p.fulfilment, p.status, p.sync_orders, p.sync_payments,
        p.sync_inventory, p.settings, p.invoice_prefix, p.credit_note_prefix,
        p.last_test_at, p.last_test_ok, p.last_test_message,
        m.id, m.channel, m.name, m.country_code, m.currency, m.channel_marketplace_id, m.api_region
    FROM profiles p JOIN marketplaces m ON m.id = p.marketplace_id";

fn row_to_profile(r: &rusqlite::Row<'_>) -> rusqlite::Result<Profile> {
    let marketplace = row_to_marketplace(r, 13)?;
    let settings: String = r.get(7)?;
    Ok(Profile {
        id: r.get(0)?,
        name: r.get(1)?,
        channel_name: marketplace.spec().map_or("Unknown channel", |s| s.name),
        marketplace,
        fulfilment: Fulfilment::parse(&r.get::<_, String>(2)?).unwrap_or(Fulfilment::Seller),
        status: AccountStatus::parse(&r.get::<_, String>(3)?),
        sync_orders: r.get(4)?,
        sync_payments: r.get(5)?,
        sync_inventory: r.get(6)?,
        settings: serde_json::from_str(&settings).unwrap_or_default(),
        invoice_prefix: r.get(8)?,
        credit_note_prefix: r.get(9)?,
        last_test_at: r.get(10)?,
        last_test_ok: r.get::<_, Option<i64>>(11)?.map(|v| v != 0),
        last_test_message: r.get(12)?,
        credentials: Vec::new(),
    })
}

fn fill_hints(conn: &Connection, mut p: Profile) -> Result<Profile, ProfileError> {
    p.credentials = hints_for(conn, &p.id, p.spec())?;
    Ok(p)
}

pub fn list(conn: &Connection) -> Result<Vec<Profile>, ProfileError> {
    let mut st = conn.prepare(&format!("{SELECT} ORDER BY p.name COLLATE NOCASE"))?;
    let rows: Vec<Profile> = st
        .query_map([], row_to_profile)?
        .collect::<Result<_, _>>()?;
    rows.into_iter().map(|p| fill_hints(conn, p)).collect()
}

pub fn get(conn: &Connection, id: &str) -> Result<Profile, ProfileError> {
    let p = conn
        .query_row(&format!("{SELECT} WHERE p.id = ?1"), [id], row_to_profile)
        .optional()?
        .ok_or(ProfileError::NotFound)?;
    fill_hints(conn, p)
}

fn clean_opt(s: &Option<String>) -> Option<String> {
    s.as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

/// Create (id = None) or update an account. Returns its id.
pub fn save(
    conn: &Connection,
    id: Option<&str>,
    input: &ProfileInput,
) -> Result<String, ProfileError> {
    let name = input.name.trim();
    if name.is_empty() || name.chars().count() > 60 {
        return Err(ProfileError::BadName);
    }
    let mp = marketplace(conn, &input.marketplace_id)?;
    let spec = mp
        .spec()
        .ok_or_else(|| ProfileError::UnknownMarketplace(mp.id.clone()))?;
    if !spec.supports(input.fulfilment) {
        return Err(ProfileError::BadFulfilment(spec.name.into()));
    }
    let mut settings = BTreeMap::new();
    for f in spec.settings {
        if let Some(v) = input.settings.get(f.key).filter(|v| !v.trim().is_empty()) {
            let v =
                channels::normalize_setting(spec.id, f.key, v).map_err(ProfileError::BadSetting)?;
            settings.insert(f.key.to_string(), v);
        }
    }
    if let Some(id) = id {
        let old = get(conn, id)?;
        if old.marketplace.channel != mp.channel {
            return Err(ProfileError::ChannelChange);
        }
    }
    let dup: Option<String> = conn
        .query_row(
            "SELECT id FROM profiles WHERE name = ?1 COLLATE NOCASE",
            [name],
            |r| r.get(0),
        )
        .optional()?;
    if dup.is_some() && dup.as_deref() != id {
        return Err(ProfileError::DuplicateName(name.to_string()));
    }
    let settings = serde_json::to_string(&settings).expect("string map serialises");
    let ts = now();
    let new_id;
    let id = match id {
        Some(id) => id,
        None => {
            new_id = uuid::Uuid::now_v7().to_string();
            conn.execute(
                "INSERT INTO profiles (id, name, marketplace_id, created_at, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?4)",
                params![new_id, name, mp.id, ts],
            )?;
            &new_id
        }
    };
    // A paused account stays paused/active as chosen; a broken one stays broken until a
    // successful test, unless the seller pauses it.
    let status_sql = if input.paused {
        "'paused'"
    } else {
        "CASE status WHEN 'broken' THEN 'broken' ELSE 'active' END"
    };
    let n = conn.execute(
        &format!(
            "UPDATE profiles SET name = ?2, marketplace_id = ?3, fulfilment = ?4, settings = ?5,
                sync_orders = ?6, sync_payments = ?7, sync_inventory = ?8,
                invoice_prefix = ?9, credit_note_prefix = ?10, updated_at = ?11,
                status = {status_sql}
             WHERE id = ?1"
        ),
        params![
            id,
            name,
            mp.id,
            input.fulfilment.as_str(),
            settings,
            input.sync_orders,
            input.sync_payments,
            input.sync_inventory,
            clean_opt(&input.invoice_prefix),
            clean_opt(&input.credit_note_prefix),
            ts
        ],
    )?;
    if n == 0 {
        return Err(ProfileError::NotFound);
    }
    Ok(id.to_string())
}

/// Delete the account row; everything imported for it cascades. Secrets must be removed
/// from the secret store by the caller.
pub fn delete(conn: &Connection, id: &str) -> Result<(), ProfileError> {
    if conn.execute("DELETE FROM profiles WHERE id = ?1", [id])? == 0 {
        return Err(ProfileError::NotFound);
    }
    Ok(())
}

/// Refuse credentials that belong to another channel (e.g. a Flipkart secret on Amazon).
pub fn check_credential_kind(p: &Profile, kind: CredentialKind) -> Result<(), ProfileError> {
    match p.spec() {
        Some(s) if s.uses(kind) => Ok(()),
        _ => Err(ProfileError::WrongCredential(
            p.channel_name.to_string(),
            kind.label(),
        )),
    }
}

pub fn set_hint(
    conn: &Connection,
    id: &str,
    kind: CredentialKind,
    hint: &str,
) -> Result<(), ProfileError> {
    conn.execute(
        "INSERT INTO credential_hints (profile_id, kind, hint, updated_at) VALUES (?1, ?2, ?3, ?4)
         ON CONFLICT(profile_id, kind) DO UPDATE SET hint = excluded.hint, updated_at = excluded.updated_at",
        params![id, kind.as_str(), hint, now()],
    )?;
    Ok(())
}

pub fn remove_hint(conn: &Connection, id: &str, kind: CredentialKind) -> Result<(), ProfileError> {
    conn.execute(
        "DELETE FROM credential_hints WHERE profile_id = ?1 AND kind = ?2",
        params![id, kind.as_str()],
    )?;
    Ok(())
}

/// Record a connection test. Success clears a "broken" status.
pub fn record_test(
    conn: &Connection,
    id: &str,
    ok: bool,
    message: &str,
) -> Result<(), ProfileError> {
    conn.execute(
        "UPDATE profiles SET last_test_at = ?2, last_test_ok = ?3, last_test_message = ?4,
            status = CASE WHEN ?3 AND status = 'broken' THEN 'active' ELSE status END
         WHERE id = ?1",
        params![id, now(), ok, message],
    )?;
    Ok(())
}

/// A sync found the keys no longer work.
pub fn mark_broken(conn: &Connection, id: &str, message: &str) -> Result<(), ProfileError> {
    conn.execute(
        "UPDATE profiles SET status = 'broken', last_test_ok = 0, last_test_message = ?2,
            last_test_at = ?3 WHERE id = ?1",
        params![id, message, now()],
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::workspace::testing::new_workspace;

    fn amazon(name: &str) -> ProfileInput {
        ProfileInput::new(name, "amazon.in", Fulfilment::Channel)
    }

    #[test]
    fn every_seeded_marketplace_has_a_channel() {
        let ws = new_workspace("mp");
        let n: i64 = ws
            .conn
            .query_row("SELECT count(*) FROM marketplaces", [], |r| r.get(0))
            .unwrap();
        assert_eq!(list_marketplaces(&ws.conn).unwrap().len() as i64, n);
    }

    #[test]
    fn crud_and_hints() {
        let ws = new_workspace("profiles");
        let c = &ws.conn;
        let a = save(c, None, &amazon(" Main account ")).unwrap();
        let b = save(c, None, &amazon("Second")).unwrap();
        assert!(matches!(
            save(c, None, &amazon("main ACCOUNT")),
            Err(ProfileError::DuplicateName(_))
        ));
        assert!(matches!(
            save(c, None, &amazon("  ")),
            Err(ProfileError::BadName)
        ));
        assert!(matches!(
            save(
                c,
                None,
                &ProfileInput::new("X", "nowhere", Fulfilment::Seller)
            ),
            Err(ProfileError::UnknownMarketplace(_))
        ));
        save(c, Some(&a), &amazon("Main account")).unwrap();

        let names: Vec<_> = list(c).unwrap().into_iter().map(|p| p.name).collect();
        assert_eq!(names, ["Main account", "Second"]);

        let p = get(c, &a).unwrap();
        assert_eq!(p.channel_name, "Amazon");
        assert_eq!(p.credentials.len(), 6, "Amazon shows SP-API and Ads keys");
        assert!(!p.has_required_credentials());
        for k in [
            CredentialKind::LwaClientId,
            CredentialKind::LwaClientSecret,
            CredentialKind::RefreshToken,
        ] {
            set_hint(c, &a, k, "••••abcd").unwrap();
        }
        assert!(
            get(c, &a).unwrap().has_required_credentials(),
            "Ads keys are optional"
        );
        remove_hint(c, &a, CredentialKind::RefreshToken).unwrap();
        assert!(!get(c, &a).unwrap().has_required_credentials());

        mark_broken(c, &a, "keys revoked").unwrap();
        assert_eq!(get(c, &a).unwrap().status, AccountStatus::Broken);
        save(c, Some(&a), &amazon("Main account")).unwrap();
        assert_eq!(
            get(c, &a).unwrap().status,
            AccountStatus::Broken,
            "saving doesn't hide a broken account"
        );
        record_test(c, &a, true, "Connected").unwrap();
        let p = get(c, &a).unwrap();
        assert_eq!(
            (p.last_test_ok, p.status),
            (Some(true), AccountStatus::Active)
        );

        delete(c, &b).unwrap();
        assert!(matches!(get(c, &b), Err(ProfileError::NotFound)));
        assert!(matches!(delete(c, &b), Err(ProfileError::NotFound)));
    }

    #[test]
    fn channel_rules_are_enforced() {
        let ws = new_workspace("channels");
        let c = &ws.conn;
        // Shopify: only seller fulfilment, store address checked and normalised.
        assert!(matches!(
            save(
                c,
                None,
                &ProfileInput::new("Shop", "shopify", Fulfilment::Channel)
            ),
            Err(ProfileError::BadFulfilment(_))
        ));
        let mut shop = ProfileInput::new("Shop", "shopify", Fulfilment::Seller);
        shop.settings
            .insert("shop_domain".into(), "www.mystore.in".into());
        assert!(matches!(
            save(c, None, &shop),
            Err(ProfileError::BadSetting(_))
        ));
        shop.settings.insert("shop_domain".into(), "MyStore".into());
        shop.settings.insert("not_a_setting".into(), "x".into());
        let s = save(c, None, &shop).unwrap();
        let p = get(c, &s).unwrap();
        assert_eq!(p.setting("shop_domain"), Some("mystore.myshopify.com"));
        assert!(!p.settings.contains_key("not_a_setting"));
        assert_eq!(p.credentials.len(), 2);

        // Credentials of another channel are refused; moving channels is refused.
        assert!(check_credential_kind(&p, CredentialKind::ShopifyClientSecret).is_ok());
        assert!(check_credential_kind(&p, CredentialKind::RefreshToken).is_err());
        let mut to_fk = shop.clone();
        to_fk.marketplace_id = "flipkart.in".into();
        assert!(matches!(
            save(c, Some(&s), &to_fk),
            Err(ProfileError::ChannelChange)
        ));

        // Files-only channel: nothing to enter, so it counts as complete.
        let m = save(
            c,
            None,
            &ProfileInput::new("Meesho", "meesho.in", Fulfilment::Seller),
        )
        .unwrap();
        let p = get(c, &m).unwrap();
        assert!(p.credentials.is_empty() && p.has_required_credentials());

        let mut paused = ProfileInput::new("Meesho", "meesho.in", Fulfilment::Seller);
        paused.paused = true;
        paused.invoice_prefix = Some(" MS/ ".into());
        save(c, Some(&m), &paused).unwrap();
        let p = get(c, &m).unwrap();
        assert_eq!(
            (p.status, p.invoice_prefix.as_deref()),
            (AccountStatus::Paused, Some("MS/"))
        );
    }
}
