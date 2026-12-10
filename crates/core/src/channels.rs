//! The sales channels the app knows, as data: what each one needs from the seller (their own
//! API keys, non-secret settings), how fulfilment works there, and a step-by-step guide to
//! set up the seller's OWN API access. There is no shared ecombites app on any channel.
//!
//! Adding a channel = adding a `ChannelSpec` here, a `marketplaces` row in a migration, and
//! (if it has an API) a connector. Everything after the data arrives (catalogue, ledger,
//! reconciliation, claims, Tally) is shared.
//!
//! Guides are written in our own words from each channel's official documentation, and link
//! to the official pages for the exact, current screens.

use serde::{Deserialize, Serialize};

use crate::credentials::CredentialKind;

/// Who ships the order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Fulfilment {
    /// You pack and ship (Amazon Easy Ship / Self Ship, Flipkart non-Smart, own website).
    Seller,
    /// The channel stores and ships your stock (Amazon FBA, Flipkart Smart Fulfilment).
    Channel,
}

impl Fulfilment {
    pub fn as_str(self) -> &'static str {
        match self {
            Fulfilment::Seller => "seller",
            Fulfilment::Channel => "channel",
        }
    }
    pub fn parse(s: &str) -> Option<Fulfilment> {
        match s {
            "seller" => Some(Fulfilment::Seller),
            "channel" => Some(Fulfilment::Channel),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ChannelKind {
    Marketplace,
    Webstore,
    Custom,
}

/// Can the app pull data from this channel itself?
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ApiSupport {
    /// Connect with the seller's own API keys; files can still be imported.
    Api,
    /// No seller API the app can use: import the reports downloaded from the seller panel.
    FilesOnly,
}

#[derive(Debug, Clone, Copy, Serialize)]
pub struct FulfilmentOption {
    pub mode: Fulfilment,
    /// What the channel calls it.
    pub label: &'static str,
}

#[derive(Debug, Clone, Copy, Serialize)]
pub struct CredentialField {
    pub kind: CredentialKind,
    pub label: &'static str,
    /// Where to find it, in a few words.
    pub help: &'static str,
    pub optional: bool,
}

/// Non-secret account settings (shop address etc.). Stored in the database as JSON.
#[derive(Debug, Clone, Copy, Serialize)]
pub struct SettingField {
    pub key: &'static str,
    pub label: &'static str,
    pub help: &'static str,
    pub placeholder: &'static str,
    /// Shown with the optional keys, e.g. the Ads profile id.
    pub optional: bool,
}

#[derive(Debug, Clone, Copy, Serialize)]
pub struct HelpLink {
    /// Globally unique id; the UI can only ask to open links by id.
    pub id: &'static str,
    pub label: &'static str,
    pub url: &'static str,
}

#[derive(Debug, Clone, Copy, Serialize)]
pub struct GuideStep {
    pub title: &'static str,
    pub body: &'static [&'static str],
    /// Ids from the channel's `links`.
    pub links: &'static [&'static str],
}

#[derive(Debug, Clone, Copy, Serialize)]
pub struct ChannelSpec {
    pub id: &'static str,
    pub name: &'static str,
    pub kind: ChannelKind,
    pub api: ApiSupport,
    pub fulfilment: &'static [FulfilmentOption],
    pub credentials: &'static [CredentialField],
    pub settings: &'static [SettingField],
    /// Reports to download and import (always possible, also for API channels).
    pub files: &'static [&'static str],
    pub guide: &'static [GuideStep],
    pub links: &'static [HelpLink],
}

impl ChannelSpec {
    pub fn required_credentials(&self) -> impl Iterator<Item = CredentialKind> + '_ {
        self.credentials
            .iter()
            .filter(|c| !c.optional)
            .map(|c| c.kind)
    }
    pub fn uses(&self, kind: CredentialKind) -> bool {
        self.credentials.iter().any(|c| c.kind == kind)
    }
    pub fn supports(&self, f: Fulfilment) -> bool {
        self.fulfilment.iter().any(|o| o.mode == f)
    }
}

pub fn all() -> &'static [ChannelSpec] {
    CHANNELS
}

pub fn get(id: &str) -> Option<&'static ChannelSpec> {
    CHANNELS.iter().find(|c| c.id == id)
}

