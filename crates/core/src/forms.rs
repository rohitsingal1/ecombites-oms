//! What the seller types, as text, turned into checked values. The UI never does money or
//! percentage maths: it sends the text, Rust parses it (no floats) and answers with a plain
//! sentence naming the field when something is wrong.

use serde::Deserialize;

use crate::catalog::{ProductInput, TaxSlab};
use crate::channels::Fulfilment;
use crate::recon::{ClaimStatus, ClaimUpdate, ReconSettings};
use crate::rules::{CommissionRule, ShippingRule, Zone};
use crate::Paise;

#[derive(Debug, thiserror::Error, PartialEq)]
#[error("{0}")]
pub struct FormError(pub String);

type Result<T> = std::result::Result<T, FormError>;

fn err<T>(m: String) -> Result<T> {
    Err(FormError(m))
}

fn blank(s: &str) -> bool {
    s.trim().is_empty()
}

/// "1,049.50" → 104950 paise. Must not be negative.
pub fn money(label: &str, s: &str) -> Result<i64> {
    match Paise::parse(s.trim().trim_start_matches('₹')) {
        Ok(p) if p.0 >= 0 => Ok(p.0),
        Ok(_) => err(format!("{label} can't be negative.")),
        Err(_) => err(format!(
            "{label}: enter an amount in rupees, like 1049 or 1,049.50."
        )),
    }
}

pub fn opt_money(label: &str, s: &str) -> Result<Option<i64>> {
    if blank(s) {
        Ok(None)
    } else {
        money(label, s).map(Some)
    }
}

/// "12.5" or "12.5%" → 1250 basis points (up to two decimals, 0–100).
pub fn percent(label: &str, s: &str) -> Result<u32> {
    let t = s.trim().trim_end_matches('%').trim();
    let bad = || FormError(format!("{label}: enter a percentage like 12 or 12.5."));
    let (w, f) = t.split_once('.').unwrap_or((t, ""));
    if w.is_empty() && f.is_empty()
        || f.len() > 2
        || !w.bytes().chain(f.bytes()).all(|b| b.is_ascii_digit())
    {
        return Err(bad());
    }
    let w: u32 = if w.is_empty() {
        0
    } else {
        w.parse().map_err(|_| bad())?
    };
    let f: u32 = if f.is_empty() {
        0
    } else {
        format!("{f:0<2}").parse().map_err(|_| bad())?
    };
    let bp = w
        .checked_mul(100)
        .and_then(|x| x.checked_add(f))
        .ok_or_else(bad)?;
    if bp > 10_000 {
        return err(format!("{label} can't be more than 100%."));
    }
    Ok(bp)
}

/// Whole grams.
pub fn grams(label: &str, s: &str) -> Result<Option<i64>> {
    if blank(s) {
        return Ok(None);
    }
    match s
        .trim()
        .trim_end_matches('g')
        .trim()
        .replace(',', "")
        .parse::<i64>()
    {
        Ok(g) if g >= 0 => Ok(Some(g)),
        _ => err(format!("{label}: enter whole grams, like 450.")),
    }
}

/// Centimetres with up to one decimal → millimetres.
pub fn cm(label: &str, s: &str) -> Result<Option<i64>> {
    if blank(s) {
        return Ok(None);
    }
    let t = s.trim().trim_end_matches("cm").trim();
    let bad = || FormError(format!("{label}: enter centimetres, like 30 or 30.5."));
    let (w, f) = t.split_once('.').unwrap_or((t, ""));
    if w.is_empty() || f.len() > 1 || !w.bytes().chain(f.bytes()).all(|b| b.is_ascii_digit()) {
        return Err(bad());
    }
    let w: i64 = w.parse().map_err(|_| bad())?;
    let f: i64 = if f.is_empty() {
        0
    } else {
        f.parse().map_err(|_| bad())?
    };
    Ok(Some(w * 10 + f))
}

