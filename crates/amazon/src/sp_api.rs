//! SP-API HTTP client: auth headers, rate limits, retries, and the calls used by "Test connection".

use std::time::Duration;

use secrecy::ExposeSecret;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::lwa::{self, LwaCredentials, TokenCache};
use crate::rate::{Backoff, Limit, RateLimiter};
use crate::{ApiError, Region, LWA_TOKEN_URL};

const USER_AGENT: &str = concat!(
    "ecombites-OMS/",
    env!("CARGO_PKG_VERSION"),
    " (Language=Rust)"
);

/// Published default limits (docs/sp-api-notes.md).
const PARTICIPATIONS: (&str, Limit) = (
    "getMarketplaceParticipations",
    Limit {
        rate_per_sec: 0.016,
        burst: 15.0,
    },
);
const GET_REPORTS: (&str, Limit) = (
    "getReports",
    Limit {
        rate_per_sec: 0.0222,
        burst: 10.0,
    },
);

pub struct SpApiClient {
    http: reqwest::Client,
    token_url: String,
    base_override: Option<String>,
    pub tokens: TokenCache,
    limiter: RateLimiter,
    backoff: Backoff,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct MarketplaceParticipation {
    pub id: String,
    pub name: String,
    pub country_code: String,
    pub participating: bool,
    pub has_suspended_listings: bool,
}

/// Can this app read the GST tax reports (needs the Tax Remittance (Restricted) role)?
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(tag = "status", content = "detail", rename_all = "snake_case")]
pub enum TaxReportAccess {
    Yes,
    No,
    Unknown(String),
}

#[derive(Debug, Clone, Serialize)]
pub struct ConnectionReport {
    pub marketplaces: Vec<MarketplaceParticipation>,
    /// True if the account participates in the profile's marketplace.
    pub sells_on_expected: bool,
    pub tax_reports: TaxReportAccess,
}

#[derive(Deserialize)]
struct ErrorBody {
    #[serde(default)]
    errors: Vec<ErrorItem>,
}
#[derive(Deserialize)]
struct ErrorItem {
    #[serde(default)]
    code: String,
    #[serde(default)]
    message: String,
}

impl Default for SpApiClient {
    fn default() -> Self {
        Self::new()
    }
}

impl SpApiClient {
    pub fn new() -> Self {
        let http = reqwest::Client::builder()
            .user_agent(USER_AGENT)
            .timeout(Duration::from_secs(60))
            .build()
            .expect("HTTP client builds with static settings");
        Self {
            http,
            token_url: LWA_TOKEN_URL.to_string(),
            base_override: None,
            tokens: TokenCache::default(),
            limiter: RateLimiter::default(),
            backoff: Backoff::default(),
        }
    }

    /// Point at a mock server (tests).
    pub fn with_endpoints(mut self, token_url: &str, base: &str) -> Self {
        self.token_url = token_url.to_string();
        self.base_override = Some(base.trim_end_matches('/').to_string());
        self
    }

    pub fn with_backoff(mut self, b: Backoff) -> Self {
        self.backoff = b;
        self
    }

    fn base(&self, region: Region) -> String {
        self.base_override
            .clone()
            .unwrap_or_else(|| region.endpoint().to_string())
    }

