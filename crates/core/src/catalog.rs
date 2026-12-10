//! Your own catalogue (products, categories, GST groups, warehouses) and how each channel's
//! listings map onto it. Shared by every channel.

use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};

#[derive(Debug, thiserror::Error)]
pub enum CatalogError {
    #[error("{0}")]
    Invalid(String),
    #[error("\"{0}\" already exists.")]
    Duplicate(String),
    #[error("Not found.")]
    NotFound,
    #[error("database error: {0}")]
    Db(#[from] rusqlite::Error),
}

type Result<T> = std::result::Result<T, CatalogError>;

fn now() -> String {
    chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
}

fn new_id() -> String {
    uuid::Uuid::now_v7().to_string()
}

fn unique(e: rusqlite::Error, what: &str) -> CatalogError {
    match e {
        rusqlite::Error::SqliteFailure(f, _)
            if f.code == rusqlite::ErrorCode::ConstraintViolation =>
        {
            CatalogError::Duplicate(what.to_string())
        }
        e => CatalogError::Db(e),
    }
}

fn need_name(name: &str) -> Result<&str> {
    let n = name.trim();
    if n.is_empty() || n.chars().count() > 120 {
        return Err(CatalogError::Invalid(
            "Enter a name (up to 120 characters).".into(),
        ));
    }
    Ok(n)
}

// ------------------------------------------------------------------ categories

#[derive(Debug, Clone, Serialize)]
pub struct Category {
    pub id: String,
    pub name: String,
}

pub fn add_category(conn: &Connection, name: &str) -> Result<Category> {
    let name = need_name(name)?;
    let id = new_id();
    conn.execute(
        "INSERT INTO categories (id, name) VALUES (?1, ?2)",
        params![id, name],
    )
    .map_err(|e| unique(e, name))?;
    Ok(Category {
        id,
        name: name.into(),
    })
}

pub fn list_categories(conn: &Connection) -> Result<Vec<Category>> {
    let mut st = conn.prepare("SELECT id, name FROM categories ORDER BY name COLLATE NOCASE")?;
    let rows = st.query_map([], |r| {
        Ok(Category {
            id: r.get(0)?,
            name: r.get(1)?,
        })
    })?;
    Ok(rows.collect::<std::result::Result<_, _>>()?)
}

/// Delete a category. Its products keep working but lose the category (and its rates).
pub fn delete_category(conn: &Connection, id: &str) -> Result<()> {
    if conn.execute("DELETE FROM categories WHERE id = ?1", [id])? == 0 {
        return Err(CatalogError::NotFound);
    }
    Ok(())
}

// ------------------------------------------------------------------ GST

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct TaxSlab {
    /// Inclusive upper limit of the unit selling price; None = no limit.
    pub upto_paise: Option<i64>,
    pub rate_bp: u32,
}

#[derive(Debug, Clone, Serialize)]
pub struct TaxGroup {
    pub id: String,
    pub name: String,
    pub hsn: Option<String>,
    pub slabs: Vec<TaxSlab>,
}

/// Create a GST group, e.g. "Apparel": [up to ₹2,500 → 5%, above → 18%]. The seller enters
/// the rates; the app never assumes them, because they change.
pub fn add_tax_group(
    conn: &Connection,
    name: &str,
    hsn: Option<&str>,
    slabs: &[TaxSlab],
) -> Result<TaxGroup> {
    let name = need_name(name)?;
    let slabs = check_slabs(slabs)?;
    let id = new_id();
    let tx = conn.unchecked_transaction()?;
    tx.execute(
        "INSERT INTO tax_groups (id, name, hsn) VALUES (?1, ?2, ?3)",
        params![id, name, hsn.map(str::trim).filter(|s| !s.is_empty())],
    )
    .map_err(|e| unique(e, name))?;
    for s in &slabs {
        tx.execute(
            "INSERT INTO tax_slabs (tax_group_id, upto_paise, rate_bp) VALUES (?1, ?2, ?3)",
            params![id, s.upto_paise, s.rate_bp],
        )?;
    }
    tx.commit()?;
    Ok(TaxGroup {
        id,
        name: name.into(),
        hsn: hsn.map(str::to_string),
        slabs,
    })
}

fn check_slabs(slabs: &[TaxSlab]) -> Result<Vec<TaxSlab>> {
    let bad = |m: &str| Err(CatalogError::Invalid(m.into()));
    if slabs.is_empty() {
        return bad("Add at least one GST rate.");
    }
    let mut s = slabs.to_vec();
    s.sort_by_key(|x| x.upto_paise.unwrap_or(i64::MAX));
    if s.iter().any(|x| x.rate_bp > 10_000) {
        return bad("A GST rate can't be above 100%.");
    }
    if s.last().and_then(|x| x.upto_paise).is_some() {
        return bad("The last price slab must have no upper limit (\"and above\").");
    }
    if s.iter().filter(|x| x.upto_paise.is_none()).count() > 1
        || s.windows(2).any(|w| w[0].upto_paise == w[1].upto_paise)
    {
        return bad("Two GST slabs have the same price limit.");
    }
    Ok(s)
}

pub fn tax_group_slabs(conn: &Connection, id: &str) -> Result<Vec<TaxSlab>> {
    let mut st = conn.prepare(
        "SELECT upto_paise, rate_bp FROM tax_slabs WHERE tax_group_id = ?1
         ORDER BY upto_paise IS NULL, upto_paise",
    )?;
    let rows = st.query_map([id], |r| {
        Ok(TaxSlab {
            upto_paise: r.get(0)?,
            rate_bp: r.get(1)?,
        })
    })?;
    Ok(rows.collect::<std::result::Result<_, _>>()?)
}

pub fn list_tax_groups(conn: &Connection) -> Result<Vec<TaxGroup>> {
    let mut st =
        conn.prepare("SELECT id, name, hsn FROM tax_groups ORDER BY name COLLATE NOCASE")?;
    let rows: Vec<(String, String, Option<String>)> = st
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
        .collect::<std::result::Result<_, _>>()?;
    rows.into_iter()
        .map(|(id, name, hsn)| {
            Ok(TaxGroup {
                slabs: tax_group_slabs(conn, &id)?,
                id,
                name,
                hsn,
            })
        })
        .collect()
}

pub fn delete_tax_group(conn: &Connection, id: &str) -> Result<()> {
    if conn.execute("DELETE FROM tax_groups WHERE id = ?1", [id])? == 0 {
        return Err(CatalogError::NotFound);
    }
    Ok(())
}

/// GST rate for a unit price (incl. GST, as the buyer paid). Slabs are on the price
/// excluding GST in law; we test the taxable value at each slab's own rate.
pub fn gst_rate_bp(slabs: &[TaxSlab], unit_price_incl_paise: i64) -> Option<u32> {
    slabs.iter().find_map(|s| {
        let taxable = taxable_value(unit_price_incl_paise, s.rate_bp);
        match s.upto_paise {
            Some(lim) if taxable > lim => None,
            _ => Some(s.rate_bp),
        }
    })
}

/// Value excluding GST, rounded to the nearest paisa.
pub fn taxable_value(incl_paise: i64, rate_bp: u32) -> i64 {
    let d = 10_000 + rate_bp as i64;
    (incl_paise * 10_000 + d / 2).div_euclid(d)
}

// ------------------------------------------------------------------ products

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ProductInput {
    pub sku: String,
    #[serde(default)]
    pub title: String,
    pub category_id: Option<String>,
    pub tax_group_id: Option<String>,
    pub hsn: Option<String>,
    pub mrp_paise: Option<i64>,
    pub cost_paise: Option<i64>,
    pub weight_g: Option<i64>,
    pub length_mm: Option<i64>,
    pub width_mm: Option<i64>,
    pub height_mm: Option<i64>,
    /// For combos: (component product id, quantity).
    #[serde(default)]
    pub components: Vec<(String, i64)>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Product {
    pub id: String,
    pub sku: String,
    pub title: String,
    pub category_id: Option<String>,
    pub tax_group_id: Option<String>,
    pub hsn: Option<String>,
    pub mrp_paise: Option<i64>,
    pub cost_paise: Option<i64>,
    pub weight_g: Option<i64>,
    pub length_mm: Option<i64>,
    pub width_mm: Option<i64>,
    pub height_mm: Option<i64>,
    pub is_combo: bool,
    pub active: bool,
}

impl Product {
    /// Chargeable weight: the larger of the packed weight and the volumetric weight
    /// (L×W×H in cm ÷ divisor, in kg). None if neither is known.
    pub fn chargeable_weight_g(&self, volumetric_divisor: i64) -> Option<i64> {
        let vol = match (self.length_mm, self.width_mm, self.height_mm) {
            (Some(l), Some(w), Some(h)) if volumetric_divisor > 0 => {
                // mm³ → cm³ is /1000; cm³ / divisor = kg; ×1000 = g. Round up.
                let cm3_x1000 = l * w * h; // mm³
                Some((cm3_x1000 + volumetric_divisor - 1) / volumetric_divisor)
            }
            _ => None,
        };
        match (self.weight_g, vol) {
            (Some(a), Some(b)) => Some(a.max(b)),
            (a, b) => a.or(b),
        }
    }
}

const PRODUCT_COLS: &str = "id, sku, title, category_id, tax_group_id, hsn, mrp_paise, cost_paise,
    weight_g, length_mm, width_mm, height_mm, is_combo, active";

fn row_to_product(r: &rusqlite::Row<'_>) -> rusqlite::Result<Product> {
    Ok(Product {
        id: r.get(0)?,
        sku: r.get(1)?,
        title: r.get(2)?,
        category_id: r.get(3)?,
        tax_group_id: r.get(4)?,
        hsn: r.get(5)?,
        mrp_paise: r.get(6)?,
        cost_paise: r.get(7)?,
        weight_g: r.get(8)?,
        length_mm: r.get(9)?,
        width_mm: r.get(10)?,
        height_mm: r.get(11)?,
        is_combo: r.get(12)?,
        active: r.get(13)?,
    })
}

fn check_product(p: &ProductInput) -> Result<String> {
    let sku = p.sku.trim();
    if sku.is_empty() || sku.chars().count() > 80 {
        return Err(CatalogError::Invalid(
            "Enter a SKU (up to 80 characters).".into(),
        ));
    }
    let neg = [
        p.mrp_paise,
        p.cost_paise,
        p.weight_g,
        p.length_mm,
        p.width_mm,
        p.height_mm,
    ]
    .iter()
    .flatten()
    .any(|v| *v < 0);
    if neg {
        return Err(CatalogError::Invalid(
            "Prices, weight and sizes can't be negative.".into(),
        ));
    }
    if p.components.iter().any(|(_, q)| *q <= 0) {
        return Err(CatalogError::Invalid(
            "Combo quantities must be at least 1.".into(),
        ));
    }
    Ok(sku.to_string())
}

/// Create (id None) or update a product. Returns its id.
pub fn save_product(conn: &Connection, id: Option<&str>, p: &ProductInput) -> Result<String> {
    let sku = check_product(p)?;
    let ts = now();
    let tx = conn.unchecked_transaction()?;
    let pid = match id {
        Some(id) => {
            let n = tx
                .execute(
                    "UPDATE products SET sku=?2, title=?3, category_id=?4, tax_group_id=?5, hsn=?6,
                        mrp_paise=?7, cost_paise=?8, weight_g=?9, length_mm=?10, width_mm=?11,
                        height_mm=?12, is_combo=?13, updated_at=?14 WHERE id=?1",
                    params![
                        id,
                        sku,
                        p.title.trim(),
                        p.category_id,
                        p.tax_group_id,
                        p.hsn,
                        p.mrp_paise,
                        p.cost_paise,
                        p.weight_g,
                        p.length_mm,
                        p.width_mm,
                        p.height_mm,
                        !p.components.is_empty(),
                        ts
                    ],
                )
                .map_err(|e| unique(e, &sku))?;
            if n == 0 {
                return Err(CatalogError::NotFound);
            }
            id.to_string()
        }
        None => {
            let id = new_id();
            tx.execute(
                "INSERT INTO products (id, sku, title, category_id, tax_group_id, hsn, mrp_paise,
                    cost_paise, weight_g, length_mm, width_mm, height_mm, is_combo, created_at, updated_at)
                 VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?14)",
                params![id, sku, p.title.trim(), p.category_id, p.tax_group_id, p.hsn,
                    p.mrp_paise, p.cost_paise, p.weight_g, p.length_mm, p.width_mm,
                    p.height_mm, !p.components.is_empty(), ts],
            )
            .map_err(|e| unique(e, &sku))?;
            id
        }
    };
    tx.execute("DELETE FROM product_components WHERE combo_id = ?1", [&pid])?;
    for (cid, qty) in &p.components {
        if *cid == pid {
            return Err(CatalogError::Invalid(
                "A combo can't contain itself.".into(),
            ));
        }
        tx.execute(
            "INSERT INTO product_components (combo_id, component_id, qty) VALUES (?1, ?2, ?3)",
            params![pid, cid, qty],
        )?;
    }
    tx.commit()?;
    // A new product may match listings that arrived before it.
    auto_map_listings(conn)?;
    Ok(pid)
}

