//! WooCommerce sync with the seller's own REST API key: read orders, set stock quantities.
//! Endpoints and fields follow the official WooCommerce REST API v3 docs
//! (woocommerce.github.io/woocommerce-rest-api-docs): `GET /orders` with `modified_after`,
//! `GET /products?sku=`, `PUT /products/<id>` and `PUT /products/<parent>/variations/<id>`
//! with `manage_stock` + `stock_quantity`.
//!
//! The docs don't say whether `products?sku=` also finds variations, so both answers are
//! handled: a match with a `parent_id` is updated through the variations endpoint.

use ecombites_oms_core::channels::Fulfilment;
use ecombites_oms_core::ledger::{NewLine, NewOrder, OrderStatus};
use ecombites_oms_core::Paise;
use secrecy::{ExposeSecret, SecretString};
use serde::Deserialize;
use serde_json::{json, Value};

use crate::Clients;

#[derive(Debug, thiserror::Error)]
pub enum WooError {
    #[error("The shop address must start with https:// so your keys are not sent in the clear.")]
    NotHttps,
    #[error("Could not reach your shop. Check your internet connection, then try again. ({0})")]
    Net(String),
    #[error("Your shop did not accept the API key, or the key doesn't allow this. Reading orders needs Read; updating stock needs Read/Write (WooCommerce → Settings → Advanced → REST API).")]
    Denied,
    #[error("Your shop returned an error (HTTP {0}). Try again later.")]
    Http(u16),
    #[error("Your shop sent something unexpected: {0}")]
    Bad(String),
}

#[derive(Debug, Clone, Deserialize, Default)]
#[serde(default)]
pub struct WooAddress {
    pub first_name: String,
    pub last_name: String,
    pub city: String,
    pub state: String,
    pub postcode: String,
    pub country: String,
}

#[derive(Debug, Clone, Deserialize, Default)]
#[serde(default)]
pub struct WooLine {
    pub id: i64,
    pub name: String,
    pub product_id: i64,
    pub variation_id: i64,
    pub quantity: i64,
    pub sku: Option<String>,
    /// After discounts, before tax.
    pub total: String,
    pub total_tax: String,
}

#[derive(Debug, Clone, Deserialize, Default)]
#[serde(default)]
pub struct WooOrder {
    pub id: i64,
    pub number: String,
    pub status: String,
    pub date_created: String,
    pub date_modified_gmt: String,
    pub shipping_total: String,
    pub shipping_tax: String,
    pub payment_method: String,
    pub billing: WooAddress,
    pub shipping: WooAddress,
    pub line_items: Vec<WooLine>,
}

/// Buyer details we keep for packing (filled only where still empty).
#[derive(Debug, Clone, PartialEq)]
pub struct WooContact {
    pub payment: Option<String>,
    pub buyer_name: Option<String>,
    pub city: Option<String>,
}

fn paise(s: &str) -> i64 {
    let t = s.trim();
    if t.is_empty() {
        return 0;
    }
    Paise::parse(t).map(|p| p.0).unwrap_or(0)
}

fn opt(s: &str) -> Option<String> {
    let t = s.trim();
    (!t.is_empty()).then(|| t.to_string())
}

