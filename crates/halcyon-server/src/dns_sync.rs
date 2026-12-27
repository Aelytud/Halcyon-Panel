use std::time::Duration;

use halcyon_core::{DnsConfig, DnsScope, ServerDns};
use reqwest::Client;
use serde::{Deserialize, Serialize};
use tracing::warn;

/// Comment on every Cloudflare record Halcyon writes. Records without it belong to someone else
/// and are neither changed nor deleted.
const CF_MARK: &str = "Managed by Halcyon";
const CF_API: &str = "https://api.cloudflare.com/client/v4";
const CF_PAGE: usize = 50;
const UNIFI_PAGE: usize = 200;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CloudflareZone {
    pub id: String,
    pub name: String,
}

#[derive(Debug, Deserialize)]
#[serde(bound(deserialize = "T: Deserialize<'de>"))]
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
    #[serde(rename = "type")]
    kind: String,
    content: Option<String>,
    ttl: Option<u32>,
    data: Option<serde_json::Value>,
    comment: Option<String>,
}

impl CfRecord {
    fn is_ours(&self) -> bool {
        self.comment.as_deref() == Some(CF_MARK)
    }

    /// An existing SRV record already says `port` at `target`.
    fn srv_matches(&self, port: u16, target: &str) -> bool {
        let Some(data) = self.data.as_ref() else {
            return false;
        };
        data["port"].as_u64() == Some(u64::from(port))
            && data["target"]
                .as_str()
                .is_some_and(|t| t.trim_end_matches('.').eq_ignore_ascii_case(target))
    }
}

#[derive(Debug, Deserialize)]
#[serde(bound(deserialize = "T: Deserialize<'de>"))]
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

impl UnifiDnsPolicy {
    /// The address of an A or AAAA record.
    fn address(&self) -> Option<&str> {
        match self.kind.as_str() {
            "A_RECORD" => self.ipv4_address.as_deref(),
            "AAAA_RECORD" => self.ipv6_address.as_deref(),
            _ => None,
        }
    }
}

/// What came of a sync: `problems` are sentences for the person who set the name.
#[derive(Debug, Default)]
pub struct DnsSyncOutcome {
    pub problems: Vec<String>,
    /// The home records are as planned, so the planned address is now Halcyon's own.
    pub home_written: bool,
}

/// Reads a Cloudflare answer; its error texts go to the caller.
async fn cf_result<T: serde::de::DeserializeOwned>(
    resp: reqwest::Response,
) -> Result<Vec<T>, String> {
    let status = resp.status();
    let body: CfListResponse<T> = resp
        .json()
        .await
        .map_err(|e| format!("invalid Cloudflare response ({status}): {e}"))?;
    if body.success {
        Ok(body.result)
    } else {
        Err(format!(
            "Cloudflare refused ({status}): {}",
            cf_errors(&body.errors)
        ))
    }
}

