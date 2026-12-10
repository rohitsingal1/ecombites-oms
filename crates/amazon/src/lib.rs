//! Amazon Selling Partner API connector.
//!
//! Auth is Login with Amazon only: refresh token → short-lived access token, sent as
//! `x-amz-access-token`. No AWS keys or SigV4 (see docs/sp-api-notes.md).
//! Access tokens live in memory only and are refreshed shortly before they expire.

pub mod lwa;
pub mod rate;
pub mod sp_api;

pub use lwa::{LwaCredentials, TokenCache};
pub use sp_api::{ConnectionReport, MarketplaceParticipation, SpApiClient, TaxReportAccess};

/// SP-API regions. India is served by the Europe endpoint.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Region {
    NorthAmerica,
    Europe,
    FarEast,
}

impl Region {
    pub fn parse(code: &str) -> Option<Region> {
        match code {
            "na" => Some(Region::NorthAmerica),
            "eu" => Some(Region::Europe),
            "fe" => Some(Region::FarEast),
            _ => None,
        }
    }

    pub fn endpoint(self) -> &'static str {
        match self {
            Region::NorthAmerica => "https://sellingpartnerapi-na.amazon.com",
            Region::Europe => "https://sellingpartnerapi-eu.amazon.com",
            Region::FarEast => "https://sellingpartnerapi-fe.amazon.com",
        }
    }
}

pub const INDIA_MARKETPLACE_ID: &str = "A21TJRUUN4KGV";
pub const LWA_TOKEN_URL: &str = "https://api.amazon.com/auth/o2/token";

/// Errors in words a seller can act on.
#[derive(Debug, thiserror::Error)]
pub enum ApiError {
    #[error("Could not reach Amazon. Check your internet connection and try again. ({0})")]
    Network(String),
    #[error(
        "Amazon did not accept the LWA client ID or client secret. Copy both again from \
         Seller Central → Apps and Services → Develop Apps → your app → View (LWA credentials)."
    )]
    BadClient,
    #[error(
        "Amazon rejected the refresh token. It may be incomplete, revoked, or made for a \
         different app. Authorise the app again in Seller Central and paste the new refresh token."
    )]
    BadRefreshToken,
    #[error(
        "Amazon accepted the login but refused this request ({0}). Check that the app has the \
         needed roles and that you authorised it for this seller account."
    )]
    Forbidden(String),
    #[error("Amazon is limiting how fast we can ask. Wait a minute and try again.")]
    RateLimited,
    #[error("Amazon returned an error (HTTP {status}): {message}")]
    Http { status: u16, message: String },
    #[error("Amazon sent a reply we could not read: {0}")]
    BadResponse(String),
}

impl From<reqwest::Error> for ApiError {
    fn from(e: reqwest::Error) -> Self {
        // reqwest errors carry the URL; ours never contain secrets (tokens go in headers/body).
        ApiError::Network(e.without_url().to_string())
    }
}