impl WooOrder {
    /// Orders not paid yet ("pending" payment, "failed") are skipped: they don't need packing.
    pub fn to_new_order(&self) -> Option<(NewOrder, WooContact)> {
        let status = match self.status.as_str() {
            "processing" | "on-hold" => OrderStatus::Pending,
            "completed" => OrderStatus::Shipped,
            "cancelled" | "trash" => OrderStatus::Cancelled,
            "refunded" => OrderStatus::Returned,
            _ => return None,
        };
        if self.line_items.is_empty() || self.date_created.len() < 10 {
            return None;
        }
        let ship_paise = paise(&self.shipping_total) + paise(&self.shipping_tax);
        let lines = self
            .line_items
            .iter()
            .filter(|l| l.quantity > 0)
            .enumerate()
            .map(|(i, l)| {
                let sku = l.sku.as_deref().and_then(opt).unwrap_or_else(|| {
                    if l.variation_id > 0 {
                        format!("woo-{}-{}", l.product_id, l.variation_id)
                    } else {
                        format!("woo-{}", l.product_id)
                    }
                });
                NewLine {
                    line_ref: l.id.to_string(),
                    channel_sku: sku,
                    channel_item_id: Some(
                        if l.variation_id > 0 {
                            l.variation_id
                        } else {
                            l.product_id
                        }
                        .to_string(),
                    ),
                    title: opt(&l.name),
                    qty: l.quantity,
                    item_price_paise: paise(&l.total) + paise(&l.total_tax),
                    shipping_paise: if i == 0 { ship_paise } else { 0 },
                    discount_paise: 0,
                }
            })
            .collect::<Vec<_>>();
        if lines.is_empty() {
            return None;
        }
        let addr =
            if self.shipping.city.trim().is_empty() && self.shipping.postcode.trim().is_empty() {
                &self.billing
            } else {
                &self.shipping
            };
        let name = format!("{} {}", addr.first_name.trim(), addr.last_name.trim());
        let order = NewOrder {
            channel_order_id: opt(&self.number).unwrap_or_else(|| self.id.to_string()),
            order_date: self.date_created[..10].to_string(),
            status,
            fulfilment: Some(Fulfilment::Seller),
            warehouse_code: None,
            ship_to_state: opt(&addr.state),
            ship_to_pincode: opt(&addr.postcode),
            buyer_gstin: None,
            invoice_no: None,
            lines,
        };
        let contact = WooContact {
            payment: Some(
                if self.payment_method == "cod" {
                    "cod"
                } else {
                    "prepaid"
                }
                .to_string(),
            ),
            buyer_name: opt(&name),
            city: opt(&addr.city),
        };
        Some((order, contact))
    }
}

impl Clients {
    fn woo_url(&self, site: &str, path: &str) -> Result<String, WooError> {
        // Tests point every shop at the mock server.
        let base = match &self.shopify_base {
            Some(test) => test.as_str(),
            None if site.starts_with("https://") => site,
            None => return Err(WooError::NotHttps),
        };
        Ok(format!(
            "{}/wp-json/wc/v3{path}",
            base.trim_end_matches('/')
        ))
    }

