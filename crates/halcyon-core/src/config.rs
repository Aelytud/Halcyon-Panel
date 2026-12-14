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
    /// Server names published through external-dns. See `crate::dns`.
    pub dns: crate::dns::DnsConfig,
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

impl kronos_config::AppConfig for Config {
    const APP: &'static str = "halcyon";

    fn validate(&self, v: &mut Validator) {
        v.section("server", |v| self.server.validate(v));
        v.section("auth", |v| {
            self.auth.validate(v, self.server.public_url.is_some());
        });
        v.section("database", |v| self.database.validate(v, true));
        v.section("kubernetes", |v| {
            v.check(
                is_dns_label(&self.kubernetes.namespace),
                "namespace",
                "must be a valid Kubernetes namespace name",
            );
        });
        v.section("dns", |v| {
            if self.dns.enabled {
                v.check(
                    !self.dns.zone.trim().is_empty()
                        && self.dns.zone.trim().trim_end_matches('.').split('.').all(is_dns_label),
                    "zone",
                    "must be a domain like play.example.com",
                );
                v.check(
                    !self.dns.public.enabled || !self.dns.public.target.trim().is_empty(),
                    "public.target",
                    "is required when public names are enabled (your public IP or a hostname for it)",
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
