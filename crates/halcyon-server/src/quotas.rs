use axum::Json;
use axum::extract::{Path, State};
use chrono::{DateTime, Utc};
use halcyon_core::{Actor, OwnerType, ResourceLimits, Server, memory_to_mib, parse_cpu_millicores};
use serde::{Deserialize, Serialize};
use sqlx::{PgPool, Row};
use uuid::Uuid;

use crate::actor::CurrentUser;
use crate::audit::record_audit;
use crate::error::AppError;
use crate::routes::servers::status_to_str;
use crate::state::AppState;

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct QuotaLimits {
    pub cpu_millicores: Option<i32>,
    pub memory_mib: Option<i32>,
    pub storage_gi: Option<i32>,
    pub max_servers: Option<i32>,
    pub quota_disabled: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct QuotaUsage {
    pub cpu_millicores: i64,
    pub memory_mib: i64,
    pub storage_gi: i64,
    pub server_count: i64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PrincipalQuotaRecord {
    pub id: Option<Uuid>,
    pub principal_type: OwnerType,
    pub principal_id: Uuid,
    pub principal_name: String,
    pub cpu_millicores: Option<i32>,
    pub memory_mib: Option<i32>,
    pub storage_gi: Option<i32>,
    pub max_servers: Option<i32>,
    pub quota_disabled: bool,
    pub usage: QuotaUsage,
    pub updated_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MyQuotasResponse {
    pub is_admin: bool,
    pub user: PrincipalQuotaRecord,
    pub groups: Vec<PrincipalQuotaRecord>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpsertQuotaRequest {
    pub principal_type: OwnerType,
    pub principal_id: Uuid,
    pub cpu_millicores: Option<i32>,
    pub memory_mib: Option<i32>,
    pub storage_gi: Option<i32>,
    pub max_servers: Option<i32>,
    #[serde(default)]
    pub quota_disabled: bool,
}

fn is_running_status(status: &str) -> bool {
    matches!(status, "running" | "starting" | "degraded")
}

/// Computes non-exempt usage for a specific user or group owner.
pub async fn compute_owner_usage(
    db: &PgPool,
    owner_type: OwnerType,
    owner_id: Uuid,
    exclude_server_id: Option<Uuid>,
) -> Result<QuotaUsage, AppError> {
    let rows = match owner_type {
        OwnerType::User => {
            sqlx::query(
                r"
                SELECT id, status, storage_size_gi, resource_limits
                FROM servers
                WHERE owner_type = 'user'
                  AND owner_user_id = $1
                  AND quota_exempt = FALSE
                  AND ($2::uuid IS NULL OR id <> $2)
                ",
            )
            .bind(owner_id)
            .bind(exclude_server_id)
            .fetch_all(db)
            .await?
        }
        OwnerType::Group => {
            sqlx::query(
                r"
                SELECT id, status, storage_size_gi, resource_limits
                FROM servers
                WHERE owner_type = 'group'
                  AND owner_group_id = $1
                  AND quota_exempt = FALSE
                  AND ($2::uuid IS NULL OR id <> $2)
                ",
            )
            .bind(owner_id)
            .bind(exclude_server_id)
            .fetch_all(db)
            .await?
        }
    };

    let mut usage = QuotaUsage::default();
    for r in rows {
        usage.server_count += 1;
        let storage: i32 = r.get("storage_size_gi");
        usage.storage_gi += i64::from(storage.max(0));
        let status: String = r.get("status");
        if is_running_status(&status) {
            let limits_val: serde_json::Value = r.get("resource_limits");
            let limits: ResourceLimits = serde_json::from_value(limits_val).unwrap_or_default();
            let cpu = parse_cpu_millicores(&limits.cpu_limit).unwrap_or(0);
            let mem = memory_to_mib(&limits.memory_limit).unwrap_or(0);
            usage.cpu_millicores += i64::try_from(cpu).unwrap_or(i64::MAX);
            usage.memory_mib += i64::try_from(mem).unwrap_or(i64::MAX);
        }
    }
    Ok(usage)
}

async fn load_quota_row(
    db: &PgPool,
    principal_type: OwnerType,
    principal_id: Uuid,
) -> Result<Option<QuotaLimits>, AppError> {
    let row = sqlx::query(
        r"
        SELECT cpu_millicores, memory_mib, storage_gi, max_servers, quota_disabled
        FROM resource_quotas
        WHERE principal_type = $1 AND principal_id = $2
        ",
    )
    .bind(principal_type.as_str())
    .bind(principal_id)
    .fetch_optional(db)
    .await?;

    Ok(row.map(|r| QuotaLimits {
        cpu_millicores: r.get("cpu_millicores"),
        memory_mib: r.get("memory_mib"),
        storage_gi: r.get("storage_gi"),
        max_servers: r.get("max_servers"),
        quota_disabled: r.get("quota_disabled"),
    }))
}

fn max_opt(a: Option<i32>, b: Option<i32>) -> Option<i32> {
    match (a, b) {
        (Some(x), Some(y)) => Some(x.max(y)),
        (Some(x), None) | (None, Some(x)) => Some(x),
        (None, None) => None,
    }
}

/// Resolves the effective quota for an owner:
/// - Group-owned server: uses only the group's quota row (unlimited if none or `quota_disabled`).
/// - User-owned server: user's quota row if present, else highest quota across their groups.
pub async fn resolve_effective_quota(
    db: &PgPool,
    principal: Option<&Actor>,
    owner_type: OwnerType,
    owner_id: Uuid,
) -> Result<QuotaLimits, AppError> {
    if owner_type == OwnerType::Group {
        let q = load_quota_row(db, OwnerType::Group, owner_id).await?;
        return Ok(match q {
            Some(l) if !l.quota_disabled => l,
            _ => QuotaLimits {
                quota_disabled: true,
                ..QuotaLimits::default()
            },
        });
    }

    if let Some(user_q) = load_quota_row(db, OwnerType::User, owner_id).await? {
        if user_q.quota_disabled {
            return Ok(QuotaLimits {
                quota_disabled: true,
                ..QuotaLimits::default()
            });
        }
        return Ok(user_q);
    }

    // Inherit from groups when creating for the current actor (or user).
    let gids: Vec<Uuid> = if let Some(actor) = principal.filter(|p| p.user_id == owner_id) {
        actor.group_ids.iter().copied().collect()
    } else {
        sqlx::query_scalar("SELECT group_id FROM user_groups WHERE user_id = $1")
            .bind(owner_id)
            .fetch_all(db)
            .await?
    };

    if gids.is_empty() {
        return Ok(QuotaLimits::default());
    }

    let rows = sqlx::query(
        r"
        SELECT cpu_millicores, memory_mib, storage_gi, max_servers, quota_disabled
        FROM resource_quotas
        WHERE principal_type = 'group' AND principal_id = ANY($1)
        ",
    )
    .bind(&gids)
    .fetch_all(db)
    .await?;

    if rows.is_empty() {
        return Ok(QuotaLimits::default());
    }

    let mut effective = QuotaLimits::default();
    for r in rows {
        if r.get::<bool, _>("quota_disabled") {
            return Ok(QuotaLimits {
                quota_disabled: true,
                ..QuotaLimits::default()
            });
        }
        effective.cpu_millicores = max_opt(effective.cpu_millicores, r.get("cpu_millicores"));
        effective.memory_mib = max_opt(effective.memory_mib, r.get("memory_mib"));
        effective.storage_gi = max_opt(effective.storage_gi, r.get("storage_gi"));
        effective.max_servers = max_opt(effective.max_servers, r.get("max_servers"));
    }
    Ok(effective)
}

/// "2" or "1.5": cores from millicores, GiB from MiB.
fn amount(n: i64, unit: f64) -> String {
    let n = (n.max(0) as f64 / unit * 100.0).round() / 100.0;
    n.to_string()
}

impl QuotaLimits {
    fn is_limited(&self) -> bool {
        !self.quota_disabled
            && [
                self.cpu_millicores,
                self.memory_mib,
                self.storage_gi,
                self.max_servers,
            ]
            .iter()
            .any(Option::is_some)
    }
}

/// A group without a contingent is unlimited. Someone who has limits must not get around them by
/// giving a server to one of the many groups that only stand for access to an app.
async fn check_group_owner(
    db: &PgPool,
    principal: &Actor,
    owner_type: OwnerType,
    owner_id: Uuid,
) -> Result<(), AppError> {
    if owner_type != OwnerType::Group
        || load_quota_row(db, OwnerType::Group, owner_id)
            .await?
            .is_some()
    {
        return Ok(());
    }
    let own =
        resolve_effective_quota(db, Some(principal), OwnerType::User, principal.user_id).await?;
    if own.is_limited() {
        return Err(AppError::Forbidden(
            "This group has no contingent for servers. Choose yourself as the owner.".to_string(),
        ));
    }
    Ok(())
}

fn check_limits_against(
    limits: &QuotaLimits,
    usage: &QuotaUsage,
    add_cpu_milli: i64,
    add_mem_mib: i64,
    add_storage_gi: i64,
    add_server_count: i64,
    will_run: bool,
) -> Result<(), AppError> {
    if limits.quota_disabled {
        return Ok(());
    }
    if let Some(max_srv) = limits.max_servers
        && usage.server_count + add_server_count > i64::from(max_srv)
    {
        return Err(AppError::Forbidden(format!(
            "The contingent allows {max_srv} servers, and {} are there already.",
            usage.server_count
        )));
    }
    if let Some(max_st) = limits.storage_gi
        && usage.storage_gi + add_storage_gi > i64::from(max_st)
    {
        return Err(AppError::Forbidden(format!(
            "Not enough disk in the contingent: this needs {add_storage_gi} GiB, {} of {max_st} GiB are free.",
            (i64::from(max_st) - usage.storage_gi).max(0)
        )));
    }
    if will_run {
        if let Some(max_cpu) = limits.cpu_millicores
            && usage.cpu_millicores + add_cpu_milli > i64::from(max_cpu)
        {
            return Err(AppError::Forbidden(format!(
                "Not enough CPU in the contingent: this needs {} cores, {} of {} are free.",
                amount(add_cpu_milli, 1000.0),
                amount(i64::from(max_cpu) - usage.cpu_millicores, 1000.0),
                amount(i64::from(max_cpu), 1000.0),
            )));
        }
        if let Some(max_mem) = limits.memory_mib
            && usage.memory_mib + add_mem_mib > i64::from(max_mem)
        {
            return Err(AppError::Forbidden(format!(
                "Not enough memory in the contingent: this needs {} GiB, {} of {} GiB are free.",
                amount(add_mem_mib, 1024.0),
                amount(i64::from(max_mem) - usage.memory_mib, 1024.0),
                amount(i64::from(max_mem), 1024.0),
            )));
        }
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
pub async fn check_create_quota(
    db: &PgPool,
    principal: &Actor,
    owner_type: OwnerType,
    owner_id: Uuid,
    limits: &ResourceLimits,
    storage_gi: i32,
    start_immediately: bool,
    quota_exempt: bool,
) -> Result<(), AppError> {
    if principal.is_admin() || quota_exempt {
        return Ok(());
    }
    check_group_owner(db, principal, owner_type, owner_id).await?;
    let effective = resolve_effective_quota(db, Some(principal), owner_type, owner_id).await?;
    let usage = compute_owner_usage(db, owner_type, owner_id, None).await?;
    let cpu = i64::try_from(parse_cpu_millicores(&limits.cpu_limit).unwrap_or(0)).unwrap_or(0);
    let mem = i64::try_from(memory_to_mib(&limits.memory_limit).unwrap_or(0)).unwrap_or(0);
    check_limits_against(
        &effective,
        &usage,
        cpu,
        mem,
        i64::from(storage_gi.max(0)),
        1,
        start_immediately,
    )
}

#[allow(clippy::too_many_arguments)]
pub async fn check_start_quota(
    db: &PgPool,
    principal: &Actor,
    owner_type: OwnerType,
    owner_user_id: Option<Uuid>,
    owner_group_id: Option<Uuid>,
    server_id: Uuid,
    limits: &ResourceLimits,
    quota_exempt: bool,
    already_running: bool,
) -> Result<(), AppError> {
    if principal.is_admin() || quota_exempt || already_running {
        return Ok(());
    }
    let owner_id = match owner_type {
        OwnerType::User => owner_user_id,
        OwnerType::Group => owner_group_id,
    }
    .ok_or_else(|| AppError::Internal("server has missing owner id".to_string()))?;

    let effective = resolve_effective_quota(db, Some(principal), owner_type, owner_id).await?;
    let usage = compute_owner_usage(db, owner_type, owner_id, Some(server_id)).await?;
    let cpu = i64::try_from(parse_cpu_millicores(&limits.cpu_limit).unwrap_or(0)).unwrap_or(0);
    let mem = i64::try_from(memory_to_mib(&limits.memory_limit).unwrap_or(0)).unwrap_or(0);
    check_limits_against(&effective, &usage, cpu, mem, 0, 0, true)
}

/// For a start nobody is signed in for, like one from a schedule: the contingent of the owner counts.
pub async fn check_unattended_start_quota(db: &PgPool, server: &Server) -> Result<(), AppError> {
    if server.quota_exempt || is_running_status(status_to_str(server.status)) {
        return Ok(());
    }
    let owner_id = match server.owner_type {
        OwnerType::User => server.owner_user_id,
        OwnerType::Group => server.owner_group_id,
    }
    .ok_or_else(|| AppError::Internal("server has missing owner id".to_string()))?;
    let limits = &server.resource_limits;
    let effective = resolve_effective_quota(db, None, server.owner_type, owner_id).await?;
    let usage = compute_owner_usage(db, server.owner_type, owner_id, Some(server.id)).await?;
    let cpu = i64::try_from(parse_cpu_millicores(&limits.cpu_limit).unwrap_or(0)).unwrap_or(0);
    let mem = i64::try_from(memory_to_mib(&limits.memory_limit).unwrap_or(0)).unwrap_or(0);
    check_limits_against(&effective, &usage, cpu, mem, 0, 0, true)
}

/// `new_owner`: the server comes to this owner, so it also counts as one more server.
#[allow(clippy::too_many_arguments)]
pub async fn check_resize_quota(
    db: &PgPool,
    principal: &Actor,
    owner_type: OwnerType,
    owner_user_id: Option<Uuid>,
    owner_group_id: Option<Uuid>,
    server_id: Uuid,
    new_limits: &ResourceLimits,
    new_storage_gi: i32,
    quota_exempt: bool,
    currently_running: bool,
    new_owner: bool,
) -> Result<(), AppError> {
    if principal.is_admin() || quota_exempt {
        return Ok(());
    }
    let owner_id = match owner_type {
        OwnerType::User => owner_user_id,
        OwnerType::Group => owner_group_id,
    }
    .ok_or_else(|| AppError::Internal("server has missing owner id".to_string()))?;

    if new_owner {
        check_group_owner(db, principal, owner_type, owner_id).await?;
    }
    let effective = resolve_effective_quota(db, Some(principal), owner_type, owner_id).await?;
    let usage = compute_owner_usage(db, owner_type, owner_id, Some(server_id)).await?;
    let cpu = i64::try_from(parse_cpu_millicores(&new_limits.cpu_limit).unwrap_or(0)).unwrap_or(0);
    let mem = i64::try_from(memory_to_mib(&new_limits.memory_limit).unwrap_or(0)).unwrap_or(0);
    check_limits_against(
        &effective,
        &usage,
        cpu,
        mem,
        i64::from(new_storage_gi.max(0)),
        i64::from(new_owner),
        currently_running,
    )
}

pub async fn get_my_quotas(
    CurrentUser(principal): CurrentUser,
    State(state): State<AppState>,
) -> Result<Json<MyQuotasResponse>, AppError> {
    let eff_user = resolve_effective_quota(
        &state.db,
        Some(&principal),
        OwnerType::User,
        principal.user_id,
    )
    .await?;
    let user_usage =
        compute_owner_usage(&state.db, OwnerType::User, principal.user_id, None).await?;
    let user = PrincipalQuotaRecord {
        id: None,
        principal_type: OwnerType::User,
        principal_id: principal.user_id,
        principal_name: principal.username.clone(),
        cpu_millicores: eff_user.cpu_millicores,
        memory_mib: eff_user.memory_mib,
        storage_gi: eff_user.storage_gi,
        max_servers: eff_user.max_servers,
        quota_disabled: eff_user.quota_disabled || principal.is_admin(),
        usage: user_usage,
        updated_at: None,
    };

    let group_ids: Vec<Uuid> = principal.group_ids.iter().copied().collect();
    let group_rows = if group_ids.is_empty() {
        Vec::new()
    } else {
        sqlx::query(
            r"
            SELECT g.id, g.authentik_group_name, rq.id AS rq_id,
                   rq.cpu_millicores, rq.memory_mib, rq.storage_gi, rq.max_servers,
                   COALESCE(rq.quota_disabled, FALSE) AS quota_disabled, rq.updated_at
            FROM groups g
            LEFT JOIN resource_quotas rq ON rq.principal_type = 'group' AND rq.principal_id = g.id
            WHERE g.id = ANY($1)
            ORDER BY g.authentik_group_name
            ",
        )
        .bind(&group_ids)
        .fetch_all(&state.db)
        .await?
    };

    let mut groups = Vec::with_capacity(group_rows.len());
    for r in group_rows {
        let gid: Uuid = r.get("id");
        let usage = compute_owner_usage(&state.db, OwnerType::Group, gid, None).await?;
        let rq_id: Option<Uuid> = r.get("rq_id");
        groups.push(PrincipalQuotaRecord {
            id: rq_id,
            principal_type: OwnerType::Group,
            principal_id: gid,
            principal_name: r.get("authentik_group_name"),
            cpu_millicores: r.get("cpu_millicores"),
            memory_mib: r.get("memory_mib"),
            storage_gi: r.get("storage_gi"),
            max_servers: r.get("max_servers"),
            quota_disabled: rq_id.is_none() || r.get::<bool, _>("quota_disabled"),
            usage,
            updated_at: r.get("updated_at"),
        });
    }

    Ok(Json(MyQuotasResponse {
        is_admin: principal.is_admin(),
        user,
        groups,
    }))
}

pub async fn admin_list_quotas(
    CurrentUser(principal): CurrentUser,
    State(state): State<AppState>,
) -> Result<Json<Vec<PrincipalQuotaRecord>>, AppError> {
    if !principal.is_admin() {
        return Err(AppError::Forbidden("admin access required".to_string()));
    }

    let user_rows = sqlx::query(
        r"
        SELECT u.id, u.username, rq.id AS rq_id,
               rq.cpu_millicores, rq.memory_mib, rq.storage_gi, rq.max_servers,
               COALESCE(rq.quota_disabled, FALSE) AS quota_disabled, rq.updated_at
        FROM users u
        LEFT JOIN resource_quotas rq ON rq.principal_type = 'user' AND rq.principal_id = u.id
        ORDER BY u.username
        ",
    )
    .fetch_all(&state.db)
    .await?;

    let group_rows = sqlx::query(
        r"
        SELECT g.id, g.authentik_group_name, rq.id AS rq_id,
               rq.cpu_millicores, rq.memory_mib, rq.storage_gi, rq.max_servers,
               COALESCE(rq.quota_disabled, FALSE) AS quota_disabled, rq.updated_at
        FROM groups g
        LEFT JOIN resource_quotas rq ON rq.principal_type = 'group' AND rq.principal_id = g.id
        ORDER BY g.authentik_group_name
        ",
    )
    .fetch_all(&state.db)
    .await?;

    let mut out = Vec::with_capacity(user_rows.len() + group_rows.len());
    for r in group_rows {
        let gid: Uuid = r.get("id");
        let usage = compute_owner_usage(&state.db, OwnerType::Group, gid, None).await?;
        out.push(PrincipalQuotaRecord {
            id: r.get("rq_id"),
            principal_type: OwnerType::Group,
            principal_id: gid,
            principal_name: r.get("authentik_group_name"),
            cpu_millicores: r.get("cpu_millicores"),
            memory_mib: r.get("memory_mib"),
            storage_gi: r.get("storage_gi"),
            max_servers: r.get("max_servers"),
            quota_disabled: r.get("quota_disabled"),
            usage,
            updated_at: r.get("updated_at"),
        });
    }
    for r in user_rows {
        let uid: Uuid = r.get("id");
        let usage = compute_owner_usage(&state.db, OwnerType::User, uid, None).await?;
        out.push(PrincipalQuotaRecord {
            id: r.get("rq_id"),
            principal_type: OwnerType::User,
            principal_id: uid,
            principal_name: r.get("username"),
            cpu_millicores: r.get("cpu_millicores"),
            memory_mib: r.get("memory_mib"),
            storage_gi: r.get("storage_gi"),
            max_servers: r.get("max_servers"),
            quota_disabled: r.get("quota_disabled"),
            usage,
            updated_at: r.get("updated_at"),
        });
    }
    Ok(Json(out))
}

pub async fn admin_upsert_quota(
    CurrentUser(principal): CurrentUser,
    State(state): State<AppState>,
    Json(req): Json<UpsertQuotaRequest>,
) -> Result<Json<serde_json::Value>, AppError> {
    if !principal.is_admin() {
        return Err(AppError::Forbidden("admin access required".to_string()));
    }
    for (name, val) in [
        ("cpuMillicores", req.cpu_millicores),
        ("memoryMib", req.memory_mib),
        ("storageGi", req.storage_gi),
        ("maxServers", req.max_servers),
    ] {
        if let Some(v) = val
            && v < 0
        {
            return Err(AppError::BadRequestField(
                name,
                format!("{name} must be >= 0"),
            ));
        }
    }

    let id: Uuid = sqlx::query_scalar(
        r"
        INSERT INTO resource_quotas (
            principal_type, principal_id, cpu_millicores, memory_mib, storage_gi, max_servers, quota_disabled, updated_at
        )
        VALUES ($1, $2, $3, $4, $5, $6, $7, NOW())
        ON CONFLICT (principal_type, principal_id) DO UPDATE
        SET cpu_millicores = EXCLUDED.cpu_millicores,
            memory_mib = EXCLUDED.memory_mib,
            storage_gi = EXCLUDED.storage_gi,
            max_servers = EXCLUDED.max_servers,
            quota_disabled = EXCLUDED.quota_disabled,
            updated_at = NOW()
        RETURNING id
        ",
    )
    .bind(req.principal_type.as_str())
    .bind(req.principal_id)
    .bind(req.cpu_millicores)
    .bind(req.memory_mib)
    .bind(req.storage_gi)
    .bind(req.max_servers)
    .bind(req.quota_disabled)
    .fetch_one(&state.db)
    .await?;

    record_audit(
        &state.db,
        Some(principal.user_id),
        "quota.upsert",
        req.principal_type.as_str(),
        Some(&req.principal_id.to_string()),
        serde_json::json!({
            "cpuMillicores": req.cpu_millicores,
            "memoryMib": req.memory_mib,
            "storageGi": req.storage_gi,
            "maxServers": req.max_servers,
            "quotaDisabled": req.quota_disabled,
        }),
    )
    .await;

    Ok(Json(serde_json::json!({ "id": id, "saved": true })))
}

pub async fn admin_delete_quota(
    CurrentUser(principal): CurrentUser,
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
) -> Result<Json<serde_json::Value>, AppError> {
    if !principal.is_admin() {
        return Err(AppError::Forbidden("admin access required".to_string()));
    }
    let res = sqlx::query("DELETE FROM resource_quotas WHERE id = $1")
        .bind(id)
        .execute(&state.db)
        .await?;
    if res.rows_affected() == 0 {
        return Err(AppError::NotFound("quota record not found".to_string()));
    }
    Ok(Json(serde_json::json!({ "deleted": true })))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_refusal_says_what_is_free() {
        let limits = QuotaLimits {
            cpu_millicores: Some(2000),
            memory_mib: Some(4096),
            storage_gi: Some(50),
            ..QuotaLimits::default()
        };
        let usage = QuotaUsage {
            cpu_millicores: 500,
            memory_mib: 1024,
            storage_gi: 20,
            server_count: 1,
        };
        let check = |cpu, mem, disk, runs| match check_limits_against(
            &limits, &usage, cpu, mem, disk, 1, runs,
        ) {
            Ok(()) => String::new(),
            Err(e) => e.to_string(),
        };
        assert_eq!(check(1500, 3072, 30, true), "");
        assert_eq!(check(4000, 6144, 30, false), "");
        assert!(check(4000, 1, 1, true).contains("needs 4 cores, 1.5 of 2 are free"));
        assert!(check(1, 6144, 1, true).contains("needs 6 GiB, 3 of 4 GiB are free"));
        assert!(check(1, 1, 31, false).contains("needs 31 GiB, 30 of 50 GiB are free"));
    }

    #[test]
    fn only_real_limits_count() {
        assert!(!QuotaLimits::default().is_limited());
        let mut limits = QuotaLimits {
            storage_gi: Some(50),
            ..QuotaLimits::default()
        };
        assert!(limits.is_limited());
        limits.quota_disabled = true;
        assert!(!limits.is_limited());
    }
}
