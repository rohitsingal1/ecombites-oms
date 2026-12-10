//! The once-a-day update check against the public site. Sends only what the URL shows:
//! the random install id, the app version and the operating system.

use serde::Deserialize;

use crate::Clients;

#[derive(Deserialize)]
struct Releases {
    apps: Vec<AppReleases>,
}

#[derive(Deserialize)]
struct AppReleases {
    id: String,
    releases: Vec<Release>,
}

#[derive(Deserialize)]
struct Release {
    version: String,
    status: String,
    #[serde(default)]
    files: Vec<serde_json::Value>,
}

impl Clients {
    /// The newest downloadable version of `app_id`, if the site lists one.
    pub async fn latest_version(
        &self,
        check_url: &str,
        app_id: &str,
        install_id: &str,
        version: &str,
        os: &str,
    ) -> Result<Option<String>, String> {
        let base = match &self.shopify_base {
            Some(test) => format!("{test}/check"),
            None => check_url.to_string(),
        };
        let resp = self
            .http
            .get(base)
            .query(&[
                ("app", app_id),
                ("id", install_id),
                ("v", version),
                ("os", os),
            ])
            .send()
            .await
            .map_err(|e| e.without_url().to_string())?;
        if !resp.status().is_success() {
            return Err(format!("HTTP {}", resp.status().as_u16()));
        }
        let r: Releases = resp.json().await.map_err(|e| e.without_url().to_string())?;
        Ok(r.apps
            .into_iter()
            .find(|a| a.id == app_id)
            .and_then(|a| {
                a.releases
                    .into_iter()
                    .find(|r| r.status != "coming-soon" && !r.files.is_empty())
            })
            .map(|r| r.version))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use wiremock::matchers::{method, path, query_param};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    #[tokio::test]
    async fn reads_latest_downloadable_version() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/check"))
            .and(query_param("v", "0.1.0"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({"apps": [
                {"id": "oms", "releases": [
                    {"version": "0.3.0", "status": "coming-soon", "files": []},
                    {"version": "0.2.0", "status": "beta", "files": [{"platform": "Linux", "file": "x"}]}
                ]}
            ]})))
            .mount(&server)
            .await;
        let c = Clients::new().with_test_base(&server.uri());
        let v = c
            .latest_version("https://unused", "oms", "id-1", "0.1.0", "linux")
            .await;
        assert_eq!(v, Ok(Some("0.2.0".into())));
        let none = c
            .latest_version("https://unused", "other", "id-1", "0.1.0", "linux")
            .await;
        assert_eq!(none, Ok(None));
    }
}
