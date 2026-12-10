use std::sync::Arc;

use ecombites_oms_core::workspace::testing::temp_dir;
use ecombites_oms_vault::MemoryStore;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

use ecombites_oms_core::channels::Fulfilment;

use super::*;

// Dummy credentials only. Never put real seller credentials in tests.
const CLIENT_ID: &str = "amzn1.application-oa2-client.DUMMYclientIDdummy";
const CLIENT_SECRET: &str = "amzn1.oa2-cs.v1.DUMMYsecretDUMMYsecret";
const REFRESH: &str = "Atzr|IwEBIDUMMYrefreshDUMMYrefresh";

fn secret(s: &str) -> SecretString {
    SecretString::from(s.to_string())
}

fn no_keyring() -> bool {
    false
}

fn app_with_vault(api: SpApiClient) -> (App, PathBuf) {
    let dir = temp_dir("app");
    let app = App::with_parts(
        &dir,
        api,
        default_store_factory(),
        no_keyring,
        KdfParams::TEST,
    );
    (app, dir)
}

fn india(name: &str) -> ProfileInput {
    ProfileInput::new(name, "amazon.in", Fulfilment::Channel)
}

async fn fill_creds(app: &App, id: &str) {
    for (k, v) in [
        (CredentialKind::LwaClientId, CLIENT_ID),
        (CredentialKind::LwaClientSecret, CLIENT_SECRET),
        (CredentialKind::RefreshToken, REFRESH),
    ] {
        app.set_credential(id, k, secret(v)).await.unwrap();
    }
}

async fn mock_amazon(server: &MockServer, token_status: u16) {
    let token = if token_status == 200 {
        ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "access_token": "Atza|DUMMYaccessDUMMYaccess", "token_type": "bearer", "expires_in": 3600
        }))
    } else {
        ResponseTemplate::new(token_status)
            .set_body_json(serde_json::json!({"error": "invalid_grant"}))
    };
    Mock::given(method("POST"))
        .and(path("/auth/o2/token"))
        .respond_with(token)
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
}

fn mock_api(server: &MockServer) -> SpApiClient {
    SpApiClient::new().with_endpoints(&format!("{}/auth/o2/token", server.uri()), &server.uri())
}

#[tokio::test]
async fn first_run_lock_unlock_and_wrong_password() {
    let (app, _) = app_with_vault(SpApiClient::new());
    let s = app.status();
    assert!(!s.set_up && !s.unlocked);
    assert!(app.list_profiles().is_err(), "locked app must refuse");

    assert!(app.create(secret("short")).is_err());
    let s = app.create(secret("password-1")).unwrap();
    assert!(s.set_up && s.unlocked);
    assert_eq!(
        s.secret_store.as_deref(),
        Some("the encrypted credential vault in the data folder")
    );

    app.lock().await;
    assert!(!app.status().unlocked);
    let e = app.unlock(secret("wrong-password")).unwrap_err();
    assert_eq!(e.0, "That password is not correct.");
    app.unlock(secret("password-1")).unwrap();

    app.change_password(secret("password-1"), secret("password-2"))
        .unwrap();
    app.lock().await;
    assert!(app.unlock(secret("password-1")).is_err());
    app.unlock(secret("password-2")).unwrap();
}

#[tokio::test]
async fn credentials_masked_persisted_and_replaced() {
    let (app, _) = app_with_vault(SpApiClient::new());
    app.create(secret("password-1")).unwrap();
    let p = app.save_profile(None, &india("Main")).unwrap();
    assert!(!p.has_required_credentials());

    let saved = app
        .set_credential(
            &p.id,
            CredentialKind::RefreshToken,
            secret(&format!("  {REFRESH}\n")),
        )
        .await
        .unwrap();
    assert_eq!(saved.hint, "••••resh");
    assert!(saved.warning.is_none());
    let w = app
        .set_credential(
            &p.id,
            CredentialKind::LwaClientId,
            secret("not-a-client-id-value"),
        )
        .await
        .unwrap();
    assert!(w.warning.is_some());
    assert!(app
        .set_credential(&p.id, CredentialKind::LwaClientSecret, secret("  "))
        .await
        .is_err());

    fill_creds(&app, &p.id).await;
    app.lock().await;
    app.unlock(secret("password-1")).unwrap();
    let p = app.get_profile(&p.id).unwrap();
    assert!(p.has_required_credentials());
    // The profile carries hints only; serialised, it must not contain any secret.
    let json = serde_json::to_string(&p).unwrap();
    for s in [CLIENT_ID, CLIENT_SECRET, REFRESH] {
        assert!(!json.contains(s));
    }

    app.clear_credential(&p.id, CredentialKind::RefreshToken)
        .await
        .unwrap();
    assert!(!app.get_profile(&p.id).unwrap().has_required_credentials());

    app.delete_profile(&p.id).await.unwrap();
    assert!(app.list_profiles().unwrap().is_empty());
}