/// Retire a product you no longer sell (kept for old orders) or bring it back.
pub fn set_product_active(conn: &Connection, id: &str, active: bool) -> Result<()> {
    let n = conn.execute(
        "UPDATE products SET active = ?2, updated_at = ?3 WHERE id = ?1",
        params![id, active, now()],
    )?;
    if n == 0 {
        return Err(CatalogError::NotFound);
    }
    Ok(())
}

pub fn get_product(conn: &Connection, id: &str) -> Result<Product> {
    conn.query_row(
        &format!("SELECT {PRODUCT_COLS} FROM products WHERE id = ?1"),
        [id],
        row_to_product,
    )
    .optional()?
    .ok_or(CatalogError::NotFound)
}

pub fn list_products(conn: &Connection) -> Result<Vec<Product>> {
    let mut st = conn.prepare(&format!(
        "SELECT {PRODUCT_COLS} FROM products ORDER BY sku COLLATE NOCASE"
    ))?;
    let rows = st.query_map([], row_to_product)?;
    Ok(rows.collect::<std::result::Result<_, _>>()?)
}

pub fn components(conn: &Connection, combo_id: &str) -> Result<Vec<(String, i64)>> {
    let mut st =
        conn.prepare("SELECT component_id, qty FROM product_components WHERE combo_id = ?1")?;
    let rows = st.query_map([combo_id], |r| Ok((r.get(0)?, r.get(1)?)))?;
    Ok(rows.collect::<std::result::Result<_, _>>()?)
}