    async fn woo_send(
        &self,
        req: reqwest::RequestBuilder,
        key: &SecretString,
        secret: &SecretString,
    ) -> Result<(Value, Option<u32>), WooError> {
        let resp = req
            .basic_auth(key.expose_secret(), Some(secret.expose_secret()))
            .send()
            .await
            .map_err(|e| WooError::Net(e.without_url().to_string()))?;
        let status = resp.status().as_u16();
        let pages = resp
            .headers()
            .get("x-wp-totalpages")
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.parse().ok());
        match status {
            200..=299 => {}
            401 | 403 => return Err(WooError::Denied),
            s => return Err(WooError::Http(s)),
        }
        let body = resp
            .json::<Value>()
            .await
            .map_err(|e| WooError::Bad(e.without_url().to_string()))?;
        Ok((body, pages))
    }

    /// Orders changed after `modified_after` (ISO 8601, GMT), oldest first, all pages (capped).
    pub async fn woocommerce_orders(
        &self,
        site: &str,
        key: &SecretString,
        secret: &SecretString,
        modified_after: Option<&str>,
    ) -> Result<Vec<WooOrder>, WooError> {
        tracing::info!("reading WooCommerce orders");
        let mut out = Vec::new();
        let mut page = 1u32;
        loop {
            let mut url = self.woo_url(site, "/orders")?;
            url.push_str(&format!("?per_page=50&page={page}&orderby=date&order=asc"));
            if let Some(after) = modified_after {
                url.push_str("&dates_are_gmt=true&modified_after=");
                url.push_str(&url_encode(after));
            }
            let (body, pages) = self.woo_send(self.http.get(url), key, secret).await?;
            let batch: Vec<WooOrder> =
                serde_json::from_value(body).map_err(|e| WooError::Bad(e.to_string()))?;
            let n = batch.len();
            out.extend(batch);
            let last = pages.map_or(n < 50, |p| page >= p);
            // A safety cap: 100 pages = 5,000 orders per run; the next run continues.
            if last || page >= 100 {
                break;
            }
            page += 1;
        }
        tracing::info!("WooCommerce returned {} order(s)", out.len());
        Ok(out)
    }

    /// Set the stock of the product or variation with this SKU. Ok(false) if no such SKU.
    pub async fn woocommerce_set_stock(
        &self,
        site: &str,
        key: &SecretString,
        secret: &SecretString,
        sku: &str,
        qty: i64,
    ) -> Result<bool, WooError> {
        let mut find = self.woo_url(site, "/products")?;
        find.push_str("?sku=");
        find.push_str(&url_encode(sku));
        let (body, _) = self.woo_send(self.http.get(find), key, secret).await?;
        let hits = body.as_array().cloned().unwrap_or_default();
        let Some(hit) = hits
            .iter()
            .find(|p| p["sku"].as_str() == Some(sku))
            .or(hits.first())
        else {
            return Ok(false);
        };
        let id = hit["id"]
            .as_i64()
            .ok_or_else(|| WooError::Bad("product without id".into()))?;
        let parent = hit["parent_id"].as_i64().unwrap_or(0);
        if hit["type"].as_str() == Some("variable") {
            return Err(WooError::Bad(format!(
                "SKU {sku} belongs to a product with variations; give each variation its own SKU and link those."
            )));
        }
        let path = if parent > 0 {
            format!("/products/{parent}/variations/{id}")
        } else {
            format!("/products/{id}")
        };
        let url = self.woo_url(site, &path)?;
        let body = json!({ "manage_stock": true, "stock_quantity": qty.max(0) });
        self.woo_send(self.http.put(url).json(&body), key, secret)
            .await?;
        Ok(true)
    }
}