fn cf_errors(errors: &[serde_json::Value]) -> String {
    let texts: Vec<&str> = errors
        .iter()
        .filter_map(|e| e["message"].as_str())
        .collect();
    if texts.is_empty() {
        "no reason given".to_string()
    } else {
        texts.join("; ")
    }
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
        let mut zones = Vec::new();
        for page in 1.. {
            let resp = self
                .http
                .get(format!(
                    "{CF_API}/zones?status=active&order=name&per_page={CF_PAGE}&page={page}"
                ))
                .bearer_auth(token)
                .send()
                .await
                .map_err(|e| format!("Cloudflare request failed: {}", e.without_url()))?;
            let batch: Vec<CloudflareZone> = cf_result(resp).await?;
            let last = batch.len() < CF_PAGE;
            // Zones for reverse lookups hold no names a player could type.
            zones.extend(
                batch
                    .into_iter()
                    .filter(|z| z.name.rsplit('.').next() != Some("arpa")),
            );
            if last {
                break;
            }
        }
        Ok(zones)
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

    /// Brings the records of a server at Cloudflare (public) and `UniFi` (home network) in line
    /// with its plan. `home_ip` is the address Halcyon last wrote at `UniFi` for this server: only
    /// a record with that address is its own.
    pub async fn sync_server(
        &self,
        old_fqdn: Option<&str>,
        old_srv_name: Option<&str>,
        plan: Option<&ServerDns>,
        cloudflare_zone_id: Option<&str>,
        home_ip: Option<&str>,
    ) -> DnsSyncOutcome {
        let public = async {
            if !self.cloudflare_configured() {
                return None;
            }
            self.sync_cloudflare(old_fqdn, old_srv_name, plan, cloudflare_zone_id)
                .await
                .inspect_err(|err| warn!(error = %err, "Cloudflare DNS sync failed"))
                .err()
        };
        let home = async {
            if !self.unifi_configured() {
                return (None, false);
            }
            match self.sync_unifi(old_fqdn, old_srv_name, plan, home_ip).await {
                Ok(()) => (None, true),
                Err(err) => {
                    warn!(error = %err, "UniFi DNS sync failed");
                    (Some(err), false)
                }
            }
        };
        let (public, (home, home_written)) = tokio::join!(public, home);
        DnsSyncOutcome {
            problems: public.into_iter().chain(home).collect(),
            home_written,
        }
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
            self.cf_delete_by_name(token, &zid, old, &["A", "AAAA", "CNAME"])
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

        let srv = pub_records.iter().find(|r| r.kind == "SRV");
        let Some(address) = pub_records.iter().find(|r| r.kind != "SRV") else {
            return Ok(());
        };
        let target = address.value.as_deref().unwrap_or_default();

        // The name may already have an address, for example of a website. That record stays; a game
        // with SRV lookup only needs the SRV record beside it.
        let existing = self
            .cf_list_records(token, &zone_id, &address.name)
            .await?
            .into_iter()
            .filter(|r| matches!(r.kind.as_str(), "A" | "AAAA" | "CNAME"))
            .collect::<Vec<_>>();
        let foreign = existing.iter().find(|r| !r.is_ours());
        let mut srv_target = plan.hostname.as_str();
        if let Some(foreign) = foreign {
            if srv.is_none() || target.parse::<std::net::IpAddr>().is_ok() {
                return Err(format!(
                    "{} already has a {} record in Cloudflare that Halcyon did not create. Pick another name or delete that record.",
                    address.name, foreign.kind
                ));
            }
            srv_target = target;
        } else {
            let (same, other): (Vec<_>, Vec<_>) =
                existing.iter().partition(|r| r.kind == address.kind);
            for rec in other.iter().chain(same.iter().skip(1)) {
                self.cf_delete(token, &zone_id, &rec.id).await?;
            }
            let current = same.first();
            if current
                .is_none_or(|r| r.content.as_deref() != Some(target) || r.ttl != Some(address.ttl))
            {
                let payload = serde_json::json!({
                    "type": address.kind,
                    "name": address.name,
                    "content": target,
                    "ttl": address.ttl,
                    "proxied": false,
                    "comment": CF_MARK,
                });
                self.cf_write(token, &zone_id, current.map(|r| r.id.as_str()), &payload)
                    .await?;
            }
        }

        // SRV value: "0 5 <port> <hostname>."
        if let Some(srv) = srv
            && let Some(port) = srv
                .value
                .as_deref()
                .and_then(|v| v.split_whitespace().nth(2))
                .and_then(|p| p.parse::<u16>().ok())
        {
            let existing = self
                .cf_list_records(token, &zone_id, &srv.name)
                .await?
                .into_iter()
                .filter(|r| r.kind == "SRV")
                .collect::<Vec<_>>();
            if existing.iter().any(|r| !r.is_ours()) {
                return Err(format!(
                    "{} already has an SRV record in Cloudflare that Halcyon did not create. Pick another name or delete that record.",
                    srv.name
                ));
            }
            let current = existing.first();
            if current.is_none_or(|r| !r.srv_matches(port, srv_target) || r.ttl != Some(srv.ttl)) {
                let payload = serde_json::json!({
                    "type": "SRV",
                    "name": srv.name,
                    "ttl": srv.ttl,
                    "comment": CF_MARK,
                    "data": { "priority": 0, "weight": 5, "port": port, "target": srv_target },
                });
                self.cf_write(token, &zone_id, current.map(|r| r.id.as_str()), &payload)
                    .await?;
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
    ) -> Result<Vec<CfRecord>, String> {
        let resp = self
            .http
            .get(format!("{CF_API}/zones/{zone_id}/dns_records"))
            .query(&[("name", name), ("per_page", "100")])
            .bearer_auth(token)
            .send()
            .await
            .map_err(|e| format!("Cloudflare request failed: {}", e.without_url()))?;
        let mut records: Vec<CfRecord> = cf_result(resp).await?;
        records.retain(|r| r.name.eq_ignore_ascii_case(name));
        Ok(records)
    }

    /// Deletes Halcyon's own records of these kinds; others with the same name stay.
    async fn cf_delete_by_name(
        &self,
        token: &str,
        zone_id: &str,
        name: &str,
        kinds: &[&str],
    ) -> Result<(), String> {
        for rec in self.cf_list_records(token, zone_id, name).await? {
            if rec.is_ours() && kinds.contains(&rec.kind.as_str()) {
                self.cf_delete(token, zone_id, &rec.id).await?;
            }
        }
        Ok(())
    }

    async fn cf_delete(&self, token: &str, zone_id: &str, id: &str) -> Result<(), String> {
        let resp = self
            .http
            .delete(format!("{CF_API}/zones/{zone_id}/dns_records/{id}"))
            .bearer_auth(token)
            .send()
            .await
            .map_err(|e| format!("Cloudflare request failed: {}", e.without_url()))?;
        let status = resp.status();
        if status.is_success() || status == reqwest::StatusCode::NOT_FOUND {
            Ok(())
        } else {
            Err(format!("Cloudflare did not delete a record ({status})"))
        }
    }

    /// Creates a record, or replaces the one with this id.
    async fn cf_write(
        &self,
        token: &str,
        zone_id: &str,
        id: Option<&str>,
        payload: &serde_json::Value,
    ) -> Result<(), String> {
        let base = format!("{CF_API}/zones/{zone_id}/dns_records");
        let req = match id {
            Some(id) => self.http.put(format!("{base}/{id}")),
            None => self.http.post(base),
        };
        let resp = req
            .bearer_auth(token)
            .json(payload)
            .send()
            .await
            .map_err(|e| format!("Cloudflare request failed: {}", e.without_url()))?;
        let status = resp.status();
        if status.is_success() {
            return Ok(());
        }
        let body: serde_json::Value = resp.json().await.unwrap_or_default();
        Err(format!(
            "Cloudflare did not accept the record ({status}): {}",
            cf_errors(body["errors"].as_array().map_or(&[], Vec::as_slice))
        ))
    }

    async fn sync_unifi(
        &self,
        old_fqdn: Option<&str>,
        old_srv_name: Option<&str>,
        plan: Option<&ServerDns>,
        home_ip: Option<&str>,
    ) -> Result<(), String> {
        let key = self
            .unifi_key()
            .ok_or_else(|| "UniFi API key missing".to_string())?;
        let base = format!(
            "{}/proxy/network/integration/v1",
            self.cfg.unifi.url.trim().trim_end_matches('/')
        );
        let site_id = self
            .unifi_list::<UnifiSite>(&format!("{base}/sites"), key)
            .await?
            .into_iter()
            .find(|s| s.internal_reference == self.cfg.unifi.site)
            .map(|s| s.id)
            .ok_or_else(|| format!("UniFi site '{}' not found", self.cfg.unifi.site))?;
        let policies_url = format!("{base}/sites/{site_id}/dns/policies");
        let existing: Vec<UnifiDnsPolicy> = self.unifi_list(&policies_url, key).await?;

        let new_fqdn = plan.map(|p| p.hostname.as_str());
        let new_srv_name = plan.and_then(|p| {
            p.records
                .iter()
                .find(|r| r.scope == DnsScope::Internal && r.kind == "SRV")
                .map(|r| r.name.as_str())
        });

        for pol in &existing {
            let remove_addr = old_fqdn.is_some_and(|old| {
                pol.domain.eq_ignore_ascii_case(old)
                    && pol.address().is_some()
                    && pol.address() == home_ip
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
                    && pol.target.as_deref() == old_fqdn
                    && (Some(old) != new_srv_name
                        || plan.is_none_or(|p| {
                            !p.records
                                .iter()
                                .any(|r| r.scope == DnsScope::Internal && r.kind == "SRV")
                        }))
            });
            if remove_addr || remove_srv {
                let resp = self
                    .unifi_http
                    .delete(format!("{policies_url}/{}", pol.id))
                    .header("X-API-KEY", key)
                    .send()
                    .await
                    .map_err(|e| format!("UniFi request failed: {}", e.without_url()))?;
                if !resp.status().is_success() && resp.status() != reqwest::StatusCode::NOT_FOUND {
                    return Err(format!("UniFi did not delete a record ({})", resp.status()));
                }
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
                    .iter()
                    .find(|p| p.kind == "SRV_RECORD" && p.domain.eq_ignore_ascii_case(&rec.name));
                if let Some(cur) = current {
                    if cur.target.as_deref() != Some(plan.hostname.as_str()) {
                        return Err(format!(
                            "{} already has a record in the home network that Halcyon did not create. Pick another name or delete that record.",
                            rec.name
                        ));
                    }
                    if cur.port == Some(port) && cur.ttl_seconds == Some(rec.ttl) {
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
                    .iter()
                    .find(|p| p.kind == kind && p.domain.eq_ignore_ascii_case(&rec.name));
                if let Some(cur) = current {
                    let cur_ip = cur.address();
                    // The same address alone does not make it Halcyon's: it would be deleted with
                    // the server.
                    let own = home_ip.is_some()
                        && cur_ip == home_ip
                        && old_fqdn.is_some_and(|old| old.eq_ignore_ascii_case(&rec.name));
                    if !own {
                        return Err(format!(
                            "{} already has a record in the home network that Halcyon did not create. Pick another name or delete that record.",
                            rec.name
                        ));
                    }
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

    async fn unifi_list<T: serde::de::DeserializeOwned>(
        &self,
        url: &str,
        key: &str,
    ) -> Result<Vec<T>, String> {
        let mut all = Vec::new();
        loop {
            let resp = self
                .unifi_http
                .get(format!("{url}?offset={}&limit={UNIFI_PAGE}", all.len()))
                .header("X-API-KEY", key)
                .send()
                .await
                .map_err(|e| format!("UniFi request failed: {}", e.without_url()))?
                .error_for_status()
                .map_err(|e| format!("UniFi refused: {}", e.without_url()))?;
            let batch: UnifiListResponse<T> = resp
                .json()
                .await
                .map_err(|e| format!("invalid UniFi response: {}", e.without_url()))?;
            let last = batch.data.len() < UNIFI_PAGE;
            all.extend(batch.data);
            if last {
                return Ok(all);
            }
        }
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
            .map_err(|e| format!("UniFi policy write failed: {}", e.without_url()))?;
        if !resp.status().is_success() {
            return Err(format!("UniFi policy write returned {}", resp.status()));
        }
        Ok(())
    }
}