// ------------------------------------------------------------------ warehouses

#[derive(Debug, Clone, Serialize)]
pub struct Warehouse {
    pub id: String,
    pub name: String,
    pub kind: String,
    pub profile_id: Option<String>,
    pub code: Option<String>,
    pub state_code: Option<String>,
    pub pincode: Option<String>,
}

pub fn add_own_warehouse(
    conn: &Connection,
    name: &str,
    state_code: Option<&str>,
    pincode: Option<&str>,
) -> Result<String> {
    let name = need_name(name)?;
    let id = new_id();
    conn.execute(
        "INSERT INTO warehouses (id, name, kind, state_code, pincode, created_at)
         VALUES (?1, ?2, 'own', ?3, ?4, ?5)",
        params![id, name, state_code, pincode, now()],
    )?;
    Ok(id)
}

/// A channel fulfilment centre seen in data (e.g. FBA "BLR7"); created the first time.
pub fn channel_warehouse(conn: &Connection, profile_id: &str, code: &str) -> Result<String> {
    let code = code.trim().to_ascii_uppercase();
    if code.is_empty() {
        return Err(CatalogError::Invalid("empty warehouse code".into()));
    }
    if let Some(id) = conn
        .query_row(
            "SELECT id FROM warehouses WHERE profile_id = ?1 AND code = ?2",
            params![profile_id, code],
            |r| r.get(0),
        )
        .optional()?
    {
        return Ok(id);
    }
    let id = new_id();
    conn.execute(
        "INSERT INTO warehouses (id, name, kind, profile_id, code, created_at)
         VALUES (?1, ?2, 'channel', ?3, ?2, ?4)",
        params![id, code, profile_id, now()],
    )?;
    Ok(id)
}