#[tokio::test]
async fn test_connection_reports_in_plain_language() {
    let server = MockServer::start().await;
    mock_amazon(&server, 200).await;
    let (app, _) = app_with_vault(mock_api(&server));
    app.create(secret("password-1")).unwrap();
    let p = app.save_profile(None, &india("Main")).unwrap();

    let missing = app.test_connection(&p.id).await.unwrap();
    assert!(!missing.ok);
    assert!(missing.headline.contains("Enter the LWA client ID"));

    fill_creds(&app, &p.id).await;
    let ok = app.test_connection(&p.id).await.unwrap();
    assert!(ok.ok, "{ok:?}");
    assert!(ok.headline.contains("Amazon.in"));
    assert!(ok
        .details
        .iter()
        .any(|d| d.contains("can read the GST tax reports")));
    assert_eq!(app.get_profile(&p.id).unwrap().last_test_ok, Some(true));
}

#[tokio::test]
async fn test_connection_bad_token() {
    let server = MockServer::start().await;
    mock_amazon(&server, 400).await;
    let (app, _) = app_with_vault(mock_api(&server));
    app.create(secret("password-1")).unwrap();
    let p = app.save_profile(None, &india("Main")).unwrap();
    fill_creds(&app, &p.id).await;
    let r = app.test_connection(&p.id).await.unwrap();
    assert!(!r.ok);
    assert!(r.headline.contains("refresh token"), "{}", r.headline);
}

#[tokio::test]
async fn shared_memory_store_survives_lock() {
    let mem = Arc::new(MemoryStore::default());
    let m2 = mem.clone();
    let dir = temp_dir("mem");
    let app = App::with_parts(
        &dir,
        SpApiClient::new(),
        Box::new(move |_| m2.clone() as Arc<dyn SecretStore>),
        || true,
        KdfParams::TEST,
    );
    app.create(secret("password-1")).unwrap();
    let p = app.save_profile(None, &india("Main")).unwrap();
    fill_creds(&app, &p.id).await;
    app.lock().await;
    app.unlock(secret("password-1")).unwrap();
    assert!(mem
        .get(&p.id, CredentialKind::RefreshToken)
        .unwrap()
        .is_some());
}

#[tokio::test]
async fn flipkart_account_uses_its_own_keys() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/oauth-service/oauth/token"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "access_token": "dummy-fk-access-token", "expires_in": 5184000
        })))
        .mount(&server)
        .await;
    let (app, _) = app_with_vault(SpApiClient::new());
    let app = app
        .with_channel_clients(ecombites_oms_channels::Clients::new().with_test_base(&server.uri()));
    app.create(secret("password-1")).unwrap();
    let p = app
        .save_profile(
            None,
            &ProfileInput::new("My Flipkart", "flipkart.in", Fulfilment::Seller),
        )
        .unwrap();
    assert_eq!(p.credentials.len(), 2);

    // Amazon keys don't belong on a Flipkart account.
    assert!(app
        .set_credential(&p.id, CredentialKind::RefreshToken, secret(REFRESH))
        .await
        .is_err());

    let missing = app.test_connection(&p.id).await.unwrap();
    assert!(!missing.ok);
    assert_eq!(
        missing.headline,
        "Enter the Application ID and Application secret first."
    );

    app.set_credential(
        &p.id,
        CredentialKind::FlipkartAppId,
        secret("dummy-flipkart-app-id"),
    )
    .await
    .unwrap();
    app.set_credential(
        &p.id,
        CredentialKind::FlipkartAppSecret,
        secret("dummy-flipkart-app-secret"),
    )
    .await
    .unwrap();
    let ok = app.test_connection(&p.id).await.unwrap();
    assert!(ok.ok, "{ok:?}");

    let items = app.checklist().unwrap();
    assert!(items.iter().find(|i| i.id == "tested").unwrap().done);
    assert!(app.list_channels().iter().any(|c| c.id == "meesho"));
}

// The end-to-end secret-leak test lives in tests/no_secret_leak.rs: it needs a process-wide
// logger, which can't be shared safely with the parallel tests in this file.

