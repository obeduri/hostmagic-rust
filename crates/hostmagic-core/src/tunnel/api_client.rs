use crate::tunnel::{DesktopExchangeResponse, TunnelStartResponse};
use anyhow::{Context, Result, anyhow};
use serde_json::json;
use std::time::Duration;

#[derive(Debug, Clone)]
pub struct TunnelApiClient {
    base_url: String,
    http: reqwest::Client,
}

impl TunnelApiClient {
    pub fn new(base_url: impl Into<String>) -> Result<Self> {
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(15))
            .user_agent(format!("Hostmagic/{}", crate::HOSTMAGIC_VERSION))
            .build()?;
        Ok(Self {
            base_url: base_url.into().trim().trim_end_matches('/').to_string(),
            http,
        })
    }

    pub async fn exchange_desktop_code(&self, code: &str) -> Result<DesktopExchangeResponse> {
        let url = format!("{}/_hm/api/auth/desktop-exchange", self.base_url);
        let resp = self
            .http
            .post(&url)
            .json(&json!({ "code": code }))
            .send()
            .await
            .with_context(|| format!("Failed to reach {url}"))?;

        if !resp.status().is_success() {
            let status = resp.status();
            let text = resp.text().await.unwrap_or_default();
            return Err(anyhow!("Desktop auth exchange failed ({status}): {text}"));
        }

        resp.json::<DesktopExchangeResponse>()
            .await
            .context("Failed to parse desktop auth exchange response")
    }

    pub async fn start_tunnel(
        &self,
        bearer_token: &str,
        app_name: &str,
        project_path_hash: &str,
        local_port: u16,
        origin_url: &str,
        desired_slug: Option<&str>,
    ) -> Result<TunnelStartResponse> {
        let url = format!("{}/_hm/api/tunnels/start", self.base_url);
        let mut payload = json!({
            "appName": app_name,
            "projectPathHash": project_path_hash,
            "localPort": local_port,
            "originUrl": origin_url,
        });
        if let Some(slug) = desired_slug
            && !slug.trim().is_empty()
        {
            payload["desiredSlug"] = json!(slug.trim().to_ascii_lowercase());
        }

        let resp = self
            .http
            .post(&url)
            .bearer_auth(bearer_token)
            .json(&payload)
            .send()
            .await
            .with_context(|| format!("Failed to reach {url}"))?;

        if !resp.status().is_success() {
            let status = resp.status();
            let text = resp.text().await.unwrap_or_default();
            return Err(anyhow!("Tunnel start failed ({status}): {text}"));
        }

        resp.json::<TunnelStartResponse>()
            .await
            .context("Failed to parse tunnel start response")
    }

    pub async fn heartbeat(&self, bearer_token: &str, slug: &str) -> Result<()> {
        let url = format!("{}/_hm/api/tunnels/{}/heartbeat", self.base_url, slug);
        let resp = self
            .http
            .post(&url)
            .bearer_auth(bearer_token)
            .send()
            .await
            .with_context(|| format!("Failed to reach {url}"))?;

        if !resp.status().is_success() {
            let status = resp.status();
            let text = resp.text().await.unwrap_or_default();
            return Err(anyhow!("Tunnel heartbeat failed ({status}): {text}"));
        }
        Ok(())
    }

    pub async fn stop_tunnel(&self, bearer_token: &str, slug: &str) -> Result<()> {
        let url = format!("{}/_hm/api/tunnels/{}", self.base_url, slug);
        let resp = self
            .http
            .delete(&url)
            .bearer_auth(bearer_token)
            .timeout(Duration::from_secs(5))
            .send()
            .await
            .with_context(|| format!("Failed to reach {url}"))?;

        if !resp.status().is_success() && resp.status().as_u16() != 404 {
            let status = resp.status();
            let text = resp.text().await.unwrap_or_default();
            return Err(anyhow!("Tunnel stop failed ({status}): {text}"));
        }
        Ok(())
    }
}
