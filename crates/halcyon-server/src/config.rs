use std::net::SocketAddr;
use std::path::PathBuf;

use anyhow::bail;
use ipnet::IpNet;
use serde::Serialize;
use sha2::{Digest, Sha256};

const DEFAULT_DEV_SECRET: &str = "halcyon-change-me-in-production-32-bytes-minimum";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum AuthMode {
    Outpost,
    Oidc,
    Both,
    Dev,
}

impl AuthMode {
    pub fn parse(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "outpost" => Self::Outpost,
            "oidc" => Self::Oidc,
            "dev" => Self::Dev,
            _ => Self::Both,
        }
    }

    pub fn allows_outpost(&self) -> bool {
        matches!(self, Self::Outpost | Self::Both | Self::Dev)
    }

    pub fn allows_oidc(&self) -> bool {
        matches!(self, Self::Oidc | Self::Both)
    }
}

#[derive(Debug, Clone)]
pub struct Config {
    pub database_url: String,
    pub bind_addr: SocketAddr,
    pub auth_mode: AuthMode,
    pub trusted_proxy_cidrs: Vec<IpNet>,
    pub trusted_proxy_secret: Option<String>,
    pub session_secret: String,
    pub cookie_secure: bool,
    pub cors_origins: Vec<String>,
    pub log_level: String,
    pub log_format: String,
    pub oidc_issuer: Option<String>,
    pub oidc_client_id: Option<String>,
    pub oidc_client_secret: Option<String>,
    pub oidc_redirect_url: Option<String>,
    pub k8s_namespace: String,
    pub templates_dir: PathBuf,
    pub default_storage_class: String,
}

impl Config {
    pub fn from_env() -> anyhow::Result<Self> {
        let database_url = std::env::var("HALCYON_DATABASE_URL")
            .unwrap_or_else(|_| "postgres://halcyon:halcyon@127.0.0.1:5432/halcyon".to_string());
        let bind_addr: SocketAddr = std::env::var("HALCYON_BIND_ADDR")
            .unwrap_or_else(|_| "0.0.0.0:8080".to_string())
            .parse()?;
        let auth_mode = AuthMode::parse(
            &std::env::var("HALCYON_AUTH_MODE").unwrap_or_else(|_| "both".to_string()),
        );

        let cidrs_raw = std::env::var("HALCYON_TRUSTED_PROXY_CIDRS")
            .unwrap_or_else(|_| "127.0.0.1/32,10.0.0.0/8,172.16.0.0/12,192.168.0.0/16".to_string());
        let trusted_proxy_cidrs = cidrs_raw
            .split(',')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| s.parse::<IpNet>())
            .collect::<Result<Vec<_>, _>>()?;

        let trusted_proxy_secret = std::env::var("HALCYON_TRUSTED_PROXY_SECRET")
            .ok()
            .filter(|s| !s.trim().is_empty());

        let session_secret = std::env::var("HALCYON_SESSION_SECRET")
            .unwrap_or_else(|_| DEFAULT_DEV_SECRET.to_string());

        let cookie_secure = std::env::var("HALCYON_COOKIE_SECURE")
            .ok()
            .map(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "1" | "true" | "yes"))
            .unwrap_or(false);

        let cors_origins = std::env::var("HALCYON_CORS_ORIGINS")
            .unwrap_or_default()
            .split(',')
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect();

        let log_level = std::env::var("HALCYON_LOG_LEVEL").unwrap_or_else(|_| "info".to_string());
        let log_format =
            std::env::var("HALCYON_LOG_FORMAT").unwrap_or_else(|_| "pretty".to_string());

        let oidc_issuer = std::env::var("HALCYON_OIDC_ISSUER")
            .ok()
            .filter(|s| !s.is_empty());
        let oidc_client_id = std::env::var("HALCYON_OIDC_CLIENT_ID")
            .ok()
            .filter(|s| !s.is_empty());
        let oidc_client_secret = std::env::var("HALCYON_OIDC_CLIENT_SECRET")
            .ok()
            .filter(|s| !s.is_empty());
        let oidc_redirect_url = std::env::var("HALCYON_OIDC_REDIRECT_URL")
            .ok()
            .filter(|s| !s.is_empty());

        let k8s_namespace =
            std::env::var("HALCYON_K8S_NAMESPACE").unwrap_or_else(|_| "halcyon-games".to_string());
        let templates_dir = PathBuf::from(
            std::env::var("HALCYON_TEMPLATES_DIR").unwrap_or_else(|_| "./templates".to_string()),
        );
        let default_storage_class = std::env::var("HALCYON_DEFAULT_STORAGE_CLASS")
            .unwrap_or_else(|_| "longhorn-game-fast".to_string());

        Ok(Self {
            database_url,
            bind_addr,
            auth_mode,
            trusted_proxy_cidrs,
            trusted_proxy_secret,
            session_secret,
            cookie_secure,
            cors_origins,
            log_level,
            log_format,
            oidc_issuer,
            oidc_client_id,
            oidc_client_secret,
            oidc_redirect_url,
            k8s_namespace,
            templates_dir,
            default_storage_class,
        })
    }

    pub fn validate(&self) -> anyhow::Result<()> {
        if self.auth_mode != AuthMode::Dev {
            if self.session_secret.trim().len() < 16 || self.session_secret == DEFAULT_DEV_SECRET {
                bail!(
                    "HALCYON_SESSION_SECRET must be set to a non-default secret (>= 16 chars) when HALCYON_AUTH_MODE != dev"
                );
            }
            if self.auth_mode.allows_outpost() && self.trusted_proxy_cidrs.is_empty() {
                bail!("HALCYON_TRUSTED_PROXY_CIDRS must not be empty when outpost auth is enabled");
            }
        }
        if self.auth_mode == AuthMode::Oidc
            && (self.oidc_issuer.is_none()
                || self.oidc_client_id.is_none()
                || self.oidc_redirect_url.is_none())
        {
            bail!(
                "HALCYON_AUTH_MODE=oidc requires HALCYON_OIDC_ISSUER, HALCYON_OIDC_CLIENT_ID, and HALCYON_OIDC_REDIRECT_URL"
            );
        }
        Ok(())
    }

    pub fn cookie_key(&self) -> [u8; 32] {
        let mut hasher = Sha256::new();
        hasher.update(b"halcyon-cookie-key-v1:");
        hasher.update(self.session_secret.as_bytes());
        hasher.finalize().into()
    }
}
