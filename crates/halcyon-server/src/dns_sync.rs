use std::time::Duration;

use halcyon_core::{DnsConfig, DnsScope, ServerDns};
use reqwest::Client;
use serde::{Deserialize, Serialize};
use tracing::warn;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CloudflareZone {
    pub id: String,
    pub name: String,
}

#[derive(Debug, Deserialize)]
struct CfListResponse<T> {
    success: bool,
    #[serde(default)]
    result: Vec<T>,
    #[serde(default)]
    errors: Vec<serde_json::Value>,
}

#[derive(Debug, Default, Deserialize)]
struct CfRecord {
    id: String,
    name: String,
    content: Option<String>,
    ttl: Option<u32>,
    data: Option<serde_json::Value>,
}

#[derive(Debug, Deserialize)]
struct UnifiListResponse<T> {
    #[serde(default)]
    data: Vec<T>,
}

#[derive(Debug, Default, Deserialize)]
struct UnifiSite {
    id: String,
    #[serde(rename = "internalReference")]
    internal_reference: String,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct UnifiDnsPolicy {
    id: String,
    #[serde(rename = "type")]
    kind: String,
    domain: String,
    ipv4_address: Option<String>,
    ipv6_address: Option<String>,
    target: Option<String>,
    port: Option<i32>,
    ttl_seconds: Option<u32>,
}

/// Synchronizes server DNS records directly with Cloudflare (public) and `UniFi` (internal).
#[derive(Clone)]
pub struct DnsSyncService {
    cfg: DnsConfig,
    http: Client,
    unifi_http: Client,
}

impl DnsSyncService {
    #[must_use]
    pub fn new(cfg: DnsConfig) -> Self {
        let http = Client::builder()
            .timeout(Duration::from_secs(12))
            .build()
            .unwrap_or_else(|_| Client::new());
        let unifi_http = Client::builder()
            .timeout(Duration::from_secs(12))
            .danger_accept_invalid_certs(cfg.unifi.insecure_tls)
            .build()
            .unwrap_or_else(|_| Client::new());
        Self {
            cfg,
            http,
            unifi_http,
        }
    }

    pub fn cloudflare_configured(&self) -> bool {
        self.cfg.cloudflare.enabled
            && self
                .cfg
                .cloudflare
                .api_token
                .as_deref()
                .is_some_and(|t| !t.trim().is_empty())
    }

    pub fn unifi_configured(&self) -> bool {
        self.cfg.unifi.enabled
            && !self.cfg.unifi.url.trim().is_empty()
            && self
                .cfg
                .unifi
                .api_key
                .as_deref()
                .is_some_and(|k| !k.trim().is_empty())
    }

    fn cf_token(&self) -> Option<&str> {
        self.cfg
            .cloudflare
            .api_token
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
    }

    fn unifi_key(&self) -> Option<&str> {
        self.cfg
            .unifi
            .api_key
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
    }

    pub async fn list_cloudflare_zones(&self) -> Result<Vec<CloudflareZone>, String> {
        let Some(token) = self.cf_token() else {
            return Err("Cloudflare API token is not configured".to_string());
        };
        if !self.cfg.cloudflare.enabled {
            return Err("Cloudflare DNS integration is disabled".to_string());
        }
        let resp = self
            .http
            .get("https://api.cloudflare.com/client/v4/zones?status=active&per_page=50")
            .bearer_auth(token)
            .send()
            .await
            .map_err(|e| format!("Cloudflare request failed: {e}"))?;
        let status = resp.status();
        let body: CfListResponse<CloudflareZone> = resp
            .json()
            .await
            .map_err(|e| format!("invalid Cloudflare response ({status}): {e}"))?;
        if !body.success {
            return Err(format!("Cloudflare API returned errors: {:?}", body.errors));
        }
        Ok(body.result)
    }

