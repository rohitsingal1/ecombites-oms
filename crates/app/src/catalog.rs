//! Catalogue and fee-rule services for the screens. Thin: checks the app is unlocked, parses
//! the typed form (core::forms) and calls core.

use ecombites_oms_core::catalog::{
    self, Category, Listing, ListingState, Product, TaxGroup, Warehouse,
};
use ecombites_oms_core::forms::{CommissionForm, ProductForm, ShippingForm, TaxGroupForm};
use ecombites_oms_core::rules::{self, CommissionRule, ShippingRule};
use serde::Serialize;

use crate::{App, AppError};

/// Everything the catalogue screens need in one call.
#[derive(Debug, Serialize)]
pub struct CatalogData {
    pub products: Vec<Product>,
    pub categories: Vec<Category>,
    pub tax_groups: Vec<TaxGroup>,
    pub warehouses: Vec<Warehouse>,
}

/// Fee rules of one storefront.
#[derive(Debug, Serialize)]
pub struct RulesData {
    pub commission: Vec<CommissionRule>,
    pub shipping: Vec<ShippingRule>,
}

impl App {
    pub fn catalog(&self) -> Result<CatalogData, AppError> {
        self.with_session(|s| {
            let c = &s.ws.conn;
            Ok(CatalogData {
                products: catalog::list_products(c)?,
                categories: catalog::list_categories(c)?,
                tax_groups: catalog::list_tax_groups(c)?,
                warehouses: catalog::list_warehouses(c)?,
            })
        })
    }

    pub fn save_product(&self, id: Option<&str>, form: &ProductForm) -> Result<Product, AppError> {
        let input = form.parse()?;
        self.with_session(|s| {
            let id = catalog::save_product(&s.ws.conn, id, &input)?;
            Ok(catalog::get_product(&s.ws.conn, &id)?)
        })
    }

    pub fn set_product_active(&self, id: &str, active: bool) -> Result<(), AppError> {
        self.with_session(|s| Ok(catalog::set_product_active(&s.ws.conn, id, active)?))
    }

    pub fn add_category(&self, name: &str) -> Result<Category, AppError> {
        self.with_session(|s| Ok(catalog::add_category(&s.ws.conn, name)?))
    }

    pub fn delete_category(&self, id: &str) -> Result<(), AppError> {
        self.with_session(|s| Ok(catalog::delete_category(&s.ws.conn, id)?))
    }

    pub fn add_tax_group(&self, form: &TaxGroupForm) -> Result<TaxGroup, AppError> {
        let slabs = form.parse()?;
        let hsn = Some(form.hsn.trim()).filter(|h| !h.is_empty());
        self.with_session(|s| Ok(catalog::add_tax_group(&s.ws.conn, &form.name, hsn, &slabs)?))
    }

    pub fn delete_tax_group(&self, id: &str) -> Result<(), AppError> {
        self.with_session(|s| Ok(catalog::delete_tax_group(&s.ws.conn, id)?))
    }

    pub fn add_warehouse(
        &self,
        name: &str,
        state_code: &str,
        pincode: &str,
    ) -> Result<(), AppError> {
        let pin = pincode.trim();
        if !pin.is_empty() && (pin.len() != 6 || !pin.bytes().all(|b| b.is_ascii_digit())) {
            return Err(AppError("PIN code: enter 6 digits.".into()));
        }
        let state = state_code.trim();
        self.with_session(|s| {
            catalog::add_own_warehouse(
                &s.ws.conn,
                name,
                Some(state).filter(|x| !x.is_empty()),
                Some(pin).filter(|x| !x.is_empty()),
            )?;
            Ok(())
        })
    }

    pub fn listings(
        &self,
        profile_id: Option<&str>,
        state: Option<ListingState>,
    ) -> Result<Vec<Listing>, AppError> {
        self.with_session(|s| Ok(catalog::list_listings(&s.ws.conn, profile_id, state)?))
    }

    pub fn map_listing(&self, listing_id: &str, product_id: Option<&str>) -> Result<(), AppError> {
        self.with_session(|s| Ok(catalog::map_listing(&s.ws.conn, listing_id, product_id)?))
    }

    pub fn ignore_listing(&self, listing_id: &str) -> Result<(), AppError> {
        self.with_session(|s| Ok(catalog::ignore_listing(&s.ws.conn, listing_id)?))
    }

    pub fn rules(&self, marketplace_id: &str) -> Result<RulesData, AppError> {
        self.with_session(|s| {
            Ok(RulesData {
                commission: rules::list_commission_rules(&s.ws.conn, Some(marketplace_id))?,
                shipping: rules::list_shipping_rules(&s.ws.conn, Some(marketplace_id))?,
            })
        })
    }

    pub fn add_commission_rule(&self, form: &CommissionForm) -> Result<(), AppError> {
        let r = form.parse()?;
        self.with_session(|s| {
            rules::add_commission_rule(&s.ws.conn, &r)?;
            Ok(())
        })
    }

    pub fn add_shipping_rule(&self, form: &ShippingForm) -> Result<(), AppError> {
        let r = form.parse()?;
        self.with_session(|s| {
            rules::add_shipping_rule(&s.ws.conn, &r)?;
            Ok(())
        })
    }

    pub fn delete_rule(&self, id: &str) -> Result<(), AppError> {
        self.with_session(|s| Ok(rules::delete_rule(&s.ws.conn, id)?))
    }
}

// ------------------------------------------------------------------ money check and claims

use ecombites_oms_core::forms::{ClaimForm, ReconSettingsForm};
use ecombites_oms_core::recon::{self, Claim, Problem, ProblemStatus, ReconSettings, RunSummary};

impl App {
    /// Re-check every account as of today.
    pub fn run_money_check(&self) -> Result<RunSummary, AppError> {
        let today = recon::today();
        self.with_session(|s| Ok(recon::run(&s.ws.conn, None, &today)?))
    }

    pub fn problems(&self, status: Option<ProblemStatus>) -> Result<Vec<Problem>, AppError> {
        self.with_session(|s| Ok(recon::list_problems(&s.ws.conn, None, status)?))
    }

    pub fn dismiss_problems(&self, ids: &[String]) -> Result<(), AppError> {
        self.with_session(|s| {
            for id in ids {
                recon::dismiss_problem(&s.ws.conn, id)?;
            }
            Ok(())
        })
    }

    pub fn reopen_problem(&self, id: &str) -> Result<(), AppError> {
        self.with_session(|s| Ok(recon::reopen_problem(&s.ws.conn, id)?))
    }

    pub fn create_claim(
        &self,
        problem_ids: &[String],
        title: Option<&str>,
    ) -> Result<Claim, AppError> {
        self.with_session(|s| Ok(recon::create_claim(&s.ws.conn, problem_ids, title)?))
    }

    pub fn claims(&self) -> Result<Vec<Claim>, AppError> {
        self.with_session(|s| Ok(recon::list_claims(&s.ws.conn, None)?))
    }

    pub fn update_claim(&self, id: &str, form: &ClaimForm) -> Result<Claim, AppError> {
        let u = form.parse()?;
        self.with_session(|s| Ok(recon::update_claim(&s.ws.conn, id, &u)?))
    }

    pub fn recon_settings(&self) -> Result<ReconSettings, AppError> {
        self.with_session(|s| Ok(recon::load_settings(&s.ws.conn)?))
    }

    pub fn save_recon_settings(&self, form: &ReconSettingsForm) -> Result<ReconSettings, AppError> {
        let v = form.parse()?;
        self.with_session(|s| {
            recon::save_settings(&s.ws.conn, &v)?;
            Ok(v)
        })
    }
}