pub fn list_warehouses(conn: &Connection) -> Result<Vec<Warehouse>> {
    let mut st = conn.prepare(
        "SELECT id, name, kind, profile_id, code, state_code, pincode FROM warehouses
         ORDER BY kind DESC, name COLLATE NOCASE",
    )?;
    let rows = st.query_map([], |r| {
        Ok(Warehouse {
            id: r.get(0)?,
            name: r.get(1)?,
            kind: r.get(2)?,
            profile_id: r.get(3)?,
            code: r.get(4)?,
            state_code: r.get(5)?,
            pincode: r.get(6)?,
        })
    })?;
    Ok(rows.collect::<std::result::Result<_, _>>()?)
}

// ------------------------------------------------------------------ listings

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ListingState {
    Mapped,
    Unmapped,
    Ignored,
}

#[derive(Debug, Clone, Serialize)]
pub struct Listing {
    pub id: String,
    pub profile_id: String,
    pub channel_sku: String,
    pub channel_item_id: Option<String>,
    pub title: Option<String>,
    pub product_id: Option<String>,
    pub product_sku: Option<String>,
    pub state: ListingState,
}

/// Called by importers/connectors for every channel SKU they see. Creates the listing if
/// new and fills in missing details. Auto-maps when the channel SKU equals one of your SKUs
/// (ignoring case). Returns the listing id.
pub fn upsert_listing(
    conn: &Connection,
    profile_id: &str,
    channel_sku: &str,
    channel_item_id: Option<&str>,
    title: Option<&str>,
) -> Result<String> {
    let sku = channel_sku.trim();
    if sku.is_empty() {
        return Err(CatalogError::Invalid("A channel SKU is empty.".into()));
    }
    let ts = now();
    conn.execute(
        "INSERT INTO listings (id, profile_id, channel_sku, channel_item_id, title, product_id, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, (SELECT id FROM products WHERE sku = ?3 COLLATE NOCASE), ?6, ?6)
         ON CONFLICT(profile_id, channel_sku) DO UPDATE SET
            channel_item_id = coalesce(listings.channel_item_id, excluded.channel_item_id),
            title = coalesce(listings.title, excluded.title)",
        params![new_id(), profile_id, sku, channel_item_id, title, ts],
    )?;
    Ok(conn.query_row(
        "SELECT id FROM listings WHERE profile_id = ?1 AND channel_sku = ?2",
        params![profile_id, sku],
        |r| r.get(0),
    )?)
}

