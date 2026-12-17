//! Game-server DNS. A server can get its own name under a zone (`survival.play.example.com`) so
//! players never type an IP or a port. Halcyon does not talk to a DNS provider itself: it writes
//! the records as Kubernetes objects and [external-dns](https://github.com/kubernetes-sigs/external-dns)
//! publishes them. Two scopes, each picked up by its own external-dns instance through the
//! `halcyon.io/dns-scope` annotation:
//!
//! * `internal`: the `LoadBalancer` IP for the home network (`CoreDNS`, Pi-hole, RFC 2136, …). The
//!   A record comes from the Service itself, so external-dns fills in the IP once it is assigned.
//! * `public`: the address the internet reaches you at (your router), usually Cloudflare. Always
//!   DNS-only: game traffic cannot go through Cloudflare's proxy.
//!
//! Games that look up SRV records (Minecraft: `_minecraft._tcp`) also get one pointing at the
//! game port, so a non-default port still works with just the name.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::models::{PortExposure, Server, ServerPort};

/// `dns:` in `halcyon.yaml`.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(default, deny_unknown_fields)]
pub struct DnsConfig {
    /// Offer server names at all.
    pub enabled: bool,
    /// Zone the names live under, e.g. `play.example.com`.
    pub zone: String,
    /// TTL in seconds for every record.
    pub ttl: u32,
    /// Publish names inside the network (via `UniFi` DNS or internal external-dns).
    pub internal: bool,
    pub public: PublicDnsConfig,
    pub cloudflare: CloudflareDnsConfig,
    pub unifi: UnifiDnsConfig,
}

impl Default for DnsConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            zone: String::new(),
            ttl: 300,
            internal: true,
            public: PublicDnsConfig::default(),
            cloudflare: CloudflareDnsConfig::default(),
            unifi: UnifiDnsConfig::default(),
        }
    }
}

/// Direct Cloudflare API v4 integration (auto-discovers zones and syncs A/CNAME/SRV records).
#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(default, deny_unknown_fields)]
pub struct CloudflareDnsConfig {
    /// Enable direct Cloudflare API v4 record management & zone discovery.
    pub enabled: bool,
    /// Cloudflare API token (`Zone:Read`, `DNS:Edit`). Prefer env `HALCYON_DNS__CLOUDFLARE__API_TOKEN`.
    pub api_token: Option<String>,
}

/// Direct `UniFi` Network Integration API v1 DNS policy sync for internal LAN records.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(default, deny_unknown_fields)]
pub struct UnifiDnsConfig {
    /// Enable direct `UniFi` internal DNS record creation (`A_RECORD` and `SRV_RECORD`).
    pub enabled: bool,
    /// `UniFi` gateway URL, e.g. `https://10.10.11.1`.
    pub url: String,
    /// `UniFi` site internal reference (`default` on most controllers).
    pub site: String,
    /// `UniFi` Integration API key (`X-API-KEY`). Prefer env `HALCYON_DNS__UNIFI__API_KEY`.
    pub api_key: Option<String>,
    /// Accept self-signed TLS certificates from the local `UniFi` controller.
    pub insecure_tls: bool,
}

impl Default for UnifiDnsConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            url: String::new(),
            site: "default".to_string(),
            api_key: None,
            insecure_tls: true,
        }
    }
}

/// Names reachable from the internet.
#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(default, deny_unknown_fields)]
pub struct PublicDnsConfig {
    /// Allow servers to be published publicly (needs an external-dns for Cloudflare with
    /// `--source=crd --annotation-filter=halcyon.io/dns-scope in (public)`).
    pub enabled: bool,
    /// Your public IP or a hostname that points at it (for example a `DynDNS` name). Forward the
    /// game ports on the router to the `LoadBalancer` IPs.
    pub target: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum DnsScope {
    Internal,
    Public,
}

impl DnsScope {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Internal => "internal",
            Self::Public => "public",
        }
    }
}

/// One record as it will exist (or exists) at the provider.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct DnsRecord {
    pub scope: DnsScope,
    /// `A`, `CNAME` or `SRV`.
    pub kind: String,
    pub name: String,
    /// Target; `None` while the `LoadBalancer` IP is not assigned yet.
    pub value: Option<String>,
    pub ttl: u32,
}

/// What a server's name resolves to, for the API.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ServerDns {
    /// `survival.play.example.com`.
    pub hostname: String,
    /// What players type: the hostname, plus `:port` when the game has no SRV lookup and the
    /// port is not its default.
    pub address: String,
    pub records: Vec<DnsRecord>,
    /// Set when a name cannot be published, e.g. no `LoadBalancer` port.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub problem: Option<String>,
}

/// `survival` → valid? Lowercase letters, digits and dashes, 1–63 chars, no dash at the ends.
pub fn is_valid_label(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 63
        && s.bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        && !s.starts_with('-')
        && !s.ends_with('-')
}

