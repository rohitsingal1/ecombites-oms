//! The kinds of secret a profile can hold, how they are shown masked, and gentle format checks.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CredentialKind {
    /// SP-API: Login with Amazon client identifier.
    LwaClientId,
    /// SP-API: Login with Amazon client secret.
    LwaClientSecret,
    /// SP-API: refresh token from self-authorisation.
    RefreshToken,
    /// Amazon Ads API (separate app and authorisation).
    AdsClientId,
    AdsClientSecret,
    AdsRefreshToken,
    /// Flipkart self-access application (Seller Hub → Manage Profile → Developer Access).
    FlipkartAppId,
    FlipkartAppSecret,
    /// Shopify app made in the Dev Dashboard and installed on the seller's own store.
    ShopifyClientId,
    ShopifyClientSecret,
    /// WooCommerce REST API key (WooCommerce → Settings → Advanced → REST API).
    WooConsumerKey,
    WooConsumerSecret,
}

impl CredentialKind {
    pub const ALL: [CredentialKind; 12] = [
        CredentialKind::LwaClientId,
        CredentialKind::LwaClientSecret,
        CredentialKind::RefreshToken,
        CredentialKind::AdsClientId,
        CredentialKind::AdsClientSecret,
        CredentialKind::AdsRefreshToken,
        CredentialKind::FlipkartAppId,
        CredentialKind::FlipkartAppSecret,
        CredentialKind::ShopifyClientId,
        CredentialKind::ShopifyClientSecret,
        CredentialKind::WooConsumerKey,
        CredentialKind::WooConsumerSecret,
    ];

    /// The three needed to call the SP-API.
    pub const SP_API: [CredentialKind; 3] = [
        CredentialKind::LwaClientId,
        CredentialKind::LwaClientSecret,
        CredentialKind::RefreshToken,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            CredentialKind::LwaClientId => "lwa_client_id",
            CredentialKind::LwaClientSecret => "lwa_client_secret",
            CredentialKind::RefreshToken => "refresh_token",
            CredentialKind::AdsClientId => "ads_client_id",
            CredentialKind::AdsClientSecret => "ads_client_secret",
            CredentialKind::AdsRefreshToken => "ads_refresh_token",
            CredentialKind::FlipkartAppId => "flipkart_app_id",
            CredentialKind::FlipkartAppSecret => "flipkart_app_secret",
            CredentialKind::ShopifyClientId => "shopify_client_id",
            CredentialKind::ShopifyClientSecret => "shopify_client_secret",
            CredentialKind::WooConsumerKey => "woo_consumer_key",
            CredentialKind::WooConsumerSecret => "woo_consumer_secret",
        }
    }

    pub fn parse(s: &str) -> Option<CredentialKind> {
        Self::ALL.into_iter().find(|k| k.as_str() == s)
    }

    pub fn label(self) -> &'static str {
        match self {
            CredentialKind::LwaClientId => "LWA client ID",
            CredentialKind::LwaClientSecret => "LWA client secret",
            CredentialKind::RefreshToken => "Refresh token",
            CredentialKind::AdsClientId => "Ads client ID",
            CredentialKind::AdsClientSecret => "Ads client secret",
            CredentialKind::AdsRefreshToken => "Ads refresh token",
            CredentialKind::FlipkartAppId => "Flipkart application ID",
            CredentialKind::FlipkartAppSecret => "Flipkart application secret",
            CredentialKind::ShopifyClientId => "Shopify client ID",
            CredentialKind::ShopifyClientSecret => "Shopify client secret",
            CredentialKind::WooConsumerKey => "WooCommerce consumer key",
            CredentialKind::WooConsumerSecret => "WooCommerce consumer secret",
        }
    }

    /// Prefixes Amazon currently uses. Only used for a friendly warning, never to reject:
    /// formats can change.
    fn expected_prefix(self) -> Option<&'static str> {
        match self {
            CredentialKind::LwaClientId | CredentialKind::AdsClientId => {
                Some("amzn1.application-oa2-client.")
            }
            CredentialKind::LwaClientSecret | CredentialKind::AdsClientSecret => {
                Some("amzn1.oa2-cs.v1.")
            }
            CredentialKind::RefreshToken | CredentialKind::AdsRefreshToken => Some("Atzr|"),
            CredentialKind::WooConsumerKey => Some("ck_"),
            CredentialKind::WooConsumerSecret => Some("cs_"),
            CredentialKind::FlipkartAppId
            | CredentialKind::FlipkartAppSecret
            | CredentialKind::ShopifyClientId
            | CredentialKind::ShopifyClientSecret => None,
        }
    }
}

/// Clean up pasted text: trim spaces and line breaks around it.
pub fn normalize(value: &str) -> &str {
    value.trim()
}

/// Plain-language warning if a pasted value doesn't look like the expected kind.
pub fn format_warning(kind: CredentialKind, value: &str) -> Option<String> {
    let v = normalize(value);
    if v.chars().any(char::is_whitespace) {
        return Some(format!(
            "The {} contains spaces or line breaks in the middle. Copy it again in one piece.",
            kind.label()
        ));
    }
    match kind.expected_prefix() {
        Some(p) if !v.starts_with(p) => Some(format!(
            "This doesn't look like a {} (they usually start with \"{p}\"). Saved anyway; \
             check it if the connection test fails.",
            kind.label()
        )),
        _ => None,
    }
}

/// Masked display: "••••" plus the last 4 characters. Values shorter than 12 characters
/// show no characters at all, so a hint never reveals a meaningful part of a short secret.
pub fn hint(value: &str) -> String {
    let v = normalize(value);
    let n = v.chars().count();
    if n < 12 {
        return "••••".to_string();
    }
    let last: String = v.chars().skip(n - 4).collect();
    format!("••••{last}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hints_show_only_last_four() {
        assert_eq!(hint("amzn1.oa2-cs.v1.abcdef123456"), "••••3456");
        assert_eq!(hint("  Atzr|IwEBIabcdefghijkl\n"), "••••ijkl");
        assert_eq!(hint("short"), "••••");
    }

    #[test]
    fn kinds_roundtrip() {
        for k in CredentialKind::ALL {
            assert_eq!(CredentialKind::parse(k.as_str()), Some(k));
        }
        assert_eq!(CredentialKind::parse("aws_secret"), None);
    }

    #[test]
    fn warnings() {
        assert!(format_warning(CredentialKind::RefreshToken, "Atzr|abc").is_none());
        assert!(format_warning(CredentialKind::RefreshToken, "abc").is_some());
        assert!(format_warning(CredentialKind::LwaClientSecret, "amzn1.oa2-cs.v1.a b").is_some());
        assert!(format_warning(
            CredentialKind::LwaClientId,
            " amzn1.application-oa2-client.x "
        )
        .is_none());
    }
}