    async fn get_json(
        &self,
        key: &str,
        creds: &LwaCredentials,
        region: Region,
        (op, limit): (&'static str, Limit),
        path_and_query: &str,
    ) -> Result<Value, ApiError> {
        let url = format!("{}{}", self.base(region), path_and_query);
        let mut attempt = 0u32;
        let mut refreshed = false;
        loop {
            self.limiter.acquire(op, limit).await;
            let token =
                lwa::access_token(&self.http, &self.token_url, &self.tokens, key, creds).await?;
            let date = chrono::Utc::now().format("%Y%m%dT%H%M%SZ").to_string();
            let resp = self
                .http
                .get(&url)
                .header("x-amz-access-token", token.expose_secret())
                .header("x-amz-date", date)
                .send()
                .await?;
            let status = resp.status().as_u16();
            let retry_after = resp
                .headers()
                .get("retry-after")
                .and_then(|v| v.to_str().ok())
                .and_then(|s| s.parse::<u64>().ok())
                .map(Duration::from_secs);
            let body = resp.text().await?;
            tracing::info!("{op}: HTTP {status}");
            match status {
                200..=299 => {
                    return serde_json::from_str(&body)
                        .map_err(|_| ApiError::BadResponse(op.to_string()));
                }
                429 | 500 | 502 | 503 | 504 if attempt < self.backoff.retries => {
                    let d = self.backoff.delay(attempt, retry_after);
                    tracing::info!("{op}: retrying in {:.1}s", d.as_secs_f64());
                    tokio::time::sleep(d).await;
                    attempt += 1;
                }
                429 => return Err(ApiError::RateLimited),
                401 | 403 => {
                    let msg = first_error(&body);
                    // An expired or revoked access token: get a fresh one once, then give up.
                    if !refreshed && msg.to_lowercase().contains("token") {
                        refreshed = true;
                        self.tokens.forget(key).await;
                        continue;
                    }
                    return Err(ApiError::Forbidden(msg));
                }
                _ => {
                    return Err(ApiError::Http {
                        status,
                        message: first_error(&body),
                    })
                }
            }
        }
    }

    pub async fn marketplace_participations(
        &self,
        key: &str,
        creds: &LwaCredentials,
        region: Region,
    ) -> Result<Vec<MarketplaceParticipation>, ApiError> {
        let v = self
            .get_json(
                key,
                creds,
                region,
                PARTICIPATIONS,
                "/sellers/v1/marketplaceParticipations",
            )
            .await?;
        let items = v["payload"]
            .as_array()
            .ok_or_else(|| ApiError::BadResponse("marketplace participations".into()))?;
        let s = |x: &Value| x.as_str().unwrap_or_default().to_string();
        Ok(items
            .iter()
            .map(|i| MarketplaceParticipation {
                id: s(&i["marketplace"]["id"]),
                name: s(&i["marketplace"]["name"]),
                country_code: s(&i["marketplace"]["countryCode"]),
                participating: i["participation"]["isParticipating"]
                    .as_bool()
                    .unwrap_or(false),
                has_suspended_listings: i["participation"]["hasSuspendedListings"]
                    .as_bool()
                    .unwrap_or(false),
            })
            .collect())
    }

    /// Harmless read of the report list for one GST report type. A 403 means the app lacks the
    /// Tax Remittance (Restricted) role (assumption to verify, see sp-api-notes.md).
    pub async fn tax_report_access(
        &self,
        key: &str,
        creds: &LwaCredentials,
        region: Region,
        marketplace_id: &str,
    ) -> TaxReportAccess {
        let path = format!(
            "/reports/2021-06-30/reports?reportTypes=GST_MTR_B2C&marketplaceIds={marketplace_id}&pageSize=1"
        );
        match self.get_json(key, creds, region, GET_REPORTS, &path).await {
            Ok(_) => TaxReportAccess::Yes,
            Err(ApiError::Forbidden(_)) => TaxReportAccess::No,
            Err(e) => TaxReportAccess::Unknown(e.to_string()),
        }
    }

    pub async fn test_connection(
        &self,
        key: &str,
        creds: &LwaCredentials,
        region: Region,
        marketplace_id: &str,
    ) -> Result<ConnectionReport, ApiError> {
        let marketplaces = self.marketplace_participations(key, creds, region).await?;
        let sells_on_expected = marketplaces
            .iter()
            .any(|m| m.id == marketplace_id && m.participating);
        let tax_reports = self
            .tax_report_access(key, creds, region, marketplace_id)
            .await;
        Ok(ConnectionReport {
            marketplaces,
            sells_on_expected,
            tax_reports,
        })
    }
}

fn first_error(body: &str) -> String {
    serde_json::from_str::<ErrorBody>(body)
        .ok()
        .and_then(|b| b.errors.into_iter().next())
        .map(|e| {
            if e.message.is_empty() {
                e.code
            } else {
                format!("{}: {}", e.code, e.message)
            }
        })
        .unwrap_or_else(|| "no details".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use secrecy::SecretString;
    use wiremock::matchers::{body_string_contains, header, method, path, query_param};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    fn creds() -> LwaCredentials {
        LwaCredentials {
            client_id: SecretString::from("amzn1.application-oa2-client.dummy".to_string()),
            client_secret: SecretString::from("amzn1.oa2-cs.v1.dummy-secret".to_string()),
            refresh_token: SecretString::from("Atzr|dummy-refresh".to_string()),
        }
    }

    fn client(server: &MockServer) -> SpApiClient {
        SpApiClient::new()
            .with_endpoints(&format!("{}/auth/o2/token", server.uri()), &server.uri())
            .with_backoff(Backoff {
                base: Duration::from_millis(1),
                max: Duration::from_millis(5),
                retries: 3,
            })
    }

    async fn mock_token(server: &MockServer, expect: u64) {
        Mock::given(method("POST"))
            .and(path("/auth/o2/token"))
            .and(body_string_contains("grant_type=refresh_token"))
            .and(body_string_contains(
                "client_secret=amzn1.oa2-cs.v1.dummy-secret",
            ))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "access_token": "Atza|dummy-access", "token_type": "bearer",
                "expires_in": 3600, "refresh_token": "Atzr|dummy-refresh"
            })))
            .expect(expect)
            .mount(server)
            .await;
    }

    fn participations() -> serde_json::Value {
        serde_json::json!({"payload": [{
            "marketplace": {"id": "A21TJRUUN4KGV", "name": "Amazon.in", "countryCode": "IN",
                            "defaultCurrencyCode": "INR", "defaultLanguageCode": "en_IN",
                            "domainName": "www.amazon.in"},
            "participation": {"isParticipating": true, "hasSuspendedListings": false}
        }]})
    }

    #[tokio::test]
    async fn test_connection_happy_path_reuses_token() {
        let server = MockServer::start().await;
        mock_token(&server, 1).await;
        Mock::given(method("GET"))
            .and(path("/sellers/v1/marketplaceParticipations"))
            .and(header("x-amz-access-token", "Atza|dummy-access"))
            .respond_with(ResponseTemplate::new(200).set_body_json(participations()))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/reports/2021-06-30/reports"))
            .and(query_param("reportTypes", "GST_MTR_B2C"))
            .respond_with(ResponseTemplate::new(403).set_body_json(serde_json::json!({
                "errors": [{"code": "Unauthorized", "message": "Access to requested resource is denied."}]
            })))
            .mount(&server)
            .await;

        let c = client(&server);
        let r = c
            .test_connection("p1", &creds(), Region::Europe, crate::INDIA_MARKETPLACE_ID)
            .await
            .unwrap();
        assert!(r.sells_on_expected);
        assert_eq!(r.marketplaces[0].name, "Amazon.in");
        assert_eq!(r.tax_reports, TaxReportAccess::No);
    }

    #[tokio::test]
    async fn bad_refresh_token_is_explained() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/auth/o2/token"))
            .respond_with(ResponseTemplate::new(400).set_body_json(serde_json::json!({
                "error": "invalid_grant", "error_description": "The request has an invalid grant parameter"
            })))
            .mount(&server)
            .await;
        let err = client(&server)
            .marketplace_participations("p1", &creds(), Region::Europe)
            .await
            .unwrap_err();
        assert!(matches!(err, ApiError::BadRefreshToken), "{err}");
    }

    #[tokio::test]
    async fn bad_client_is_explained() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/auth/o2/token"))
            .respond_with(
                ResponseTemplate::new(401)
                    .set_body_json(serde_json::json!({"error": "invalid_client"})),
            )
            .mount(&server)
            .await;
        let err = client(&server)
            .marketplace_participations("p1", &creds(), Region::Europe)
            .await
            .unwrap_err();
        assert!(matches!(err, ApiError::BadClient));
    }

    #[tokio::test]
    async fn retries_429_then_succeeds() {
        let server = MockServer::start().await;
        mock_token(&server, 1).await;
        Mock::given(method("GET"))
            .and(path("/sellers/v1/marketplaceParticipations"))
            .respond_with(ResponseTemplate::new(429))
            .up_to_n_times(2)
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/sellers/v1/marketplaceParticipations"))
            .respond_with(ResponseTemplate::new(200).set_body_json(participations()))
            .mount(&server)
            .await;
        let m = client(&server)
            .marketplace_participations("p1", &creds(), Region::Europe)
            .await
            .unwrap();
        assert_eq!(m.len(), 1);
    }

    #[tokio::test]
    async fn gives_up_after_retries() {
        let server = MockServer::start().await;
        mock_token(&server, 1).await;
        Mock::given(method("GET"))
            .respond_with(ResponseTemplate::new(429))
            .expect(4) // first try + 3 retries
            .mount(&server)
            .await;
        let err = client(&server)
            .marketplace_participations("p1", &creds(), Region::Europe)
            .await
            .unwrap_err();
        assert!(matches!(err, ApiError::RateLimited));
    }

    #[tokio::test]
    async fn expired_access_token_is_refreshed_once() {
        let server = MockServer::start().await;
        mock_token(&server, 2).await;
        Mock::given(method("GET"))
            .respond_with(ResponseTemplate::new(403).set_body_json(serde_json::json!({
                "errors": [{"code": "Unauthorized", "message": "The access token you provided has expired."}]
            })))
            .up_to_n_times(1)
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .respond_with(ResponseTemplate::new(200).set_body_json(participations()))
            .mount(&server)
            .await;
        client(&server)
            .marketplace_participations("p1", &creds(), Region::Europe)
            .await
            .unwrap();
    }

    #[test]
    fn india_uses_eu_endpoint() {
        assert_eq!(
            Region::parse("eu").unwrap().endpoint(),
            "https://sellingpartnerapi-eu.amazon.com"
        );
    }
}
