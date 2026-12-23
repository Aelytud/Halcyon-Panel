use std::path::PathBuf;

use kronos_auth::AuthConfig;
use kronos_config::Validator;
use kronos_db::DatabaseConfig;
use kronos_http::ServerConfig;
use kronos_telemetry::TelemetryConfig;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// Default maximum request body size (6 MiB) so 5 MiB file uploads fit cleanly.
pub const DEFAULT_BODY_LIMIT_BYTES: usize = 6 * 1024 * 1024;

/// Root configuration (`halcyon.yaml`). See `docs/configuration.md`.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    pub server: ServerConfig,
    pub auth: AuthConfig,
    #[serde(default = "crate::rbac::default_rbac_config")]
    pub rbac: kronos_rbac::RbacConfig,
    pub telemetry: TelemetryConfig,
    pub database: DatabaseConfig,
    pub kubernetes: KubernetesConfig,
    pub templates: TemplatesConfig,
    pub limits: LimitsConfig,
    /// Server names published through external-dns or Cloudflare/UniFi. See `crate::dns`.
    pub dns: crate::dns::DnsConfig,
    /// Multi-Load-Balancer endpoints, fixed external port pool, and internal IP privacy.
    pub networking: NetworkingConfig,
    /// Reads all groups from the identity provider, not only those of users who signed in.
    pub directory: DirectoryConfig,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            server: ServerConfig {
                body_limit_bytes: DEFAULT_BODY_LIMIT_BYTES,
                ..ServerConfig::default()
            },
            auth: AuthConfig::default(),
            rbac: crate::rbac::default_rbac_config(),
            telemetry: TelemetryConfig::default(),
            database: DatabaseConfig::default(),
            kubernetes: KubernetesConfig::default(),
            templates: TemplatesConfig::default(),
            limits: LimitsConfig::default(),
            dns: crate::dns::DnsConfig::default(),
            networking: NetworkingConfig::default(),
            directory: DirectoryConfig::default(),
        }
    }
}

impl Config {
    /// Returns the server config with Halcyon's 6 MiB upload body limit applied unless
    /// the operator explicitly overrode `server.body_limit_bytes`.
    pub fn effective_server_config(&self) -> ServerConfig {
        let mut server = self.server.clone();
        if server.body_limit_bytes == ServerConfig::default().body_limit_bytes {
            server.body_limit_bytes = DEFAULT_BODY_LIMIT_BYTES;
        }
        server
    }
}

/// Group directory: Halcyon signs in to the OIDC provider as itself (client credentials grant of
/// `auth.oidc`) and reads the names of all groups from one userinfo claim.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(default, deny_unknown_fields)]
pub struct DirectoryConfig {
    pub enabled: bool,
    /// Scope requested in addition to `openid`; its mapping returns the claim below.
    pub scope: String,
    /// Claim with the list of group names.
    pub claim: String,
}

impl Default for DirectoryConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            scope: "directory".to_string(),
            claim: "directory_groups".to_string(),
        }
    }
}

/// Where game servers run.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(default, deny_unknown_fields)]
pub struct KubernetesConfig {
    /// Default namespace for game server workloads.
    pub namespace: String,
    /// `StorageClass` used when neither the request nor the template names one.
    pub default_storage_class: String,
}

impl Default for KubernetesConfig {
    fn default() -> Self {
        Self {
            namespace: "halcyon-games".to_string(),
            default_storage_class: "longhorn-game-fast".to_string(),
        }
    }
}

/// Built-in game templates.
#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(default, deny_unknown_fields)]
pub struct TemplatesConfig {
    /// Directory with `*.yaml` game templates, upserted into the database on startup
    /// (the image ships them in `/usr/share/halcyon/templates`).
    pub dir: Option<PathBuf>,
}

/// Per-user request limits.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(default, deny_unknown_fields)]
pub struct LimitsConfig {
    /// Server creations per user and minute.
    pub server_creates_per_min: u32,
}

impl Default for LimitsConfig {
    fn default() -> Self {
        Self {
            server_creates_per_min: 20,
        }
    }
}

/// Optional `LoadBalancer` endpoint seeded on startup when the `load_balancers` table is empty.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(default, deny_unknown_fields)]
pub struct LoadBalancerSeedConfig {
    pub name: String,
    pub slug: String,
    pub internal_ip: String,
    pub public_target: Option<String>,
    pub port_range_start: u16,
    pub port_range_end: u16,
    pub is_default: bool,
    pub allow_all_users: bool,
}

impl Default for LoadBalancerSeedConfig {
    fn default() -> Self {
        Self {
            name: "Primary".to_string(),
            slug: "primary".to_string(),
            internal_ip: String::new(),
            public_target: None,
            port_range_start: 25500,
            port_range_end: 25999,
            is_default: false,
            allow_all_users: true,
        }
    }
}

