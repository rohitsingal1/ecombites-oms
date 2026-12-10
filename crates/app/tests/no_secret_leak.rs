//! End-to-end secret-leak test. Runs the whole credential flow (set password, save keys, test
//! connection, lock) with every log line captured, and fails if any dummy secret appears in the
//! logs or in plain text anywhere in the data folder.
//!
//! This is its own test binary on purpose: it installs a *global* logger at TRACE level, so no
//! log line can be skipped (a thread-local logger can miss lines whose "is anyone listening?"
//! answer was cached by other tests running in parallel).

use std::io::Write;
use std::path::Path;
use std::sync::{Arc, Mutex};

use ecombites_oms_amazon::SpApiClient;
use ecombites_oms_app::{default_store_factory, App};
use ecombites_oms_core::channels::Fulfilment;
use ecombites_oms_core::credentials::CredentialKind;
use ecombites_oms_core::crypto::KdfParams;
use ecombites_oms_core::logging::RedactingMakeWriter;
use ecombites_oms_core::profiles::ProfileInput;
use ecombites_oms_core::workspace::testing::temp_dir;
use secrecy::SecretString;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

// Dummy credentials only. Never put real seller credentials in tests.
const CLIENT_ID: &str = "amzn1.application-oa2-client.DUMMYclientIDdummy";
const CLIENT_SECRET: &str = "amzn1.oa2-cs.v1.DUMMYsecretDUMMYsecret";
const REFRESH: &str = "Atzr|IwEBIDUMMYrefreshDUMMYrefresh";
const ACCESS: &str = "Atza|DUMMYaccessDUMMYaccess";
const APP_PASSWORD: &str = "dummy-app-password-1";
const FK_ID: &str = "DUMMYflipkartAppId42";
const FK_SECRET: &str = "DUMMYflipkartSecret42";
const FK_TOKEN: &str = "DUMMYflipkartAccessToken42";
const SHOP_ID: &str = "DUMMYshopifyClientId42";
const SHOP_SECRET: &str = "DUMMYshopifyClientSecret42";
const SHOP_TOKEN: &str = "DUMMYshopifyAccessToken42";

#[derive(Clone, Default)]
struct Capture(Arc<Mutex<Vec<u8>>>);

impl Write for Capture {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(b);
        Ok(b.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

fn secret(s: &str) -> SecretString {
    SecretString::from(s.to_string())
}

async fn mock_amazon(server: &MockServer) {
    Mock::given(method("POST"))
        .and(path("/auth/o2/token"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "access_token": ACCESS, "token_type": "bearer", "expires_in": 3600
        })))
        .mount(server)
        .await;
    Mock::given(method("GET"))
        .and(path("/sellers/v1/marketplaceParticipations"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(serde_json::json!({"payload": [{
                "marketplace": {"id": "A21TJRUUN4KGV", "name": "Amazon.in", "countryCode": "IN"},
                "participation": {"isParticipating": true, "hasSuspendedListings": false}
            }]})),
        )
        .mount(server)
        .await;
    Mock::given(method("GET"))
        .and(path("/reports/2021-06-30/reports"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({"reports": []})))
        .mount(server)
        .await;
    Mock::given(method("GET"))
        .and(path("/oauth-service/oauth/token"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "access_token": FK_TOKEN, "expires_in": 5184000
        })))
        .mount(server)
        .await;
    Mock::given(method("POST"))
        .and(path("/admin/oauth/access_token"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "access_token": SHOP_TOKEN, "expires_in": 86399
        })))
        .mount(server)
        .await;
    Mock::given(method("POST"))
        .and(path(format!(
            "/admin/api/{}/graphql.json",
            ecombites_oms_channels::SHOPIFY_API_VERSION
        )))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "data": {"shop": {"name": "Dummy Store", "currencyCode": "INR"}}
        })))
        .mount(server)
        .await;
}

const ALL_SECRETS: [&str; 13] = [
    CLIENT_ID,
    CLIENT_SECRET,
    REFRESH,
    ACCESS,
    APP_PASSWORD,
    "DUMMYsecret",
    "DUMMYrefresh",
    FK_ID,
    FK_SECRET,
    FK_TOKEN,
    SHOP_ID,
    SHOP_SECRET,
    SHOP_TOKEN,
];