    pub async fn resolve_cloudflare_zone_id(&self, name: &str) -> Result<Option<String>, String> {
        let target = name.trim().trim_end_matches('.').to_ascii_lowercase();
        let zones = self.list_cloudflare_zones().await?;
        let matched = zones
            .into_iter()
            .filter(|z| {
                let zn = z.name.trim_end_matches('.').to_ascii_lowercase();
                target == zn || target.ends_with(&format!(".{zn}"))
            })
            .max_by_key(|z| z.name.len());
        Ok(matched.map(|z| z.id))
    }

    /// Synchronizes both Cloudflare (public) and `UniFi` (internal) records for a server,
    /// returning any non-fatal provider warning strings.
    pub async fn sync_server(
        &self,
        old_fqdn: Option<&str>,
        old_srv_name: Option<&str>,
        plan: Option<&ServerDns>,
        cloudflare_zone_id: Option<&str>,
        sync_public: bool,
        sync_internal: bool,
    ) -> Vec<String> {
        let mut warnings = Vec::new();
        if sync_public
            && self.cloudflare_configured()
            && let Err(err) = self
                .sync_cloudflare(old_fqdn, old_srv_name, plan, cloudflare_zone_id)
                .await
        {
            warn!(error = %err, "Cloudflare DNS sync failed");
            warnings.push(format!("Cloudflare DNS sync warning: {err}"));
        }
        if sync_internal
            && self.unifi_configured()
            && let Err(err) = self.sync_unifi(old_fqdn, old_srv_name, plan).await
        {
            warn!(error = %err, "UniFi DNS sync failed");
            warnings.push(format!("UniFi DNS sync warning: {err}"));
        }
        warnings
    }

    async fn sync_cloudflare(
        &self,
        old_fqdn: Option<&str>,
        old_srv_name: Option<&str>,
        plan: Option<&ServerDns>,
        explicit_zone_id: Option<&str>,
    ) -> Result<(), String> {
        let token = self
            .cf_token()
            .ok_or_else(|| "Cloudflare API token missing".to_string())?;

        // Clean up old records when removed or hostname changed.
        let new_fqdn = plan.map(|p| p.hostname.as_str());
        let new_srv_name = plan.and_then(|p| {
            p.records
                .iter()
                .find(|r| r.scope == DnsScope::Public && r.kind == "SRV")
                .map(|r| r.name.as_str())
        });

        if let Some(old) = old_fqdn.filter(|o| {
            Some(*o) != new_fqdn
                || plan.is_none_or(|p| !p.records.iter().any(|r| r.scope == DnsScope::Public))
        }) && let Some(zid) = self.resolve_zone_for(old, explicit_zone_id).await?
        {
            self.cf_delete_by_name(token, &zid, old, &["A", "CNAME"])
                .await?;
        }
        if let Some(old_srv) = old_srv_name.filter(|o| {
            Some(*o) != new_srv_name
                || plan.is_none_or(|p| {
                    !p.records
                        .iter()
                        .any(|r| r.scope == DnsScope::Public && r.kind == "SRV")
                })
        }) && let Some(zid) = self.resolve_zone_for(old_srv, explicit_zone_id).await?
        {
            self.cf_delete_by_name(token, &zid, old_srv, &["SRV"])
                .await?;
        }

        let Some(plan) = plan else {
            return Ok(());
        };
        if plan.problem.is_some() {
            return Ok(());
        }
        let pub_records: Vec<_> = plan
            .records
            .iter()
            .filter(|r| r.scope == DnsScope::Public && r.value.is_some())
            .collect();
        if pub_records.is_empty() {
            return Ok(());
        }
        let Some(zone_id) = self
            .resolve_zone_for(&plan.hostname, explicit_zone_id)
            .await?
        else {
            return Err(format!(
                "no active Cloudflare zone matches {}",
                plan.hostname
            ));
        };

        for rec in pub_records {
            let Some(val) = rec.value.as_deref() else {
                continue;
            };
            if rec.kind == "A" || rec.kind == "CNAME" {
                let other = if rec.kind == "A" { "CNAME" } else { "A" };
                self.cf_delete_by_name(token, &zone_id, &rec.name, &[other])
                    .await?;
                self.cf_upsert_address(token, &zone_id, &rec.kind, &rec.name, val, rec.ttl)
                    .await?;
            } else if rec.kind == "SRV" {
                // val format: "0 5 <port> <hostname>."
                let parts: Vec<&str> = val.split_whitespace().collect();
                let labels: Vec<&str> = rec.name.split('.').collect();
                if parts.len() >= 4
                    && labels.len() >= 3
                    && let Ok(port) = parts[2].parse::<u16>()
                {
                    let service = labels[0];
                    let proto = labels[1];
                    let payload = serde_json::json!({
                        "type": "SRV",
                        "name": rec.name,
                        "ttl": rec.ttl,
                        "proxied": false,
                        "data": {
                            "service": service,
                            "proto": proto,
                            "name": plan.hostname,
                            "priority": 0,
                            "weight": 5,
                            "port": port,
                            "target": plan.hostname,
                        }
                    });
                    self.cf_upsert_srv(token, &zone_id, &rec.name, port, payload)
                        .await?;
                }
            }
        }
        Ok(())
    }