/// Map unmapped, not-ignored listings whose channel SKU equals a product SKU.
pub fn auto_map_listings(conn: &Connection) -> Result<usize> {
    Ok(conn.execute(
        "UPDATE listings SET product_id = (SELECT p.id FROM products p WHERE p.sku = listings.channel_sku COLLATE NOCASE),
            updated_at = ?1
         WHERE product_id IS NULL AND ignored = 0
           AND EXISTS (SELECT 1 FROM products p WHERE p.sku = listings.channel_sku COLLATE NOCASE)",
        [now()],
    )?)
}

/// Link a listing to one of your products (None = unlink).
pub fn map_listing(conn: &Connection, listing_id: &str, product_id: Option<&str>) -> Result<()> {
    let n = conn.execute(
        "UPDATE listings SET product_id = ?2, ignored = 0, updated_at = ?3 WHERE id = ?1",
        params![listing_id, product_id, now()],
    )?;
    if n == 0 {
        return Err(CatalogError::NotFound);
    }
    Ok(())
}

/// Stop asking about a listing you don't manage here.
pub fn ignore_listing(conn: &Connection, listing_id: &str) -> Result<()> {
    let n = conn.execute(
        "UPDATE listings SET product_id = NULL, ignored = 1, updated_at = ?2 WHERE id = ?1",
        params![listing_id, now()],
    )?;
    if n == 0 {
        return Err(CatalogError::NotFound);
    }
    Ok(())
}

