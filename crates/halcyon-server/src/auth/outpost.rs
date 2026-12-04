use std::net::IpAddr;

use axum::http::HeaderMap;
use ipnet::IpNet;

use crate::auth::oidc::constant_time_eq;
use crate::auth::sync::ExternalIdentity;
use crate::error::ApiError;

pub fn is_trusted_proxy(peer_ip: Option<IpAddr>, trusted_cidrs: &[IpNet]) -> bool {
    let Some(ip) = peer_ip else {
        return false;
    };
    trusted_cidrs.iter().any(|net| net.contains(&ip))
}

pub fn parse_authentik_groups(raw: Option<&str>) -> Vec<String> {
    let Some(val) = raw else {
        return Vec::new();
    };
    let mut groups: Vec<String> = val
        .split(['|', ','])
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToString::to_string)
        .collect();
    groups.sort();
    groups.dedup();
    groups
}

/// Extracts Authentik Proxy Outpost Forward-Auth headers strictly when `peer_ip`
/// is inside `trusted_cidrs` and (when configured) `x-halcyon-proxy-secret` matches.
pub fn extract_outpost_identity(
    headers: &HeaderMap,
    peer_ip: Option<IpAddr>,
    trusted_cidrs: &[IpNet],
    shared_secret: Option<&str>,
) -> Result<Option<ExternalIdentity>, ApiError> {
    let uid = headers
        .get("x-authentik-uid")
        .and_then(|v| v.to_str().ok())
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let username = headers
        .get("x-authentik-username")
        .and_then(|v| v.to_str().ok())
        .map(str::trim)
        .filter(|s| !s.is_empty());

    if uid.is_none() && username.is_none() {
        return Ok(None);
    }

    if !is_trusted_proxy(peer_ip, trusted_cidrs) {
        return Err(ApiError::Unauthorized(
            "X-authentik-* headers rejected from untrusted proxy IP".to_string(),
        ));
    }

    if let Some(expected) = shared_secret.filter(|s| !s.is_empty()) {
        let provided = headers
            .get("x-halcyon-proxy-secret")
            .and_then(|v| v.to_str().ok())
            .ok_or_else(|| ApiError::Unauthorized("missing proxy shared secret".to_string()))?;
        if !constant_time_eq(provided, expected) {
            return Err(ApiError::Forbidden(
                "invalid proxy shared secret".to_string(),
            ));
        }
    }

    let username = username
        .or(uid)
        .ok_or_else(|| ApiError::Unauthorized("missing X-authentik-username".to_string()))?
        .to_string();
    let uid = uid.unwrap_or(&username).to_string();

    let email = headers
        .get("x-authentik-email")
        .and_then(|v| v.to_str().ok())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToString::to_string);
    let display_name = headers
        .get("x-authentik-name")
        .and_then(|v| v.to_str().ok())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToString::to_string);
    let groups_raw = headers
        .get("x-authentik-groups")
        .and_then(|v| v.to_str().ok());

    Ok(Some(ExternalIdentity {
        authentik_uid: uid,
        username,
        email,
        display_name,
        groups: parse_authentik_groups(groups_raw),
    }))
}

#[cfg(test)]
mod tests {
    use axum::http::HeaderValue;

    use super::*;

    #[test]
    fn rejects_outpost_headers_from_untrusted_ip() {
        let mut headers = HeaderMap::new();
        headers.insert("x-authentik-uid", HeaderValue::from_static("uid-123"));
        headers.insert("x-authentik-username", HeaderValue::from_static("elia"));
        let cidrs: Vec<IpNet> = vec!["10.42.0.0/16".parse().unwrap()];
        let untrusted: IpAddr = "203.0.113.5".parse().unwrap();

        let err = extract_outpost_identity(&headers, Some(untrusted), &cidrs, None).unwrap_err();
        assert!(matches!(err, ApiError::Unauthorized(_)));
    }

    #[test]
    fn enforces_proxy_shared_secret_when_configured() {
        let mut headers = HeaderMap::new();
        headers.insert("x-authentik-uid", HeaderValue::from_static("uid-123"));
        headers.insert("x-authentik-username", HeaderValue::from_static("elia"));
        let cidrs: Vec<IpNet> = vec!["10.42.0.0/16".parse().unwrap()];
        let trusted: IpAddr = "10.42.1.5".parse().unwrap();

        let err = extract_outpost_identity(&headers, Some(trusted), &cidrs, Some("top-secret"))
            .unwrap_err();
        assert!(matches!(err, ApiError::Unauthorized(_)));

        headers.insert("x-halcyon-proxy-secret", HeaderValue::from_static("wrong"));
        let err = extract_outpost_identity(&headers, Some(trusted), &cidrs, Some("top-secret"))
            .unwrap_err();
        assert!(matches!(err, ApiError::Forbidden(_)));

        headers.insert(
            "x-halcyon-proxy-secret",
            HeaderValue::from_static("top-secret"),
        );
        assert!(
            extract_outpost_identity(&headers, Some(trusted), &cidrs, Some("top-secret"))
                .unwrap()
                .is_some()
        );
    }

    #[test]
    fn accepts_outpost_headers_from_trusted_ip_and_parses_groups() {
        let mut headers = HeaderMap::new();
        headers.insert("x-authentik-uid", HeaderValue::from_static("uid-123"));
        headers.insert("x-authentik-username", HeaderValue::from_static("elia"));
        headers.insert(
            "x-authentik-email",
            HeaderValue::from_static("elia@aelytud.ch"),
        );
        headers.insert(
            "x-authentik-groups",
            HeaderValue::from_static("halcyon-admins|friends|halcyon-admins"),
        );
        let cidrs: Vec<IpNet> = vec!["10.42.0.0/16".parse().unwrap()];
        let trusted: IpAddr = "10.42.0.15".parse().unwrap();

        let id = extract_outpost_identity(&headers, Some(trusted), &cidrs, None)
            .unwrap()
            .expect("should parse identity");
        assert_eq!(id.username, "elia");
        assert_eq!(id.groups, vec!["friends", "halcyon-admins"]);
    }
}
