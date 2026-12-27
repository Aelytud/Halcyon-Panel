use std::collections::HashMap;

use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use chrono::{DateTime, Utc};
use halcyon_core::dns::{is_valid_subdomain, is_valid_zone};
use halcyon_core::{Actor, Config, OwnerType};
use serde::{Deserialize, Serialize};
use sqlx::{PgPool, Row};
use uuid::Uuid;

use crate::actor::CurrentUser;
use crate::audit::record_audit;
use crate::dns_sync::CloudflareZone;
use crate::error::AppError;
use crate::state::AppState;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DnsDomainPermission {
    pub id: Uuid,
    pub domain_id: Uuid,
    pub principal_type: OwnerType,
    pub principal_id: Uuid,
    pub principal_name: String,
    pub allow_apex: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[allow(clippy::struct_excessive_bools)]
pub struct DnsDomain {
    pub id: Uuid,
    pub zone: String,
    pub cloudflare_zone_id: Option<String>,
    pub is_default: bool,
    pub allow_apex: bool,
    pub allow_all_users: bool,
    pub public_enabled: bool,
    /// Names under the zone that no server may use, with everything below them.
    pub reserved_names: Vec<String>,
    /// The group at the identity provider that Halcyon made for this domain.
    pub directory_group: Option<String>,
    /// Computed for the signed-in caller.
    pub can_use_apex: bool,
    pub permissions: Vec<DnsDomainPermission>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
#[allow(clippy::struct_excessive_bools)]
pub struct CreateDomainRequest {
    pub zone: String,
    pub cloudflare_zone_id: Option<String>,
    #[serde(default)]
    pub is_default: bool,
    #[serde(default)]
    pub allow_apex: bool,
    #[serde(default)]
    pub allow_all_users: bool,
    #[serde(default = "default_true")]
    pub public_enabled: bool,
    #[serde(default)]
    pub reserved_names: Vec<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateDomainRequest {
    pub cloudflare_zone_id: Option<String>,
    pub is_default: Option<bool>,
    pub allow_apex: Option<bool>,
    pub allow_all_users: Option<bool>,
    pub public_enabled: Option<bool>,
    pub reserved_names: Option<Vec<String>>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpsertDomainPermissionRequest {
    pub principal_type: OwnerType,
    pub principal_id: Uuid,
    #[serde(default)]
    pub allow_apex: bool,
}

fn default_true() -> bool {
    true
}

/// Seeds `dns.zone` from config on first boot when `dns_domains` is empty.
pub async fn seed_default_domain(db: &PgPool, cfg: &Config) -> Result<(), sqlx::Error> {
    let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM dns_domains")
        .fetch_one(db)
        .await?;
    if count > 0 {
        return Ok(());
    }
    let zone = cfg
        .dns
        .zone
        .trim()
        .trim_end_matches('.')
        .to_ascii_lowercase();
    if is_valid_zone(&zone) {
        sqlx::query(
            r"
            INSERT INTO dns_domains (zone, is_default, allow_apex, allow_all_users, public_enabled)
            VALUES ($1, TRUE, FALSE, TRUE, $2)
            ON CONFLICT (zone) DO NOTHING
            ",
        )
        .bind(&zone)
        .bind(cfg.dns.public.enabled || cfg.dns.cloudflare.enabled)
        .execute(db)
        .await?;
    }
    Ok(())
}

pub async fn load_all_domains(
    db: &PgPool,
    actor: Option<&Actor>,
) -> Result<Vec<DnsDomain>, AppError> {
    let rows = sqlx::query("SELECT * FROM dns_domains ORDER BY is_default DESC, zone ASC")
        .fetch_all(db)
        .await?;

    let perm_rows = sqlx::query(
        r"
        SELECT p.id, p.domain_id, p.principal_type, p.principal_id, p.allow_apex,
               COALESCE(u.username, g.authentik_group_name, p.principal_id::text) AS principal_name
        FROM dns_domain_permissions p
        LEFT JOIN users u ON p.principal_type = 'user' AND u.id = p.principal_id
        LEFT JOIN groups g ON p.principal_type = 'group' AND g.id = p.principal_id
        ORDER BY p.principal_type, principal_name
        ",
    )
    .fetch_all(db)
    .await?;

    let mut perms_map: HashMap<Uuid, Vec<DnsDomainPermission>> = HashMap::new();
    for pr in perm_rows {
        let ptype_str: String = pr.get("principal_type");
        let Some(principal_type) = OwnerType::parse(&ptype_str) else {
            continue;
        };
        let domain_id: Uuid = pr.get("domain_id");
        perms_map
            .entry(domain_id)
            .or_default()
            .push(DnsDomainPermission {
                id: pr.get("id"),
                domain_id,
                principal_type,
                principal_id: pr.get("principal_id"),
                principal_name: pr.get("principal_name"),
                allow_apex: pr.get("allow_apex"),
            });
    }

    Ok(rows
        .into_iter()
        .map(|r| {
            let id: Uuid = r.get("id");
            let allow_apex: bool = r.get("allow_apex");
            let allow_all_users: bool = r.get("allow_all_users");
            let perms = perms_map.remove(&id).unwrap_or_default();
            let can_use_apex = allow_apex
                && actor.is_some_and(|a| {
                    a.is_admin()
                        || allow_all_users
                        || perms.iter().any(|p| {
                            p.allow_apex
                                && match p.principal_type {
                                    OwnerType::User => p.principal_id == a.user_id,
                                    OwnerType::Group => a.group_ids.contains(&p.principal_id),
                                }
                        })
                });
            DnsDomain {
                id,
                zone: r.get("zone"),
                cloudflare_zone_id: r.get("cloudflare_zone_id"),
                is_default: r.get("is_default"),
                allow_apex,
                allow_all_users,
                public_enabled: r.get("public_enabled"),
                reserved_names: r.get("reserved_names"),
                directory_group: r.get("directory_group"),
                can_use_apex,
                permissions: perms,
                created_at: r.get("created_at"),
                updated_at: r.get("updated_at"),
            }
        })
        .collect())
}

pub async fn allowed_domains_for_actor(
    db: &PgPool,
    actor: &Actor,
) -> Result<Vec<DnsDomain>, AppError> {
    let all = load_all_domains(db, Some(actor)).await?;
    if actor.is_admin() {
        return Ok(all);
    }
    Ok(all
        .into_iter()
        .filter(|d| {
            d.allow_all_users
                || d.permissions.iter().any(|p| match p.principal_type {
                    OwnerType::User => p.principal_id == actor.user_id,
                    OwnerType::Group => actor.group_ids.contains(&p.principal_id),
                })
        })
        .map(DnsDomain::without_admin_details)
        .collect())
}

impl DnsDomain {
    /// Who else may use the domain is only for admins.
    fn without_admin_details(mut self) -> Self {
        self.permissions.clear();
        self.directory_group = None;
        self.cloudflare_zone_id = None;
        self
    }
}

#[derive(Debug, Clone)]
pub struct ResolvedDnsSelection {
    pub domain: Option<DnsDomain>,
    pub dns_name: Option<String>,
    pub dns_fqdn: Option<String>,
}

fn belongs_to_zone(name: &str, zone: &str) -> bool {
    name == zone
        || name
            .strip_suffix(zone)
            .is_some_and(|prefix| prefix.ends_with('.'))
}

const MAX_RESERVED: usize = 100;

/// Reserved names as they are stored: relative to the zone, lower case, sorted, each once.
/// `www`, `www.example.com` and `*.www.example.com` all mean `www`.
fn clean_reserved(names: &[String], zone: &str) -> Result<Vec<String>, AppError> {
    let mut clean = Vec::new();
    for raw in names {
        let name = raw.trim().trim_end_matches('.').to_ascii_lowercase();
        let name = name.strip_prefix("*.").unwrap_or(&name);
        let name = name
            .strip_suffix(zone)
            .and_then(|n| n.strip_suffix('.'))
            .unwrap_or(name);
        if name.is_empty() {
            continue;
        }
        if name == zone || !is_valid_subdomain(name) {
            return Err(AppError::BadRequestField(
                "reservedNames",
                format!("'{raw}' is not a subdomain of {zone}"),
            ));
        }
        clean.push(name.to_string());
    }
    clean.sort();
    clean.dedup();
    if clean.len() > MAX_RESERVED {
        return Err(AppError::BadRequestField(
            "reservedNames",
            format!("a domain can have at most {MAX_RESERVED} reserved subdomains"),
        ));
    }
    Ok(clean)
}

fn is_reserved(sub: &str, reserved: &[String]) -> bool {
    reserved.iter().any(|name| belongs_to_zone(sub, name))
}

/// Validates and resolves a domain + subdomain pair (or legacy `dns_name`) into an exact FQDN.
#[allow(clippy::too_many_arguments)]
pub async fn resolve_dns_selection(
    db: &PgPool,
    actor: &Actor,
    requested_domain_id: Option<Uuid>,
    requested_subdomain: Option<&str>,
    legacy_dns_name: Option<&str>,
    server_slug_or_name: &str,
    default_on_create: bool,
    except_server_id: Option<Uuid>,
    legacy_zone: &str,
) -> Result<ResolvedDnsSelection, AppError> {
    let all = load_all_domains(db, Some(actor)).await?;
    let permitted = allowed_domains_for_actor(db, actor).await?;

    // Determine target domain if a domain_id was passed or we want the default domain.
    let target_domain: Option<DnsDomain> = if let Some(did) = requested_domain_id {
        let found = all.iter().find(|d| d.id == did).cloned().ok_or_else(|| {
            AppError::BadRequestField("dnsDomainId", "selected domain does not exist".to_string())
        })?;
        if !actor.is_admin() && !permitted.iter().any(|p| p.id == did) {
            return Err(AppError::Forbidden(format!(
                "you do not have permission to use domain '{}'",
                found.zone
            )));
        }
        Some(found)
    } else if requested_subdomain.is_some() || legacy_dns_name.is_some() || default_on_create {
        permitted
            .iter()
            .find(|d| d.is_default)
            .cloned()
            .or_else(|| permitted.first().cloned())
    } else {
        None
    };

    // Subdomain string when caller provided an explicit field, or auto-default on create.
    let raw_sub = requested_subdomain.or(legacy_dns_name);
    let clean_sub: Option<String> = match (raw_sub, &target_domain, default_on_create) {
        (Some(raw), Some(_), _) => Some(raw.trim().trim_end_matches('.').to_ascii_lowercase()),
        (None, Some(_), true) => Some(halcyon_core::slugify(server_slug_or_name)),
        (Some(raw), None, _) => {
            let trimmed = raw.trim().trim_end_matches('.').to_ascii_lowercase();
            if trimmed.is_empty() {
                None
            } else {
                Some(trimmed)
            }
        }
        _ => None,
    };

    let Some(sub) = clean_sub else {
        return Ok(ResolvedDnsSelection {
            domain: None,
            dns_name: None,
            dns_fqdn: None,
        });
    };

    if let Some(domain) = target_domain {
        if sub.is_empty() {
            if !domain.allow_apex {
                return Err(AppError::BadRequestField(
                    "dnsName",
                    format!(
                        "root domain '{}' cannot be used without a subdomain",
                        domain.zone
                    ),
                ));
            }
            if !domain.can_use_apex {
                return Err(AppError::Forbidden(format!(
                    "you do not have permission to assign the root domain '{}'",
                    domain.zone
                )));
            }
        } else if !is_valid_subdomain(&sub) {
            return Err(AppError::BadRequestField(
                "dnsName",
                "subdomain may only use a-z, 0-9, hyphens, and dots".to_string(),
            ));
        }

        let fqdn = if sub.is_empty() {
            domain.zone.clone()
        } else {
            format!("{sub}.{}", domain.zone)
        };
        if fqdn.len() > 253 {
            return Err(AppError::BadRequestField(
                "dnsName",
                "address exceeds 253 characters".into(),
            ));
        }
        // Nested zones have their own access and apex rules.
        if all.iter().any(|other| {
            other.zone.len() > domain.zone.len() && belongs_to_zone(&fqdn, &other.zone)
        }) {
            return Err(AppError::Forbidden(
                "this name is managed under a separate domain".into(),
            ));
        }
        if is_reserved(&sub, &domain.reserved_names) {
            // A server that had the name before it was reserved keeps it.
            let is_own: bool = sqlx::query_scalar(
                "SELECT EXISTS(SELECT 1 FROM servers WHERE dns_fqdn = $1 AND id = $2)",
            )
            .bind(&fqdn)
            .bind(except_server_id)
            .fetch_one(db)
            .await?;
            if !is_own {
                return Err(AppError::BadRequestField(
                    "dnsName",
                    format!("{fqdn} is reserved"),
                ));
            }
        }
        let taken: Option<Uuid> = sqlx::query_scalar(
            "SELECT id FROM servers WHERE dns_fqdn = $1 AND ($2::uuid IS NULL OR id <> $2)",
        )
        .bind(&fqdn)
        .bind(except_server_id)
        .fetch_optional(db)
        .await?;
        if taken.is_some() {
            return Err(AppError::ConflictField(
                "dnsName",
                format!("{fqdn} is already used by another server"),
            ));
        }

        return Ok(ResolvedDnsSelection {
            domain: Some(domain),
            dns_name: Some(sub),
            dns_fqdn: Some(fqdn),
        });
    }

    if !all.is_empty() {
        return Err(AppError::Forbidden(
            "no permitted domain for this name".into(),
        ));
    }
    // Fallback to legacy single zone from halcyon.yaml when no dns_domains row exists.
    if !halcyon_core::dns::is_valid_label(&sub) {
        return Err(AppError::BadRequestField(
            "dnsName",
            "dnsName may only use a-z, 0-9 and dashes".to_string(),
        ));
    }
    let clean_legacy_zone = legacy_zone
        .trim()
        .trim_end_matches('.')
        .to_ascii_lowercase();
    // A bare name would end up in the home network as it is, like the one of another machine.
    if clean_legacy_zone.is_empty() {
        return Err(AppError::BadRequestField(
            "dnsName",
            "there is no domain for this name yet".to_string(),
        ));
    }
    let fqdn = format!("{sub}.{clean_legacy_zone}");
    let taken: Option<Uuid> = sqlx::query_scalar(
        "SELECT id FROM servers WHERE (dns_fqdn = $1 OR dns_name = $2) AND ($3::uuid IS NULL OR id <> $3)",
    )
    .bind(&fqdn)
    .bind(&sub)
    .bind(except_server_id)
    .fetch_optional(db)
    .await?;
    if taken.is_some() {
        return Err(AppError::ConflictField(
            "dnsName",
            format!("{fqdn} is already used by another server"),
        ));
    }

    Ok(ResolvedDnsSelection {
        domain: None,
        dns_name: Some(sub),
        dns_fqdn: Some(fqdn),
    })
}

pub async fn admin_list_domains(
    CurrentUser(principal): CurrentUser,
    State(state): State<AppState>,
) -> Result<Json<Vec<DnsDomain>>, AppError> {
    if !principal.is_admin() {
        return Err(AppError::Forbidden("admin access required".to_string()));
    }
    Ok(Json(load_all_domains(&state.db, Some(&principal)).await?))
}

pub async fn admin_create_domain(
    CurrentUser(principal): CurrentUser,
    State(state): State<AppState>,
    Json(req): Json<CreateDomainRequest>,
) -> Result<(StatusCode, Json<DnsDomain>), AppError> {
    if !principal.is_admin() {
        return Err(AppError::Forbidden("admin access required".to_string()));
    }
    let zone = req.zone.trim().trim_end_matches('.').to_ascii_lowercase();
    if !is_valid_zone(&zone) {
        return Err(AppError::BadRequestField(
            "zone",
            "zone must be a valid domain like halcyon.andefy.com or lostattack.com".to_string(),
        ));
    }

    let reserved = clean_reserved(&req.reserved_names, &zone)?;

    let exists: bool =
        sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM dns_domains WHERE zone = $1)")
            .bind(&zone)
            .fetch_one(&state.db)
            .await?;
    if exists {
        return Err(AppError::ConflictField(
            "zone",
            format!("{zone} is already added"),
        ));
    }

    let mut cf_zone_id = req
        .cloudflare_zone_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToString::to_string);
    if cf_zone_id.is_none() && state.dns_sync.cloudflare_configured() {
        cf_zone_id = state
            .dns_sync
            .resolve_cloudflare_zone_id(&zone)
            .await
            .unwrap_or(None);
    }

    let mut tx = state.db.begin().await?;
    if req.is_default {
        sqlx::query("UPDATE dns_domains SET is_default = FALSE")
            .execute(&mut *tx)
            .await?;
    }
    let id: Uuid = sqlx::query_scalar(
        r"
        INSERT INTO dns_domains (
            zone, cloudflare_zone_id, is_default, allow_apex, allow_all_users, public_enabled, reserved_names
        )
        VALUES ($1, $2, $3, $4, $5, $6, $7)
        RETURNING id
        ",
    )
    .bind(&zone)
    .bind(&cf_zone_id)
    .bind(req.is_default)
    .bind(req.allow_apex)
    .bind(req.allow_all_users)
    .bind(req.public_enabled)
    .bind(&reserved)
    .fetch_one(&mut *tx)
    .await?;
    tx.commit().await?;

    record_audit(
        &state.db,
        Some(principal.user_id),
        "domain.create",
        "dns_domain",
        Some(&id.to_string()),
        serde_json::json!({ "zone": zone }),
    )
    .await;
    crate::authentik::ensure_domain_groups(&state).await;

    let created = load_all_domains(&state.db, Some(&principal))
        .await?
        .into_iter()
        .find(|d| d.id == id)
        .ok_or_else(|| AppError::NotFound("domain not found".to_string()))?;
    Ok((StatusCode::CREATED, Json(created)))
}

pub async fn admin_update_domain(
    CurrentUser(principal): CurrentUser,
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
    Json(req): Json<UpdateDomainRequest>,
) -> Result<Json<DnsDomain>, AppError> {
    if !principal.is_admin() {
        return Err(AppError::Forbidden("admin access required".to_string()));
    }
    let existing = load_all_domains(&state.db, Some(&principal))
        .await?
        .into_iter()
        .find(|d| d.id == id)
        .ok_or_else(|| AppError::NotFound("domain not found".to_string()))?;

    let reserved = req
        .reserved_names
        .as_deref()
        .map(|names| clean_reserved(names, &existing.zone))
        .transpose()?;
    let is_default = req.is_default.unwrap_or(existing.is_default);
    let mut tx = state.db.begin().await?;
    if is_default {
        sqlx::query("UPDATE dns_domains SET is_default = FALSE WHERE id <> $1")
            .bind(id)
            .execute(&mut *tx)
            .await?;
    }
    sqlx::query(
        r"
        UPDATE dns_domains
        SET cloudflare_zone_id = COALESCE($2, cloudflare_zone_id),
            is_default = $3,
            allow_apex = $4,
            allow_all_users = $5,
            public_enabled = $6,
            reserved_names = COALESCE($7, reserved_names),
            updated_at = NOW()
        WHERE id = $1
        ",
    )
    .bind(id)
    .bind(
        req.cloudflare_zone_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty()),
    )
    .bind(is_default)
    .bind(req.allow_apex.unwrap_or(existing.allow_apex))
    .bind(req.allow_all_users.unwrap_or(existing.allow_all_users))
    .bind(req.public_enabled.unwrap_or(existing.public_enabled))
    .bind(reserved)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;

    record_audit(
        &state.db,
        Some(principal.user_id),
        "domain.update",
        "dns_domain",
        Some(&id.to_string()),
        serde_json::json!({ "zone": existing.zone }),
    )
    .await;
    // Published or not is a property of the domain: its servers follow.
    let background = state.clone();
    tokio::spawn(async move { crate::routes::servers::sync_all_dns(&background, Some(id)).await });

    let updated = load_all_domains(&state.db, Some(&principal))
        .await?
        .into_iter()
        .find(|d| d.id == id)
        .ok_or_else(|| AppError::NotFound("domain not found".to_string()))?;
    Ok(Json(updated))
}

pub async fn admin_delete_domain(
    CurrentUser(principal): CurrentUser,
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
) -> Result<Json<serde_json::Value>, AppError> {
    if !principal.is_admin() {
        return Err(AppError::Forbidden("admin access required".to_string()));
    }
    let in_use: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM servers WHERE dns_domain_id = $1")
        .bind(id)
        .fetch_one(&state.db)
        .await?;
    if in_use > 0 {
        return Err(AppError::Conflict(format!(
            "cannot delete domain while {in_use} server(s) still use it"
        )));
    }
    let zone: String = sqlx::query_scalar("DELETE FROM dns_domains WHERE id = $1 RETURNING zone")
        .bind(id)
        .fetch_optional(&state.db)
        .await?
        .ok_or_else(|| AppError::NotFound("domain not found".to_string()))?;
    record_audit(
        &state.db,
        Some(principal.user_id),
        "domain.delete",
        "dns_domain",
        Some(&id.to_string()),
        serde_json::json!({ "zone": zone }),
    )
    .await;
    Ok(Json(serde_json::json!({ "deleted": true })))
}

/// `GET /api/v1/admin/cloudflare/zones`: the domains in the connected Cloudflare account, to pick from.
pub async fn admin_list_cloudflare_zones(
    CurrentUser(principal): CurrentUser,
    State(state): State<AppState>,
) -> Result<Json<Vec<CloudflareZone>>, AppError> {
    if !principal.is_admin() {
        return Err(AppError::Forbidden("admin access required".to_string()));
    }
    state
        .dns_sync
        .list_cloudflare_zones()
        .await
        .map(Json)
        .map_err(AppError::ServiceUnavailable)
}

pub async fn admin_upsert_domain_permission(
    CurrentUser(principal): CurrentUser,
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
    Json(req): Json<UpsertDomainPermissionRequest>,
) -> Result<Json<serde_json::Value>, AppError> {
    if !principal.is_admin() {
        return Err(AppError::Forbidden("admin access required".to_string()));
    }
    let pid: Uuid = sqlx::query_scalar(
        r"
        INSERT INTO dns_domain_permissions (domain_id, principal_type, principal_id, allow_apex)
        VALUES ($1, $2, $3, $4)
        ON CONFLICT (domain_id, principal_type, principal_id) DO UPDATE
        SET allow_apex = EXCLUDED.allow_apex
        RETURNING id
        ",
    )
    .bind(id)
    .bind(req.principal_type.as_str())
    .bind(req.principal_id)
    .bind(req.allow_apex)
    .fetch_one(&state.db)
    .await?;
    record_audit(
        &state.db,
        Some(principal.user_id),
        "domain.access.grant",
        "dns_domain",
        Some(&id.to_string()),
        serde_json::json!({ "principalType": req.principal_type.as_str(), "principalId": req.principal_id }),
    )
    .await;

    Ok(Json(serde_json::json!({ "id": pid, "saved": true })))
}

pub async fn admin_delete_domain_permission(
    CurrentUser(principal): CurrentUser,
    State(state): State<AppState>,
    Path((id, perm_id)): Path<(Uuid, Uuid)>,
) -> Result<Json<serde_json::Value>, AppError> {
    if !principal.is_admin() {
        return Err(AppError::Forbidden("admin access required".to_string()));
    }
    let res = sqlx::query("DELETE FROM dns_domain_permissions WHERE id = $1 AND domain_id = $2")
        .bind(perm_id)
        .bind(id)
        .execute(&state.db)
        .await?;
    if res.rows_affected() == 0 {
        return Err(AppError::NotFound(
            "domain permission not found".to_string(),
        ));
    }
    record_audit(
        &state.db,
        Some(principal.user_id),
        "domain.access.revoke",
        "dns_domain",
        Some(&id.to_string()),
        serde_json::json!({ "permissionId": perm_id }),
    )
    .await;
    Ok(Json(serde_json::json!({ "deleted": true })))
}

#[cfg(test)]
mod tests {
    use chrono::Utc;
    use halcyon_core::OwnerType;
    use uuid::Uuid;

    use super::{DnsDomain, DnsDomainPermission, belongs_to_zone, clean_reserved, is_reserved};

    #[test]
    fn users_do_not_see_who_else_may_use_a_domain() {
        let id = Uuid::new_v4();
        let domain = DnsDomain {
            id,
            zone: "example.com".into(),
            cloudflare_zone_id: Some("zone".into()),
            is_default: true,
            allow_apex: true,
            allow_all_users: false,
            public_enabled: true,
            reserved_names: vec!["www".into()],
            directory_group: Some("grp-secret".into()),
            can_use_apex: true,
            permissions: vec![DnsDomainPermission {
                id: Uuid::new_v4(),
                domain_id: id,
                principal_type: OwnerType::User,
                principal_id: Uuid::new_v4(),
                principal_name: "someone".into(),
                allow_apex: true,
            }],
            created_at: Utc::now(),
            updated_at: Utc::now(),
        };
        let seen = serde_json::to_string(&domain.without_admin_details()).unwrap();
        for hidden in ["someone", "grp-secret", "\"zone\":\"zone\""] {
            assert!(!seen.contains(hidden), "{hidden}");
        }
        assert!(
            seen.contains("example.com")
                && seen.contains("www")
                && seen.contains("canUseApex\":true")
        );
    }

    #[test]
    fn reserved_names_cover_what_is_below_them() {
        let names = ["WWW", "www.example.com.", "*.admin.example.com", " "].map(String::from);
        let clean = clean_reserved(&names, "example.com").unwrap();
        assert_eq!(clean, ["admin", "www"]);
        assert!(is_reserved("www", &clean) && is_reserved("a.b.admin", &clean));
        assert!(!is_reserved("superadmin", &clean) && !is_reserved("", &clean));
        for wrong in ["example.com", "no spaces", "-a"] {
            assert!(clean_reserved(&[wrong.to_string()], "example.com").is_err());
        }
    }

    #[test]
    fn managed_zone_matches_only_at_label_boundaries() {
        let zone = "play.example.com";
        assert!(belongs_to_zone(zone, zone));
        assert!(belongs_to_zone("one.two.play.example.com", zone));
        assert!(!belongs_to_zone("replay.example.com", zone));
        assert!(!belongs_to_zone("play.example.com.other.net", zone));
    }
}