#[tokio::test]
async fn catalogue_and_rules_from_typed_forms() {
    use ecombites_oms_core::forms::{
        CommissionForm, ProductForm, ShippingForm, SlabForm, TaxGroupForm,
    };
    let (app, _) = app_with_vault(SpApiClient::new());
    assert!(app.catalog().is_err(), "locked");
    app.create(secret("password-1")).unwrap();

    let cat = app.add_category("Shirts").unwrap();
    let gst = app
        .add_tax_group(&TaxGroupForm {
            name: "Apparel".into(),
            hsn: "6205".into(),
            slabs: vec![
                SlabForm {
                    upto: "2500".into(),
                    rate: "5".into(),
                },
                SlabForm {
                    upto: "".into(),
                    rate: "18".into(),
                },
            ],
        })
        .unwrap();
    let p = app
        .save_product(
            None,
            &ProductForm {
                sku: "SH-01".into(),
                category_id: Some(cat.id.clone()),
                tax_group_id: Some(gst.id.clone()),
                mrp: "1,299".into(),
                weight_g: "350".into(),
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(p.mrp_paise, Some(129_900));
    let e = app
        .save_product(
            None,
            &ProductForm {
                sku: "X".into(),
                mrp: "12.345".into(),
                ..Default::default()
            },
        )
        .unwrap_err();
    assert!(e.0.starts_with("MRP"), "{}", e.0);

    app.add_commission_rule(&CommissionForm {
        marketplace_id: "flipkart.in".into(),
        category_id: Some(cat.id.clone()),
        commission: "11.5".into(),
        ..Default::default()
    })
    .unwrap();
    app.add_shipping_rule(&ShippingForm {
        marketplace_id: "flipkart.in".into(),
        base_fee: "45".into(),
        ..Default::default()
    })
    .unwrap();
    let r = app.rules("flipkart.in").unwrap();
    assert_eq!((r.commission.len(), r.shipping.len()), (1, 1));
    assert_eq!(r.commission[0].commission_bp, 1_150);
    app.delete_rule(&r.shipping[0].id).unwrap();
    assert!(app.rules("flipkart.in").unwrap().shipping.is_empty());
    assert!(app.rules("amazon.in").unwrap().commission.is_empty());

    assert!(app.add_warehouse("Godown", "07", "1100").is_err());
    app.add_warehouse("Godown", "07", "110001").unwrap();
    let data = app.catalog().unwrap();
    assert_eq!(
        (
            data.products.len(),
            data.tax_groups.len(),
            data.warehouses.len()
        ),
        (1, 1, 1)
    );
}

#[tokio::test]
async fn money_check_problems_and_claims() {
    use ecombites_oms_core::forms::{ClaimForm, ReconSettingsForm};
    use ecombites_oms_core::ledger::{self, NewLine, NewOrder, OrderStatus};
    use ecombites_oms_core::recon::{ClaimStatus, ProblemStatus};

    let (app, _) = app_with_vault(SpApiClient::new());
    app.create(secret("password-1")).unwrap();
    let p = app
        .save_profile(
            None,
            &ProfileInput::new("FK", "flipkart.in", Fulfilment::Seller),
        )
        .unwrap();
    // An old shipped order with no payment: a problem today.
    app.with_session(|s| {
        ledger::upsert_order(
            &s.ws.conn,
            &p.id,
            None,
            &NewOrder {
                channel_order_id: "OD-1".into(),
                order_date: "2025-01-10".into(),
                status: OrderStatus::Delivered,
                fulfilment: None,
                warehouse_code: None,
                ship_to_state: None,
                ship_to_pincode: None,
                buyer_gstin: None,
                invoice_no: None,
                lines: vec![NewLine {
                    line_ref: "1".into(),
                    channel_sku: "X".into(),
                    qty: 1,
                    item_price_paise: 59_900,
                    ..Default::default()
                }],
            },
        )
        .map_err(|e| AppError(e.to_string()))
    })
    .unwrap();

    let s = app.run_money_check().unwrap();
    assert_eq!((s.problems_open, s.open_amount_paise), (1, 59_900));
    let probs = app.problems(Some(ProblemStatus::Open)).unwrap();
    let ids = vec![probs[0].id.clone()];

    let claim = app.create_claim(&ids, None).unwrap();
    assert_eq!(claim.title, "Order not paid");
    let claim = app
        .update_claim(
            &claim.id,
            &ClaimForm {
                status: Some(ClaimStatus::Submitted),
                case_ref: "FK-123".into(),
                follow_up_on: "15-01-2027".into(),
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(
        (claim.case_ref.as_deref(), claim.follow_up_on.as_deref()),
        (Some("FK-123"), Some("2027-01-15"))
    );
    let claim = app
        .update_claim(
            &claim.id,
            &ClaimForm {
                follow_up_on: "".into(),
                case_ref: "FK-123".into(),
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(claim.follow_up_on, None, "blank clears the follow-up date");
    app.update_claim(
        &claim.id,
        &ClaimForm {
            status: Some(ClaimStatus::Paid),
            case_ref: "FK-123".into(),
            recovered: "599".into(),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(
        app.problems(Some(ProblemStatus::Resolved)).unwrap().len(),
        1
    );
    assert_eq!(app.claims().unwrap()[0].recovered_paise, 59_900);

    let e = app
        .save_recon_settings(&ReconSettingsForm {
            threshold: "x".into(),
            payment_wait_days: "30".into(),
            return_wait_days: "45".into(),
        })
        .unwrap_err();
    assert!(e.0.starts_with("Ignore differences"), "{}", e.0);
    app.save_recon_settings(&ReconSettingsForm {
        threshold: "10".into(),
        payment_wait_days: "20".into(),
        return_wait_days: "40".into(),
    })
    .unwrap();
    assert_eq!(app.recon_settings().unwrap().payment_wait_days, 20);
}

#[tokio::test]
async fn backup_and_restore_on_another_computer_and_after_forgotten_password() {
    let (app, dir) = app_with_vault(SpApiClient::new());
    app.create(secret("password-1")).unwrap();
    let p = app.save_profile(None, &india("Main")).unwrap();
    fill_creds(&app, &p.id).await;
    let file = dir.join("my.ecbackup");
    assert!(app.write_backup(&file, secret("short")).is_err());
    app.write_backup(&file, secret("backup-pass-1")).unwrap();
    let bytes = std::fs::read(&file).unwrap();
    for s in [
        CLIENT_ID,
        CLIENT_SECRET,
        REFRESH,
        "DUMMYsecret",
        "password-1",
    ] {
        assert!(
            !bytes.windows(s.len()).any(|w| w == s.as_bytes()),
            "{s} visible in the backup"
        );
    }
    assert_eq!(app.backup_info(&file).unwrap().version, 1);

    // "Another computer": an empty data folder.
    let (other, _) = app_with_vault(SpApiClient::new());
    assert!(other
        .restore_backup(&file, secret("wrong-pass"), secret("new-password"))
        .is_err());
    assert!(!other.status().set_up, "a failed restore changes nothing");
    let out = other
        .restore_backup(&file, secret("backup-pass-1"), secret("new-password"))
        .unwrap();
    assert!(out.status.unlocked && out.previous_folder.is_none());
    assert_eq!((out.accounts, out.keys_not_restored), (1, 0));
    let q = other.get_profile(&p.id).unwrap();
    assert!(q.has_required_credentials());
    let got = other
        .with_session(|s| Ok(s.secrets.get(&p.id, CredentialKind::RefreshToken)?))
        .unwrap();
    assert_eq!(
        got.unwrap().expose_secret(),
        REFRESH,
        "keys are in the new computer's store"
    );
    other.lock().await;
    other.unlock(secret("new-password")).unwrap();

    // Forgot the app password on the first computer: restore over it; old data kept aside.
    app.lock().await;
    let out = app
        .restore_backup(&file, secret("backup-pass-1"), secret("another-password"))
        .unwrap();
    let aside = out.previous_folder.expect("old folder kept");
    assert!(std::path::Path::new(&aside).join("header.json").is_file());
    app.lock().await;
    assert!(app.unlock(secret("password-1")).is_err());
    app.unlock(secret("another-password")).unwrap();
    assert_eq!(app.list_profiles().unwrap().len(), 1);
}

#[tokio::test]
async fn orders_stock_and_returns_from_typed_forms() {
    use ecombites_oms_core::channels::Fulfilment;
    use ecombites_oms_core::forms::{
        ManualLineForm, ManualOrderForm, ManualReturnForm, ProductForm, PurchaseForm,
        PurchaseLineForm, ReceiveForm, StockCountForm, StockRuleForm,
    };
    use ecombites_oms_core::orders::{OrderFilter, Stage};

    let (app, _) = app_with_vault(SpApiClient::new());
    assert!(app.dashboard().is_err(), "locked");
    app.create(secret("password-1")).unwrap();
    app.add_warehouse("Main", "29", "560001").unwrap();
    let wh = app.catalog().unwrap().warehouses[0].id.clone();
    let site = app
        .save_profile(
            None,
            &ProfileInput {
                sync_inventory: true,
                ..ProfileInput::new("My website", "woocommerce", Fulfilment::Seller)
            },
        )
        .unwrap();
    let p = app
        .save_product(
            None,
            &ProductForm {
                sku: "KURTA-L".into(),
                title: "Kurta".into(),
                ..Default::default()
            },
        )
        .unwrap();

    let e = app
        .count_stock(&StockCountForm {
            product_id: p.id.clone(),
            warehouse_id: wh.clone(),
            counted: "lots".into(),
            date: "2026-12-01".into(),
            note: "".into(),
        })
        .unwrap_err();
    assert!(e.0.contains("Counted"));
    app.count_stock(&StockCountForm {
        product_id: p.id.clone(),
        warehouse_id: wh.clone(),
        counted: "4".into(),
        date: "01-12-2026".into(),
        note: "".into(),
    })
    .unwrap();
    app.add_purchase(&PurchaseForm {
        vendor: "Weaver".into(),
        bill_date: "02-12-2026".into(),
        warehouse_id: wh.clone(),
        lines: vec![PurchaseLineForm {
            product_id: p.id.clone(),
            qty: "6".into(),
            unit_cost: "250".into(),
        }],
        ..Default::default()
    })
    .unwrap();
    app.set_stock_rule(
        &p.id,
        &StockRuleForm {
            buffer: "1".into(),
            low_at: "3".into(),
            sync_mode: "full".into(),
        },
    )
    .unwrap();

    let o = app
        .create_manual_order(&ManualOrderForm {
            profile_id: site.id.clone(),
            order_date: "05-12-2026".into(),
            payment: "prepaid".into(),
            lines: vec![ManualLineForm {
                product_id: p.id.clone(),
                qty: "2".into(),
                unit_price: "799".into(),
            }],
            ..Default::default()
        })
        .unwrap();
    assert_eq!((o.stage, o.total_paise), (Stage::New, 159_800));
    let s = &app.stock(None).unwrap()[0];
    assert_eq!((s.good, s.blocked, s.available), (10, 2, 7));
    let plan = app.push_plan().unwrap();
    assert_eq!((plan.len(), plan[0].qty, plan[0].changed), (1, 7, true));
    assert_eq!(
        app.mark_stock_updated(&[plan[0].listing_id.clone()])
            .unwrap(),
        1
    );
    assert!(!app.push_plan().unwrap()[0].changed);

    let pl = app
        .create_picklist(std::slice::from_ref(&o.id), None)
        .unwrap();
    assert_eq!(pl.items[0].qty, 2);
    app.pack_order(&o.id, &[]).unwrap();
    let o = app
        .set_shipment(&o.id, "India Post", "EM123456789IN")
        .unwrap();
    assert_eq!(o.stage, Stage::Ready);
    assert_eq!(app.scan("EM123456789IN").unwrap().orders.len(), 1);
    assert_eq!(
        app.dispatch_orders(std::slice::from_ref(&o.id), None)
            .unwrap(),
        1
    );
    assert_eq!(app.stock(None).unwrap()[0].good, 8);
    assert!(
        !app.push_plan().unwrap()[0].changed,
        "dispatch moves blocked units to sold: available is unchanged"
    );
    assert_eq!(
        app.orders(&OrderFilter {
            stage: Some(Stage::Dispatched),
            ..Default::default()
        })
        .unwrap()
        .len(),
        1
    );

    let r = app
        .create_manual_return(&ManualReturnForm {
            order_id: o.id.clone(),
            order_line_id: o.items[0].line_id.clone(),
            qty: "1".into(),
            kind: "customer".into(),
            initiated_on: "06-12-2026".into(),
            ..Default::default()
        })
        .unwrap();
    let got = app
        .receive_return(
            &r.id,
            &ReceiveForm {
                good: "0".into(),
                bad: "1".into(),
                received_on: "07-12-2026".into(),
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(got.action, "damaged");
    let s = &app.stock(None).unwrap()[0];
    assert_eq!((s.good, s.bad), (8, 1));
    app.write_off_bad(&p.id, &wh, "1", "torn seam").unwrap();
    let led = app
        .stock_ledger(&p.id, None, "01-12-2026", "31-12-2026")
        .unwrap();
    assert_eq!(
        (led.opening_good, led.closing_good, led.closing_bad),
        (0, 8, 0)
    );

    let d = app.dashboard().unwrap();
    assert_eq!(d.returns.damaged_open, 1);
    assert_eq!(d.week[0].orders, 1);
}

#[tokio::test]
async fn woocommerce_sync_reads_orders_and_sends_stock() {
    use ecombites_oms_core::forms::{ProductForm, StockCountForm};
    use ecombites_oms_core::orders::{OrderFilter, Stage};
    use wiremock::matchers::body_json;

    let server = MockServer::start().await;
    let order = |id: i64, status: &str, modified: &str| {
        serde_json::json!({
            "id": id, "number": id.to_string(), "status": status,
            "date_created": "2026-12-05T10:00:00", "date_modified_gmt": modified,
            "shipping_total": "0.00", "payment_method": "cod",
            "billing": {"first_name": "Test", "last_name": "Buyer", "city": "Pune", "state": "MH", "postcode": "411001", "country": "IN"},
            "line_items": [{"id": id * 10, "name": "Kurta", "product_id": 7, "quantity": 2, "sku": "KURTA-L", "total": "1000.00", "total_tax": "50.00"}]
        })
    };
    Mock::given(method("GET"))
        .and(path("/wp-json/wc/v3/orders"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!([
            order(101, "processing", "2026-12-05T10:05:00"),
            order(102, "pending", "2026-12-05T11:00:00"),
        ])))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/wp-json/wc/v3/products"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!([
            {"id": 7, "sku": "KURTA-L", "parent_id": 0, "type": "simple"}
        ])))
        .mount(&server)
        .await;
    Mock::given(method("PUT"))
        .and(path("/wp-json/wc/v3/products/7"))
        .and(body_json(
            serde_json::json!({"manage_stock": true, "stock_quantity": 3}),
        ))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({"id": 7})))
        .expect(1)
        .mount(&server)
        .await;

    let (app, _) = app_with_vault(SpApiClient::new());
    let app = app
        .with_channel_clients(ecombites_oms_channels::Clients::new().with_test_base(&server.uri()));
    app.create(secret("password-1")).unwrap();
    app.add_warehouse("Main", "29", "560001").unwrap();
    let wh = app.catalog().unwrap().warehouses[0].id.clone();
    let mut input = ProfileInput {
        sync_inventory: true,
        ..ProfileInput::new("My website", "woocommerce", Fulfilment::Seller)
    };
    input
        .settings
        .insert("site_url".into(), "https://shop.example.test".into());
    let site = app.save_profile(None, &input).unwrap();

    // Keys missing: a plain message, no network call.
    let e = app.sync_account(&site.id).await.unwrap_err();
    assert!(e.0.contains("first"), "{e:?}");
    app.set_credential(&site.id, CredentialKind::WooConsumerKey, secret("ck_dummy"))
        .await
        .unwrap();
    app.set_credential(
        &site.id,
        CredentialKind::WooConsumerSecret,
        secret("cs_dummy"),
    )
    .await
    .unwrap();

    let p = app
        .save_product(
            None,
            &ProductForm {
                sku: "KURTA-L".into(),
                title: "Kurta".into(),
                ..Default::default()
            },
        )
        .unwrap();
    app.count_stock(&StockCountForm {
        product_id: p.id.clone(),
        warehouse_id: wh,
        counted: "5".into(),
        date: "01-12-2026".into(),
        note: "".into(),
    })
    .unwrap();

    let r = app.sync_account(&site.id).await.unwrap();
    assert_eq!(
        (
            r.orders_read,
            r.orders_saved,
            r.orders_skipped,
            r.stock_sent,
            r.stock_failed
        ),
        (2, 1, 1, 1, 0),
        "{r:?}"
    );
    let list = app.orders(&OrderFilter::default()).unwrap();
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].stage, Stage::New);
    assert_eq!(list[0].buyer_name.as_deref(), Some("Test Buyer"));
    // 5 counted − 2 blocked by the new order = 3 sent to the shop.
    assert_eq!(app.stock(None).unwrap()[0].available, 3);

    let states = app.sync_states().unwrap();
    let orders_state = states.iter().find(|s| s.feed == "orders").unwrap();
    assert_eq!(orders_state.cursor.as_deref(), Some("2026-12-05T11:00:00"));

    // Second run: same orders again (idempotent), nothing new to send.
    let r = app.sync_account(&site.id).await.unwrap();
    assert_eq!((r.orders_saved, r.stock_sent), (1, 0));
    assert_eq!(app.orders(&OrderFilter::default()).unwrap().len(), 1);
}

/// A WooCommerce account with keys, one product with 5 counted, against `server`.
async fn woo_shop(server: &MockServer) -> (App, String, String, String) {
    use ecombites_oms_core::forms::{ProductForm, StockCountForm};
    let (app, _) = app_with_vault(SpApiClient::new());
    let app = app
        .with_channel_clients(ecombites_oms_channels::Clients::new().with_test_base(&server.uri()));
    app.create(secret("password-1")).unwrap();
    app.add_warehouse("Main", "29", "560001").unwrap();
    let wh = app.catalog().unwrap().warehouses[0].id.clone();
    let mut input = ProfileInput {
        sync_inventory: true,
        ..ProfileInput::new("My website", "woocommerce", Fulfilment::Seller)
    };
    input
        .settings
        .insert("site_url".into(), "https://shop.example.test".into());
    let site = app.save_profile(None, &input).unwrap();
    app.set_credential(&site.id, CredentialKind::WooConsumerKey, secret("ck_dummy"))
        .await
        .unwrap();
    app.set_credential(
        &site.id,
        CredentialKind::WooConsumerSecret,
        secret("cs_dummy"),
    )
    .await
    .unwrap();
    let p = app
        .save_product(
            None,
            &ProductForm {
                sku: "KURTA-L".into(),
                title: "Kurta".into(),
                ..Default::default()
            },
        )
        .unwrap();
    app.count_stock(&StockCountForm {
        product_id: p.id.clone(),
        warehouse_id: wh.clone(),
        counted: "5".into(),
        date: "01-12-2026".into(),
        note: "".into(),
    })
    .unwrap();
    (app, site.id, p.id, wh)
}

#[tokio::test]
async fn automatic_sync_runs_on_its_own_and_sends_stock_changes_quickly() {
    use ecombites_oms_core::autosync::{AutoSettings, Every};
    use ecombites_oms_core::forms::StockCountForm;
    use wiremock::matchers::body_json;

    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/wp-json/wc/v3/orders"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!([{
            "id": 101, "number": "101", "status": "processing",
            "date_created": "2026-12-05T10:00:00", "date_modified_gmt": "2026-12-05T10:05:00",
            "shipping_total": "0.00", "payment_method": "cod",
            "billing": {"first_name": "Test", "last_name": "Buyer", "city": "Pune", "state": "MH", "postcode": "411001", "country": "IN"},
            "line_items": [{"id": 1010, "name": "Kurta", "product_id": 7, "quantity": 2, "sku": "KURTA-L", "total": "1000.00", "total_tax": "50.00"}]
        }])))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/wp-json/wc/v3/products"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!([
            {"id": 7, "sku": "KURTA-L", "parent_id": 0, "type": "simple"}
        ])))
        .mount(&server)
        .await;
    for qty in [3, 6] {
        Mock::given(method("PUT"))
            .and(path("/wp-json/wc/v3/products/7"))
            .and(body_json(
                serde_json::json!({"manage_stock": true, "stock_quantity": qty}),
            ))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({"id": 7})))
            .expect(1)
            .mount(&server)
            .await;
    }
    let (app, site, product, wh) = woo_shop(&server).await;

    // First tick: the new account syncs straight away (orders in, 5 − 2 = 3 sent).
    let t = 1_000_000;
    assert_eq!(app.auto_sync_tick(t).await, 1);
    assert_eq!(app.orders(&Default::default()).unwrap().len(), 1);
    let st = app.auto_sync_status(t).unwrap();
    assert_eq!(
        (st.accounts, st.problem.clone(), st.last_ok_ago_secs),
        (1, None, Some(0))
    );
    // An order came in, so Auto checks again in 2 minutes.
    assert_eq!(st.next_in_secs, Some(120));
    assert_eq!(app.auto_sync_tick(t + 5).await, 0);

    // Stock changes: sent about 20 seconds later, on its own (8 counted − 2 = 6).
    app.count_stock(&StockCountForm {
        product_id: product,
        warehouse_id: wh,
        counted: "8".into(),
        date: "02-12-2026".into(),
        note: "".into(),
    })
    .unwrap();
    assert_eq!(
        app.auto_sync_tick(t + 10).await,
        0,
        "waits for more changes"
    );
    assert_eq!(app.auto_sync_tick(t + 31).await, 1, "then sends");
    assert_eq!(app.auto_sync_tick(t + 36).await, 0, "nothing left to send");

    // Paused: nothing runs, even when due.
    app.pause_auto_sync(true, t + 40).unwrap();
    assert_eq!(app.auto_sync_tick(t + 200).await, 0);
    assert!(app.auto_sync_paused());
    app.pause_auto_sync(false, t + 205).unwrap();

    // Peak season: every minute (WooCommerce's floor); a new setting checks right away.
    let st = app
        .set_auto_sync(
            AutoSettings {
                every: Every::Auto,
                peak: true,
            },
            t + 210,
        )
        .unwrap();
    assert!(st.settings.peak);
    assert_eq!(app.auto_sync_tick(t + 210).await, 1);
    assert_eq!(
        app.auto_sync_status(t + 210).unwrap().next_in_secs,
        Some(60)
    );

    // The computer slept for an hour: everything checks as soon as it wakes.
    assert_eq!(app.auto_sync_tick(t + 3_810).await, 1);

    // Locked: nothing runs and the status can't be read; unlocking starts afresh.
    app.lock().await;
    assert_eq!(app.auto_sync_tick(t + 3_900).await, 0);
    assert!(app.auto_sync_status(t + 3_900).is_err());
    app.unlock(secret("password-1")).unwrap();
    assert_eq!(app.auto_sync_tick(t + 3_905).await, 1);
    let _ = site;
}