/// Networking defaults: shared `LoadBalancer` endpoints, fixed external port pool, and IP hiding.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(default, deny_unknown_fields)]
pub struct NetworkingConfig {
    /// Convenience `LoadBalancer` IP used to seed a default `primary` LB when `load_balancers` is empty.
    pub shared_load_balancer_ip: Option<String>,
    /// Inclusive start of the external port range allocated to exposed server ports.
    pub port_range_start: u16,
    /// Inclusive end of the external port range allocated to exposed server ports.
    pub port_range_end: u16,
    /// Hide raw internal cluster/LoadBalancer IPs in player-facing join addresses.
    pub hide_internal_ips: bool,
    /// Multiple `LoadBalancer` definitions seeded on first startup.
    pub load_balancers: Vec<LoadBalancerSeedConfig>,
}

impl Default for NetworkingConfig {
    fn default() -> Self {
        Self {
            shared_load_balancer_ip: None,
            port_range_start: 25500,
            port_range_end: 25999,
            hide_internal_ips: true,
            load_balancers: Vec::new(),
        }
    }
}

impl kronos_config::AppConfig for Config {
    const APP: &'static str = "halcyon";

    fn validate(&self, v: &mut Validator) {
        v.section("server", |v| self.server.validate(v));
        v.section("auth", |v| {
            self.auth.validate(v, self.server.public_url.is_some());
        });
        v.section("database", |v| self.database.validate(v, true));
        v.section("directory", |v| {
            v.check(
                !self.directory.enabled
                    || (self.auth.oidc.enabled && self.auth.oidc.client_secret.is_some()),
                "enabled",
                "needs auth.oidc with a client secret",
            );
        });
        v.section("kubernetes", |v| {
            v.check(
                is_dns_label(&self.kubernetes.namespace),
                "namespace",
                "must be a valid Kubernetes namespace name",
            );
        });
        v.section("dns", |v| {
            let zone = self.dns.zone.trim().trim_end_matches('.');
            if !zone.is_empty() {
                v.check(
                    zone.split('.').all(is_dns_label),
                    "zone",
                    "must be a domain like play.example.com",
                );
            } else if self.dns.enabled
                && !self.dns.cloudflare.enabled
                && !self.dns.unifi.enabled
            {
                v.check(false, "zone", "must be a domain like play.example.com");
            }
            if self.dns.enabled && !self.dns.cloudflare.enabled && self.dns.public.enabled {
                v.check(
                    !self.dns.public.target.trim().is_empty(),
                    "public.target",
                    "is required when public names are enabled (your public IP or a hostname for it)",
                );
            }
            if self.dns.unifi.enabled {
                let u = self.dns.unifi.url.trim();
                v.check(
                    u.starts_with("https://") || u.starts_with("http://"),
                    "unifi.url",
                    "must start with http:// or https://",
                );
                v.check(
                    !self.dns.unifi.site.trim().is_empty(),
                    "unifi.site",
                    "must not be empty",
                );
            }
        });
        v.section("networking", |v| {
            v.check(
                self.networking.port_range_start >= 1024
                    && self.networking.port_range_start <= self.networking.port_range_end,
                "port_range",
                "port_range_start must be >= 1024 and <= port_range_end",
            );
            if let Some(ip) = self.networking.shared_load_balancer_ip.as_deref()
                && !ip.trim().is_empty()
            {
                v.check(
                    ip.trim().parse::<std::net::IpAddr>().is_ok(),
                    "shared_load_balancer_ip",
                    "must be a valid IPv4 or IPv6 address",
                );
            }
            for (idx, lb) in self.networking.load_balancers.iter().enumerate() {
                v.check(
                    !lb.name.trim().is_empty() && is_dns_label(&lb.slug),
                    &format!("load_balancers[{idx}].slug"),
                    "slug must be lowercase a-z/0-9/hyphens and name must be non-empty",
                );
                v.check(
                    lb.internal_ip.trim().parse::<std::net::IpAddr>().is_ok(),
                    &format!("load_balancers[{idx}].internal_ip"),
                    "must be a valid IP address",
                );
                v.check(
                    lb.port_range_start >= 1024 && lb.port_range_start <= lb.port_range_end,
                    &format!("load_balancers[{idx}].port_range"),
                    "port_range_start must be >= 1024 and <= port_range_end",
                );
            }
        });
        v.section("limits", |v| {
            v.check(
                self.limits.server_creates_per_min > 0,
                "server_creates_per_min",
                "must be > 0",
            );
        });
    }
}

fn is_dns_label(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 63
        && s.bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        && !s.starts_with('-')
        && !s.ends_with('-')
}
