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

use crate::models::{PortExposure, Server};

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
    /// Publish names inside the network (needs an external-dns with
    /// `--annotation-filter=halcyon.io/dns-scope in (internal)`).
    pub internal: bool,
    pub public: PublicDnsConfig,
}

impl Default for DnsConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            zone: String::new(),
            ttl: 300,
            internal: true,
            public: PublicDnsConfig::default(),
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

fn is_ip(s: &str) -> bool {
    s.parse::<std::net::IpAddr>().is_ok()
}

/// The records for one server, or `None` when it has no name (or names are off).
pub fn plan(server: &Server, cfg: &DnsConfig) -> Option<ServerDns> {
    if !cfg.enabled || cfg.zone.trim().is_empty() {
        return None;
    }
    let label = server.dns_name.as_deref()?;
    let zone = cfg.zone.trim().trim_end_matches('.');
    let hostname = format!("{label}.{zone}");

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
    let lb_ip = game_port.and_then(|p| p.external_ip.clone());

    let mut problem = None;
    if game_port.is_none_or(|p| p.exposure != PortExposure::LoadBalancer) {
        problem = Some(
            "The game port is not exposed through a LoadBalancer, so there is no address to point the name at."
                .to_string(),
        );
    }

    let srv = server
        .dns_srv_service
        .as_deref()
        .zip(game_port)
        .map(|(svc, p)| {
            (
                format!(
                    "_{svc}._{}.{hostname}",
                    p.protocol.as_k8s_str().to_ascii_lowercase()
                ),
                format!("0 5 {} {hostname}.", p.port),
            )
        });

    let mut records = Vec::new();
    let mut scopes = Vec::new();
    if cfg.internal {
        scopes.push((DnsScope::Internal, lb_ip.clone()));
    }
    if cfg.public.enabled && server.dns_public && !cfg.public.target.trim().is_empty() {
        scopes.push((DnsScope::Public, Some(cfg.public.target.trim().to_string())));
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
            ttl: cfg.ttl,
        });
        if let Some((name, value)) = &srv {
            records.push(DnsRecord {
                scope,
                kind: "SRV".to_string(),
                name: name.clone(),
                value: Some(value.clone()),
                ttl: cfg.ttl,
            });
        }
    }

    let address = match (srv.is_some(), game_port) {
        (false, Some(p)) => format!("{hostname}:{}", p.port),
        _ => hostname.clone(),
    };

    Some(ServerDns {
        hostname,
        address,
        records,
        problem,
    })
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