/// Validates a DNS zone such as `halcyon.andefy.com` or `lostattack.com` (at least two labels).
pub fn is_valid_zone(s: &str) -> bool {
    let z = s.trim().trim_end_matches('.');
    !z.is_empty() && z.len() <= 253 && z.contains('.') && z.split('.').all(is_valid_label)
}

/// Validates a relative subdomain under a zone: empty `""` (apex) or dot-separated labels like `mc` or `eu.mc`.
pub fn is_valid_subdomain(s: &str) -> bool {
    let clean = s.trim().trim_end_matches('.');
    if clean.is_empty() {
        return true;
    }
    clean.len() <= 200 && clean.split('.').all(is_valid_label)
}

fn is_ip(s: &str) -> bool {
    s.parse::<std::net::IpAddr>().is_ok()
}

/// Computes the DNS plan for an explicit FQDN, internal IP, and public target,
/// using each port's permanent `allocated_port` when present.
pub fn plan_with_targets(
    server: &Server,
    fqdn: &str,
    ttl: u32,
    internal_enabled: bool,
    internal_target: Option<&str>,
    public_enabled: bool,
    public_target: Option<&str>,
) -> ServerDns {
    let hostname = fqdn.trim().trim_end_matches('.').to_ascii_lowercase();

    let srv_port = server
        .dns_srv_port
        .as_deref()
        .and_then(|name| server.ports.iter().find(|p| p.name == name));
    let game_port = srv_port.or_else(|| {
        server
            .ports
            .iter()
            .find(|p| p.exposure == PortExposure::LoadBalancer)
    });
    let lb_ip = internal_target
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToString::to_string)
        .or_else(|| {
            server
                .load_balancer_internal_ip
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(ToString::to_string)
        })
        .or_else(|| game_port.and_then(|p| p.external_ip.clone()));

    let mut problem = None;
    if game_port.is_none_or(|p| p.exposure != PortExposure::LoadBalancer) {
        problem = Some(
            "The game port is not exposed through a LoadBalancer, so there is no endpoint to point the name at."
                .to_string(),
        );
    }

    let ext_port = game_port.map(ServerPort::effective_external_port);
    let srv = server
        .dns_srv_service
        .as_deref()
        .zip(game_port)
        .zip(ext_port)
        .map(|((svc, p), port)| {
            (
                format!(
                    "_{svc}._{}.{hostname}",
                    p.protocol.as_k8s_str().to_ascii_lowercase()
                ),
                format!("0 5 {port} {hostname}."),
            )
        });

    let mut records = Vec::new();
    let mut scopes = Vec::new();
    if internal_enabled {
        scopes.push((DnsScope::Internal, lb_ip));
    }
    if let Some(pub_t) = public_target.map(str::trim).filter(|s| !s.is_empty())
        && public_enabled
        && server.dns_public
    {
        scopes.push((DnsScope::Public, Some(pub_t.to_string())));
    }
    for (scope, target) in scopes {
        let kind = match &target {
            Some(t) if !is_ip(t) => "CNAME",
            _ => "A",
        };
        records.push(DnsRecord {
            scope,
            kind: kind.to_string(),
            name: hostname.clone(),
            value: target,
            ttl,
        });
        if let Some((name, value)) = &srv {
            records.push(DnsRecord {
                scope,
                kind: "SRV".to_string(),
                name: name.clone(),
                value: Some(value.clone()),
                ttl,
            });
        }
    }

    let address = match (srv.is_some(), ext_port) {
        (false, Some(p)) => format!("{hostname}:{p}"),
        _ => hostname.clone(),
    };

    ServerDns {
        hostname,
        address,
        records,
        problem,
    }
}

/// Legacy single-zone planner (prefers `server.dns_fqdn` when set).
pub fn plan(server: &Server, cfg: &DnsConfig) -> Option<ServerDns> {
    let fqdn = if let Some(f) = server.dns_fqdn.as_deref().filter(|s| !s.is_empty()) {
        f.to_string()
    } else {
        if !cfg.enabled || cfg.zone.trim().is_empty() {
            return None;
        }
        let label = server.dns_name.as_deref()?;
        let zone = cfg.zone.trim().trim_end_matches('.');
        format!("{label}.{zone}")
    };

    Some(plan_with_targets(
        server,
        &fqdn,
        cfg.ttl,
        cfg.internal,
        None,
        cfg.public.enabled,
        Some(cfg.public.target.trim()),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn labels() {
        assert!(is_valid_label("survival-2"));
        assert!(!is_valid_label("-a"));
        assert!(!is_valid_label("Big"));
        assert!(!is_valid_label(""));
        assert!(!is_valid_label("a.b"));
    }
}