    async fn resolve_zone_for(
        &self,
        fqdn: &str,
        preferred_zone_id: Option<&str>,
    ) -> Result<Option<String>, String> {
        if let Some(id) = preferred_zone_id.map(str::trim).filter(|s| !s.is_empty()) {
            return Ok(Some(id.to_string()));
        }
        self.resolve_cloudflare_zone_id(fqdn).await
    }

    async fn cf_list_records(
        &self,
        token: &str,
        zone_id: &str,
        name: &str,
        kind: &str,
    ) -> Result<Vec<CfRecord>, String> {
        let url = format!(
            "https://api.cloudflare.com/client/v4/zones/{zone_id}/dns_records?name={name}&type={kind}"
        );
        let resp = self
            .http
            .get(url)
            .bearer_auth(token)
            .send()
            .await
            .map_err(|e| format!("Cloudflare list failed: {e}"))?;
        let body: CfListResponse<CfRecord> = resp
            .json()
            .await
            .map_err(|e| format!("Cloudflare list parse failed: {e}"))?;
        if !body.success {
            return Err(format!("Cloudflare list failed: {:?}", body.errors));
        }
        Ok(body.result)
    }

    async fn cf_delete_by_name(
        &self,
        token: &str,
        zone_id: &str,
        name: &str,
        kinds: &[&str],
    ) -> Result<(), String> {
        for kind in kinds {
            for rec in self.cf_list_records(token, zone_id, name, kind).await? {
                if rec.name.eq_ignore_ascii_case(name) {
                    let url = format!(
                        "https://api.cloudflare.com/client/v4/zones/{zone_id}/dns_records/{}",
                        rec.id
                    );
                    let _ = self.http.delete(url).bearer_auth(token).send().await;
                }
            }
        }
        Ok(())
    }

    async fn cf_upsert_address(
        &self,
        token: &str,
        zone_id: &str,
        kind: &str,
        name: &str,
        content: &str,
        ttl: u32,
    ) -> Result<(), String> {
        let existing = self.cf_list_records(token, zone_id, name, kind).await?;
        let payload = serde_json::json!({
            "type": kind,
            "name": name,
            "content": content,
            "ttl": ttl,
            "proxied": false
        });
        if let Some(first) = existing.first() {
            if first.content.as_deref() == Some(content) && first.ttl == Some(ttl) {
                return Ok(());
            }
            let url = format!(
                "https://api.cloudflare.com/client/v4/zones/{zone_id}/dns_records/{}",
                first.id
            );
            let resp = self
                .http
                .put(url)
                .bearer_auth(token)
                .json(&payload)
                .send()
                .await
                .map_err(|e| format!("Cloudflare update failed: {e}"))?;
            if !resp.status().is_success() {
                return Err(format!("Cloudflare update returned {}", resp.status()));
            }
        } else {
            let url = format!("https://api.cloudflare.com/client/v4/zones/{zone_id}/dns_records");
            let resp = self
                .http
                .post(url)
                .bearer_auth(token)
                .json(&payload)
                .send()
                .await
                .map_err(|e| format!("Cloudflare create failed: {e}"))?;
            if !resp.status().is_success() {
                return Err(format!("Cloudflare create returned {}", resp.status()));
            }
        }
        Ok(())
    }

