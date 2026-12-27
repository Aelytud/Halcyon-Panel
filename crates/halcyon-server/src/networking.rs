use std::collections::HashSet;

use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use chrono::{DateTime, Utc};
use halcyon_core::{Actor, Config, OwnerType, PortProtocol};
use serde::{Deserialize, Serialize};
use sqlx::{PgPool, Postgres, Row, Transaction};
use uuid::Uuid;

use crate::actor::CurrentUser;
use crate::audit::record_audit;
use crate::error::AppError;
use crate::state::AppState;

const PORT_ALLOC_LOCK_KEY: i64 = 74_619_201;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LoadBalancerPermission {
    pub id: Uuid,
    pub load_balancer_id: Uuid,
    pub principal_type: OwnerType,
    pub principal_id: Uuid,
    pub principal_name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LoadBalancer {
    pub id: Uuid,
    pub name: String,
    pub slug: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub internal_ip: Option<String>,
    pub public_target: Option<String>,
    pub port_range_start: i32,
    pub port_range_end: i32,
    pub is_default: bool,
    pub allow_all_users: bool,
    pub enabled: bool,
    pub notes: Option<String>,
    pub allocated_ports: i64,
    pub permissions: Vec<LoadBalancerPermission>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NetworkingSettings {
    pub port_range_start: i32,
    pub port_range_end: i32,
    pub hide_internal_ips: bool,
    pub cloudflare_enabled: bool,
    pub unifi_enabled: bool,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateNetworkingRequest {
    pub port_range_start: i32,
    pub port_range_end: i32,
    pub hide_internal_ips: bool,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateLoadBalancerRequest {
    pub name: String,
    pub slug: Option<String>,
    pub internal_ip: String,
    pub public_target: Option<String>,
    pub port_range_start: i32,
    pub port_range_end: i32,
    #[serde(default)]
    pub is_default: bool,
    #[serde(default = "default_true")]
    pub allow_all_users: bool,
    #[serde(default = "default_true")]
    pub enabled: bool,
    pub notes: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateLoadBalancerRequest {
    pub name: Option<String>,
    pub internal_ip: Option<String>,
    pub public_target: Option<String>,
    pub port_range_start: Option<i32>,
    pub port_range_end: Option<i32>,
    pub is_default: Option<bool>,
    pub allow_all_users: Option<bool>,
    pub enabled: Option<bool>,
    pub notes: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpsertLoadBalancerPermissionRequest {
    pub principal_type: OwnerType,
    pub principal_id: Uuid,
}

fn default_true() -> bool {
    true
}

fn validate_slug(raw: &str) -> Result<String, AppError> {
    let clean = halcyon_core::slugify(raw);
    if clean.is_empty() || clean.len() > 36 {
        return Err(AppError::BadRequestField(
            "slug",
            "slug must be 1 to 36 lowercase letters, digits, or hyphens".to_string(),
        ));
    }
    Ok(clean)
}

fn validate_ip(raw: &str) -> Result<String, AppError> {
    let trimmed = raw.trim();
    if trimmed.parse::<std::net::IpAddr>().is_err() {
        return Err(AppError::BadRequestField(
            "internalIp",
            "internalIp must be a valid IPv4 or IPv6 address".to_string(),
        ));
    }
    Ok(trimmed.to_string())
}

fn validate_range(start: i32, end: i32) -> Result<(), AppError> {
    if !(1024..=65535).contains(&start) || start > end || !(1024..=65535).contains(&end) {
        return Err(AppError::BadRequestField(
            "portRangeStart",
            "port range must stay within 1024..=65535 and start <= end".to_string(),
        ));
    }
    Ok(())
}

/// Seeds initial `LoadBalancer` rows from config when the `load_balancers` table is empty.
pub async fn seed_default_load_balancers(db: &PgPool, cfg: &Config) -> Result<(), sqlx::Error> {
    let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM load_balancers")
        .fetch_one(db)
        .await?;
    if count > 0 {
        return Ok(());
    }
    if !cfg.networking.load_balancers.is_empty() {
        let has_default = cfg.networking.load_balancers.iter().any(|lb| lb.is_default);
        for (idx, lb) in cfg.networking.load_balancers.iter().enumerate() {
            let is_default = lb.is_default || (!has_default && idx == 0);
            sqlx::query(
                r"
                INSERT INTO load_balancers (
                    name, slug, internal_ip, public_target, port_range_start, port_range_end,
                    is_default, allow_all_users, enabled
                )
                VALUES ($1, $2, $3, $4, $5, $6, $7, $8, TRUE)
                ON CONFLICT (slug) DO NOTHING
                ",
            )
            .bind(lb.name.trim())
            .bind(lb.slug.trim())
            .bind(lb.internal_ip.trim())
            .bind(
                lb.public_target
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty()),
            )
            .bind(i32::from(lb.port_range_start))
            .bind(i32::from(lb.port_range_end))
            .bind(is_default)
            .bind(lb.allow_all_users)
            .execute(db)
            .await?;
        }
        return Ok(());
    }

    if let Some(ip) = cfg
        .networking
        .shared_load_balancer_ip
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        let public_target = Some(cfg.dns.public.target.trim())
            .filter(|s| !s.is_empty())
            .map(ToString::to_string);
        sqlx::query(
            r"
            INSERT INTO load_balancers (
                name, slug, internal_ip, public_target, port_range_start, port_range_end,
                is_default, allow_all_users, enabled
            )
            VALUES ($1, $2, $3, $4, $5, $6, TRUE, TRUE, TRUE)
            ON CONFLICT (slug) DO NOTHING
            ",
        )
        .bind("Primary Load Balancer")
        .bind("primary")
        .bind(ip)
        .bind(public_target)
        .bind(i32::from(cfg.networking.port_range_start))
        .bind(i32::from(cfg.networking.port_range_end))
        .execute(db)
        .await?;
    }

    Ok(())
}

/// Loads effective networking settings (`panel_settings['networking']` overlaid on `cfg`).
pub async fn load_networking_settings(
    db: &PgPool,
    state: &AppState,
) -> Result<NetworkingSettings, AppError> {
    let mut settings = NetworkingSettings {
        port_range_start: i32::from(state.config.networking.port_range_start),
        port_range_end: i32::from(state.config.networking.port_range_end),
        hide_internal_ips: state.config.networking.hide_internal_ips,
        cloudflare_enabled: state.dns_sync.cloudflare_configured(),
        unifi_enabled: state.dns_sync.unifi_configured(),
    };

    if let Some(val) = sqlx::query_scalar::<_, serde_json::Value>(
        "SELECT value FROM panel_settings WHERE key = 'networking'",
    )
    .fetch_optional(db)
    .await?
    {
        if let Some(start) = val
            .get("portRangeStart")
            .and_then(serde_json::Value::as_i64)
            && let Ok(p) = i32::try_from(start)
        {
            settings.port_range_start = p;
        }
        if let Some(end) = val.get("portRangeEnd").and_then(serde_json::Value::as_i64)
            && let Ok(p) = i32::try_from(end)
        {
            settings.port_range_end = p;
        }
        if let Some(hide) = val
            .get("hideInternalIps")
            .and_then(serde_json::Value::as_bool)
        {
            settings.hide_internal_ips = hide;
        }
    }

    Ok(settings)
}

pub async fn load_all_load_balancers(
    db: &PgPool,
    include_internal_ip: bool,
) -> Result<Vec<LoadBalancer>, AppError> {
    let rows = sqlx::query(
        r"
        SELECT lb.*,
               COALESCE((
                   SELECT COUNT(*) FROM server_ports sp
                   WHERE sp.load_balancer_id = lb.id AND sp.allocated_port IS NOT NULL
               ), 0) AS allocated_ports
        FROM load_balancers lb
        ORDER BY lb.is_default DESC, lb.name
        ",
    )
    .fetch_all(db)
    .await?;

    let perm_rows = sqlx::query(
        r"
        SELECT p.id, p.load_balancer_id, p.principal_type, p.principal_id,
               COALESCE(u.username, g.authentik_group_name, p.principal_id::text) AS principal_name
        FROM load_balancer_permissions p
        LEFT JOIN users u ON p.principal_type = 'user' AND u.id = p.principal_id
        LEFT JOIN groups g ON p.principal_type = 'group' AND g.id = p.principal_id
        ORDER BY p.principal_type, principal_name
        ",
    )
    .fetch_all(db)
    .await?;

    let mut perms_by_lb = std::collections::HashMap::<Uuid, Vec<LoadBalancerPermission>>::new();
    for pr in perm_rows {
        let ptype_str: String = pr.get("principal_type");
        let Some(principal_type) = OwnerType::parse(&ptype_str) else {
            continue;
        };
        let lb_id: Uuid = pr.get("load_balancer_id");
        perms_by_lb
            .entry(lb_id)
            .or_default()
            .push(LoadBalancerPermission {
                id: pr.get("id"),
                load_balancer_id: lb_id,
                principal_type,
                principal_id: pr.get("principal_id"),
                principal_name: pr.get("principal_name"),
            });
    }

    Ok(rows
        .into_iter()
        .map(|r| {
            let id: Uuid = r.get("id");
            LoadBalancer {
                id,
                name: r.get("name"),
                slug: r.get("slug"),
                internal_ip: if include_internal_ip {
                    Some(r.get("internal_ip"))
                } else {
                    None
                },
                public_target: r.get("public_target"),
                port_range_start: r.get("port_range_start"),
                port_range_end: r.get("port_range_end"),
                is_default: r.get("is_default"),
                allow_all_users: r.get("allow_all_users"),
                enabled: r.get("enabled"),
                notes: r.get("notes"),
                allocated_ports: r.get("allocated_ports"),
                permissions: perms_by_lb.remove(&id).unwrap_or_default(),
                created_at: r.get("created_at"),
                updated_at: r.get("updated_at"),
            }
        })
        .collect())
}

pub async fn load_load_balancer_internal(
    db: &PgPool,
    id: Uuid,
) -> Result<Option<LoadBalancer>, AppError> {
    Ok(load_all_load_balancers(db, true)
        .await?
        .into_iter()
        .find(|lb| lb.id == id))
}

pub async fn allowed_load_balancers_for_actor(
    db: &PgPool,
    actor: &Actor,
) -> Result<Vec<LoadBalancer>, AppError> {
    let all = load_all_load_balancers(db, actor.is_admin()).await?;
    if actor.is_admin() {
        return Ok(all.into_iter().filter(|lb| lb.enabled).collect());
    }
    Ok(all
        .into_iter()
        .filter(|lb| {
            lb.enabled
                && (lb.allow_all_users
                    || lb.permissions.iter().any(|p| match p.principal_type {
                        OwnerType::User => p.principal_id == actor.user_id,
                        OwnerType::Group => actor.group_ids.contains(&p.principal_id),
                    }))
        })
        // Who else may use it, and the notes, are only for admins.
        .map(|lb| LoadBalancer {
            permissions: Vec::new(),
            notes: None,
            ..lb
        })
        .collect())
}

/// Resolves which `LoadBalancer` should bind to a server and validates actor permissions.
pub async fn resolve_load_balancer_choice(
    db: &PgPool,
    actor: &Actor,
    requested_lb_id: Option<Uuid>,
) -> Result<Option<LoadBalancer>, AppError> {
    let all = load_all_load_balancers(db, true).await?;
    if all.is_empty() {
        return Ok(None);
    }

    let chosen = if let Some(id) = requested_lb_id {
        all.into_iter().find(|lb| lb.id == id).ok_or_else(|| {
            AppError::BadRequestField(
                "loadBalancerId",
                "selected load balancer does not exist".to_string(),
            )
        })?
    } else if let Some(def) = all.iter().find(|lb| lb.enabled && lb.is_default).cloned() {
        def
    } else if let Some(first_enabled) = all.iter().find(|lb| lb.enabled).cloned() {
        first_enabled
    } else {
        return Ok(None);
    };

    if !chosen.enabled {
        return Err(AppError::BadRequestField(
            "loadBalancerId",
            format!("load balancer '{}' is currently disabled", chosen.name),
        ));
    }

    if !actor.is_admin()
        && !chosen.allow_all_users
        && !chosen.permissions.iter().any(|p| match p.principal_type {
            OwnerType::User => p.principal_id == actor.user_id,
            OwnerType::Group => actor.group_ids.contains(&p.principal_id),
        })
    {
        return Err(AppError::Forbidden(format!(
            "you do not have permission to use load balancer '{}'",
            chosen.name
        )));
    }

    Ok(Some(chosen))
}

/// Allocates a fixed, unique external port within `[range_start, range_end]` scoped to `(lb_id, protocol)`.
pub async fn allocate_port_in_tx(
    tx: &mut Transaction<'_, Postgres>,
    lb_id: Option<Uuid>,
    protocol: PortProtocol,
    preferred_port: i32,
    range_start: i32,
    range_end: i32,
    requested_external_port: Option<i32>,
) -> Result<i32, AppError> {
    validate_range(range_start, range_end)?;

    sqlx::query("SELECT pg_advisory_xact_lock($1)")
        .bind(PORT_ALLOC_LOCK_KEY)
        .execute(&mut **tx)
        .await?;

    let used_rows = sqlx::query_scalar::<_, i32>(
        r"
        SELECT allocated_port
        FROM server_ports
        WHERE protocol = $1
          AND allocated_port IS NOT NULL
          AND (($2::uuid IS NULL AND load_balancer_id IS NULL) OR load_balancer_id = $2)
        ",
    )
    .bind(protocol.as_k8s_str())
    .bind(lb_id)
    .fetch_all(&mut **tx)
    .await?;

    let used: HashSet<i32> = used_rows.into_iter().collect();

    if let Some(req_port) = requested_external_port {
        if !(range_start..=range_end).contains(&req_port) {
            return Err(AppError::BadRequestField(
                "externalPort",
                format!(
                    "external port {req_port} is outside the allowed range {range_start}–{range_end}"
                ),
            ));
        }
        if used.contains(&req_port) {
            return Err(AppError::ConflictField(
                "externalPort",
                format!(
                    "port {req_port}/{} is already allocated on this load balancer",
                    protocol.as_k8s_str()
                ),
            ));
        }
        return Ok(req_port);
    }

    if (range_start..=range_end).contains(&preferred_port) && !used.contains(&preferred_port) {
        return Ok(preferred_port);
    }

    for candidate in range_start..=range_end {
        if !used.contains(&candidate) {
            return Ok(candidate);
        }
    }

    Err(AppError::Conflict(format!(
        "no free {} ports remain in range {range_start}–{range_end}",
        protocol.as_k8s_str()
    )))
}

/// Ports closer than this belong together: many games find their second port by counting on from
/// the first, and expect TCP and UDP under one number.
const PORT_GAP: i32 = 10;

/// External ports for all ports of a server. Ports that belong together keep their distance; they
/// keep their numbers when those are free and in the range.
pub async fn allocate_ports_in_tx(
    tx: &mut Transaction<'_, Postgres>,
    lb_id: Option<Uuid>,
    ports: &[(PortProtocol, i32)],
    range_start: i32,
    range_end: i32,
) -> Result<Vec<i32>, AppError> {
    validate_range(range_start, range_end)?;
    sqlx::query("SELECT pg_advisory_xact_lock($1)")
        .bind(PORT_ALLOC_LOCK_KEY)
        .execute(&mut **tx)
        .await?;
    let used: HashSet<(String, i32)> = sqlx::query_as::<_, (String, i32)>(
        r"
        SELECT protocol, allocated_port
        FROM server_ports
        WHERE allocated_port IS NOT NULL
          AND (($1::uuid IS NULL AND load_balancer_id IS NULL) OR load_balancer_id = $1)
        ",
    )
    .bind(lb_id)
    .fetch_all(&mut **tx)
    .await?
    .into_iter()
    .collect();
    let wanted: Vec<(&str, i32)> = ports.iter().map(|(p, n)| (p.as_k8s_str(), *n)).collect();
    place_ports(&wanted, used, range_start, range_end).ok_or_else(|| {
        AppError::Conflict(format!(
            "not enough free ports remain in range {range_start}–{range_end}"
        ))
    })
}

fn place_ports(
    wanted: &[(&str, i32)],
    mut used: HashSet<(String, i32)>,
    range_start: i32,
    range_end: i32,
) -> Option<Vec<i32>> {
    let mut order: Vec<usize> = (0..wanted.len()).collect();
    order.sort_by_key(|i| wanted[*i].1);
    let mut placed = vec![0; wanted.len()];
    for group in order.chunk_by(|a, b| wanted[*b].1 - wanted[*a].1 < PORT_GAP) {
        let first = wanted[group[0]].1;
        let last = wanted[group[group.len() - 1]].1;
        let start = std::iter::once(first)
            .chain(range_start..=range_end)
            .find(|start| {
                *start >= range_start
                    && start + (last - first) <= range_end
                    && group.iter().all(|i| {
                        let (protocol, port) = wanted[*i];
                        !used.contains(&(protocol.to_string(), start + port - first))
                    })
            })?;
        for i in group {
            let (protocol, port) = wanted[*i];
            placed[*i] = start + port - first;
            used.insert((protocol.to_string(), placed[*i]));
        }
    }
    Some(placed)
}

pub async fn list_load_balancers(
    CurrentUser(principal): CurrentUser,
    State(state): State<AppState>,
) -> Result<Json<Vec<LoadBalancer>>, AppError> {
    Ok(Json(
        allowed_load_balancers_for_actor(&state.db, &principal).await?,
    ))
}

pub async fn admin_list_load_balancers(
    CurrentUser(principal): CurrentUser,
    State(state): State<AppState>,
) -> Result<Json<Vec<LoadBalancer>>, AppError> {
    if !principal.is_admin() {
        return Err(AppError::Forbidden("admin access required".to_string()));
    }
    Ok(Json(load_all_load_balancers(&state.db, true).await?))
}

pub async fn admin_create_load_balancer(
    CurrentUser(principal): CurrentUser,
    State(state): State<AppState>,
    Json(req): Json<CreateLoadBalancerRequest>,
) -> Result<(StatusCode, Json<LoadBalancer>), AppError> {
    if !principal.is_admin() {
        return Err(AppError::Forbidden("admin access required".to_string()));
    }
    let name = req.name.trim();
    if name.is_empty() {
        return Err(AppError::BadRequestField(
            "name",
            "name is required".to_string(),
        ));
    }
    let slug = validate_slug(req.slug.as_deref().unwrap_or(name))?;
    let internal_ip = validate_ip(&req.internal_ip)?;
    validate_range(req.port_range_start, req.port_range_end)?;
    let public_target = req
        .public_target
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToString::to_string);
    let notes = req
        .notes
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToString::to_string);

    let mut tx = state.db.begin().await?;
    if req.is_default {
        sqlx::query("UPDATE load_balancers SET is_default = FALSE")
            .execute(&mut *tx)
            .await?;
    }
    let id: Uuid = sqlx::query_scalar(
        r"
        INSERT INTO load_balancers (
            name, slug, internal_ip, public_target, port_range_start, port_range_end,
            is_default, allow_all_users, enabled, notes
        )
        VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10)
        RETURNING id
        ",
    )
    .bind(name)
    .bind(&slug)
    .bind(&internal_ip)
    .bind(&public_target)
    .bind(req.port_range_start)
    .bind(req.port_range_end)
    .bind(req.is_default)
    .bind(req.allow_all_users)
    .bind(req.enabled)
    .bind(&notes)
    .fetch_one(&mut *tx)
    .await?;
    tx.commit().await?;

    record_audit(
        &state.db,
        Some(principal.user_id),
        "load_balancer.create",
        "load_balancer",
        Some(&id.to_string()),
        serde_json::json!({ "name": name, "slug": slug }),
    )
    .await;

    let created = load_load_balancer_internal(&state.db, id)
        .await?
        .ok_or_else(|| AppError::NotFound("load balancer not found".to_string()))?;
    Ok((StatusCode::CREATED, Json(created)))
}

pub async fn admin_update_load_balancer(
    CurrentUser(principal): CurrentUser,
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
    Json(req): Json<UpdateLoadBalancerRequest>,
) -> Result<Json<LoadBalancer>, AppError> {
    if !principal.is_admin() {
        return Err(AppError::Forbidden("admin access required".to_string()));
    }
    let existing = load_load_balancer_internal(&state.db, id)
        .await?
        .ok_or_else(|| AppError::NotFound("load balancer not found".to_string()))?;

    let name = req
        .name
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(&existing.name)
        .to_string();
    let internal_ip = match req.internal_ip.as_deref() {
        Some(ip) => validate_ip(ip)?,
        None => existing.internal_ip.unwrap_or_default(),
    };
    let public_target = match req.public_target {
        Some(t) => {
            let clean = t.trim().to_string();
            if clean.is_empty() { None } else { Some(clean) }
        }
        None => existing.public_target,
    };
    let port_range_start = req.port_range_start.unwrap_or(existing.port_range_start);
    let port_range_end = req.port_range_end.unwrap_or(existing.port_range_end);
    validate_range(port_range_start, port_range_end)?;
    let is_default = req.is_default.unwrap_or(existing.is_default);
    let allow_all_users = req.allow_all_users.unwrap_or(existing.allow_all_users);
    let enabled = req.enabled.unwrap_or(existing.enabled);
    let notes = match req.notes {
        Some(n) => {
            let clean = n.trim().to_string();
            if clean.is_empty() { None } else { Some(clean) }
        }
        None => existing.notes,
    };

    let mut tx = state.db.begin().await?;
    if is_default {
        sqlx::query("UPDATE load_balancers SET is_default = FALSE WHERE id <> $1")
            .bind(id)
            .execute(&mut *tx)
            .await?;
    }
    sqlx::query(
        r"
        UPDATE load_balancers
        SET name = $2,
            internal_ip = $3,
            public_target = $4,
            port_range_start = $5,
            port_range_end = $6,
            is_default = $7,
            allow_all_users = $8,
            enabled = $9,
            notes = $10,
            updated_at = NOW()
        WHERE id = $1
        ",
    )
    .bind(id)
    .bind(&name)
    .bind(&internal_ip)
    .bind(&public_target)
    .bind(port_range_start)
    .bind(port_range_end)
    .bind(is_default)
    .bind(allow_all_users)
    .bind(enabled)
    .bind(&notes)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;

    let updated = load_load_balancer_internal(&state.db, id)
        .await?
        .ok_or_else(|| AppError::NotFound("load balancer not found".to_string()))?;
    Ok(Json(updated))
}

pub async fn admin_delete_load_balancer(
    CurrentUser(principal): CurrentUser,
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
) -> Result<Json<serde_json::Value>, AppError> {
    if !principal.is_admin() {
        return Err(AppError::Forbidden("admin access required".to_string()));
    }
    let in_use: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM servers WHERE load_balancer_id = $1")
            .bind(id)
            .fetch_one(&state.db)
            .await?;
    if in_use > 0 {
        return Err(AppError::Conflict(format!(
            "cannot delete load balancer while {in_use} server(s) still use it"
        )));
    }
    let res = sqlx::query("DELETE FROM load_balancers WHERE id = $1")
        .bind(id)
        .execute(&state.db)
        .await?;
    if res.rows_affected() == 0 {
        return Err(AppError::NotFound("load balancer not found".to_string()));
    }
    Ok(Json(serde_json::json!({ "deleted": true })))
}

pub async fn admin_upsert_load_balancer_permission(
    CurrentUser(principal): CurrentUser,
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
    Json(req): Json<UpsertLoadBalancerPermissionRequest>,
) -> Result<Json<serde_json::Value>, AppError> {
    if !principal.is_admin() {
        return Err(AppError::Forbidden("admin access required".to_string()));
    }
    let pid: Uuid = sqlx::query_scalar(
        r"
        INSERT INTO load_balancer_permissions (load_balancer_id, principal_type, principal_id)
        VALUES ($1, $2, $3)
        ON CONFLICT (load_balancer_id, principal_type, principal_id) DO UPDATE
        SET principal_id = EXCLUDED.principal_id
        RETURNING id
        ",
    )
    .bind(id)
    .bind(req.principal_type.as_str())
    .bind(req.principal_id)
    .fetch_one(&state.db)
    .await?;

    Ok(Json(serde_json::json!({ "id": pid, "saved": true })))
}

pub async fn admin_delete_load_balancer_permission(
    CurrentUser(principal): CurrentUser,
    State(state): State<AppState>,
    Path((id, perm_id)): Path<(Uuid, Uuid)>,
) -> Result<Json<serde_json::Value>, AppError> {
    if !principal.is_admin() {
        return Err(AppError::Forbidden("admin access required".to_string()));
    }
    let res = sqlx::query(
        "DELETE FROM load_balancer_permissions WHERE id = $1 AND load_balancer_id = $2",
    )
    .bind(perm_id)
    .bind(id)
    .execute(&state.db)
    .await?;
    if res.rows_affected() == 0 {
        return Err(AppError::NotFound(
            "load balancer permission not found".to_string(),
        ));
    }
    Ok(Json(serde_json::json!({ "deleted": true })))
}

pub async fn admin_get_networking(
    CurrentUser(principal): CurrentUser,
    State(state): State<AppState>,
) -> Result<Json<NetworkingSettings>, AppError> {
    if !principal.is_admin() {
        return Err(AppError::Forbidden("admin access required".to_string()));
    }
    Ok(Json(load_networking_settings(&state.db, &state).await?))
}

pub async fn admin_update_networking(
    CurrentUser(principal): CurrentUser,
    State(state): State<AppState>,
    Json(req): Json<UpdateNetworkingRequest>,
) -> Result<Json<NetworkingSettings>, AppError> {
    if !principal.is_admin() {
        return Err(AppError::Forbidden("admin access required".to_string()));
    }
    validate_range(req.port_range_start, req.port_range_end)?;
    let value = serde_json::json!({
        "portRangeStart": req.port_range_start,
        "portRangeEnd": req.port_range_end,
        "hideInternalIps": req.hide_internal_ips,
    });
    sqlx::query(
        r"
        INSERT INTO panel_settings (key, value, updated_at)
        VALUES ('networking', $1, NOW())
        ON CONFLICT (key) DO UPDATE
        SET value = EXCLUDED.value, updated_at = NOW()
        ",
    )
    .bind(value)
    .execute(&state.db)
    .await?;
    Ok(Json(load_networking_settings(&state.db, &state).await?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ports_that_belong_together_stay_together() {
        let taken = |list: &[(&str, i32)]| -> HashSet<(String, i32)> {
            list.iter().map(|(p, n)| ((*p).to_string(), *n)).collect()
        };
        let place = |wanted: &[(&str, i32)], used: &[(&str, i32)]| {
            place_ports(wanted, taken(used), 25500, 25999)
        };
        // Free and in the range: as the game likes it.
        assert_eq!(place(&[("TCP", 25565)], &[]), Some(vec![25565]));
        assert_eq!(
            place(&[("TCP", 25565)], &[("TCP", 25565)]),
            Some(vec![25500])
        );
        // Valheim asks on the port after the first one.
        let valheim = [("UDP", 2456), ("UDP", 2457)];
        assert_eq!(place(&valheim, &[("UDP", 25501)]), Some(vec![25502, 25503]));
        // Satisfactory: TCP and UDP under one number, the other port anywhere.
        let satisfactory = [("TCP", 7777), ("UDP", 7777), ("TCP", 8888)];
        assert_eq!(
            place(&satisfactory, &[("UDP", 25500)]),
            Some(vec![25501, 25501, 25500])
        );
        let full = place_ports(&valheim, taken(&[("UDP", 25501)]), 25500, 25502);
        assert_eq!(full, None);
    }
}
