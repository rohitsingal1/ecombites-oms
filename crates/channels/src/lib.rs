//! Connectors for channels other than Amazon (which has its own crate). Each one uses ONLY
//! the seller's own keys, read from the secret store by the caller and passed in as
//! `SecretString`. Access tokens are kept in memory for the length of a call and registered
//! with the log redactor; nothing is written to disk.
//!
//! For now each connector offers a harmless connection test. Order and payment sync will
//! feed the common ledger (core::ledger) the same way file imports do.

use std::time::Duration;

pub mod update;
pub mod woo;
pub use woo::{WooContact, WooError, WooOrder};

use ecombites_oms_core::logging::register_secret;
use secrecy::{ExposeSecret, SecretString};
use serde::Serialize;
use serde_json::Value;

const USER_AGENT: &str = concat!("ecombites-OMS/", env!("CARGO_PKG_VERSION"));

/// Shopify Admin API version used for calls. Shopify answers requests for a retired version
/// with its oldest supported one, so an old value degrades gracefully; bump it each year.
pub const SHOPIFY_API_VERSION: &str = "2026-07";

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct ConnectionCheck {
    pub ok: bool,
    pub headline: String,
    pub details: Vec<String>,
}

impl ConnectionCheck {
    fn ok(headline: impl Into<String>, details: Vec<String>) -> Self {
        ConnectionCheck {
            ok: true,
            headline: headline.into(),
            details,
        }
    }
    fn fail(headline: impl Into<String>) -> Self {
        ConnectionCheck {
            ok: false,
            headline: headline.into(),
            details: vec![],
        }
    }
}

pub struct Clients {
    http: reqwest::Client,
    flipkart_base: String,
    /// Tests: replaces "https://{shop}" for Shopify.
    shopify_base: Option<String>,
}

impl Default for Clients {
    fn default() -> Self {
        Self::new()
    }
}

fn net_error(channel: &str, e: reqwest::Error) -> ConnectionCheck {
    // without_url: URLs can carry the shop address; never keys (those go in headers/body).
    ConnectionCheck::fail(format!(
        "Could not reach {channel}. Check your internet connection and the address, then try again. ({})",
        e.without_url()
    ))
}

impl Clients {
    pub fn new() -> Self {
        let http = reqwest::Client::builder()
            .user_agent(USER_AGENT)
            .timeout(Duration::from_secs(45))
            .build()
            .expect("HTTP client builds with static settings");
        Clients {
            http,
            flipkart_base: "https://api.flipkart.net".into(),
            shopify_base: None,
        }
    }

    /// Point at a mock server (tests).
    pub fn with_test_base(mut self, base: &str) -> Self {
        let b = base.trim_end_matches('/').to_string();
        self.flipkart_base = b.clone();
        self.shopify_base = Some(b);
        self
    }

    // -------------------------------------------------------------- Flipkart

    /// Self-access application: app id + secret → access token (client credentials).
    pub async fn flipkart_test(
        &self,
        app_id: &SecretString,
        app_secret: &SecretString,
    ) -> ConnectionCheck {
        tracing::info!("testing Flipkart connection");
        let url = format!(
            "{}/oauth-service/oauth/token?grant_type=client_credentials&scope=Seller_Api",
            self.flipkart_base
        );
        let resp = match self
            .http
            .get(url)
            .basic_auth(app_id.expose_secret(), Some(app_secret.expose_secret()))
            .send()
            .await
        {
            Ok(r) => r,
            Err(e) => return net_error("Flipkart", e),
        };
        let status = resp.status().as_u16();
        tracing::info!("Flipkart token request: HTTP {status}");
        let body: Value = resp.json().await.unwrap_or(Value::Null);
        match status {
            200 => match body.get("access_token").and_then(Value::as_str) {
                Some(t) => {
                    register_secret(t);
                    let days = body.get("expires_in").and_then(Value::as_u64).map(|s| s / 86_400);
                    ConnectionCheck::ok(
                        "Connected. Flipkart accepted your application ID and secret.",
                        days.map(|d| vec![format!("Flipkart's access token is valid for about {d} days; the app gets a new one when needed.")])
                            .unwrap_or_default(),
                    )
                }
                None => ConnectionCheck::fail("Flipkart answered, but without an access token. Try again in a few minutes."),
            },
            400 | 401 | 403 => ConnectionCheck::fail(
                "Flipkart did not accept the application ID or secret. In Seller Hub → Manage Profile → \
                 Developer Access, check the application's status: if it says Pending, Flipkart hasn't \
                 approved it yet and the keys won't work until it does (wait, or raise a ticket under \
                 API GA). If it's approved, copy both again, making sure you use a self-access application.",
            ),
            429 => ConnectionCheck::fail("Flipkart is limiting how fast we can ask. Wait a minute and try again."),
            s => ConnectionCheck::fail(format!("Flipkart returned an error (HTTP {s}). Try again later.")),
        }
    }