/// yyyy-mm-dd (what a date field gives) or dd-mm-yyyy / dd/mm/yyyy → yyyy-mm-dd.
pub fn date(label: &str, s: &str) -> Result<String> {
    let t = s.trim();
    for f in ["%Y-%m-%d", "%d-%m-%Y", "%d/%m/%Y"] {
        if let Ok(d) = chrono::NaiveDate::parse_from_str(t, f) {
            return Ok(d.format("%Y-%m-%d").to_string());
        }
    }
    err(format!("{label}: enter a date like 01-04-2026."))
}

pub fn opt_date(label: &str, s: &str) -> Result<Option<String>> {
    if blank(s) {
        Ok(None)
    } else {
        date(label, s).map(Some)
    }
}

fn opt_id(s: &Option<String>) -> Option<String> {
    s.as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

// ------------------------------------------------------------------ forms

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct ProductForm {
    pub sku: String,
    pub title: String,
    pub category_id: Option<String>,
    pub tax_group_id: Option<String>,
    pub hsn: String,
    pub mrp: String,
    pub cost: String,
    pub weight_g: String,
    pub length_cm: String,
    pub width_cm: String,
    pub height_cm: String,
}

impl ProductForm {
    pub fn parse(&self) -> Result<ProductInput> {
        let hsn = self.hsn.trim();
        if !hsn.is_empty()
            && (!hsn.bytes().all(|b| b.is_ascii_digit()) || ![4, 6, 8].contains(&hsn.len()))
        {
            return err("HSN code: enter 4, 6 or 8 digits.".into());
        }
        let dims = [
            cm("Length", &self.length_cm)?,
            cm("Width", &self.width_cm)?,
            cm("Height", &self.height_cm)?,
        ];
        if dims.iter().any(Option::is_some) && dims.iter().any(Option::is_none) {
            return err("Enter all three box sizes (length, width, height), or none.".into());
        }
        Ok(ProductInput {
            sku: self.sku.clone(),
            title: self.title.clone(),
            category_id: opt_id(&self.category_id),
            tax_group_id: opt_id(&self.tax_group_id),
            hsn: (!hsn.is_empty()).then(|| hsn.to_string()),
            mrp_paise: opt_money("MRP", &self.mrp)?,
            cost_paise: opt_money("Purchase cost", &self.cost)?,
            weight_g: grams("Packed weight", &self.weight_g)?,
            length_mm: dims[0],
            width_mm: dims[1],
            height_mm: dims[2],
            components: vec![],
        })
    }
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct SlabForm {
    /// Blank = "and above".
    pub upto: String,
    pub rate: String,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct TaxGroupForm {
    pub name: String,
    pub hsn: String,
    pub slabs: Vec<SlabForm>,
}

impl TaxGroupForm {
    pub fn parse(&self) -> Result<Vec<TaxSlab>> {
        self.slabs
            .iter()
            .filter(|s| !(blank(&s.upto) && blank(&s.rate)))
            .enumerate()
            .map(|(i, s)| {
                Ok(TaxSlab {
                    upto_paise: opt_money(&format!("Slab {} price limit", i + 1), &s.upto)?,
                    rate_bp: percent(&format!("Slab {} GST rate", i + 1), &s.rate)?,
                })
            })
            .collect()
    }
}

fn fulfilment(s: &str) -> Option<Fulfilment> {
    Fulfilment::parse(s.trim())
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct CommissionForm {
    pub marketplace_id: String,
    pub category_id: Option<String>,
    /// "seller", "channel" or "" for both.
    pub fulfilment: String,
    pub price_from: String,
    pub price_to: String,
    pub commission: String,
    pub fixed_fee: String,
    pub valid_from: String,
    pub valid_to: String,
}

impl CommissionForm {
    pub fn parse(&self) -> Result<CommissionRule> {
        Ok(CommissionRule {
            id: String::new(),
            marketplace_id: self.marketplace_id.clone(),
            category_id: opt_id(&self.category_id),
            fulfilment: fulfilment(&self.fulfilment),
            price_from_paise: opt_money("Price from", &self.price_from)?.unwrap_or(0),
            price_to_paise: opt_money("Price up to", &self.price_to)?,
            commission_bp: percent("Commission", &self.commission)?,
            fixed_fee_paise: opt_money("Fixed/closing fee", &self.fixed_fee)?.unwrap_or(0),
            valid_from: if blank(&self.valid_from) {
                "2000-01-01".into()
            } else {
                date("Valid from", &self.valid_from)?
            },
            valid_to: opt_date("Valid until", &self.valid_to)?,
        })
    }
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct ShippingForm {
    pub marketplace_id: String,
    pub fulfilment: String,
    /// "local", "regional", "national" or "" for any.
    pub zone: String,
    pub weight_from_g: String,
    pub weight_to_g: String,
    pub base_fee: String,
    pub step_g: String,
    pub step_fee: String,
    pub valid_from: String,
    pub valid_to: String,
}

impl ShippingForm {
    pub fn parse(&self) -> Result<ShippingRule> {
        let zone = match self.zone.trim() {
            "" => None,
            "local" => Some(Zone::Local),
            "regional" => Some(Zone::Regional),
            "national" => Some(Zone::National),
            z => return err(format!("Unknown zone \"{z}\".")),
        };
        let step_g = grams("Each extra step (grams)", &self.step_g)?;
        let step_fee = opt_money("Fee per extra step", &self.step_fee)?;
        if step_fee.is_some_and(|f| f > 0) && step_g.is_none() {
            return err(
                "Enter the step size in grams for the fee per extra step (e.g. 500).".into(),
            );
        }
        Ok(ShippingRule {
            id: String::new(),
            marketplace_id: self.marketplace_id.clone(),
            fulfilment: fulfilment(&self.fulfilment),
            zone,
            weight_from_g: grams("Weight from", &self.weight_from_g)?.unwrap_or(0),
            weight_to_g: grams("Weight up to", &self.weight_to_g)?,
            base_fee_paise: money("Fee", &self.base_fee)?,
            step_g,
            step_fee_paise: step_fee.unwrap_or(0),
            valid_from: if blank(&self.valid_from) {
                "2000-01-01".into()
            } else {
                date("Valid from", &self.valid_from)?
            },
            valid_to: opt_date("Valid until", &self.valid_to)?,
        })
    }
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct ClaimForm {
    pub status: Option<ClaimStatus>,
    /// The channel's case / ticket number. Blank clears it.
    pub case_ref: String,
    /// Amount the channel paid back. Blank keeps it.
    pub recovered: String,
    /// Blank keeps it (set automatically when marked submitted).
    pub submitted_on: String,
    /// Blank clears it.
    pub follow_up_on: String,
}

impl ClaimForm {
    pub fn parse(&self) -> Result<ClaimUpdate> {
        Ok(ClaimUpdate {
            status: self.status,
            case_ref: Some(self.case_ref.trim().to_string()),
            recovered_paise: opt_money("Amount recovered", &self.recovered)?,
            submitted_on: opt_date("Submitted on", &self.submitted_on)?,
            follow_up_on: Some(opt_date("Follow up on", &self.follow_up_on)?.unwrap_or_default()),
        })
    }
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct ReconSettingsForm {
    pub threshold: String,
    pub payment_wait_days: String,
    pub return_wait_days: String,
}

fn days(label: &str, s: &str) -> Result<i64> {
    match s.trim().parse::<i64>() {
        Ok(d) if (1..=365).contains(&d) => Ok(d),
        _ => err(format!("{label}: enter a number of days from 1 to 365.")),
    }
}

impl ReconSettingsForm {
    pub fn parse(&self) -> Result<ReconSettings> {
        Ok(ReconSettings {
            threshold_paise: money("Ignore differences up to", &self.threshold)?,
            payment_wait_days: days("Wait for payment", &self.payment_wait_days)?,
            return_wait_days: days("Wait for returns", &self.return_wait_days)?,
        })
    }
}

// ------------------------------------------------------------------ operations

/// Whole units, e.g. "12" or "1,200". Not negative.
pub fn qty(label: &str, s: &str) -> Result<i64> {
    match s.trim().replace(',', "").parse::<i64>() {
        Ok(n) if (0..=10_000_000).contains(&n) => Ok(n),
        Ok(_) => err(format!(
            "{label}: enter a whole number of units, 0 or more."
        )),
        Err(_) => err(format!("{label}: enter a whole number of units, like 12.")),
    }
}

pub fn opt_qty(label: &str, s: &str) -> Result<Option<i64>> {
    if blank(s) {
        Ok(None)
    } else {
        qty(label, s).map(Some)
    }
}

fn positive_qty(label: &str, s: &str) -> Result<i64> {
    match qty(label, s)? {
        0 => err(format!("{label}: enter at least 1.")),
        n => Ok(n),
    }
}

/// Whole percent 0–100 (for sharing stock between listings).
fn whole_pct(label: &str, s: &str) -> Result<Option<i64>> {
    if blank(s) {
        return Ok(None);
    }
    match s.trim().trim_end_matches('%').trim().parse::<i64>() {
        Ok(n) if (0..=100).contains(&n) => Ok(Some(n)),
        _ => err(format!("{label}: enter a whole percentage from 0 to 100.")),
    }
}

fn payment(s: &str) -> Result<Option<String>> {
    match s.trim() {
        "" => Ok(None),
        "prepaid" | "cod" => Ok(Some(s.trim().to_string())),
        _ => err("Payment: choose prepaid or cash on delivery.".into()),
    }
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct ManualLineForm {
    pub product_id: String,
    pub qty: String,
    /// Price per unit, including GST.
    pub unit_price: String,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct ManualOrderForm {
    pub profile_id: String,
    pub order_id: String,
    pub order_date: String,
    pub payment: String,
    pub buyer_name: String,
    pub city: String,
    pub state: String,
    pub pincode: String,
    pub ship_by: String,
    pub shipping: String,
    pub notes: String,
    pub lines: Vec<ManualLineForm>,
}

impl ManualOrderForm {
    pub fn parse(&self) -> Result<crate::orders::ManualOrder> {
        let some = |s: &str| (!blank(s)).then(|| s.trim().to_string());
        if blank(&self.profile_id) {
            return err("Choose the channel account this order belongs to.".into());
        }
        let mut lines = Vec::new();
        for (i, l) in self.lines.iter().enumerate() {
            if blank(&l.product_id) {
                continue;
            }
            let n = i + 1;
            let q = positive_qty(&format!("Item {n} quantity"), &l.qty)?;
            let unit = money(&format!("Item {n} price"), &l.unit_price)?;
            lines.push(crate::orders::ManualLine {
                product_id: l.product_id.trim().to_string(),
                qty: q,
                price_paise: unit
                    .checked_mul(q)
                    .ok_or_else(|| FormError(format!("Item {n}: the amount is too large.")))?,
            });
        }
        if lines.is_empty() {
            return err("Add at least one product.".into());
        }
        Ok(crate::orders::ManualOrder {
            profile_id: self.profile_id.trim().to_string(),
            channel_order_id: some(&self.order_id),
            order_date: date("Order date", &self.order_date)?,
            payment: payment(&self.payment)?,
            buyer_name: some(&self.buyer_name),
            ship_to_city: some(&self.city),
            ship_to_state: some(&self.state),
            ship_to_pincode: some(&self.pincode),
            ship_by: opt_date("Ship by", &self.ship_by)?,
            shipping_paise: opt_money("Shipping charged", &self.shipping)?.unwrap_or(0),
            notes: some(&self.notes),
            lines,
        })
    }
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct OrderEditForm {
    pub ship_by: String,
    pub payment: String,
    pub buyer_name: String,
    pub notes: String,
}

impl OrderEditForm {
    pub fn parse(&self) -> Result<crate::orders::OrderEdit> {
        Ok(crate::orders::OrderEdit {
            ship_by: opt_date("Ship by", &self.ship_by)?,
            payment: payment(&self.payment)?,
            buyer_name: Some(self.buyer_name.clone()),
            notes: Some(self.notes.clone()),
        })
    }
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct StockCountForm {
    pub product_id: String,
    pub warehouse_id: String,
    pub counted: String,
    pub date: String,
    pub note: String,
}

impl StockCountForm {
    pub fn parse(&self) -> Result<(String, String, i64, String, Option<String>)> {
        if blank(&self.product_id) || blank(&self.warehouse_id) {
            return err("Choose the product and the warehouse.".into());
        }
        Ok((
            self.product_id.trim().into(),
            self.warehouse_id.trim().into(),
            qty("Counted", &self.counted)?,
            date("Date", &self.date)?,
            (!blank(&self.note)).then(|| self.note.trim().to_string()),
        ))
    }
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct PurchaseLineForm {
    pub product_id: String,
    pub qty: String,
    pub unit_cost: String,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct PurchaseForm {
    pub vendor: String,
    pub bill_no: String,
    pub bill_date: String,
    pub warehouse_id: String,
    pub notes: String,
    pub lines: Vec<PurchaseLineForm>,
}

impl PurchaseForm {
    pub fn parse(&self) -> Result<crate::stock::PurchaseInput> {
        if blank(&self.warehouse_id) {
            return err("Choose the warehouse the stock went into.".into());
        }
        let mut lines = Vec::new();
        for (i, l) in self.lines.iter().enumerate() {
            if blank(&l.product_id) {
                continue;
            }
            let n = i + 1;
            lines.push(crate::stock::PurchaseLine {
                product_id: l.product_id.trim().into(),
                qty: positive_qty(&format!("Item {n} quantity"), &l.qty)?,
                unit_cost_paise: opt_money(&format!("Item {n} cost per unit"), &l.unit_cost)?,
            });
        }
        if lines.is_empty() {
            return err("Add at least one product.".into());
        }
        Ok(crate::stock::PurchaseInput {
            vendor: self.vendor.trim().into(),
            bill_no: (!blank(&self.bill_no)).then(|| self.bill_no.trim().into()),
            bill_date: date("Bill date", &self.bill_date)?,
            warehouse_id: self.warehouse_id.trim().into(),
            notes: (!blank(&self.notes)).then(|| self.notes.trim().into()),
            lines,
        })
    }
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct StockRuleForm {
    pub buffer: String,
    pub low_at: String,
    pub sync_mode: String,
}

impl StockRuleForm {
    pub fn parse(&self) -> Result<crate::stock::StockRule> {
        Ok(crate::stock::StockRule {
            buffer: opt_qty("Keep back (buffer)", &self.buffer)?.unwrap_or(0),
            low_at: opt_qty("Warn when stock falls to", &self.low_at)?,
            sync_mode: crate::stock::SyncMode::parse(self.sync_mode.trim())
                .ok_or_else(|| FormError("Choose how stock is shared with channels.".into()))?,
        })
    }
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct ListingSyncForm {
    pub max_qty: String,
    pub share_pct: String,
    pub manual_qty: String,
}

impl ListingSyncForm {
    pub fn parse(&self) -> Result<crate::stock::ListingSync> {
        Ok(crate::stock::ListingSync {
            max_qty: opt_qty("Never show more than", &self.max_qty)?,
            share_pct: whole_pct("Share of stock", &self.share_pct)?,
            manual_qty: opt_qty("Fixed quantity", &self.manual_qty)?,
        })
    }
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct ReceiveForm {
    pub good: String,
    pub bad: String,
    pub received_on: String,
    pub warehouse_id: String,
    pub notes: String,
}

impl ReceiveForm {
    pub fn parse(&self) -> Result<crate::returns::Receive> {
        Ok(crate::returns::Receive {
            good: opt_qty("Good units", &self.good)?.unwrap_or(0),
            bad: opt_qty("Damaged units", &self.bad)?.unwrap_or(0),
            received_on: date("Received on", &self.received_on)?,
            warehouse_id: opt_id(&Some(self.warehouse_id.clone())),
            notes: (!blank(&self.notes)).then(|| self.notes.trim().into()),
        })
    }
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct ManualReturnForm {
    pub order_id: String,
    pub order_line_id: String,
    pub qty: String,
    /// "customer" or "undelivered".
    pub kind: String,
    pub initiated_on: String,
    pub reason: String,
    pub awb: String,
}

impl ManualReturnForm {
    pub fn parse(&self) -> Result<crate::returns::NewManualReturn> {
        use crate::ledger::ReturnKind;
        let kind = match self.kind.trim() {
            "customer" => ReturnKind::Customer,
            "undelivered" => ReturnKind::Undelivered,
            _ => {
                return err(
                    "Choose whether the buyer returned it or it was never delivered.".into(),
                )
            }
        };
        if blank(&self.order_line_id) {
            return err("Choose the item that is coming back.".into());
        }
        Ok(crate::returns::NewManualReturn {
            order_id: self.order_id.trim().into(),
            order_line_id: self.order_line_id.trim().into(),
            qty: positive_qty("Quantity", &self.qty)?,
            kind,
            initiated_on: date("Return started on", &self.initiated_on)?,
            reason: (!blank(&self.reason)).then(|| self.reason.trim().into()),
            awb: (!blank(&self.awb)).then(|| self.awb.trim().into()),
        })
    }
}

#[cfg(test)]
mod ops_tests {
    use super::*;

    #[test]
    fn operation_forms() {
        assert_eq!(qty("Q", "1,200"), Ok(1200));
        assert!(qty("Q", "-1").is_err());
        assert!(qty("Q", "1.5").is_err());
        assert_eq!(whole_pct("S", "40%"), Ok(Some(40)));
        assert!(whole_pct("S", "140").is_err());

        let f = ManualOrderForm {
            profile_id: "p".into(),
            order_date: "05-12-2026".into(),
            payment: "cod".into(),
            shipping: "50".into(),
            lines: vec![
                ManualLineForm {
                    product_id: "a".into(),
                    qty: "2".into(),
                    unit_price: "199.50".into(),
                },
                ManualLineForm::default(),
            ],
            ..Default::default()
        }
        .parse()
        .unwrap();
        assert_eq!(
            (f.lines.len(), f.lines[0].price_paise, f.shipping_paise),
            (1, 39_900, 5_000)
        );
        assert_eq!(f.order_date, "2026-12-05");
        let e = ManualOrderForm {
            profile_id: "p".into(),
            order_date: "05-12-2026".into(),
            ..Default::default()
        }
        .parse()
        .unwrap_err();
        assert!(e.0.contains("at least one product"));
        let e = ManualOrderForm {
            profile_id: "p".into(),
            order_date: "05-12-2026".into(),
            lines: vec![ManualLineForm {
                product_id: "a".into(),
                qty: "0".into(),
                unit_price: "1".into(),
            }],
            ..Default::default()
        }
        .parse()
        .unwrap_err();
        assert!(e.0.contains("Item 1 quantity"));

        let r = StockRuleForm {
            buffer: "".into(),
            low_at: "5".into(),
            sync_mode: "split".into(),
        }
        .parse()
        .unwrap();
        assert_eq!(
            (r.buffer, r.low_at, r.sync_mode),
            (0, Some(5), crate::stock::SyncMode::Split)
        );
        assert!(ReceiveForm {
            good: "x".into(),
            received_on: "2026-12-01".into(),
            ..Default::default()
        }
        .parse()
        .is_err());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_what_sellers_type() {
        assert_eq!(money("MRP", "₹1,049.50"), Ok(104_950));
        assert!(money("MRP", "-5").unwrap_err().0.contains("negative"));
        assert!(money("MRP", "12.345").is_err());
        assert_eq!(percent("C", "12.5%"), Ok(1_250));
        assert_eq!(percent("C", "8.25"), Ok(825));
        assert_eq!(percent("C", ".5"), Ok(50));
        assert!(percent("C", "101").is_err());
        assert!(percent("C", "12.555").is_err());
        assert!(percent("C", "abc").is_err());
        assert_eq!(cm("L", "30.5"), Ok(Some(305)));
        assert_eq!(cm("L", " "), Ok(None));
        assert!(cm("L", "30.55").is_err());
        assert_eq!(grams("W", "1,200 g"), Ok(Some(1_200)));
        assert_eq!(date("D", "01-04-2026"), Ok("2026-04-01".into()));
        assert_eq!(date("D", "2026-04-01"), Ok("2026-04-01".into()));
        assert!(date("D", "31-02-2026").is_err());
    }

    #[test]
    fn forms() {
        let p = ProductForm {
            sku: "A".into(),
            mrp: "999".into(),
            length_cm: "30".into(),
            width_cm: "20".into(),
            height_cm: "2.5".into(),
            hsn: "6109".into(),
            ..Default::default()
        }
        .parse()
        .unwrap();
        assert_eq!((p.mrp_paise, p.height_mm), (Some(99_900), Some(25)));
        assert!(ProductForm {
            sku: "A".into(),
            length_cm: "30".into(),
            ..Default::default()
        }
        .parse()
        .is_err());
        assert!(ProductForm {
            sku: "A".into(),
            hsn: "61".into(),
            ..Default::default()
        }
        .parse()
        .is_err());

        let slabs = TaxGroupForm {
            name: "Apparel".into(),
            hsn: String::new(),
            slabs: vec![
                SlabForm {
                    upto: "2,500".into(),
                    rate: "5".into(),
                },
                SlabForm {
                    upto: "".into(),
                    rate: "18".into(),
                },
                SlabForm::default(),
            ],
        }
        .parse()
        .unwrap();
        assert_eq!(
            slabs,
            vec![
                TaxSlab {
                    upto_paise: Some(250_000),
                    rate_bp: 500
                },
                TaxSlab {
                    upto_paise: None,
                    rate_bp: 1_800
                }
            ]
        );

        let c = CommissionForm {
            marketplace_id: "amazon.in".into(),
            commission: "9.5".into(),
            fixed_fee: "20".into(),
            valid_from: "01-04-2026".into(),
            ..Default::default()
        }
        .parse()
        .unwrap();
        assert_eq!(
            (
                c.commission_bp,
                c.fixed_fee_paise,
                c.valid_from.as_str(),
                c.fulfilment
            ),
            (950, 2_000, "2026-04-01", None)
        );

        assert!(ShippingForm {
            base_fee: "39".into(),
            step_fee: "12".into(),
            ..Default::default()
        }
        .parse()
        .is_err());
        let s = ShippingForm {
            marketplace_id: "amazon.in".into(),
            fulfilment: "channel".into(),
            zone: "local".into(),
            base_fee: "39".into(),
            step_g: "500".into(),
            step_fee: "12".into(),
            ..Default::default()
        }
        .parse()
        .unwrap();
        assert_eq!(
            (s.step_g, s.step_fee_paise, s.zone, s.fulfilment),
            (
                Some(500),
                1_200,
                Some(Zone::Local),
                Some(Fulfilment::Channel)
            )
        );
    }
}