#[tokio::test]
async fn automatic_sync_stops_when_the_shop_refuses_the_keys() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/wp-json/wc/v3/orders"))
        .respond_with(ResponseTemplate::new(401))
        .expect(1)
        .mount(&server)
        .await;
    let (app, site, _, _) = woo_shop(&server).await;
    let t = 2_000_000;
    assert_eq!(app.auto_sync_tick(t).await, 1);
    // Marked broken (the top bar asks for new keys) and left alone until fixed.
    let p = app.get_profile(&site).unwrap();
    assert_eq!(
        p.status,
        ecombites_oms_core::profiles::AccountStatus::Broken
    );
    assert_eq!(app.auto_sync_tick(t + 4_000).await, 0);
    assert_eq!(app.auto_sync_status(t + 4_000).unwrap().accounts, 0);
    let n = app.notices("0.0.0").unwrap();
    assert!(
        n.iter().any(|n| n.text.contains("keys stopped working")),
        "{n:?}"
    );
}

#[tokio::test]
async fn update_check_counts_copy_and_shows_notice() {
    use wiremock::matchers::query_param;
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/check"))
        .and(query_param("v", "0.1.0"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({"apps": [
            {"id": "oms", "releases": [{"version": "0.2.0", "status": "beta", "files": [{"platform": "Linux", "file": "x"}]}]}
        ]})))
        .expect(1) // the second, non-forced call within a day doesn't go out
        .mount(&server)
        .await;
    let (app, _) = app_with_vault(SpApiClient::new());
    let app = app
        .with_channel_clients(ecombites_oms_channels::Clients::new().with_test_base(&server.uri()));
    app.create(secret("password-1")).unwrap();

    let s = app.check_for_update("0.1.0", false).await.unwrap();
    assert_eq!(s.latest.as_deref(), Some("0.2.0"));
    app.check_for_update("0.1.0", false).await.unwrap();
    let n = app.notices("0.1.0").unwrap();
    assert!(n.iter().any(|x| x.go == "update"), "{n:?}");

    // Switched off: nothing is sent, even on "Check now".
    app.set_update_check(false).unwrap();
    assert!(!app.check_for_update("0.1.0", true).await.unwrap().enabled);
}