    async fn cf_upsert_srv(
        &self,
        token: &str,
        zone_id: &str,
        name: &str,
        port: u16,
        payload: serde_json::Value,
    ) -> Result<(), String> {
        let existing = self.cf_list_records(token, zone_id, name, "SRV").await?;
        if let Some(first) = existing.first() {
            let current_port = first
                .data
                .as_ref()
                .and_then(|d| d.get("port"))
                .and_then(serde_json::Value::as_u64)
                .and_then(|p| u16::try_from(p).ok());
            if current_port == Some(port) {
                return Ok(());
            }
            let url = format!(
                "https://api.cloudflare.com/client/v4/zones/{zone_id}/dns_records/{}",
                first.id
            );
            let resp = self
                .http
                .put(url)
                .bearer_auth(token)
                .json(&payload)
                .send()
                .await
                .map_err(|e| format!("Cloudflare SRV update failed: {e}"))?;
            if !resp.status().is_success() {
                return Err(format!("Cloudflare SRV update returned {}", resp.status()));
            }
        } else {
            let url = format!("https://api.cloudflare.com/client/v4/zones/{zone_id}/dns_records");
            let resp = self
                .http
                .post(url)
                .bearer_auth(token)
                .json(&payload)
                .send()
                .await
                .map_err(|e| format!("Cloudflare SRV create failed: {e}"))?;
            if !resp.status().is_success() {
                return Err(format!("Cloudflare SRV create returned {}", resp.status()));
            }
        }
        Ok(())
    }

