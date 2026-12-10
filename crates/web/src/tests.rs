use std::sync::Arc;

use axum::body::{to_bytes, Body};
use axum::http::{header, Request, StatusCode};
use ecombites_oms_amazon::SpApiClient;
use ecombites_oms_app::{default_store_factory, App};
use ecombites_oms_core::crypto::KdfParams;
use ecombites_oms_core::twofa::code_for;
use ecombites_oms_core::workspace::testing::temp_dir;
use secrecy::SecretString;
use serde_json::{json, Value};
use tower::ServiceExt;

use super::*;

const PW: &str = "correct horse battery";

fn no_keyring() -> bool {
    false
}

fn assets() -> Assets {
    Arc::new(|p: &str| {
        (p == "index.html").then(|| (b"<html>ok</html>".to_vec(), "text/html".into()))
    })
}

/// An app with two-step login on; returns the app and the authenticator key.
fn app_with_2fa() -> (Arc<App>, String) {
    let app = App::with_parts(
        &temp_dir("web"),
        SpApiClient::new(),
        default_store_factory(),
        no_keyring,
        KdfParams::TEST,
    );
    app.create(SecretString::from(PW.to_string())).unwrap();
    let setup = app.begin_two_factor().unwrap();
    let now = chrono::Utc::now().timestamp();
    app.confirm_two_factor(&code_for(&setup.secret, now - 30).unwrap())
        .unwrap();
    (Arc::new(app), setup.secret)
}

async fn send(r: &Router, req: Request<Body>) -> (StatusCode, Option<String>, Value) {
    let res = r.clone().oneshot(req).await.unwrap();
    let status = res.status();
    let cookie = res
        .headers()
        .get(header::SET_COOKIE)
        .map(|v| v.to_str().unwrap().split(';').next().unwrap().to_string());
    let body = to_bytes(res.into_body(), 1 << 20).await.unwrap();
    (
        status,
        cookie,
        serde_json::from_slice(&body).unwrap_or(Value::Null),
    )
}

fn post(path: &str, body: Value, cookie: Option<&str>) -> Request<Body> {
    let mut b = Request::post(path)
        .header(header::CONTENT_TYPE, "application/json")
        .header("x-ecombites", "1");
    if let Some(c) = cookie {
        b = b.header(header::COOKIE, c);
    }
    b.body(Body::from(body.to_string())).unwrap()
}

#[tokio::test]
async fn login_then_call_commands() {
    let (app, secret) = app_with_2fa();
    let r = router(Server::new(app.clone(), assets(), "0.2.0".into()));
    let now = chrono::Utc::now().timestamp();

    // Screens are served, with the security headers.
    let res = r
        .clone()
        .oneshot(Request::get("/").body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    assert!(res.headers()[header::CONTENT_SECURITY_POLICY]
        .to_str()
        .unwrap()
        .contains("frame-ancestors 'none'"));

    // Nothing without a login.
    let (st, _, _) = send(&r, post("/api/call/list_profiles", json!({}), None)).await;
    assert_eq!(st, StatusCode::UNAUTHORIZED);

    // Password alone is not enough; the right pair logs in.
    let (st, _, msg) = send(
        &r,
        post(
            "/api/login",
            json!({"password": PW, "code": "000000"}),
            None,
        ),
    )
    .await;
    assert_eq!(st, StatusCode::UNAUTHORIZED, "{msg}");
    let code = code_for(&secret, now).unwrap();
    let (st, cookie, _) = send(
        &r,
        post("/api/login", json!({"password": PW, "code": code}), None),
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    let cookie = cookie.unwrap();

    // Commands work, with camelCase arguments like the desktop.
    let (st, _, v) = send(
        &r,
        post("/api/call/list_profiles", json!({}), Some(&cookie)),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!(v, json!([]));
    let (st, _, v) = send(
        &r,
        post(
            "/api/call/picklists",
            json!({"includeClosed": true}),
            Some(&cookie),
        ),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{v}");
    let (_, _, v) = send(&r, post("/api/call/app_version", json!({}), Some(&cookie))).await;
    assert_eq!(v, json!("0.2.0"));
    let (_, _, v) = send(
        &r,
        post(
            "/api/call/open_help",
            json!({"topic": "ecombites.site"}),
            Some(&cookie),
        ),
    )
    .await;
    assert_eq!(v, json!("https://apps.ecombites.com/"));

    // Desktop-only actions are refused.
    let (st, _, v) = send(
        &r,
        post(
            "/api/call/disable_two_factor",
            json!({"code": "1"}),
            Some(&cookie),
        ),
    )
    .await;
    assert_eq!(st, StatusCode::BAD_REQUEST);
    assert!(v.as_str().unwrap().contains("main computer"));

    // Without the custom header (e.g. a form on another site): refused.
    let req = Request::post("/api/call/list_profiles")
        .header(header::COOKIE, &cookie)
        .body(Body::empty())
        .unwrap();
    assert_eq!(send(&r, req).await.0, StatusCode::FORBIDDEN);

    // Locking on the main computer ends the browser login.
    app.lock().await;
    let (st, _, v) = send(
        &r,
        post("/api/call/list_profiles", json!({}), Some(&cookie)),
    )
    .await;
    assert_eq!(st, StatusCode::UNAUTHORIZED);
    assert!(v.as_str().unwrap().contains("locked"));

    // Logging in again opens it for the browser; logout ends it.
    let code = code_for(&secret, now + 30).unwrap();
    let (st, cookie, _) = send(
        &r,
        post("/api/login", json!({"password": PW, "code": code}), None),
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    let cookie = cookie.unwrap();
    send(&r, post("/api/logout", json!({}), Some(&cookie))).await;
    let (st, _, _) = send(
        &r,
        post("/api/call/list_profiles", json!({}), Some(&cookie)),
    )
    .await;
    assert_eq!(st, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn wrong_logins_are_slowed_down() {
    let (app, _) = app_with_2fa();
    let r = router(Server::new(app, assets(), "0.2.0".into()));
    for _ in 0..FREE_TRIES {
        let (st, _, _) = send(
            &r,
            post(
                "/api/login",
                json!({"password": "nope nope", "code": "1"}),
                None,
            ),
        )
        .await;
        assert_eq!(st, StatusCode::UNAUTHORIZED);
    }
    let (st, _, v) = send(
        &r,
        post("/api/login", json!({"password": PW, "code": "1"}), None),
    )
    .await;
    assert_eq!(st, StatusCode::TOO_MANY_REQUESTS);
    assert!(v.as_str().unwrap().contains("Too many"));
}