#[test]
fn two_step_login_after_password() {
    use ecombites_oms_core::twofa::code_for;
    let (app, _dir) = app_with_vault(SpApiClient::new());
    app.create(secret("correct horse battery")).unwrap();
    assert!(!app.two_factor_status().unwrap().enabled);

    // Off: the password alone opens the app.
    pollster(app.lock());
    let st = app.unlock(secret("correct horse battery")).unwrap();
    assert!(st.unlocked && !st.needs_code);

    // Switch on with the first code from the "phone".
    let setup = app.begin_two_factor().unwrap();
    assert!(setup.qr_svg.starts_with("<?xml") || setup.qr_svg.contains("<svg"));
    let now = chrono::Utc::now().timestamp();
    let recovery = app
        .confirm_two_factor(&code_for(&setup.secret, now).unwrap())
        .unwrap();
    assert_eq!(recovery.len(), 8);

    // Now the password only gets as far as the code.
    pollster(app.lock());
    let st = app.unlock(secret("correct horse battery")).unwrap();
    assert!(!st.unlocked && st.needs_code);
    assert!(app.list_profiles().is_err());
    assert!(app.verify_code("12345x").is_err());
    let st = app
        .verify_code(&code_for(&setup.secret, now + 30).unwrap())
        .unwrap();
    assert!(st.unlocked && !st.needs_code);

    // Five wrong codes: back to the password.
    pollster(app.lock());
    app.unlock(secret("correct horse battery")).unwrap();
    for _ in 0..4 {
        assert!(app.verify_code("abcd-efgh").is_err());
    }
    let e = app.verify_code("abcd-efgh").unwrap_err();
    assert!(e.0.contains("password again"));
    assert!(!app.status().needs_code);

    // A recovery code works; switching off needs a code.
    app.unlock(secret("correct horse battery")).unwrap();
    app.verify_code(&recovery[0]).unwrap();
    assert!(app.disable_two_factor("000000x").is_err());
    let st = app.disable_two_factor(&recovery[1]).unwrap();
    assert!(!st.enabled);
}