    // -------------------------------------------------------------- Shopify

    fn shop_base(&self, shop_domain: &str) -> String {
        self.shopify_base
            .clone()
            .unwrap_or_else(|| format!("https://{shop_domain}"))
    }

    /// Dev Dashboard app installed on the seller's store: client id + secret → 24-hour token
    /// (client credentials grant), then read the shop's name.
    pub async fn shopify_test(
        &self,
        shop_domain: &str,
        client_id: &SecretString,
        client_secret: &SecretString,
    ) -> ConnectionCheck {
        tracing::info!("testing Shopify connection");
        let base = self.shop_base(shop_domain);
        let form = [
            ("grant_type", "client_credentials"),
            ("client_id", client_id.expose_secret()),
            ("client_secret", client_secret.expose_secret()),
        ];
        let resp = match self
            .http
            .post(format!("{base}/admin/oauth/access_token"))
            .form(&form)
            .send()
            .await
        {
            Ok(r) => r,
            Err(e) => return net_error("your Shopify store", e),
        };
        let status = resp.status().as_u16();
        tracing::info!("Shopify token request: HTTP {status}");
        let body: Value = resp.json().await.unwrap_or(Value::Null);
        let token = match (status, body.get("access_token").and_then(Value::as_str)) {
            (200, Some(t)) => {
                register_secret(t);
                SecretString::from(t.to_string())
            }
            (404, _) => {
                return ConnectionCheck::fail(format!(
                    "No Shopify store answered at {shop_domain}. Check the myshopify.com address \
                     (Shopify admin → Settings → Domains)."
                ))
            }
            (400 | 401 | 403, _) => {
                return ConnectionCheck::fail(
                    "Shopify did not accept the client ID or secret. Check that you copied both from the \
                     Dev Dashboard → your app → Settings, that the app has a released version, and that it \
                     is installed on this store.",
                )
            }
            (s, _) => return ConnectionCheck::fail(format!("Shopify returned an error (HTTP {s}). Try again later.")),
        };
        let q = serde_json::json!({ "query": "{ shop { name currencyCode } }" });
        let resp = match self
            .http
            .post(format!(
                "{base}/admin/api/{SHOPIFY_API_VERSION}/graphql.json"
            ))
            .header("X-Shopify-Access-Token", token.expose_secret())
            .json(&q)
            .send()
            .await
        {
            Ok(r) => r,
            Err(e) => return net_error("your Shopify store", e),
        };
        let status = resp.status().as_u16();
        tracing::info!("Shopify shop query: HTTP {status}");
        let body: Value = resp.json().await.unwrap_or(Value::Null);
        match body.pointer("/data/shop/name").and_then(Value::as_str) {
            Some(name) if status == 200 => {
                let mut details = vec!["The access token lasts 24 hours and is kept in memory only.".to_string()];
                if let Some(cur) = body.pointer("/data/shop/currencyCode").and_then(Value::as_str) {
                    if cur != "INR" {
                        details.push(format!("This store's currency is {cur}, not INR. Amounts will be imported as they are."));
                    }
                }
                ConnectionCheck::ok(format!("Connected to the Shopify store “{name}”."), details)
            }
            _ => ConnectionCheck::fail(
                "Shopify gave a token but refused to read the store. Check the app's scopes in the Dev \
                 Dashboard (read_orders, read_products, read_inventory) and release a new version.",
            ),
        }
    }

    // -------------------------------------------------------------- WooCommerce