pub fn list_listings(
    conn: &Connection,
    profile_id: Option<&str>,
    state: Option<ListingState>,
) -> Result<Vec<Listing>> {
    let mut st = conn.prepare(
        "SELECT l.id, l.profile_id, l.channel_sku, l.channel_item_id, l.title, l.product_id, p.sku, l.ignored
         FROM listings l LEFT JOIN products p ON p.id = l.product_id
         WHERE (?1 IS NULL OR l.profile_id = ?1)
         ORDER BY l.channel_sku COLLATE NOCASE",
    )?;
    let rows = st.query_map([profile_id], |r| {
        let product_id: Option<String> = r.get(5)?;
        let ignored: bool = r.get(7)?;
        Ok(Listing {
            id: r.get(0)?,
            profile_id: r.get(1)?,
            channel_sku: r.get(2)?,
            channel_item_id: r.get(3)?,
            title: r.get(4)?,
            state: if ignored {
                ListingState::Ignored
            } else if product_id.is_some() {
                ListingState::Mapped
            } else {
                ListingState::Unmapped
            },
            product_id,
            product_sku: r.get(6)?,
        })
    })?;
    let all: Vec<Listing> = rows.collect::<std::result::Result<_, _>>()?;
    Ok(all
        .into_iter()
        .filter(|l| state.is_none_or(|s| s == l.state))
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::channels::Fulfilment;
    use crate::profiles::{self, ProfileInput};
    use crate::workspace::testing::new_workspace;

    #[test]
    fn gst_slabs_by_price() {
        let ws = new_workspace("gst");
        let slabs = [
            TaxSlab {
                upto_paise: None,
                rate_bp: 1800,
            },
            TaxSlab {
                upto_paise: Some(250_000),
                rate_bp: 500,
            },
        ];
        let g = add_tax_group(&ws.conn, "Apparel", Some("6205"), &slabs).unwrap();
        assert_eq!(g.slabs[0].upto_paise, Some(250_000), "sorted by limit");
        let s = tax_group_slabs(&ws.conn, &g.id).unwrap();
        assert_eq!(gst_rate_bp(&s, 105_000), Some(500)); // ₹1,050 incl → ₹1,000 taxable
        assert_eq!(gst_rate_bp(&s, 262_500), Some(500)); // ₹2,625 incl → exactly ₹2,500
        assert_eq!(gst_rate_bp(&s, 262_600), Some(1800));
        assert_eq!(taxable_value(105_000, 500), 100_000);

        assert!(
            add_tax_group(&ws.conn, "apparel", None, &slabs).is_err(),
            "duplicate name"
        );
        assert!(add_tax_group(
            &ws.conn,
            "Bad",
            None,
            &[TaxSlab {
                upto_paise: Some(1),
                rate_bp: 500
            }]
        )
        .is_err());
        assert!(add_tax_group(&ws.conn, "Bad", None, &[]).is_err());
        assert_eq!(list_tax_groups(&ws.conn).unwrap()[0].slabs.len(), 2);
        delete_tax_group(&ws.conn, &g.id).unwrap();
        assert!(list_tax_groups(&ws.conn).unwrap().is_empty());
    }

    #[test]
    fn products_listings_and_auto_mapping() {
        let ws = new_workspace("catalog");
        let c = &ws.conn;
        let acct = profiles::save(
            c,
            None,
            &ProfileInput::new("FK", "flipkart.in", Fulfilment::Seller),
        )
        .unwrap();

        // A listing seen before the product exists stays unmapped...
        let l1 = upsert_listing(c, &acct, "TSHIRT-RED-M", Some("FSN123"), Some("Red tee")).unwrap();
        let l2 = upsert_listing(c, &acct, "OLD-SKU", None, None).unwrap();
        assert_eq!(
            upsert_listing(c, &acct, "TSHIRT-RED-M", None, None).unwrap(),
            l1,
            "idempotent"
        );
        assert_eq!(
            list_listings(c, Some(&acct), Some(ListingState::Unmapped))
                .unwrap()
                .len(),
            2
        );

        // ...and maps itself once a product with the same SKU is added.
        let cat = add_category(c, "T-shirts").unwrap();
        let p = save_product(
            c,
            None,
            &ProductInput {
                sku: "tshirt-red-m".into(),
                category_id: Some(cat.id.clone()),
                weight_g: Some(200),
                length_mm: Some(300),
                width_mm: Some(250),
                height_mm: Some(30),
                ..Default::default()
            },
        )
        .unwrap();
        let mapped = list_listings(c, Some(&acct), Some(ListingState::Mapped)).unwrap();
        assert_eq!(mapped.len(), 1);
        assert_eq!(mapped[0].product_id.as_deref(), Some(p.as_str()));
        assert_eq!(mapped[0].channel_item_id.as_deref(), Some("FSN123"));

        ignore_listing(c, &l2).unwrap();
        assert_eq!(
            list_listings(c, None, Some(ListingState::Ignored))
                .unwrap()
                .len(),
            1
        );
        map_listing(c, &l2, Some(&p)).unwrap();
        assert_eq!(
            list_listings(c, None, Some(ListingState::Mapped))
                .unwrap()
                .len(),
            2
        );

        // Volumetric 30×25×3 cm = 2250 cm³ / 5000 = 450 g > 200 g dead weight.
        let prod = get_product(c, &p).unwrap();
        assert_eq!(prod.chargeable_weight_g(5000), Some(450));
        assert_eq!(prod.chargeable_weight_g(0), Some(200));

        assert!(matches!(
            save_product(
                c,
                None,
                &ProductInput {
                    sku: "TSHIRT-RED-M".into(),
                    ..Default::default()
                }
            ),
            Err(CatalogError::Duplicate(_))
        ));
        let combo = save_product(
            c,
            None,
            &ProductInput {
                sku: "PACK-2".into(),
                components: vec![(p.clone(), 2)],
                ..Default::default()
            },
        )
        .unwrap();
        assert!(get_product(c, &combo).unwrap().is_combo);
        assert_eq!(components(c, &combo).unwrap(), vec![(p.clone(), 2)]);

        set_product_active(c, &combo, false).unwrap();
        assert!(!get_product(c, &combo).unwrap().active);
        delete_category(c, &cat.id).unwrap();
        assert_eq!(get_product(c, &p).unwrap().category_id, None);

        let w1 = channel_warehouse(c, &acct, "blr7").unwrap();
        assert_eq!(channel_warehouse(c, &acct, "BLR7").unwrap(), w1);
        add_own_warehouse(c, "Main godown", Some("07"), Some("110001")).unwrap();
        assert_eq!(list_warehouses(c).unwrap().len(), 2);
    }
}