/// Run a small future to completion without a runtime (lock() has no real awaits on I/O).
fn pollster<F: std::future::Future>(f: F) -> F::Output {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(f)
}

#[test]
fn browser_login_needs_password_and_code() {
    use ecombites_oms_core::twofa::code_for;
    let (app, _dir) = app_with_vault(SpApiClient::new());
    app.create(secret("correct horse battery")).unwrap();
    let pw = || secret("correct horse battery");

    // Not allowed without two-step login.
    let e = app.web_login(pw(), "123456").unwrap_err();
    assert!(e.0.contains("two-step"));

    let setup = app.begin_two_factor().unwrap();
    let now = chrono::Utc::now().timestamp();
    let recovery = app
        .confirm_two_factor(&code_for(&setup.secret, now).unwrap())
        .unwrap();

    // Open on the desktop: password and code still both checked.
    assert!(app
        .web_login(secret("wrong password"), &recovery[0])
        .is_err());
    assert!(app.web_login(pw(), "000000x").is_err());
    app.web_login(pw(), &recovery[0]).unwrap();
    assert!(app.is_open());

    // Locked: a browser login opens the data.
    pollster(app.lock());
    assert!(!app.is_open());
    app.web_login(pw(), &code_for(&setup.secret, now + 30).unwrap())
        .unwrap();
    assert!(app.is_open());
    assert!(app.list_profiles().is_ok());
}
