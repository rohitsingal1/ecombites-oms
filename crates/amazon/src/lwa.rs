//! Login with Amazon: exchange a refresh token for an access token, cached in memory.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use secrecy::{ExposeSecret, SecretString};
use serde::Deserialize;
use tokio::sync::Mutex;

use crate::ApiError;

/// Refresh this long before the token's stated expiry.
const EARLY_REFRESH: Duration = Duration::from_secs(120);

#[derive(Clone)]
pub struct LwaCredentials {
    pub client_id: SecretString,
    pub client_secret: SecretString,
    pub refresh_token: SecretString,
}

impl std::fmt::Debug for LwaCredentials {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("LwaCredentials(<redacted>)")
    }
}

struct Cached {
    token: SecretString,
    expires_at: Instant,
}

/// In-memory access tokens, keyed by profile id. Never written to disk.
#[derive(Default)]
pub struct TokenCache(Mutex<HashMap<String, Cached>>);

impl TokenCache {
    pub async fn clear(&self) {
        self.0.lock().await.clear();
    }

    pub async fn forget(&self, key: &str) {
        self.0.lock().await.remove(key);
    }
}

#[derive(Deserialize)]
struct TokenResponse {
    access_token: String,
    expires_in: u64,
}

#[derive(Deserialize)]
struct TokenError {
    #[serde(default)]
    error: String,
}

pub(crate) async fn access_token(
    http: &reqwest::Client,
    token_url: &str,
    cache: &TokenCache,
    key: &str,
    creds: &LwaCredentials,
) -> Result<SecretString, ApiError> {
    // Holding the lock across the request also stops two parallel refreshes for one profile.
    let mut map = cache.0.lock().await;
    if let Some(c) = map.get(key) {
        if Instant::now() + EARLY_REFRESH < c.expires_at {
            return Ok(c.token.clone());
        }
    }
    tracing::info!("requesting a new LWA access token");
    let form = [
        ("grant_type", "refresh_token"),
        ("refresh_token", creds.refresh_token.expose_secret()),
        ("client_id", creds.client_id.expose_secret()),
        ("client_secret", creds.client_secret.expose_secret()),
    ];
    let resp = http.post(token_url).form(&form).send().await?;
    let status = resp.status();
    let body = resp.text().await?;
    if !status.is_success() {
        let err: TokenError = serde_json::from_str(&body).unwrap_or(TokenError {
            error: String::new(),
        });
        tracing::warn!(
            "LWA token request failed: HTTP {} {}",
            status.as_u16(),
            err.error
        );
        return Err(match err.error.as_str() {
            "invalid_client" | "unauthorized_client" => ApiError::BadClient,
            "invalid_grant" => ApiError::BadRefreshToken,
            _ if status.as_u16() == 401 => ApiError::BadClient,
            _ => ApiError::Http {
                status: status.as_u16(),
                message: if err.error.is_empty() {
                    "token request failed".into()
                } else {
                    err.error
                },
            },
        });
    }
    let t: TokenResponse = serde_json::from_str(&body)
        .map_err(|_| ApiError::BadResponse("LWA token response".into()))?;
    let token = SecretString::from(t.access_token);
    map.insert(
        key.to_string(),
        Cached {
            token: token.clone(),
            expires_at: Instant::now() + Duration::from_secs(t.expires_in),
        },
    );
    Ok(token)
}