fn assert_no_plain_secret_on_disk(dir: &Path) {
    let mut todo = vec![dir.to_path_buf()];
    while let Some(d) = todo.pop() {
        for e in std::fs::read_dir(&d).unwrap() {
            let p = e.unwrap().path();
            if p.is_dir() {
                todo.push(p);
                continue;
            }
            let bytes = std::fs::read(&p).unwrap();
            for s in ALL_SECRETS {
                assert!(
                    !bytes.windows(s.len()).any(|w| w == s.as_bytes()),
                    "{s:?} found in plain text in {}",
                    p.display()
                );
            }
        }
    }
}

#[tokio::test]
async fn no_secret_in_logs_or_data_folder() {
    let cap = Capture::default();
    let c2 = cap.clone();
    tracing_subscriber::fmt()
        .with_writer(RedactingMakeWriter(move || c2.clone()))
        .with_ansi(false)
        .with_max_level(tracing::Level::TRACE)
        .init();

    let server = MockServer::start().await;
    mock_amazon(&server).await;
    let dir = temp_dir("leak");
    let api = SpApiClient::new()
        .with_endpoints(&format!("{}/auth/o2/token", server.uri()), &server.uri());
    let app = App::with_parts(
        &dir,
        api,
        default_store_factory(),
        || false,
        KdfParams::TEST,
    )
    .with_channel_clients(ecombites_oms_channels::Clients::new().with_test_base(&server.uri()));

    app.create(secret(APP_PASSWORD)).unwrap();
    let p = app
        .save_profile(
            None,
            &ProfileInput::new("Main", "amazon.in", Fulfilment::Channel),
        )
        .unwrap();
    for (k, v) in [
        (CredentialKind::LwaClientId, CLIENT_ID),
        (CredentialKind::LwaClientSecret, CLIENT_SECRET),
        (CredentialKind::RefreshToken, REFRESH),
    ] {
        app.set_credential(&p.id, k, secret(v)).await.unwrap();
    }
    let outcome = app.test_connection(&p.id).await.unwrap();
    assert!(outcome.ok, "{outcome:?}");

    let fk = app
        .save_profile(
            None,
            &ProfileInput::new("FK", "flipkart.in", Fulfilment::Seller),
        )
        .unwrap();
    app.set_credential(&fk.id, CredentialKind::FlipkartAppId, secret(FK_ID))
        .await
        .unwrap();
    app.set_credential(&fk.id, CredentialKind::FlipkartAppSecret, secret(FK_SECRET))
        .await
        .unwrap();
    assert!(app.test_connection(&fk.id).await.unwrap().ok);

    let mut shop = ProfileInput::new("Shop", "shopify", Fulfilment::Seller);
    shop.settings
        .insert("shop_domain".into(), "dummy-store".into());
    let shop = app.save_profile(None, &shop).unwrap();
    app.set_credential(&shop.id, CredentialKind::ShopifyClientId, secret(SHOP_ID))
        .await
        .unwrap();
    app.set_credential(
        &shop.id,
        CredentialKind::ShopifyClientSecret,
        secret(SHOP_SECRET),
    )
    .await
    .unwrap();
    let r = app.test_connection(&shop.id).await.unwrap();
    assert!(r.ok, "{r:?}");

    // Simulate careless logging of values that hold secrets.
    tracing::info!("careless: {CLIENT_ID} {CLIENT_SECRET} {REFRESH} {ACCESS}");
    tracing::info!("careless: {FK_ID} {FK_SECRET} {FK_TOKEN} {SHOP_ID} {SHOP_SECRET} {SHOP_TOKEN}");
    tracing::debug!("careless debug of a secret: {:?}", secret(CLIENT_SECRET));
    app.lock().await;

    let logs = String::from_utf8(cap.0.lock().unwrap().clone()).unwrap();
    // Prove the capture saw lines from every layer, so a pass means something.
    for expected in [
        "testing connection",
        "requesting a new LWA access token",
        "getMarketplaceParticipations: HTTP 200",
        "Flipkart token request: HTTP 200",
        "Shopify shop query: HTTP 200",
        "careless:",
    ] {
        assert!(
            logs.contains(expected),
            "expected log line {expected:?} missing; captured:\n{logs}"
        );
    }
    for s in ALL_SECRETS {
        assert!(!logs.contains(s), "secret {s:?} leaked into logs:\n{logs}");
    }
    assert_no_plain_secret_on_disk(&dir);
}