/// URL for a help link id, from any channel. The desktop shell opens only these.
pub fn help_url(id: &str) -> Option<&'static str> {
    match id {
        "ecombites.versions" => return Some(crate::update::VERSIONS_URL),
        "author.email" => return Some("mailto:exportnook@gmail.com"),
        "ecombites.site" => return Some(crate::update::SITE_URL),
        "community.whatsapp" => return Some(crate::update::COMMUNITY_URL),
        _ => {}
    }
    CHANNELS
        .iter()
        .flat_map(|c| c.links.iter())
        .find(|l| l.id == id)
        .map(|l| l.url)
}

/// Clean up and check a non-secret setting. Returns the value to store.
pub fn normalize_setting(channel: &str, key: &str, value: &str) -> Result<String, String> {
    let v = value.trim();
    match (channel, key) {
        ("shopify", "shop_domain") => {
            let v = v
                .trim_start_matches("https://")
                .trim_start_matches("http://")
                .trim_end_matches('/')
                .to_ascii_lowercase();
            let v = if v.contains('.') {
                v
            } else {
                format!("{v}.myshopify.com")
            };
            let name = v.strip_suffix(".myshopify.com").unwrap_or("");
            let ok = !name.is_empty()
                && name
                    .chars()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-');
            if ok {
                Ok(v)
            } else {
                Err(
                    "Enter your store's myshopify.com address, e.g. mystore.myshopify.com \
                     (Shopify admin → Settings → Domains shows it)."
                        .into(),
                )
            }
        }
        ("woocommerce", "site_url") => {
            let v = v.trim_end_matches('/');
            let host = v.strip_prefix("https://").unwrap_or("");
            if host.is_empty() || host.contains(char::is_whitespace) || !host.contains('.') {
                return Err(
                    "Enter your shop's full address starting with https://, e.g. \
                            https://www.myshop.in. The connection must use https so your keys \
                            are not sent in the clear."
                        .into(),
                );
            }
            Ok(v.to_string())
        }
        _ => Ok(v.to_string()),
    }
}

// ------------------------------------------------------------------ the channels

const SELLER: FulfilmentOption = FulfilmentOption {
    mode: Fulfilment::Seller,
    label: "I ship the orders",
};

/// Channels without a seller API the app can use: a short guide about downloading reports.
macro_rules! files_only {
    ($id:literal, $name:literal, $kind:ident, [$($file:literal),*], $why:literal, $how:literal,
     [$($link:expr),*], [$($lid:literal),*]) => {
        ChannelSpec {
            id: $id,
            name: $name,
            kind: ChannelKind::$kind,
            api: ApiSupport::FilesOnly,
            fulfilment: &[SELLER],
            credentials: &[],
            settings: &[],
            files: &[$($file),*],
            guide: &[
                GuideStep { title: "No keys needed", body: &[$why], links: &[] },
                GuideStep { title: "Download your reports and import them", body: &[$how], links: &[$($lid),*] },
            ],
            links: &[$($link),*],
        }
    };
}