    /// REST API key (ck_/cs_) over HTTPS: read one order.
    pub async fn woocommerce_test(
        &self,
        site_url: &str,
        key: &SecretString,
        secret: &SecretString,
    ) -> ConnectionCheck {
        tracing::info!("testing WooCommerce connection");
        if !site_url.starts_with("https://") && self.shopify_base.is_none() {
            return ConnectionCheck::fail(
                "The shop address must start with https:// so your keys are not sent in the clear.",
            );
        }
        let url = format!(
            "{}/wp-json/wc/v3/orders?per_page=1",
            site_url.trim_end_matches('/')
        );
        let resp = match self
            .http
            .get(url)
            .basic_auth(key.expose_secret(), Some(secret.expose_secret()))
            .send()
            .await
        {
            Ok(r) => r,
            Err(e) => return net_error("your shop", e),
        };
        let status = resp.status().as_u16();
        tracing::info!("WooCommerce orders query: HTTP {status}");
        let body: Value = resp.json().await.unwrap_or(Value::Null);
        match status {
            200 if body.is_array() => ConnectionCheck::ok(
                "Connected. Your WooCommerce shop accepted the key and allowed reading orders.",
                vec![],
            ),
            200 => ConnectionCheck::fail(
                "The address answered, but not like a WooCommerce shop. Check the address, and that \
                 WordPress → Settings → Permalinks is not set to “Plain”.",
            ),
            401 | 403 => ConnectionCheck::fail(
                "Your shop did not accept the consumer key or secret, or the key doesn't have Read \
                 permission. Check them under WooCommerce → Settings → Advanced → REST API.",
            ),
            404 => ConnectionCheck::fail(
                "The WooCommerce API wasn't found at this address. Check the shop address, that \
                 WooCommerce is active, and that WordPress → Settings → Permalinks is not “Plain”.",
            ),
            s => ConnectionCheck::fail(format!("Your shop returned an error (HTTP {s}). Try again later.")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use wiremock::matchers::{header, method, path, query_param};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    fn s(v: &str) -> SecretString {
        SecretString::from(v.to_string())
    }

    #[tokio::test]
    async fn flipkart_ok_and_bad_keys() {
        let server = MockServer::start().await;
        // basic auth of "app-1:secret-1"
        Mock::given(method("GET"))
            .and(path("/oauth-service/oauth/token"))
            .and(query_param("grant_type", "client_credentials"))
            .and(header("authorization", "Basic YXBwLTE6c2VjcmV0LTE="))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "access_token": "dummy-flipkart-token-123", "token_type": "bearer", "expires_in": 5_184_000
            })))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/oauth-service/oauth/token"))
            .respond_with(ResponseTemplate::new(401))
            .mount(&server)
            .await;
        let c = Clients::new().with_test_base(&server.uri());
        let ok = c.flipkart_test(&s("app-1"), &s("secret-1")).await;
        assert!(ok.ok, "{ok:?}");
        assert!(ok.details[0].contains("60 days"));
        let bad = c.flipkart_test(&s("app-1"), &s("wrong")).await;
        assert!(!bad.ok && bad.headline.contains("Developer Access"));
    }

    #[tokio::test]
    async fn shopify_token_then_shop() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/admin/oauth/access_token"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "access_token": "dummy-shopify-token-123", "scope": "read_orders", "expires_in": 86399
            })))
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .and(path(format!(
                "/admin/api/{SHOPIFY_API_VERSION}/graphql.json"
            )))
            .and(header("x-shopify-access-token", "dummy-shopify-token-123"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "data": {"shop": {"name": "Test Store", "currencyCode": "INR"}}
            })))
            .mount(&server)
            .await;
        let c = Clients::new().with_test_base(&server.uri());
        let r = c
            .shopify_test("test.myshopify.com", &s("cid"), &s("csecret"))
            .await;
        assert!(r.ok, "{r:?}");
        assert!(r.headline.contains("Test Store"));
    }

    #[tokio::test]
    async fn shopify_bad_client() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/admin/oauth/access_token"))
            .respond_with(
                ResponseTemplate::new(400)
                    .set_body_json(serde_json::json!({"error": "invalid_client"})),
            )
            .mount(&server)
            .await;
        let c = Clients::new().with_test_base(&server.uri());
        let r = c
            .shopify_test("test.myshopify.com", &s("cid"), &s("bad"))
            .await;
        assert!(!r.ok && r.headline.contains("installed on this store"));
    }

    #[tokio::test]
    async fn woocommerce_cases() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/good/wp-json/wc/v3/orders"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!([])))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/badkey/wp-json/wc/v3/orders"))
            .respond_with(ResponseTemplate::new(401))
            .mount(&server)
            .await;
        let c = Clients::new().with_test_base(&server.uri());
        let base = server.uri();
        assert!(
            c.woocommerce_test(&format!("{base}/good"), &s("ck_x"), &s("cs_y"))
                .await
                .ok
        );
        let r = c
            .woocommerce_test(&format!("{base}/badkey"), &s("ck_x"), &s("cs_y"))
            .await;
        assert!(r.headline.contains("Read"), "{r:?}");
        let r = c
            .woocommerce_test(&format!("{base}/missing"), &s("ck_x"), &s("cs_y"))
            .await;
        assert!(r.headline.contains("Permalinks"), "{r:?}");
        let plain = Clients::new()
            .woocommerce_test("http://shop.example.in", &s("ck_x"), &s("cs_y"))
            .await;
        assert!(!plain.ok && plain.headline.contains("https://"));
    }
}
