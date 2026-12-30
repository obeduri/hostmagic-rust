pub mod api_client;
pub mod auth;
pub mod binary;
pub mod env;
pub mod manager;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TunnelState {
    #[default]
    Idle,
    DownloadingBinary {
        downloaded_bytes: u64,
        total_bytes: Option<u64>,
    },
    Connecting,
    Connected {
        slug: String,
        public_url: String,
        oauth_callback_url: String,
        auth_v5_callback_url: String,
        local_port: u16,
    },
    Error(String),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DesktopAuthSession {
    pub access_token: String,
    pub expires_at: String,
    pub user_email: String,
    pub user_name: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CloudEndpoints {
    pub api_base_url: String,
    pub auth_web_url: String,
}

impl CloudEndpoints {
    pub fn from_env() -> Self {
        let api_base_url = std::env::var("HOSTMAGIC_CLOUD_URL")
            .ok()
            .map(|s| s.trim().trim_end_matches('/').to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "https://hostmagic.app".to_string());
        let auth_web_url = std::env::var("HOSTMAGIC_AUTH_URL")
            .ok()
            .map(|s| s.trim().trim_end_matches('/').to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "https://hostmagic.app".to_string());
        Self {
            api_base_url,
            auth_web_url,
        }
    }

    pub fn from_settings(settings: &crate::types::AppSettings) -> Self {
        if settings.debug_mode {
            let url = settings.debug_tunnel_target.base_url().to_string();
            return Self {
                api_base_url: url.clone(),
                auth_web_url: url,
            };
        }
        Self::from_env()
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TunnelStartResponse {
    pub slug: String,
    pub public_url: String,
    pub oauth_callback_base: String,
    #[serde(default)]
    pub auth_v5_callback_base: Option<String>,
    pub status: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DesktopExchangeUser {
    pub id: String,
    pub email: String,
    pub name: String,
    pub role: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DesktopExchangeResponse {
    pub access_token: String,
    pub expires_at: String,
    pub user: DesktopExchangeUser,
}