static CHANNELS: &[ChannelSpec] = &[
    ChannelSpec {
        id: "amazon",
        name: "Amazon",
        kind: ChannelKind::Marketplace,
        api: ApiSupport::Api,
        fulfilment: &[
            FulfilmentOption { mode: Fulfilment::Channel, label: "Fulfilled by Amazon (FBA)" },
            FulfilmentOption { mode: Fulfilment::Seller, label: "Easy Ship / Self Ship (I ship)" },
        ],
        credentials: &[
            CredentialField { kind: CredentialKind::LwaClientId, label: "LWA client ID", help: "starts with amzn1.application-oa2-client.", optional: false },
            CredentialField { kind: CredentialKind::LwaClientSecret, label: "LWA client secret", help: "starts with amzn1.oa2-cs.v1.", optional: false },
            CredentialField { kind: CredentialKind::RefreshToken, label: "Refresh token", help: "starts with Atzr| (from “Authorize app”)", optional: false },
            CredentialField { kind: CredentialKind::AdsClientId, label: "Ads client ID", help: "optional: from your Amazon Ads API app, for ad spend", optional: true },
            CredentialField { kind: CredentialKind::AdsClientSecret, label: "Ads client secret", help: "optional", optional: true },
            CredentialField { kind: CredentialKind::AdsRefreshToken, label: "Ads refresh token", help: "optional", optional: true },
        ],
        settings: &[SettingField { key: "ads_profile_id", label: "Ads profile ID for Amazon.in", help: "only if you use the Ads API keys", placeholder: "", optional: true }],
        files: &[
            "Settlement report (flat file V2)",
            "GST MTR B2C and B2B (Tax reports)",
            "FBA customer returns",
            "FBA reimbursements",
            "Order report",
        ],
        guide: &[
            GuideStep {
                title: "Before you start",
                body: &[
                    "You'll create your own private connection to Amazon. Nobody else, including ecombites, gets access to your account or data.",
                    "Sign in to Seller Central as the primary user (or a user with admin rights). It takes about 15 minutes, plus Amazon's review of your developer profile, which can take a few days.",
                    "If you have two Amazon seller accounts, repeat steps 4 to 6 for each one.",
                ],
                links: &["amazon.develop-apps"],
            },
            GuideStep {
                title: "1. Register as a private developer",
                body: &[
                    "In Seller Central go to Apps and Services → Develop Apps and fill in the developer profile.",
                    "When asked what kind of developer you are, choose the option for building apps only for your own business (a private developer).",
                    "Wait for Amazon's e-mail approving the profile before going on.",
                ],
                links: &["amazon.private-developer"],
            },
            GuideStep {
                title: "2. Pick the roles your app needs",
                body: &[
                    "Roles decide what the app is allowed to read. Ask for: Selling Partner Insights, Inventory and Order Tracking, Finance and Accounting, and Amazon Fulfillment.",
                    "For GST tax reports (MTR) also ask for Tax Remittance (Restricted). Restricted roles need extra approval; until you have it, download the MTR files from Seller Central and import them here.",
                    "Direct-to-Consumer Shipping (Restricted) is only needed later, for shipping your own orders.",
                ],
                links: &["amazon.roles", "amazon.tax-reports"],
            },
            GuideStep {
                title: "3. Create the app",
                body: &["On the Develop Apps page, add a new app client. Choose the SP-API type, give it any name (e.g. “ecombites OMS – my store”) and tick the roles from step 2."],
                links: &["amazon.register-app"],
            },
            GuideStep {
                title: "4. Authorise the app for your account",
                body: &[
                    "Next to your app, open the Authorize menu and choose Authorize app. Amazon shows a refresh token starting with Atzr|.",
                    "Copy it straight into this app (step 6). Treat it like a password. If you lose it, authorise again to get a new one.",
                ],
                links: &["amazon.self-authorize"],
            },
            GuideStep {
                title: "5. Copy the LWA client ID and secret",
                body: &[
                    "On the Develop Apps page, click View under LWA credentials for your app. Copy the client ID and the client secret.",
                    "You do not need any AWS keys. Amazon no longer uses them for this.",
                ],
                links: &["amazon.develop-apps"],
            },
            GuideStep {
                title: "6. Enter the keys here and test",
                body: &[
                    "Go to Channel accounts, add an Amazon account, paste the three values and press Ctrl+T to save and test.",
                    "The test only reads basic account information. You'll see whether it worked, and whether your app can read the GST tax reports yet.",
                    "Optional, for ad spend: the Amazon Ads API is a separate application with its own keys. You can add those later.",
                ],
                links: &["amazon.ads-api"],
            },
        ],
        links: &[
            HelpLink { id: "amazon.develop-apps", label: "Open Develop Apps in Seller Central", url: "https://sellercentral.amazon.in/sellingpartner/developerconsole" },
            HelpLink { id: "amazon.private-developer", label: "Amazon's guide: register as a private developer", url: "https://developer-docs.amazon.com/sp-api/docs/register-as-a-private-developer" },
            HelpLink { id: "amazon.register-app", label: "Amazon's guide: register your application", url: "https://developer-docs.amazon.com/sp-api/docs/registering-your-application" },
            HelpLink { id: "amazon.roles", label: "Amazon's list of roles", url: "https://developer-docs.amazon.com/sp-api/docs/roles-in-the-selling-partner-api" },
            HelpLink { id: "amazon.self-authorize", label: "Amazon's guide: authorise private applications", url: "https://developer-docs.amazon.com/sp-api/docs/self-authorization" },
            HelpLink { id: "amazon.tax-reports", label: "Amazon's page on tax reports", url: "https://developer-docs.amazon.com/sp-api/docs/report-type-values-tax" },
            HelpLink { id: "amazon.ads-api", label: "Amazon Ads API onboarding", url: "https://advertising.amazon.com/API/docs/en-us/guides/onboarding/overview" },
        ],
    },
    ChannelSpec {
        id: "flipkart",
        name: "Flipkart",
        kind: ChannelKind::Marketplace,
        api: ApiSupport::Api,
        fulfilment: &[
            FulfilmentOption { mode: Fulfilment::Channel, label: "Flipkart Smart Fulfilment (Flipkart ships from its warehouse)" },
            FulfilmentOption { mode: Fulfilment::Seller, label: "I pack the orders (Flipkart picks them up)" },
        ],
        credentials: &[
            CredentialField { kind: CredentialKind::FlipkartAppId, label: "Application ID", help: "from Seller Hub → Manage Profile → Developer Access", optional: false },
            CredentialField { kind: CredentialKind::FlipkartAppSecret, label: "Application secret", help: "shown next to the application ID", optional: false },
        ],
        settings: &[],
        files: &["Settlement / payments report", "Sales (tax) report", "Orders report", "Returns report"],
        guide: &[
            GuideStep {
                title: "Before you start",
                body: &[
                    "You'll create a self-access application: Flipkart's way for a seller to use its own API for its own orders and listings. Only you hold the keys.",
                    "Flipkart's rule: never give self-access keys to a partner or aggregator; it can get the seller account deactivated. This app keeps them on your computer, encrypted, and only uses them to talk to Flipkart.",
                    "Sign in to the Flipkart Seller Hub as the account admin. It takes about 5 minutes.",
                ],
                links: &["flipkart.seller-hub", "flipkart.api-docs"],
            },
            GuideStep {
                title: "1. Open Developer Access",
                body: &["In the Seller Hub, go to Manage Profile → Developer Access."],
                links: &["flipkart.seller-hub"],
            },
            GuideStep {
                title: "2. Create a new access",
                body: &[
                    "Click Create New Access. For the application name use anything you'll recognise, e.g. “ecombites OMS”. For the description write what it's for, e.g. “Order and payment reconciliation for my own store”.",
                    "Click Submit. The new application appears in your list with an Application ID and an Application Secret.",
                    "If its status says Pending, Flipkart still has to approve it. The keys won't work until then. If it stays Pending, raise a ticket in Seller Hub under API GA asking Flipkart to approve your self-access application.",
                ],
                links: &["flipkart.api-docs"],
            },
            GuideStep {
                title: "3. Enter the keys here and test",
                body: &[
                    "Go to Channel accounts, add a Flipkart account, paste the Application ID and Application Secret, and press Ctrl+T to save and test.",
                    "The test asks Flipkart for an access token with your keys. Nothing is changed on your account.",
                    "If you have a second Flipkart seller account, create a separate application in that account and add it as another channel account here.",
                ],
                links: &[],
            },
        ],
        links: &[
            HelpLink { id: "flipkart.seller-hub", label: "Open Flipkart Seller Hub", url: "https://seller.flipkart.com/" },
            HelpLink { id: "flipkart.api-docs", label: "Flipkart's Seller API guide (Application setup)", url: "https://seller.flipkart.com/api-docs/FMSAPI.html" },
        ],
    },
    ChannelSpec {
        id: "shopify",
        name: "Shopify",
        kind: ChannelKind::Webstore,
        api: ApiSupport::Api,
        fulfilment: &[SELLER],
        credentials: &[
            CredentialField { kind: CredentialKind::ShopifyClientId, label: "Client ID", help: "Dev Dashboard → your app → Settings", optional: false },
            CredentialField { kind: CredentialKind::ShopifyClientSecret, label: "Client secret", help: "same page as the client ID", optional: false },
        ],
        settings: &[SettingField { key: "shop_domain", label: "Store address", help: "your myshopify.com address", placeholder: "mystore.myshopify.com", optional: false }],
        files: &["Orders export", "Payouts / transactions export"],
        guide: &[
            GuideStep {
                title: "Before you start",
                body: &[
                    "You'll create your own small Shopify app that only your store uses. Shopify no longer lets you make these inside the store admin; they are made in the Dev Dashboard.",
                    "You need to be the store owner or a staff member with app development permission. It takes about 10 minutes.",
                    "Note your store's myshopify.com address (Shopify admin → Settings → Domains). You'll need it at the end.",
                ],
                links: &["shopify.dev-dashboard-guide"],
            },
            GuideStep {
                title: "1. Create the app",
                body: &[
                    "Open the Dev Dashboard, go to Apps, choose Create app, then Start from Dev Dashboard.",
                    "Name it something you'll recognise, e.g. “ecombites OMS”, and select Create.",
                ],
                links: &["shopify.dev-dashboard-guide"],
            },
            GuideStep {
                title: "2. Create a version with read-only access",
                body: &[
                    "On the app's Versions page, leave the App URL at its default and leave the redirect URLs empty (this app uses the client credentials method).",
                    "Under Scopes, add only read access: read_orders, read_products, read_inventory, and read_shopify_payments_payouts if you use Shopify Payments.",
                    "Select Release. If Shopify asks you to request access to protected customer data (orders contain buyer details), fill in that request for your own store.",
                ],
                links: &["shopify.scopes"],
            },
            GuideStep {
                title: "3. Install the app on your store",
                body: &["From the app's page in the Dev Dashboard, install it on your store and approve the read-only access."],
                links: &["shopify.dev-dashboard-guide"],
            },
            GuideStep {
                title: "4. Copy the client ID and secret",
                body: &["In the Dev Dashboard open your app → Settings, and copy the Client ID and the Client secret. Treat the secret like a password."],
                links: &["shopify.client-credentials"],
            },
            GuideStep {
                title: "5. Enter them here and test",
                body: &[
                    "Go to Channel accounts, add a Shopify account, enter your myshopify.com address, paste the client ID and secret, and press Ctrl+T to save and test.",
                    "The test gets a short-lived access token (it lasts 24 hours and is kept in memory only) and reads your store's name.",
                ],
                links: &[],
            },
        ],
        links: &[
            HelpLink { id: "shopify.dev-dashboard-guide", label: "Shopify's guide: create apps using the Dev Dashboard", url: "https://shopify.dev/docs/apps/build/dev-dashboard/create-apps-using-dev-dashboard" },
            HelpLink { id: "shopify.scopes", label: "Shopify's list of access scopes", url: "https://shopify.dev/docs/api/usage/access-scopes" },
            HelpLink { id: "shopify.client-credentials", label: "Shopify's page on the client credentials grant", url: "https://shopify.dev/docs/apps/build/authentication-authorization/access-tokens/client-credentials-grant" },
        ],
    },
    ChannelSpec {
        id: "woocommerce",
        name: "WooCommerce",
        kind: ChannelKind::Webstore,
        api: ApiSupport::Api,
        fulfilment: &[SELLER],
        credentials: &[
            CredentialField { kind: CredentialKind::WooConsumerKey, label: "Consumer key", help: "starts with ck_", optional: false },
            CredentialField { kind: CredentialKind::WooConsumerSecret, label: "Consumer secret", help: "starts with cs_", optional: false },
        ],
        settings: &[SettingField { key: "site_url", label: "Shop address", help: "must start with https://", placeholder: "https://www.myshop.in", optional: false }],
        files: &["Orders export (CSV)"],
        guide: &[
            GuideStep {
                title: "Before you start",
                body: &[
                    "You'll create a read-only API key in your own WordPress admin. Only you hold it.",
                    "Your shop must be reachable over https:// (the keys are sent with every request). In WordPress → Settings → Permalinks, choose any option other than “Plain”, or the API address won't work.",
                    "Sign in to WordPress as an administrator or shop manager. It takes about 3 minutes.",
                ],
                links: &["woo.rest-api"],
            },
            GuideStep {
                title: "1. Add a key",
                body: &[
                    "In WordPress go to WooCommerce → Settings → Advanced → REST API and click Add key.",
                    "Description: e.g. “ecombites OMS”. User: yourself. Permissions: Read/Write (Read is enough for orders; Write lets the app update your stock). Then click Generate API key.",
                ],
                links: &["woo.rest-api"],
            },
            GuideStep {
                title: "2. Copy both values now",
                body: &[
                    "WooCommerce shows the Consumer key (starts with ck_) and Consumer secret (starts with cs_) only once. Copy them before leaving the page.",
                    "If you lose them, revoke the key on the same page and add a new one.",
                ],
                links: &[],
            },
            GuideStep {
                title: "3. Enter them here and test",
                body: &[
                    "Go to Channel accounts, add a WooCommerce account, enter your shop address (https://...), paste both values and press Ctrl+T to save and test.",
                    "The test reads one order to confirm the key works. Nothing is changed in your shop.",
                    "After that the app syncs by itself while it's unlocked: new orders come in every few minutes (every minute in peak season) and changed stock goes to your shop within about half a minute. Set the timing in Settings → Automatic sync.",
                ],
                links: &[],
            },
        ],
        links: &[
            HelpLink { id: "woo.rest-api", label: "WooCommerce's guide: REST API keys", url: "https://woocommerce.com/document/woocommerce-rest-api/" },
        ],
    },
    files_only!("meesho", "Meesho", Marketplace,
        ["Payments / settlement report", "Orders report", "Returns report", "GST report"],
        "Meesho does not offer an API that sellers can use for their own account, so there are no keys to set up.",
        "In the Meesho Supplier Panel, download the payments, orders, returns and GST reports for the period you want, and add them here with Import files.",
        [HelpLink { id: "meesho.supplier-panel", label: "Open the Meesho Supplier Panel", url: "https://supplier.meesho.com/" }],
        ["meesho.supplier-panel"]),
    files_only!("myntra", "Myntra", Marketplace,
        ["Payments / settlement report", "Orders report", "Returns report"],
        "Myntra's API is only set up for approved partner apps, not for individual sellers, so there are no keys to enter here.",
        "From the Myntra partner portal, download the payments, orders and returns reports and add them here with Import files.",
        [], []),
    files_only!("ajio", "AJIO", Marketplace,
        ["Payments / settlement report", "Orders report", "Returns report"],
        "AJIO's API is only set up for approved partner apps, not for individual sellers, so there are no keys to enter here.",
        "From the AJIO seller portal, download the payments, orders and returns reports and add them here with Import files.",
        [], []),
    files_only!("jiomart", "JioMart", Marketplace,
        ["Payments / settlement report", "Orders report", "Returns report"],
        "JioMart's API is only set up for approved partner apps, not for individual sellers, so there are no keys to enter here.",
        "From the JioMart seller portal, download the payments, orders and returns reports and add them here with Import files.",
        [], []),
    files_only!("custom", "Other channel", Custom,
        ["Any orders or payments file (you choose the columns once)"],
        "For any channel not listed here there is nothing to connect.",
        "Download the channel's orders and payments files and add them with Import files. The first time, you tell the app which column is which; it remembers.",
        [], []),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_unique_and_links_resolve() {
        let mut ids: Vec<_> = all().iter().map(|c| c.id).collect();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), all().len());
        let mut link_ids = Vec::new();
        for c in all() {
            assert!(!c.fulfilment.is_empty(), "{}", c.id);
            for l in c.links {
                assert!(l.url.starts_with("https://"), "{}", l.url);
                link_ids.push(l.id);
            }
            for s in c.guide {
                for l in s.links {
                    assert!(
                        c.links.iter().any(|x| x.id == *l),
                        "{} guide links {l}",
                        c.id
                    );
                }
            }
            if c.api == ApiSupport::Api {
                assert!(c.required_credentials().count() >= 2, "{}", c.id);
                assert!(c.guide.len() >= 3, "{} needs a step-by-step guide", c.id);
            } else {
                assert!(c.credentials.is_empty());
                assert!(!c.guide.is_empty(), "{}", c.id);
            }
        }
        let n = link_ids.len();
        link_ids.sort();
        link_ids.dedup();
        assert_eq!(n, link_ids.len(), "help link ids must be unique");
        assert!(help_url("flipkart.api-docs").is_some());
        assert!(help_url("nope").is_none());
    }

    #[test]
    fn credential_kinds_belong_to_one_channel() {
        for k in CredentialKind::ALL {
            let owners = all().iter().filter(|c| c.uses(k)).count();
            assert_eq!(owners, 1, "{k:?}");
        }
    }

    #[test]
    fn settings_are_checked() {
        assert_eq!(
            normalize_setting("shopify", "shop_domain", " https://MyStore.myshopify.com/ ")
                .unwrap(),
            "mystore.myshopify.com"
        );
        assert_eq!(
            normalize_setting("shopify", "shop_domain", "my-store").unwrap(),
            "my-store.myshopify.com"
        );
        assert!(normalize_setting("shopify", "shop_domain", "www.mystore.in").is_err());
        assert_eq!(
            normalize_setting("woocommerce", "site_url", "https://shop.example.in/").unwrap(),
            "https://shop.example.in"
        );
        assert!(normalize_setting("woocommerce", "site_url", "http://shop.example.in").is_err());
    }
}
