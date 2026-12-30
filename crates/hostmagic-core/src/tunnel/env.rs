use std::collections::HashMap;

/// Builds in-memory OAuth 2.0 environment variables injected into the project's
/// frontend dev process while a Cloudflare Quick Tunnel is active. Never touches `.env` on disk.
///
/// Uses the direct Cloudflare tunnel origin (e.g. `https://<random>.trycloudflare.com`).
pub fn tunnel_oauth_env_vars(tunnel_origin_url: &str) -> HashMap<String, String> {
    let base = tunnel_origin_url.trim().trim_end_matches('/');

    let mut envs = HashMap::new();
    envs.insert("AUTH_TRUST_HOST".to_string(), "true".to_string());
    envs.insert("NEXTAUTH_URL".to_string(), base.to_string());
    envs.insert("AUTH_URL".to_string(), format!("{base}/api/auth"));
    envs
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_direct_cloudflare_oauth_envs() {
        let envs = tunnel_oauth_env_vars("https://demo-app.trycloudflare.com/");
        assert_eq!(
            envs.get("AUTH_TRUST_HOST").map(String::as_str),
            Some("true")
        );
        assert_eq!(
            envs.get("NEXTAUTH_URL").map(String::as_str),
            Some("https://demo-app.trycloudflare.com")
        );
        assert_eq!(
            envs.get("AUTH_URL").map(String::as_str),
            Some("https://demo-app.trycloudflare.com/api/auth")
        );
    }
}
