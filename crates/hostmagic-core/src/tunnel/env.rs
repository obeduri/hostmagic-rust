use std::collections::HashMap;

/// Builds in-memory OAuth 2.0 environment variables injected into the project's
/// frontend dev process while a public tunnel is active. Never touches `.env` on disk.
///
/// - `NEXTAUTH_URL` includes `/t/<slug>/api/auth` for NextAuth.js v4.
/// - `AUTH_URL` uses `/api/auth` (without `/t/<slug>`) for Auth.js v5 so `@auth/core`
///   does not throw `UnknownAction` after the edge Worker strips `/t/<slug>`; callbacks
///   route back to the active tunnel via the `__hm_tunnel` cookie.
pub fn tunnel_oauth_env_vars(public_base_url: &str, slug: &str) -> HashMap<String, String> {
    let base = public_base_url.trim().trim_end_matches('/');
    let clean_slug = slug.trim().trim_matches('/');

    let mut envs = HashMap::new();
    envs.insert("AUTH_TRUST_HOST".to_string(), "true".to_string());
    envs.insert(
        "NEXTAUTH_URL".to_string(),
        format!("{base}/t/{clean_slug}/api/auth"),
    );
    envs.insert("AUTH_URL".to_string(), format!("{base}/api/auth"));
    envs
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_zero_config_oauth_envs_for_v4_and_v5() {
        let envs = tunnel_oauth_env_vars("https://hostmagic.app/", "santonicafe");
        assert_eq!(
            envs.get("AUTH_TRUST_HOST").map(String::as_str),
            Some("true")
        );
        assert_eq!(
            envs.get("NEXTAUTH_URL").map(String::as_str),
            Some("https://hostmagic.app/t/santonicafe/api/auth")
        );
        assert_eq!(
            envs.get("AUTH_URL").map(String::as_str),
            Some("https://hostmagic.app/api/auth")
        );
    }
}