fn url_encode(s: &str) -> String {
    s.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                (b as char).to_string()
            }
            _ => format!("%{b:02X}"),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use wiremock::matchers::{body_json, method, path, query_param};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    fn s(v: &str) -> SecretString {
        SecretString::from(v.to_string())
    }

    fn sample(status: &str) -> Value {
        json!({
            "id": 727, "number": "727", "status": status, "date_created": "2026-12-05T10:15:00",
            "date_modified_gmt": "2026-12-05T04:45:00", "shipping_total": "50.00", "shipping_tax": "0.00",
            "payment_method": "cod",
            "billing": {"first_name": "Test", "last_name": "Buyer", "city": "Pune", "state": "MH", "postcode": "411001", "country": "IN"},
            "shipping": {"first_name": "", "last_name": "", "city": "", "state": "", "postcode": "", "country": ""},
            "line_items": [
                {"id": 315, "name": "Kurta - L", "product_id": 93, "variation_id": 101, "quantity": 2, "sku": "KURTA-L", "total": "1500.00", "total_tax": "75.00"},
                {"id": 316, "name": "Gift wrap", "product_id": 94, "variation_id": 0, "quantity": 1, "sku": "", "total": "20.00", "total_tax": "0.00"}
            ]
        })
    }

    #[test]
    fn maps_orders() {
        let o: WooOrder = serde_json::from_value(sample("processing")).unwrap();
        let (n, c) = o.to_new_order().unwrap();
        assert_eq!(
            (n.channel_order_id.as_str(), n.order_date.as_str()),
            ("727", "2026-12-05")
        );
        assert_eq!(n.status, OrderStatus::Pending);
        assert_eq!(n.lines[0].item_price_paise, 157_500);
        assert_eq!(n.lines[0].shipping_paise, 5_000);
        assert_eq!(n.lines[1].channel_sku, "woo-94");
        assert_eq!(
            n.ship_to_pincode.as_deref(),
            Some("411001"),
            "billing used when shipping is empty"
        );
        assert_eq!(
            c,
            WooContact {
                payment: Some("cod".into()),
                buyer_name: Some("Test Buyer".into()),
                city: Some("Pune".into())
            }
        );
        for (st, want) in [
            ("completed", Some(OrderStatus::Shipped)),
            ("cancelled", Some(OrderStatus::Cancelled)),
            ("pending", None),
            ("failed", None),
        ] {
            let o: WooOrder = serde_json::from_value(sample(st)).unwrap();
            assert_eq!(o.to_new_order().map(|x| x.0.status), want, "{st}");
        }
    }

    #[tokio::test]
    async fn reads_pages_and_sets_stock() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/wp-json/wc/v3/orders"))
            .and(query_param("page", "1"))
            .respond_with(
                ResponseTemplate::new(200)
                    .insert_header("X-WP-TotalPages", "2")
                    .set_body_json(json!([sample("processing")])),
            )
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/wp-json/wc/v3/orders"))
            .and(query_param("page", "2"))
            .respond_with(
                ResponseTemplate::new(200)
                    .insert_header("X-WP-TotalPages", "2")
                    .set_body_json(json!([sample("completed")])),
            )
            .mount(&server)
            .await;
        // Simple product by SKU; a variation by SKU.
        Mock::given(method("GET"))
            .and(path("/wp-json/wc/v3/products"))
            .and(query_param("sku", "MUG"))
            .respond_with(
                ResponseTemplate::new(200).set_body_json(
                    json!([{"id": 11, "sku": "MUG", "parent_id": 0, "type": "simple"}]),
                ),
            )
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/wp-json/wc/v3/products"))
            .and(query_param("sku", "KURTA L"))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_json(json!([{"id": 101, "sku": "KURTA L", "parent_id": 93}])),
            )
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/wp-json/wc/v3/products"))
            .and(query_param("sku", "NONE"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!([])))
            .mount(&server)
            .await;
        Mock::given(method("PUT"))
            .and(path("/wp-json/wc/v3/products/11"))
            .and(body_json(
                json!({"manage_stock": true, "stock_quantity": 7}),
            ))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({"id": 11})))
            .expect(1)
            .mount(&server)
            .await;
        Mock::given(method("PUT"))
            .and(path("/wp-json/wc/v3/products/93/variations/101"))
            .and(body_json(
                json!({"manage_stock": true, "stock_quantity": 0}),
            ))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({"id": 101})))
            .expect(1)
            .mount(&server)
            .await;

        let c = Clients::new().with_test_base(&server.uri());
        let site = server.uri();
        let orders = c
            .woocommerce_orders(&site, &s("ck_a"), &s("cs_b"), Some("2026-12-01T00:00:00"))
            .await
            .unwrap();
        assert_eq!(orders.len(), 2);
        assert!(c
            .woocommerce_set_stock(&site, &s("ck_a"), &s("cs_b"), "MUG", 7)
            .await
            .unwrap());
        assert!(c
            .woocommerce_set_stock(&site, &s("ck_a"), &s("cs_b"), "KURTA L", -3)
            .await
            .unwrap());
        assert!(!c
            .woocommerce_set_stock(&site, &s("ck_a"), &s("cs_b"), "NONE", 1)
            .await
            .unwrap());

        let denied = MockServer::start().await;
        Mock::given(method("GET"))
            .respond_with(ResponseTemplate::new(401))
            .mount(&denied)
            .await;
        let c = Clients::new().with_test_base(&denied.uri());
        assert!(matches!(
            c.woocommerce_orders(&denied.uri(), &s("k"), &s("s"), None)
                .await,
            Err(WooError::Denied)
        ));
        assert!(matches!(
            Clients::new()
                .woocommerce_orders("http://x.in", &s("k"), &s("s"), None)
                .await,
            Err(WooError::NotHttps)
        ));
    }
}
