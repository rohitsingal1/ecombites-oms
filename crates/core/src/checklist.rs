//! "Before the money check can work": what the seller still has to set up, in order, with
//! counts. Computed from the data, never stored.

use rusqlite::Connection;
use serde::Serialize;

use crate::channels::ApiSupport;
use crate::profiles;

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Item {
    pub id: &'static str,
    pub done: bool,
    /// How many things are still missing (0 when done).
    pub count: i64,
    pub text: String,
}

fn count(conn: &Connection, sql: &str) -> rusqlite::Result<i64> {
    conn.query_row(sql, [], |r| r.get(0))
}

pub fn compute(conn: &Connection) -> Result<Vec<Item>, profiles::ProfileError> {
    let accounts = profiles::list(conn)?;
    let mut out = Vec::new();
    let item = |id, n: i64, todo: String, done: &str| Item {
        id,
        done: n == 0,
        count: n,
        text: if n == 0 { done.to_string() } else { todo },
    };

    out.push(Item {
        id: "accounts",
        done: !accounts.is_empty(),
        count: if accounts.is_empty() { 1 } else { 0 },
        text: if accounts.is_empty() {
            "Add your first channel account (Amazon, Flipkart, Meesho, your website...).".into()
        } else {
            format!("{} channel account(s) added.", accounts.len())
        },
    });

    let api: Vec<_> = accounts
        .iter()
        .filter(|a| a.spec().is_some_and(|s| s.api == ApiSupport::Api))
        .collect();
    let no_keys: Vec<&str> = api
        .iter()
        .filter(|a| !a.has_required_credentials())
        .map(|a| a.name.as_str())
        .collect();
    out.push(item(
        "keys",
        no_keys.len() as i64,
        format!(
            "Enter your own API keys for: {}. The setup guide shows each step.",
            no_keys.join(", ")
        ),
        "API keys entered for every connected channel.",
    ));
    let failing: Vec<&str> = api
        .iter()
        .filter(|a| a.has_required_credentials() && a.last_test_ok != Some(true))
        .map(|a| a.name.as_str())
        .collect();
    out.push(item(
        "tested",
        failing.len() as i64,
        format!(
            "Test the connection (or fix the keys) for: {}.",
            failing.join(", ")
        ),
        "Every connection tested and working.",
    ));

    // Only sellers who ship some orders themselves need a warehouse and stock counts.
    if accounts
        .iter()
        .any(|a| a.fulfilment == crate::channels::Fulfilment::Seller)
    {
        let warehouses = count(conn, "SELECT count(*) FROM warehouses WHERE kind = 'own'")?;
        out.push(item(
            "warehouse",
            i64::from(warehouses == 0),
            "Add the warehouse (or room) you pack orders from.".into(),
            "Warehouse added.",
        ));
        let uncounted = count(
            conn,
            "SELECT count(*) FROM products p WHERE p.active = 1 AND p.is_combo = 0
               AND NOT EXISTS (SELECT 1 FROM stock_moves m WHERE m.product_id = p.id)",
        )?;
        out.push(item(
            "stock",
            uncounted,
            format!("Count the stock of {uncounted} product(s) (Inventory → C), so channels show the right quantity."),
            "Stock counted for every product.",
        ));
    }

    let unmapped = count(
        conn,
        "SELECT count(*) FROM listings WHERE product_id IS NULL AND ignored = 0",
    )?;
    out.push(item(
        "listings",
        unmapped,
        format!("Link {unmapped} channel listing(s) to your own SKUs, or mark them as not managed here."),
        "Every channel listing is linked to one of your SKUs.",
    ));

    let no_cat = count(
        conn,
        "SELECT count(*) FROM products WHERE active = 1 AND category_id IS NULL",
    )?;
    out.push(item(
        "categories",
        no_cat,
        format!("Give {no_cat} product(s) a category, so the right commission rate applies."),
        "Every product has a category.",
    ));

    let no_size = count(
        conn,
        "SELECT count(*) FROM products WHERE active = 1 AND is_combo = 0 AND weight_g IS NULL
            AND (length_mm IS NULL OR width_mm IS NULL OR height_mm IS NULL)",
    )?;
    out.push(item(
        "weights",
        no_size,
        format!("Enter the packed weight or box size of {no_size} product(s), to check weight and shipping fees."),
        "Every product has a weight or box size.",
    ));

    let no_gst = count(
        conn,
        "SELECT count(*) FROM products WHERE active = 1 AND tax_group_id IS NULL",
    )?;
    out.push(item(
        "gst",
        no_gst,
        format!("Choose the GST rate group for {no_gst} product(s)."),
        "Every product has a GST rate group.",
    ));

    // Storefronts in use, by category, with no commission rule (category or default).
    let no_rate = count(
        conn,
        "SELECT count(*) FROM (SELECT DISTINCT p.marketplace_id, pr.category_id
            FROM listings l JOIN profiles p ON p.id = l.profile_id JOIN products pr ON pr.id = l.product_id
            WHERE pr.category_id IS NOT NULL) used
         WHERE NOT EXISTS (SELECT 1 FROM commission_rules r WHERE r.marketplace_id = used.marketplace_id
            AND (r.category_id = used.category_id OR r.category_id IS NULL))",
    )?;
    out.push(item(
        "commission",
        no_rate,
        format!("Enter commission rates for {no_rate} category/channel pair(s) you sell in."),
        "Commission rates entered for every category you sell in.",
    ));

    let no_ship = count(
        conn,
        "SELECT count(DISTINCT p.marketplace_id) FROM profiles p
         WHERE EXISTS (SELECT 1 FROM listings l WHERE l.profile_id = p.id)
           AND NOT EXISTS (SELECT 1 FROM shipping_rules r WHERE r.marketplace_id = p.marketplace_id)",
    )?;
    out.push(item(
        "shipping",
        no_ship,
        format!("Enter the weight/shipping fee table for {no_ship} channel(s) you sell on."),
        "Shipping fee tables entered for every channel you sell on.",
    ));
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::{self, ProductInput};
    use crate::channels::Fulfilment;
    use crate::credentials::CredentialKind;
    use crate::profiles::ProfileInput;
    use crate::workspace::testing::new_workspace;

    fn get<'a>(items: &'a [Item], id: &str) -> &'a Item {
        items.iter().find(|i| i.id == id).unwrap()
    }

    #[test]
    fn walks_the_seller_through_setup() {
        let ws = new_workspace("check");
        let c = &ws.conn;
        let items = compute(c).unwrap();
        assert!(!get(&items, "accounts").done);
        assert!(get(&items, "keys").done, "nothing to enter yet");

        let fk = profiles::save(
            c,
            None,
            &ProfileInput::new("My Flipkart", "flipkart.in", Fulfilment::Seller),
        )
        .unwrap();
        profiles::save(
            c,
            None,
            &ProfileInput::new("Meesho", "meesho.in", Fulfilment::Seller),
        )
        .unwrap();
        let items = compute(c).unwrap();
        assert!(get(&items, "accounts").done);
        let keys = get(&items, "keys");
        assert_eq!(keys.count, 1, "Meesho has no API, only Flipkart needs keys");
        assert!(keys.text.contains("My Flipkart"));

        for k in [
            CredentialKind::FlipkartAppId,
            CredentialKind::FlipkartAppSecret,
        ] {
            profiles::set_hint(c, &fk, k, "••••").unwrap();
        }
        let items = compute(c).unwrap();
        assert!(get(&items, "keys").done);
        assert_eq!(get(&items, "tested").count, 1);
        profiles::record_test(c, &fk, true, "ok").unwrap();

        catalog::upsert_listing(c, &fk, "A-1", None, None).unwrap();
        assert_eq!(get(&compute(c).unwrap(), "listings").count, 1);
        let cat = catalog::add_category(c, "Tees").unwrap();
        catalog::save_product(
            c,
            None,
            &ProductInput {
                sku: "A-1".into(),
                category_id: Some(cat.id),
                ..Default::default()
            },
        )
        .unwrap();
        let items = compute(c).unwrap();
        assert!(get(&items, "listings").done && get(&items, "tested").done);
        assert_eq!(get(&items, "weights").count, 1);
        assert_eq!(get(&items, "gst").count, 1);
        assert_eq!(get(&items, "commission").count, 1);
        assert_eq!(get(&items, "shipping").count, 1);
    }
}