    async fn sync_unifi(
        &self,
        old_fqdn: Option<&str>,
        old_srv_name: Option<&str>,
        plan: Option<&ServerDns>,
    ) -> Result<(), String> {
        let key = self
            .unifi_key()
            .ok_or_else(|| "UniFi API key missing".to_string())?;
        let base = format!(
            "{}/proxy/network/integration/v1",
            self.cfg.unifi.url.trim().trim_end_matches('/')
        );

        let sites_resp = self
            .unifi_http
            .get(format!("{base}/v1/sites?limit=200"))
            .header("X-API-KEY", key)
            .send()
            .await
            .map_err(|e| format!("UniFi sites request failed: {e}"))?;
        let sites: UnifiListResponse<UnifiSite> = sites_resp
            .json()
            .await
            .map_err(|e| format!("invalid UniFi sites response: {e}"))?;
        let site_id = sites
            .data
            .into_iter()
            .find(|s| s.internal_reference == self.cfg.unifi.site)
            .map(|s| s.id)
            .ok_or_else(|| format!("UniFi site '{}' not found", self.cfg.unifi.site))?;

        let policies_url = format!("{base}/v1/sites/{site_id}/dns/policies");
        let existing_resp = self
            .unifi_http
            .get(format!("{policies_url}?limit=200"))
            .header("X-API-KEY", key)
            .send()
            .await
            .map_err(|e| format!("UniFi policies request failed: {e}"))?;
        let existing: UnifiListResponse<UnifiDnsPolicy> = existing_resp
            .json()
            .await
            .map_err(|e| format!("invalid UniFi policies response: {e}"))?;

        let new_fqdn = plan.map(|p| p.hostname.as_str());
        let new_srv_name = plan.and_then(|p| {
            p.records
                .iter()
                .find(|r| r.scope == DnsScope::Internal && r.kind == "SRV")
                .map(|r| r.name.as_str())
        });

        for pol in &existing.data {
            let remove_addr = old_fqdn.is_some_and(|old| {
                pol.domain.eq_ignore_ascii_case(old)
                    && (pol.kind == "A_RECORD" || pol.kind == "AAAA_RECORD")
                    && (Some(old) != new_fqdn
                        || plan.is_none_or(|p| {
                            !p.records
                                .iter()
                                .any(|r| r.scope == DnsScope::Internal && r.kind != "SRV")
                        }))
            });
            let remove_srv = old_srv_name.is_some_and(|old| {
                pol.domain.eq_ignore_ascii_case(old)
                    && pol.kind == "SRV_RECORD"
                    && (Some(old) != new_srv_name
                        || plan.is_none_or(|p| {
                            !p.records
                                .iter()
                                .any(|r| r.scope == DnsScope::Internal && r.kind == "SRV")
                        }))
            });
            if remove_addr || remove_srv {
                let _ = self
                    .unifi_http
                    .delete(format!("{policies_url}/{}", pol.id))
                    .header("X-API-KEY", key)
                    .send()
                    .await;
            }
        }

        let Some(plan) = plan else {
            return Ok(());
        };
        if plan.problem.is_some() {
            return Ok(());
        }
        for rec in plan
            .records
            .iter()
            .filter(|r| r.scope == DnsScope::Internal)
        {
            let Some(val) = rec.value.as_deref() else {
                continue;
            };
            if rec.kind == "SRV" {
                let parts: Vec<&str> = val.split_whitespace().collect();
                let Some(port) = parts.get(2).and_then(|s| s.parse::<i32>().ok()) else {
                    continue;
                };
                let body = serde_json::json!({
                    "type": "SRV_RECORD",
                    "enabled": true,
                    "domain": rec.name,
                    "target": plan.hostname,
                    "port": port,
                    "priority": 0,
                    "weight": 5,
                    "ttlSeconds": rec.ttl,
                });
                let current = existing
                    .data
                    .iter()
                    .find(|p| p.kind == "SRV_RECORD" && p.domain.eq_ignore_ascii_case(&rec.name));
                if let Some(cur) = current {
                    if cur.target.as_deref() == Some(plan.hostname.as_str())
                        && cur.port == Some(port)
                        && cur.ttl_seconds == Some(rec.ttl)
                    {
                        continue;
                    }
                    self.unifi_upsert(&policies_url, key, Some(&cur.id), &body)
                        .await?;
                } else {
                    self.unifi_upsert(&policies_url, key, None, &body).await?;
                }
            } else if let Ok(ip) = val.parse::<std::net::IpAddr>() {
                let (kind, addr_key) = match ip {
                    std::net::IpAddr::V4(_) => ("A_RECORD", "ipv4Address"),
                    std::net::IpAddr::V6(_) => ("AAAA_RECORD", "ipv6Address"),
                };
                let mut body = serde_json::Map::new();
                body.insert("type".to_string(), serde_json::json!(kind));
                body.insert("enabled".to_string(), serde_json::json!(true));
                body.insert("domain".to_string(), serde_json::json!(rec.name));
                body.insert(addr_key.to_string(), serde_json::json!(val));
                body.insert("ttlSeconds".to_string(), serde_json::json!(rec.ttl));
                let body = serde_json::Value::Object(body);

                let current = existing
                    .data
                    .iter()
                    .find(|p| p.kind == kind && p.domain.eq_ignore_ascii_case(&rec.name));
                if let Some(cur) = current {
                    let cur_ip = if kind == "A_RECORD" {
                        cur.ipv4_address.as_deref()
                    } else {
                        cur.ipv6_address.as_deref()
                    };
                    if cur_ip == Some(val) && cur.ttl_seconds == Some(rec.ttl) {
                        continue;
                    }
                    self.unifi_upsert(&policies_url, key, Some(&cur.id), &body)
                        .await?;
                } else {
                    self.unifi_upsert(&policies_url, key, None, &body).await?;
                }
            }
        }
        Ok(())
    }

    async fn unifi_upsert(
        &self,
        policies_url: &str,
        key: &str,
        id: Option<&str>,
        body: &serde_json::Value,
    ) -> Result<(), String> {
        let req = match id {
            Some(pid) => self.unifi_http.put(format!("{policies_url}/{pid}")),
            None => self.unifi_http.post(policies_url),
        };
        let resp = req
            .header("X-API-KEY", key)
            .json(body)
            .send()
            .await
            .map_err(|e| format!("UniFi policy write failed: {e}"))?;
        if !resp.status().is_success() {
            return Err(format!("UniFi policy write returned {}", resp.status()));
        }
        Ok(())
    }
}
