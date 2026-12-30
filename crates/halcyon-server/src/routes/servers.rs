use std::collections::{BTreeSet, HashMap, HashSet};

use axum::Json;
use axum::extract::ws::{Message, WebSocket};
use axum::extract::{Path, Query, State, WebSocketUpgrade};
use axum::http::StatusCode;
use axum::response::Response;
use futures::StreamExt;
use halcyon_core::{
    Actor, FileEntry, GameTemplate, Group, OwnerType, PortExposure, PortProtocol, PowerAction,
    ResourceLimits, RuntimeKind, SERVER_GRANTABLE_PERMISSIONS, SchedulingMode, Server, ServerDns,
    ServerPermissionGrant, ServerPort, ServerRole, ServerStatus, can_access_server,
    can_manage_server_access, is_server_owner, slugify, validate_resource_limits,
};
use halcyon_runtime::{LogStart, RuntimeError};
use serde::{Deserialize, Serialize};
use sqlx::Row;
use tokio::time::Duration;
use uuid::Uuid;

use crate::actor::CurrentUser;
use crate::audit::record_audit;
use crate::domains::{DnsDomain, allowed_domains_for_actor, resolve_dns_selection};
use crate::error::AppError;
use crate::game_settings::{follow_rename, name_new_server, prepare};
use crate::networking::{
    allocate_ports_in_tx, load_networking_settings, resolve_load_balancer_choice,
};
use crate::quotas::{check_create_quota, check_resize_quota, check_start_quota};
use crate::state::AppState;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateServerRequest {
    pub name: String,
    pub template_id: Option<Uuid>,
    pub template_slug: Option<String>,
    pub owner_type: OwnerType,
    pub owner_user_id: Option<Uuid>,
    pub owner_group_id: Option<Uuid>,
    pub preferred_node: Option<String>,
    #[serde(default)]
    pub scheduling_mode: SchedulingMode,
    pub k8s_namespace: Option<String>,
    pub storage_class: Option<String>,
    pub storage_size_gi: Option<i32>,
    pub port_exposure: Option<PortExposure>,
    pub image: Option<String>,
    #[serde(default)]
    pub env_vars: HashMap<String, String>,
    pub resource_limits: Option<ResourceLimits>,
    #[serde(default)]
    pub start_immediately: bool,
    /// `LoadBalancer` endpoint ID when multiple LBs are configured.
    pub load_balancer_id: Option<Uuid>,
    /// Selected domain ID from `GET /api/v1/dns`.
    pub dns_domain_id: Option<Uuid>,
    /// Relative subdomain (or `""` for apex when allowed).
    pub dns_subdomain: Option<String>,
    /// Legacy alias for `dnsSubdomain`.
    pub dns_name: Option<String>,
    /// Reachable from the internet; without it, yes where the domain allows public records.
    pub dns_public: Option<bool>,
    /// Admin-only: exclude server from owner's contingent & lock resource edits for non-admins.
    #[serde(default)]
    pub quota_exempt: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateServerRequest {
    pub name: Option<String>,
    pub preferred_node: Option<String>,
    pub scheduling_mode: Option<SchedulingMode>,
    pub owner_type: Option<OwnerType>,
    pub owner_user_id: Option<Uuid>,
    pub owner_group_id: Option<Uuid>,
    pub image: Option<String>,
    pub env_vars: Option<HashMap<String, String>>,
    pub resource_limits: Option<ResourceLimits>,
    pub load_balancer_id: Option<Uuid>,
    pub dns_domain_id: Option<Uuid>,
    pub dns_subdomain: Option<String>,
    /// New name; an empty string removes it or selects apex depending on `dnsDomainId`.
    pub dns_name: Option<String>,
    pub dns_public: Option<bool>,
    pub quota_exempt: Option<bool>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PowerRequest {
    pub action: PowerAction,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FilePathQuery {
    #[serde(default)]
    pub path: String,
    #[serde(default)]
    pub raw: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WriteFileRequest {
    pub path: String,
    pub content: String,
}

const SERVER_EFFECTIVE_PERMISSIONS: &[&str] = &[
    "server.view",
    "server.delete",
    "server.power",
    "server.console.read",
    "server.console.write",
    "server.files.read",
    "server.files.write",
    "server.backups.manage",
    "server.schedules.manage",
    "server.config.edit",
    "server.mods.manage",
    "vm.vnc",
    "vm.snapshot",
];

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LogsQuery {
    pub tail_lines: Option<i64>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConsoleCommandRequest {
    pub command: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ServerResponse {
    #[serde(flatten)]
    pub server: Server,
    pub cluster_warning: Option<String>,
    /// The server's name and records, when it has one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dns: Option<ServerDns>,
    /// Why the records of the name could not be written, from the last attempt.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dns_warning: Option<String>,
    /// Address and port players use while the server has no name.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub public_target: Option<String>,
    /// Effective permissions the signed-in user holds on this server.
    pub my_permissions: Vec<String>,
    /// Whether the signed-in user may share/revoke per-server access grants.
    pub can_manage_access: bool,
}

#[derive(Clone, Default)]
pub struct DnsRenderContext {
    pub public_target: Option<String>,
    pub domain_public: bool,
}

fn srv_record_name(server: &Server, fqdn: Option<&str>) -> Option<String> {
    let fqdn = fqdn?;
    let srv_port = server
        .dns_srv_port
        .as_deref()
        .and_then(|name| server.ports.iter().find(|p| p.name == name))
        .or_else(|| {
            server
                .ports
                .iter()
                .find(|p| p.exposure == PortExposure::LoadBalancer)
        })?;
    let svc = server.dns_srv_service.as_deref()?;
    Some(format!(
        "_{svc}._{}.{fqdn}",
        srv_port.protocol.as_k8s_str().to_ascii_lowercase()
    ))
}

fn build_dns_plan(state: &AppState, server: &Server, ctx: &DnsRenderContext) -> Option<ServerDns> {
    let fqdn = server
        .dns_fqdn
        .as_deref()
        .filter(|s| !s.is_empty())
        .map(ToString::to_string)
        .or_else(|| {
            let zone = state.config.dns.zone.trim().trim_end_matches('.');
            let label = server.dns_name.as_deref().filter(|s| !s.is_empty())?;
            if zone.is_empty() {
                None
            } else {
                Some(format!("{label}.{zone}"))
            }
        })?;

    let pub_target = ctx
        .public_target
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .or_else(|| Some(state.config.dns.public.target.trim()).filter(|s| !s.is_empty()));
    let pub_enabled = ctx.domain_public
        && (state.config.dns.public.enabled || state.dns_sync.cloudflare_configured());
    let int_enabled = state.config.dns.internal || state.dns_sync.unifi_configured();

    Some(halcyon_core::plan_with_targets(
        server,
        &fqdn,
        state.config.dns.ttl,
        int_enabled,
        server.load_balancer_internal_ip.as_deref(),
        pub_enabled,
        pub_target,
    ))
}

pub async fn sync_dns_for_server(
    state: &AppState,
    server: &Server,
    old_fqdn: Option<&str>,
    old_srv_name: Option<&str>,
) -> Option<String> {
    let row = sqlx::query(
        r"
        SELECT s.dns_home_ip, d.cloudflare_zone_id,
               COALESCE(d.public_enabled, TRUE) AS public_enabled,
               lb.public_target
        FROM servers s
        LEFT JOIN dns_domains d ON d.id = s.dns_domain_id
        LEFT JOIN load_balancers lb ON lb.id = s.load_balancer_id
        WHERE s.id = $1
        ",
    )
    .bind(server.id)
    .fetch_one(&state.db)
    .await;
    let row = match row {
        Ok(row) => row,
        Err(err) => return Some(format!("could not read the domain: {err}")),
    };
    let home_ip: Option<String> = row.get("dns_home_ip");
    let ctx = DnsRenderContext {
        public_target: row.get("public_target"),
        domain_public: row.get("public_enabled"),
    };
    let plan = build_dns_plan(state, server, &ctx);
    let outcome = state
        .dns_sync
        .sync_server(
            old_fqdn,
            old_srv_name,
            plan.as_ref(),
            row.get::<Option<String>, _>("cloudflare_zone_id")
                .as_deref(),
            home_ip.as_deref(),
        )
        .await;
    if outcome.home_written {
        let written = plan
            .as_ref()
            .filter(|p| p.problem.is_none())
            .and_then(|p| {
                p.records
                    .iter()
                    .find(|r| r.scope == halcyon_core::DnsScope::Internal && r.kind != "SRV")
            })
            .and_then(|r| r.value.clone());
        if written != home_ip
            && let Err(err) = sqlx::query("UPDATE servers SET dns_home_ip = $2 WHERE id = $1")
                .bind(server.id)
                .bind(&written)
                .execute(&state.db)
                .await
        {
            tracing::warn!(error = %err, "could not store the address written to the home DNS");
        }
    }
    if outcome.problems.is_empty() {
        state.dns_problems.remove(&server.id);
        None
    } else {
        let text = outcome.problems.join(" ");
        state.dns_problems.insert(server.id, text.clone());
        Some(text)
    }
}

/// Writes the records of all servers with a name again, or of those under one domain.
pub async fn sync_all_dns(state: &AppState, domain_id: Option<Uuid>) {
    if !state.dns_sync.cloudflare_configured() && !state.dns_sync.unifi_configured() {
        return;
    }
    let ids: Vec<Uuid> = sqlx::query_scalar(
        "SELECT id FROM servers WHERE dns_fqdn IS NOT NULL AND ($1::uuid IS NULL OR dns_domain_id = $1)",
    )
    .bind(domain_id)
    .fetch_all(&state.db)
    .await
    .unwrap_or_default();
    for id in ids {
        if let Ok(server) = load_server_record(&state.db, id).await {
            let fqdn = server.dns_fqdn.clone();
            let srv = srv_record_name(&server, fqdn.as_deref());
            sync_dns_for_server(state, &server, fqdn.as_deref(), srv.as_deref()).await;
        }
    }
}

/// Passwords in the variables are for those who may change them, not for everyone who may look.
fn hide_secrets(server: &mut Server, principal: &Actor, grants: &[ServerPermissionGrant]) {
    if can_access_server(principal, server, "server.config.edit", grants) {
        return;
    }
    for (key, value) in &mut server.env_vars {
        let key = key.to_ascii_uppercase();
        let secret = ["PASS", "TOKEN", "SECRET", "KEY"]
            .iter()
            .any(|w| key.contains(w));
        if secret && !value.is_empty() {
            *value = "\u{2022}\u{2022}\u{2022}\u{2022}".to_string();
        }
    }
}

impl ServerResponse {
    pub fn with_ctx(
        state: &AppState,
        mut server: Server,
        cluster_warning: Option<String>,
        principal: &Actor,
        grants: &[ServerPermissionGrant],
        ctx: &DnsRenderContext,
    ) -> Self {
        hide_secrets(&mut server, principal, grants);
        let mut dns = build_dns_plan(state, &server, ctx);
        let hide_ips = state.config.networking.hide_internal_ips && !principal.is_admin();
        if hide_ips {
            for p in &mut server.ports {
                p.external_ip = None;
            }
            if let Some(ref mut d) = dns {
                for r in &mut d.records {
                    if r.scope == halcyon_core::DnsScope::Internal && r.kind != "SRV" {
                        r.value = Some("hidden".to_string());
                    }
                }
            }
        }
        let my_permissions = SERVER_EFFECTIVE_PERMISSIONS
            .iter()
            .filter(|perm| can_access_server(principal, &server, perm, grants))
            .map(|perm| (*perm).to_string())
            .collect();
        let can_manage_access = can_manage_server_access(principal, &server, grants);
        let dns_warning = state.dns_problems.get(&server.id).map(|p| p.clone());
        let public_target = Some(ctx.public_target.as_deref().unwrap_or_default().trim())
            .filter(|t| !t.is_empty())
            .or_else(|| Some(state.config.dns.public.target.trim()).filter(|t| !t.is_empty()))
            .map(ToString::to_string);
        Self {
            server,
            cluster_warning,
            dns,
            dns_warning,
            public_target,
            my_permissions,
            can_manage_access,
        }
    }

    pub fn new(
        state: &AppState,
        server: Server,
        cluster_warning: Option<String>,
        principal: &Actor,
        grants: &[ServerPermissionGrant],
    ) -> Self {
        Self::with_ctx(
            state,
            server,
            cluster_warning,
            principal,
            grants,
            &DnsRenderContext {
                public_target: None,
                domain_public: true,
            },
        )
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
#[allow(clippy::struct_excessive_bools)]
pub struct DnsInfo {
    pub enabled: bool,
    pub zone: String,
    pub internal: bool,
    pub public: bool,
    pub domains: Vec<DnsDomain>,
    pub default_domain_id: Option<Uuid>,
    pub port_range_start: i32,
    pub port_range_end: i32,
    pub hide_internal_ips: bool,
    pub cloudflare_enabled: bool,
    pub unifi_enabled: bool,
}

/// `GET /api/v1/dns`: permitted domains, defaults, and port range for server setup.
pub async fn dns_info(
    CurrentUser(principal): CurrentUser,
    State(state): State<AppState>,
) -> Result<Json<DnsInfo>, AppError> {
    let domains = allowed_domains_for_actor(&state.db, &principal).await?;
    let default_domain_id = domains
        .iter()
        .find(|d| d.is_default)
        .or_else(|| domains.first())
        .map(|d| d.id);
    let default_zone = domains
        .iter()
        .find(|d| Some(d.id) == default_domain_id)
        .map_or_else(
            || {
                state
                    .config
                    .dns
                    .zone
                    .trim()
                    .trim_end_matches('.')
                    .to_string()
            },
            |d| d.zone.clone(),
        );
    let net = load_networking_settings(&state.db, &state).await?;
    let enabled = !domains.is_empty()
        || (state.config.dns.enabled && !state.config.dns.zone.trim().is_empty());
    Ok(Json(DnsInfo {
        enabled,
        zone: default_zone,
        internal: state.config.dns.internal || net.unifi_enabled,
        public: state.config.dns.public.enabled || net.cloudflare_enabled,
        domains,
        default_domain_id,
        port_range_start: net.port_range_start,
        port_range_end: net.port_range_end,
        hide_internal_ips: net.hide_internal_ips,
        cloudflare_enabled: net.cloudflare_enabled,
        unifi_enabled: net.unifi_enabled,
    }))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DnsNameQuery {
    pub domain_id: Option<Uuid>,
    pub subdomain: Option<String>,
    pub name: Option<String>,
    pub except: Option<Uuid>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DnsNameCheck {
    pub available: bool,
    pub fqdn: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

/// `GET /api/v1/dns/check?domainId=...&subdomain=...`: live feedback while typing.
pub async fn dns_check(
    CurrentUser(principal): CurrentUser,
    State(state): State<AppState>,
    Query(q): Query<DnsNameQuery>,
) -> Result<Json<DnsNameCheck>, AppError> {
    let sub = q.subdomain.as_deref().or(q.name.as_deref()).unwrap_or("");
    match resolve_dns_selection(
        &state.db,
        &principal,
        q.domain_id,
        Some(sub),
        None,
        sub,
        false,
        q.except,
        &state.config.dns.zone,
    )
    .await
    {
        Ok(res) => Ok(Json(DnsNameCheck {
            available: true,
            fqdn: res.dns_fqdn,
            reason: None,
        })),
        Err(
            AppError::BadRequest(m)
            | AppError::Forbidden(m)
            | AppError::Conflict(m)
            | AppError::BadRequestField(_, m)
            | AppError::ConflictField(_, m),
        ) => Ok(Json(DnsNameCheck {
            available: false,
            fqdn: None,
            reason: Some(m),
        })),
        Err(e) => Err(e),
    }
}

pub async fn load_template_by_id_or_slug(
    db: &sqlx::PgPool,
    id: Option<Uuid>,
    slug: Option<&str>,
) -> Result<(Uuid, GameTemplate), AppError> {
    let row = if let Some(tid) = id {
        sqlx::query("SELECT id, parsed_spec FROM templates WHERE id = $1")
            .bind(tid)
            .fetch_optional(db)
            .await?
    } else if let Some(tslug) = slug {
        sqlx::query("SELECT id, parsed_spec FROM templates WHERE slug = $1")
            .bind(tslug)
            .fetch_optional(db)
            .await?
    } else {
        return Err(AppError::BadRequest(
            "template_id or template_slug is required".to_string(),
        ));
    }
    .ok_or_else(|| AppError::NotFound("template not found".to_string()))?;

    let tid: Uuid = row.get("id");
    let parsed_val: serde_json::Value = row.get("parsed_spec");
    let tpl: GameTemplate = serde_json::from_value(parsed_val)
        .map_err(|e| AppError::Internal(format!("invalid template JSON: {e}")))?;
    Ok((tid, tpl))
}

pub async fn load_server_grants(
    db: &sqlx::PgPool,
    server_id: Uuid,
) -> Result<Vec<ServerPermissionGrant>, AppError> {
    let rows = sqlx::query(
        "SELECT principal_type, principal_id, permissions FROM server_permissions WHERE server_id = $1",
    )
    .bind(server_id)
    .fetch_all(db)
    .await?;

    Ok(rows_to_grants(&rows))
}

fn rows_to_grants(rows: &[sqlx::postgres::PgRow]) -> Vec<ServerPermissionGrant> {
    let mut grants = Vec::with_capacity(rows.len());
    for r in rows {
        let ptype_str: String = r.get("principal_type");
        let Some(principal_type) = OwnerType::parse(&ptype_str) else {
            continue;
        };
        let perms_val: serde_json::Value = r.get("permissions");
        let perms_vec: Vec<String> = serde_json::from_value(perms_val).unwrap_or_default();
        grants.push(ServerPermissionGrant {
            principal_type,
            principal_id: r.get("principal_id"),
            permissions: perms_vec.into_iter().collect::<HashSet<_>>(),
        });
    }
    grants
}

pub async fn load_server_ports(
    db: &sqlx::PgPool,
    server_id: Uuid,
) -> Result<Vec<ServerPort>, AppError> {
    let rows = sqlx::query(
        "SELECT id, server_id, name, port, protocol, exposure, external_ip, external_port, load_balancer_id, allocated_port FROM server_ports WHERE server_id = $1 ORDER BY port, protocol",
    )
    .bind(server_id)
    .fetch_all(db)
    .await?;

    Ok(rows.iter().map(row_to_port).collect())
}

fn row_to_port(r: &sqlx::postgres::PgRow) -> ServerPort {
    let proto_str: String = r.get("protocol");
    let exp_str: String = r.get("exposure");
    let allocated_port: Option<i32> = r.try_get("allocated_port").ok().flatten();
    let external_port: Option<i32> = r.try_get("external_port").ok().flatten();
    ServerPort {
        id: r.get("id"),
        server_id: r.get("server_id"),
        name: r.get("name"),
        port: r.get("port"),
        protocol: PortProtocol::parse(&proto_str).unwrap_or(PortProtocol::Tcp),
        exposure: PortExposure::parse(&exp_str).unwrap_or(PortExposure::LoadBalancer),
        external_ip: r.get("external_ip"),
        external_port: allocated_port.or(external_port),
        load_balancer_id: r.try_get("load_balancer_id").ok().flatten(),
        allocated_port,
    }
}

pub fn status_from_str(s: &str) -> ServerStatus {
    match s {
        "running" => ServerStatus::Running,
        "starting" => ServerStatus::Starting,
        "stopping" => ServerStatus::Stopping,
        "degraded" => ServerStatus::Degraded,
        "failed" => ServerStatus::Failed,
        "stopped" => ServerStatus::Stopped,
        _ => ServerStatus::Unknown,
    }
}

pub fn status_to_str(s: ServerStatus) -> &'static str {
    match s {
        ServerStatus::Stopped => "stopped",
        ServerStatus::Starting => "starting",
        ServerStatus::Stopping => "stopping",
        ServerStatus::Running => "running",
        ServerStatus::Degraded => "degraded",
        ServerStatus::Failed => "failed",
        ServerStatus::Unknown => "unknown",
    }
}

async fn load_server_with_ctx(
    db: &sqlx::PgPool,
    server_id: Uuid,
) -> Result<(Server, DnsRenderContext), AppError> {
    let row = sqlx::query(
        r"
        SELECT s.*, (SELECT revision FROM server_banners WHERE server_id=s.id) AS banner_revision,
               (SELECT revision FROM server_icons WHERE server_id=s.id) AS icon_revision,
               t.slug AS template_slug,
               COALESCE(u.username, g.authentik_group_name) AS owner_name,
               lb.name AS lb_name,
               lb.internal_ip AS lb_internal_ip,
               lb.public_target AS lb_public_target,
               ('halcyon-lb-' || lb.slug) AS lb_sharing_key,
               dd.public_enabled AS domain_public_enabled
        FROM servers s
        INNER JOIN templates t ON t.id = s.template_id
        LEFT JOIN users u ON u.id = s.owner_user_id
        LEFT JOIN groups g ON g.id = s.owner_group_id
        LEFT JOIN load_balancers lb ON lb.id = s.load_balancer_id
        LEFT JOIN dns_domains dd ON dd.id = s.dns_domain_id
        WHERE s.id = $1
        ",
    )
    .bind(server_id)
    .fetch_optional(db)
    .await?
    .ok_or_else(|| AppError::NotFound("server not found".to_string()))?;

    let ports = load_server_ports(db, server_id).await?;
    Ok(row_to_server_with_ctx(&row, ports))
}

pub async fn load_server_record(db: &sqlx::PgPool, server_id: Uuid) -> Result<Server, AppError> {
    Ok(load_server_with_ctx(db, server_id).await?.0)
}

fn row_to_server_with_ctx(
    row: &sqlx::postgres::PgRow,
    ports: Vec<ServerPort>,
) -> (Server, DnsRenderContext) {
    let id: Uuid = row.get("id");
    let runtime_str: String = row.get("runtime");
    let owner_type_str: String = row.get("owner_type");
    let sched_str: String = row.get("scheduling_mode");
    let status_str: String = row.get("status");
    let env_val: serde_json::Value = row.get("env_vars");
    let limits_val: serde_json::Value = row.get("resource_limits");

    let env_vars: HashMap<String, String> = serde_json::from_value(env_val).unwrap_or_default();
    let resource_limits: ResourceLimits = serde_json::from_value(limits_val).unwrap_or_default();

    let server = Server {
        id,
        name: row.get("name"),
        slug: row.get("slug"),
        template_id: row.get("template_id"),
        template_slug: row.get("template_slug"),
        runtime: RuntimeKind::parse(&runtime_str).unwrap_or(RuntimeKind::K8sPod),
        owner_type: OwnerType::parse(&owner_type_str).unwrap_or(OwnerType::User),
        owner_user_id: row.get("owner_user_id"),
        owner_group_id: row.get("owner_group_id"),
        owner_name: row.get("owner_name"),
        preferred_node: row.get("preferred_node"),
        scheduling_mode: SchedulingMode::parse(&sched_str).unwrap_or(SchedulingMode::Preferred),
        k8s_namespace: row.get("k8s_namespace"),
        storage_class: row.get("storage_class"),
        storage_size_gi: row.get("storage_size_gi"),
        env_vars,
        resource_limits,
        status: status_from_str(&status_str),
        banner_revision: row.get("banner_revision"),
        icon_revision: row.get("icon_revision"),
        status_message: row.try_get("status_message").ok().flatten(),
        image: row.try_get("image").ok().flatten(),
        active_node: row.try_get("active_node").ok().flatten(),
        ports,
        dns_name: row.try_get("dns_name").ok().flatten(),
        dns_public: row.try_get("dns_public").unwrap_or(false),
        dns_srv_service: row.try_get("dns_srv_service").ok().flatten(),
        dns_srv_port: row.try_get("dns_srv_port").ok().flatten(),
        load_balancer_id: row.try_get("load_balancer_id").ok().flatten(),
        load_balancer_name: row.try_get("lb_name").ok().flatten(),
        load_balancer_internal_ip: row.try_get("lb_internal_ip").ok().flatten(),
        load_balancer_sharing_key: row.try_get("lb_sharing_key").ok().flatten(),
        dns_domain_id: row.try_get("dns_domain_id").ok().flatten(),
        dns_fqdn: row.try_get("dns_fqdn").ok().flatten(),
        quota_exempt: row.try_get("quota_exempt").unwrap_or(false),
        created_at: row.get("created_at"),
        updated_at: row.get("updated_at"),
    };
    let ctx = DnsRenderContext {
        public_target: row.try_get("lb_public_target").ok().flatten(),
        domain_public: row.try_get("domain_public_enabled").unwrap_or(true),
    };
    (server, ctx)
}

pub async fn enrich_live_status(state: &AppState, server: &mut Server) -> Option<String> {
    let Ok(driver) = state.drivers.get(server.runtime) else {
        return None;
    };
    match driver.get_status(server).await {
        Ok(live) => {
            server.status = live.status;
            server.status_message = live.status_message;
            server.active_node = live.active_node;
            for sp in &mut server.ports {
                if let Some(lp) = live
                    .ports
                    .iter()
                    .find(|p| p.name == sp.name && p.protocol == sp.protocol)
                    .or_else(|| {
                        live.ports
                            .iter()
                            .find(|p| p.port == sp.port && p.protocol == sp.protocol)
                    })
                {
                    sp.external_ip = lp.external_ip.clone();
                    sp.external_port = sp.allocated_port.or(lp.external_port);
                } else {
                    sp.external_ip = None;
                    sp.external_port = sp.allocated_port;
                }
            }
            let _ = sqlx::query(
                "UPDATE servers SET status = $2, active_node = $3, status_message = $4, updated_at = NOW() WHERE id = $1",
            )
            .bind(server.id)
            .bind(status_to_str(server.status))
            .bind(&server.active_node)
            .bind(&server.status_message)
            .execute(&state.db)
            .await;
            None
        }
        Err(RuntimeError::ClusterUnavailable(msg) | RuntimeError::NotImplemented(msg)) => Some(msg),
        Err(err) => Some(err.to_string()),
    }
}

fn validate_image_choice(
    tpl: &GameTemplate,
    requested: Option<&str>,
    is_admin: bool,
) -> Result<Option<String>, AppError> {
    let Some(raw) = requested.map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok(None);
    };
    let is_allowed =
        raw == tpl.spec.image.default || tpl.spec.image.alternatives.iter().any(|alt| alt == raw);
    if !is_allowed && !is_admin {
        return Err(AppError::BadRequest(format!(
            "image '{raw}' is not allowed by template '{}'",
            tpl.metadata.id
        )));
    }
    Ok(Some(raw.to_string()))
}

pub async fn list_servers(
    CurrentUser(principal): CurrentUser,
    State(state): State<AppState>,
) -> Result<Json<Vec<ServerResponse>>, AppError> {
    let rows = sqlx::query(
        r"
        SELECT s.*, (SELECT revision FROM server_banners WHERE server_id=s.id) AS banner_revision,
               (SELECT revision FROM server_icons WHERE server_id=s.id) AS icon_revision,
               t.slug AS template_slug,
               COALESCE(u.username, g.authentik_group_name) AS owner_name,
               lb.name AS lb_name,
               lb.internal_ip AS lb_internal_ip,
               lb.public_target AS lb_public_target,
               ('halcyon-lb-' || lb.slug) AS lb_sharing_key,
               dd.public_enabled AS domain_public_enabled
        FROM servers s
        INNER JOIN templates t ON t.id = s.template_id
        LEFT JOIN users u ON u.id = s.owner_user_id
        LEFT JOIN groups g ON g.id = s.owner_group_id
        LEFT JOIN load_balancers lb ON lb.id = s.load_balancer_id
        LEFT JOIN dns_domains dd ON dd.id = s.dns_domain_id
        ORDER BY s.created_at DESC
        ",
    )
    .fetch_all(&state.db)
    .await?;

    if rows.is_empty() {
        return Ok(Json(Vec::new()));
    }

    let server_ids: Vec<Uuid> = rows.iter().map(|r| r.get("id")).collect();

    let port_rows = sqlx::query(
        "SELECT id, server_id, name, port, protocol, exposure, external_ip, external_port, load_balancer_id, allocated_port FROM server_ports WHERE server_id = ANY($1) ORDER BY port, protocol",
    )
    .bind(&server_ids)
    .fetch_all(&state.db)
    .await?;

    let mut ports_map: HashMap<Uuid, Vec<ServerPort>> = HashMap::new();
    for pr in port_rows {
        let port = row_to_port(&pr);
        ports_map.entry(port.server_id).or_default().push(port);
    }

    let grant_rows = sqlx::query(
        "SELECT server_id, principal_type, principal_id, permissions FROM server_permissions WHERE server_id = ANY($1)",
    )
    .bind(&server_ids)
    .fetch_all(&state.db)
    .await?;

    let mut grants_map: HashMap<Uuid, Vec<sqlx::postgres::PgRow>> = HashMap::new();
    for gr in grant_rows {
        let sid: Uuid = gr.get("server_id");
        grants_map.entry(sid).or_default().push(gr);
    }

    let mut visible = Vec::new();
    for r in rows {
        let sid: Uuid = r.get("id");
        let ports = ports_map.remove(&sid).unwrap_or_default();
        let (srv, ctx) = row_to_server_with_ctx(&r, ports);
        let grants = grants_map.get(&sid).map_or_default(|g| rows_to_grants(g));
        if can_access_server(&principal, &srv, "server.view", &grants) {
            visible.push((srv, grants, ctx));
        }
    }

    Ok(Json(
        visible
            .into_iter()
            .map(|(s, g, ctx)| ServerResponse::with_ctx(&state, s, None, &principal, &g, &ctx))
            .collect(),
    ))
}

/// The two pictures a server can have of its own.
#[derive(Clone, Copy)]
enum Picture {
    Banner,
    Icon,
}

impl Picture {
    fn name(self) -> &'static str {
        match self {
            Self::Banner => "banner",
            Self::Icon => "icon",
        }
    }

    fn max_bytes(self) -> usize {
        match self {
            Self::Banner => 640 * 1024,
            Self::Icon => 256 * 1024,
        }
    }
}

fn is_webp(data: &[u8]) -> bool {
    data.len() >= 20
        && data.starts_with(b"RIFF")
        && &data[8..12] == b"WEBP"
        && matches!(&data[12..16], b"VP8 " | b"VP8L" | b"VP8X")
}

async fn read_picture(
    state: &AppState,
    principal: &Actor,
    id: Uuid,
    picture: Picture,
) -> Result<impl axum::response::IntoResponse + use<>, AppError> {
    let server = load_server_record(&state.db, id).await?;
    let grants = load_server_grants(&state.db, id).await?;
    if !can_access_server(principal, &server, "server.view", &grants) {
        return Err(AppError::Forbidden("cannot view this server".into()));
    }
    let bytes: Vec<u8> = sqlx::query_scalar(match picture {
        Picture::Banner => "SELECT image FROM server_banners WHERE server_id = $1",
        Picture::Icon => "SELECT image FROM server_icons WHERE server_id = $1",
    })
    .bind(id)
    .fetch_optional(&state.db)
    .await?
    .ok_or_else(|| AppError::NotFound(format!("this server has no own {}", picture.name())))?;
    Ok((
        [
            ("content-type", "image/webp"),
            ("cache-control", "private, no-store"),
            ("x-content-type-options", "nosniff"),
        ],
        bytes,
    ))
}

async fn write_picture(
    state: &AppState,
    principal: &Actor,
    id: Uuid,
    picture: Picture,
    image: &str,
) -> Result<Option<Uuid>, AppError> {
    use base64::{Engine, engine::general_purpose::STANDARD};
    let server = load_server_record(&state.db, id).await?;
    let grants = load_server_grants(&state.db, id).await?;
    if !can_access_server(principal, &server, "server.config.edit", &grants) {
        return Err(AppError::Forbidden(
            "missing permission server.config.edit".into(),
        ));
    }
    let revision = if image.is_empty() {
        sqlx::query(match picture {
            Picture::Banner => "DELETE FROM server_banners WHERE server_id = $1",
            Picture::Icon => "DELETE FROM server_icons WHERE server_id = $1",
        })
        .bind(id)
        .execute(&state.db)
        .await?;
        None
    } else {
        let data = STANDARD
            .decode(image)
            .map_err(|_| AppError::BadRequest("invalid image encoding".into()))?;
        if data.len() > picture.max_bytes() || !is_webp(&data) {
            return Err(AppError::BadRequest(format!(
                "expected a WebP {} up to {} KiB",
                picture.name(),
                picture.max_bytes() / 1024
            )));
        }
        let revision = Uuid::new_v4();
        sqlx::query(match picture {
Picture::Banner => "INSERT INTO server_banners (server_id, revision, image) VALUES ($1, $2, $3)
             ON CONFLICT (server_id) DO UPDATE SET revision = EXCLUDED.revision, image = EXCLUDED.image",
Picture::Icon => "INSERT INTO server_icons (server_id, revision, image) VALUES ($1, $2, $3)
             ON CONFLICT (server_id) DO UPDATE SET revision = EXCLUDED.revision, image = EXCLUDED.image",
})
        .bind(id)
        .bind(revision)
        .bind(data)
        .execute(&state.db)
        .await?;
        Some(revision)
    };
    if matches!(picture, Picture::Icon)
        && let Ok(driver) = state.drivers.get(server.runtime)
    {
        let (_, tpl) =
            load_template_by_id_or_slug(&state.db, Some(server.template_id), None).await?;
        prepare(state, driver.as_ref(), &server, &tpl).await;
    }
    record_audit(
        &state.db,
        Some(principal.user_id),
        &format!("server.{}.update", picture.name()),
        "server",
        Some(&id.to_string()),
        serde_json::json!({ "name": server.name, "own": revision.is_some() }),
    )
    .await;
    Ok(revision)
}

#[derive(Deserialize)]
pub struct PictureUpload {
    /// Base64 WebP; empty removes the own picture.
    image: String,
}

pub async fn get_banner(
    CurrentUser(principal): CurrentUser,
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
) -> Result<impl axum::response::IntoResponse, AppError> {
    read_picture(&state, &principal, id, Picture::Banner).await
}

pub async fn put_banner(
    CurrentUser(principal): CurrentUser,
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
    Json(req): Json<PictureUpload>,
) -> Result<Json<Option<Uuid>>, AppError> {
    write_picture(&state, &principal, id, Picture::Banner, &req.image)
        .await
        .map(Json)
}

pub async fn get_icon(
    CurrentUser(principal): CurrentUser,
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
) -> Result<impl axum::response::IntoResponse, AppError> {
    read_picture(&state, &principal, id, Picture::Icon).await
}

pub async fn put_icon(
    CurrentUser(principal): CurrentUser,
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
    Json(req): Json<PictureUpload>,
) -> Result<Json<Option<Uuid>>, AppError> {
    write_picture(&state, &principal, id, Picture::Icon, &req.image)
        .await
        .map(Json)
}

pub async fn get_server(
    CurrentUser(principal): CurrentUser,
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
) -> Result<Json<ServerResponse>, AppError> {
    let (mut server, ctx) = load_server_with_ctx(&state.db, id).await?;
    let grants = load_server_grants(&state.db, server.id).await?;
    if !can_access_server(&principal, &server, "server.view", &grants) {
        return Err(AppError::Forbidden("cannot view this server".to_string()));
    }
    let cluster_warning = enrich_live_status(&state, &mut server).await;
    Ok(Json(ServerResponse::with_ctx(
        &state,
        server,
        cluster_warning,
        &principal,
        &grants,
        &ctx,
    )))
}

pub async fn create_server(
    CurrentUser(principal): CurrentUser,
    State(state): State<AppState>,
    Json(req): Json<CreateServerRequest>,
) -> Result<(StatusCode, Json<ServerResponse>), AppError> {
    if !principal.has_global_permission("server.create") {
        return Err(AppError::Forbidden(
            "missing permission server.create".to_string(),
        ));
    }
    if req.name.trim().is_empty() {
        return Err(AppError::BadRequestField(
            "name",
            "server name must not be empty".to_string(),
        ));
    }
    if req
        .preferred_node
        .as_deref()
        .is_some_and(|n| !n.trim().is_empty())
        && !principal.has_global_permission("node.select")
    {
        return Err(AppError::Forbidden(
            "missing permission node.select".to_string(),
        ));
    }

    let (template_id, tpl) =
        load_template_by_id_or_slug(&state.db, req.template_id, req.template_slug.as_deref())
            .await?;

    let driver = state.drivers.get(tpl.spec.runtime)?;
    if !driver.is_implemented() {
        return Err(AppError::NotImplemented(format!(
            "runtime '{}' is not implemented yet",
            tpl.spec.runtime.as_str()
        )));
    }

    if let Some(ns) = req.k8s_namespace.as_deref().map(str::trim)
        && !ns.is_empty()
        && ns != state.config.kubernetes.namespace
    {
        return Err(AppError::BadRequest(format!(
            "k8s_namespace must be '{}'",
            state.config.kubernetes.namespace
        )));
    }

    let limit = state.config.limits.server_creates_per_min as usize;
    if !state
        .check_rate_limit(&format!("create_server:{}", principal.user_id), limit)
        .await
    {
        return Err(kronos_http::ApiError::too_many_requests(60).into());
    }

    let (owner_user_id, owner_group_id) = match req.owner_type {
        OwnerType::User => {
            let uid = req.owner_user_id.unwrap_or(principal.user_id);
            if !principal.is_admin() && uid != principal.user_id {
                return Err(AppError::Forbidden(
                    "cannot create a server owned by another user".to_string(),
                ));
            }
            (Some(uid), None)
        }
        OwnerType::Group => {
            let gid = req.owner_group_id.ok_or_else(|| {
                AppError::BadRequest(
                    "owner_group_id is required when owner_type is group".to_string(),
                )
            })?;
            if !principal.is_admin() && !principal.group_ids.contains(&gid) {
                return Err(AppError::Forbidden(
                    "cannot assign server to a group you do not belong to".to_string(),
                ));
            }
            (None, Some(gid))
        }
    };

    let storage_size_gi = req.storage_size_gi.unwrap_or(tpl.spec.storage.size_gi);
    if !(1..=2048).contains(&storage_size_gi) {
        return Err(AppError::BadRequestField(
            "storageSizeGi",
            "storageSizeGi must be between 1 and 2048".to_string(),
        ));
    }

    let limits = req.resource_limits.unwrap_or_else(|| ResourceLimits {
        cpu_request: tpl.spec.resources.requests.cpu.clone(),
        memory_request: tpl.spec.resources.requests.memory.clone(),
        cpu_limit: tpl.spec.resources.limits.cpu.clone(),
        memory_limit: tpl.spec.resources.limits.memory.clone(),
    });
    validate_resource_limits(&limits).map_err(|e| {
        if e.starts_with("cpu") {
            AppError::BadRequestField("cpu", e)
        } else if e.starts_with("memory") {
            AppError::BadRequestField("memory", e)
        } else {
            AppError::BadRequest(e)
        }
    })?;

    let merged_env = tpl.validate_env_vars(&req.env_vars, principal.is_admin())?;
    let image = validate_image_choice(&tpl, req.image.as_deref(), principal.is_admin())?;

    if req.quota_exempt && !principal.is_admin() {
        return Err(AppError::Forbidden(
            "only administrators can create servers outside the contingent".to_string(),
        ));
    }
    let owner_id = owner_user_id
        .or(owner_group_id)
        .ok_or_else(|| AppError::Internal("missing owner id".to_string()))?;
    let quota_lock = state.quota_lock(owner_id).await;
    check_create_quota(
        &state.db,
        &principal,
        req.owner_type,
        owner_id,
        &limits,
        storage_size_gi,
        req.start_immediately,
        req.quota_exempt,
    )
    .await?;

    let chosen_lb =
        resolve_load_balancer_choice(&state.db, &principal, req.load_balancer_id).await?;
    let net_settings = load_networking_settings(&state.db, &state).await?;
    let (range_start, range_end) = chosen_lb.as_ref().map_or(
        (net_settings.port_range_start, net_settings.port_range_end),
        |lb| (lb.port_range_start, lb.port_range_end),
    );

    let base_slug = slugify(&req.name);
    let unique_suffix = &Uuid::new_v4().to_string()[..8];
    let slug = format!("{base_slug}-{unique_suffix}");

    let namespace = state.config.kubernetes.namespace.clone();
    // Kind of storage and ports of the machines themselves are for administrators; for everyone
    // else the template decides.
    let storage_class = req
        .storage_class
        .as_deref()
        .filter(|_| principal.is_admin())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToString::to_string)
        .or_else(|| {
            tpl.spec
                .storage
                .effective_storage_class()
                .map(ToString::to_string)
        })
        .unwrap_or_else(|| {
            state
                .config
                .kubernetes
                .default_storage_class
                .trim()
                .to_string()
        });

    let dns_sel = resolve_dns_selection(
        &state.db,
        &principal,
        req.dns_domain_id,
        req.dns_subdomain.as_deref(),
        req.dns_name.as_deref(),
        &base_slug,
        true,
        None,
        &state.config.dns.zone,
    )
    .await?;
    let dns_srv = tpl.spec.dns.srv.clone();
    let dns_public = dns_sel.dns_fqdn.is_some()
        && req
            .dns_public
            .unwrap_or_else(|| dns_sel.domain.as_ref().is_some_and(|d| d.public_enabled));

    let initial_status = if req.start_immediately {
        ServerStatus::Starting
    } else {
        ServerStatus::Stopped
    };

    let mut tx = state.db.begin().await?;
    let row = sqlx::query(
        r"
        INSERT INTO servers (
            name, slug, template_id, runtime, owner_type, owner_user_id, owner_group_id,
            preferred_node, scheduling_mode, k8s_namespace, storage_class, storage_size_gi,
            env_vars, resource_limits, status, image,
            dns_name, dns_public, dns_srv_service, dns_srv_port,
            load_balancer_id, dns_domain_id, dns_fqdn, quota_exempt
        )
        VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15, $16,
                $17, $18, $19, $20, $21, $22, $23, $24)
        RETURNING id
        ",
    )
    .bind(req.name.trim())
    .bind(&slug)
    .bind(template_id)
    .bind(tpl.spec.runtime.as_str())
    .bind(req.owner_type.as_str())
    .bind(owner_user_id)
    .bind(owner_group_id)
    .bind(
        req.preferred_node
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty()),
    )
    .bind(req.scheduling_mode.as_str())
    .bind(&namespace)
    .bind(&storage_class)
    .bind(storage_size_gi)
    .bind(sqlx::types::Json(&merged_env))
    .bind(sqlx::types::Json(&limits))
    .bind(status_to_str(initial_status))
    .bind(&image)
    .bind(&dns_sel.dns_name)
    .bind(dns_public)
    .bind(dns_srv.as_ref().map(|s| s.service.clone()))
    .bind(dns_srv.as_ref().map(|s| s.port.clone()))
    .bind(chosen_lb.as_ref().map(|lb| lb.id))
    .bind(dns_sel.domain.as_ref().map(|d| d.id))
    .bind(&dns_sel.dns_fqdn)
    .bind(req.quota_exempt)
    .fetch_one(&mut *tx)
    .await?;

    let server_id: Uuid = row.get("id");
    let lb_id = chosen_lb.as_ref().map(|lb| lb.id);

    let exposures: Vec<PortExposure> = tpl
        .spec
        .ports
        .iter()
        .map(|port| {
            if port.exposure == PortExposure::Internal {
                PortExposure::Internal
            } else {
                req.port_exposure
                    .filter(|e| principal.is_admin() || *e == PortExposure::LoadBalancer)
                    .unwrap_or(port.exposure)
            }
        })
        .collect();
    let open: Vec<_> = tpl
        .spec
        .ports
        .iter()
        .zip(&exposures)
        .filter(|(_, exposure)| **exposure != PortExposure::Internal)
        .map(|(port, _)| (port.protocol, port.port))
        .collect();
    let mut allocated = allocate_ports_in_tx(&mut tx, lb_id, &open, range_start, range_end)
        .await?
        .into_iter();
    for (port, exposure) in tpl.spec.ports.iter().zip(exposures) {
        let allocated_port = if exposure == PortExposure::Internal {
            None
        } else {
            allocated.next()
        };
        sqlx::query(
            r"
            INSERT INTO server_ports (server_id, name, port, protocol, exposure, load_balancer_id, allocated_port, external_port)
            VALUES ($1, $2, $3, $4, $5, $6, $7, $7)
            ",
        )
        .bind(server_id)
        .bind(&port.name)
        .bind(port.port)
        .bind(port.protocol.as_k8s_str())
        .bind(exposure.as_str())
        .bind(lb_id)
        .bind(allocated_port)
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await?;
    drop(quota_lock);

    let (mut server, ctx) = load_server_with_ctx(&state.db, server_id).await?;
    let mut cluster_warning = None;
    name_new_server(&state, &server, &tpl).await;
    prepare(&state, driver.as_ref(), &server, &tpl).await;
    match driver.ensure_server(&server, &tpl).await {
        Ok(()) => {
            let _ = enrich_live_status(&state, &mut server).await;
        }
        Err(RuntimeError::ClusterUnavailable(msg)) => {
            cluster_warning = Some(msg);
        }
        Err(err) => {
            let _ = sqlx::query("DELETE FROM servers WHERE id = $1")
                .bind(server_id)
                .execute(&state.db)
                .await;
            return Err(AppError::from(err));
        }
    }

    if let Some(dns_warn) = sync_dns_for_server(&state, &server, None, None).await {
        cluster_warning = Some(match cluster_warning {
            Some(prev) => format!("{prev}; {dns_warn}"),
            None => dns_warn,
        });
    }

    record_audit(
        &state.db,
        Some(principal.user_id),
        "server.create",
        "server",
        Some(&server.id.to_string()),
        serde_json::json!({ "name": server.name, "template": server.template_slug }),
    )
    .await;

    Ok((
        StatusCode::CREATED,
        Json(ServerResponse::with_ctx(
            &state,
            server,
            cluster_warning,
            &principal,
            &[],
            &ctx,
        )),
    ))
}

pub async fn update_server(
    CurrentUser(principal): CurrentUser,
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
    Json(req): Json<UpdateServerRequest>,
) -> Result<Json<ServerResponse>, AppError> {
    let existing = load_server_record(&state.db, id).await?;
    let grants = load_server_grants(&state.db, id).await?;
    if !can_access_server(&principal, &existing, "server.config.edit", &grants) {
        return Err(AppError::Forbidden(
            "missing permission server.config.edit".to_string(),
        ));
    }

    let ownership_requested =
        req.owner_type.is_some() || req.owner_user_id.is_some() || req.owner_group_id.is_some();
    if ownership_requested && !can_manage_server_access(&principal, &existing, &grants) {
        return Err(AppError::Forbidden(
            "only the server owner, co-owner, or an admin can transfer ownership".to_string(),
        ));
    }

    if req
        .quota_exempt
        .is_some_and(|qe| qe != existing.quota_exempt)
        && !principal.is_admin()
    {
        return Err(AppError::Forbidden(
            "only administrators can change quota exemption".to_string(),
        ));
    }
    if existing.quota_exempt && !principal.is_admin() && req.resource_limits.is_some() {
        return Err(AppError::Forbidden(
            "only administrators can change the size of a server outside the contingent"
                .to_string(),
        ));
    }

    if req
        .preferred_node
        .as_deref()
        .is_some_and(|n| !n.trim().is_empty())
        && req.preferred_node != existing.preferred_node
        && !principal.has_global_permission("node.select")
    {
        return Err(AppError::Forbidden(
            "missing permission node.select".to_string(),
        ));
    }

    let (_, tpl) = load_template_by_id_or_slug(&state.db, Some(existing.template_id), None).await?;

    let name = match req.name {
        Some(n) => {
            if n.trim().is_empty() {
                return Err(AppError::BadRequestField(
                    "name",
                    "server name must not be empty".to_string(),
                ));
            }
            n.trim().to_string()
        }
        None => existing.name.clone(),
    };
    let preferred_node = match req.preferred_node {
        Some(n) if n.trim().is_empty() => None,
        Some(n) => Some(n.trim().to_string()),
        None => existing.preferred_node.clone(),
    };
    let scheduling_mode = req.scheduling_mode.unwrap_or(existing.scheduling_mode);

    let env_vars = match req.env_vars {
        Some(requested_env) => {
            tpl.validate_env_vars_update(&existing.env_vars, &requested_env, principal.is_admin())?
        }
        None => existing.env_vars.clone(),
    };

    let resource_limits = match req.resource_limits {
        Some(limits) => {
            validate_resource_limits(&limits).map_err(AppError::BadRequest)?;
            limits
        }
        None => existing.resource_limits.clone(),
    };
    let quota_exempt = req.quota_exempt.unwrap_or(existing.quota_exempt);
    let currently_running = matches!(
        existing.status,
        ServerStatus::Running | ServerStatus::Starting | ServerStatus::Degraded
    );

    let image = match req.image {
        Some(ref img) if img.trim().is_empty() => None,
        Some(ref img) => validate_image_choice(&tpl, Some(img), principal.is_admin())?,
        None => existing.image.clone(),
    };

    let (owner_type, owner_user_id, owner_group_id) = match req.owner_type {
        Some(OwnerType::User) => {
            let uid = req
                .owner_user_id
                .or(existing.owner_user_id)
                .unwrap_or(principal.user_id);
            if !principal.is_admin() && uid != principal.user_id {
                return Err(AppError::Forbidden(
                    "cannot transfer server ownership to another user".to_string(),
                ));
            }
            (OwnerType::User, Some(uid), None)
        }
        Some(OwnerType::Group) => {
            let gid = req
                .owner_group_id
                .or(existing.owner_group_id)
                .ok_or_else(|| AppError::BadRequest("owner_group_id is required".to_string()))?;
            if !principal.is_admin() && !principal.group_ids.contains(&gid) {
                return Err(AppError::Forbidden(
                    "cannot transfer server to a group you do not belong to".to_string(),
                ));
            }
            (OwnerType::Group, None, Some(gid))
        }
        None => (
            existing.owner_type,
            existing.owner_user_id,
            existing.owner_group_id,
        ),
    };

    let owner_id = owner_user_id
        .or(owner_group_id)
        .ok_or_else(|| AppError::Internal("missing owner id".to_string()))?;
    let quota_lock = state.quota_lock(owner_id).await;
    check_resize_quota(
        &state.db,
        &principal,
        owner_type,
        owner_user_id,
        owner_group_id,
        existing.id,
        &resource_limits,
        existing.storage_size_gi,
        quota_exempt,
        currently_running,
        existing.owner_user_id.or(existing.owner_group_id) != Some(owner_id),
    )
    .await?;

    let old_fqdn = existing.dns_fqdn.clone().or_else(|| {
        existing.dns_name.as_deref().and_then(|n| {
            let z = state.config.dns.zone.trim().trim_end_matches('.');
            (!z.is_empty()).then(|| format!("{n}.{z}"))
        })
    });
    let old_srv_name = srv_record_name(&existing, old_fqdn.as_deref());

    let mut default_public = existing.dns_public;
    let (dns_domain_id, dns_name, dns_fqdn) =
        if req.dns_domain_id.is_some() || req.dns_subdomain.is_some() || req.dns_name.is_some() {
            let domain_to_use = req.dns_domain_id.or(existing.dns_domain_id);
            let sub_raw = req.dns_subdomain.as_deref().or(req.dns_name.as_deref());
            // When caller explicitly sends empty dns_name WITHOUT a dns_domain_id/subdomain, allow removing DNS;
            // if dns_domain_id is set and sub_raw is "", check apex.
            if req.dns_domain_id.is_none()
                && req.dns_subdomain.is_none()
                && req.dns_name.as_deref().is_some_and(|s| s.trim().is_empty())
            {
                (None, None, None)
            } else {
                let res = resolve_dns_selection(
                    &state.db,
                    &principal,
                    domain_to_use,
                    sub_raw,
                    None,
                    &existing.slug,
                    false,
                    Some(id),
                    &state.config.dns.zone,
                )
                .await?;
                // A first hostname is public by default, a changed one stays as it was.
                if existing.dns_fqdn.is_none() {
                    default_public = res.domain.as_ref().is_some_and(|d| d.public_enabled);
                }
                (res.domain.map(|d| d.id), res.dns_name, res.dns_fqdn)
            }
        } else {
            (
                existing.dns_domain_id,
                existing.dns_name.clone(),
                existing.dns_fqdn.clone(),
            )
        };
    let dns_public = dns_fqdn.is_some() && req.dns_public.unwrap_or(default_public);

    let next_lb = if let Some(new_lb_id) = req.load_balancer_id
        && Some(new_lb_id) != existing.load_balancer_id
    {
        resolve_load_balancer_choice(&state.db, &principal, Some(new_lb_id)).await?
    } else {
        None
    };

    let mut tx = state.db.begin().await?;
    let next_lb_id = next_lb
        .as_ref()
        .map(|lb| lb.id)
        .or(existing.load_balancer_id);

    if let Some(ref lb) = next_lb {
        let open: Vec<_> = existing
            .ports
            .iter()
            .filter(|sp| sp.exposure != PortExposure::Internal)
            .collect();
        let wanted: Vec<_> = open
            .iter()
            .map(|sp| (sp.protocol, sp.effective_external_port()))
            .collect();
        let placed = allocate_ports_in_tx(
            &mut tx,
            Some(lb.id),
            &wanted,
            lb.port_range_start,
            lb.port_range_end,
        )
        .await?;
        for (sp, allocated) in open.into_iter().zip(placed) {
            sqlx::query(
                "UPDATE server_ports SET load_balancer_id = $2, allocated_port = $3, external_port = $3 WHERE id = $1",
            )
            .bind(sp.id)
            .bind(lb.id)
            .bind(allocated)
            .execute(&mut *tx)
            .await?;
        }
    }

    sqlx::query(
        r"
        UPDATE servers
        SET name = $2,
            preferred_node = $3,
            scheduling_mode = $4,
            owner_type = $5,
            owner_user_id = $6,
            owner_group_id = $7,
            env_vars = $8,
            resource_limits = $9,
            image = $10,
            dns_name = $11,
            dns_public = $12,
            load_balancer_id = $13,
            dns_domain_id = $14,
            dns_fqdn = $15,
            quota_exempt = $16,
            dns_srv_service = $17,
            dns_srv_port = $18,
            updated_at = NOW()
        WHERE id = $1
        ",
    )
    .bind(id)
    .bind(&name)
    .bind(&preferred_node)
    .bind(scheduling_mode.as_str())
    .bind(owner_type.as_str())
    .bind(owner_user_id)
    .bind(owner_group_id)
    .bind(sqlx::types::Json(&env_vars))
    .bind(sqlx::types::Json(&resource_limits))
    .bind(&image)
    .bind(&dns_name)
    .bind(dns_public)
    .bind(next_lb_id)
    .bind(dns_domain_id)
    .bind(&dns_fqdn)
    .bind(quota_exempt)
    .bind(tpl.spec.dns.srv.as_ref().map(|s| &s.service))
    .bind(tpl.spec.dns.srv.as_ref().map(|s| &s.port))
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    drop(quota_lock);

    let (mut server, ctx) = load_server_with_ctx(&state.db, id).await?;
    let mut cluster_warning = None;
    if let Ok(driver) = state.drivers.get(server.runtime) {
        follow_rename(&state, driver.as_ref(), &server, &tpl, &existing.name).await;
        match driver.ensure_server(&server, &tpl).await {
            Ok(()) => {
                let _ = enrich_live_status(&state, &mut server).await;
            }
            Err(RuntimeError::ClusterUnavailable(msg)) => {
                cluster_warning = Some(msg);
            }
            Err(err) => return Err(AppError::from(err)),
        }
    }

    if let Some(dns_warn) = sync_dns_for_server(
        &state,
        &server,
        old_fqdn.as_deref(),
        old_srv_name.as_deref(),
    )
    .await
    {
        cluster_warning = Some(match cluster_warning {
            Some(prev) => format!("{prev}; {dns_warn}"),
            None => dns_warn,
        });
    }

    record_audit(
        &state.db,
        Some(principal.user_id),
        "server.update",
        "server",
        Some(&id.to_string()),
        serde_json::json!({ "name": server.name }),
    )
    .await;

    Ok(Json(ServerResponse::with_ctx(
        &state,
        server,
        cluster_warning,
        &principal,
        &grants,
        &ctx,
    )))
}

pub async fn delete_server(
    CurrentUser(principal): CurrentUser,
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
) -> Result<Json<serde_json::Value>, AppError> {
    let server = load_server_record(&state.db, id).await?;
    let grants = load_server_grants(&state.db, id).await?;
    if !can_access_server(&principal, &server, "server.delete", &grants) {
        return Err(AppError::Forbidden(
            "missing permission server.delete".to_string(),
        ));
    }

    let old_fqdn = server.dns_fqdn.clone().or_else(|| {
        server.dns_name.as_deref().and_then(|n| {
            let z = state.config.dns.zone.trim().trim_end_matches('.');
            (!z.is_empty()).then(|| format!("{n}.{z}"))
        })
    });
    let old_srv_name = srv_record_name(&server, old_fqdn.as_deref());
    let (cf_zone_id, home_ip): (Option<String>, Option<String>) = sqlx::query_as(
        "SELECT d.cloudflare_zone_id, s.dns_home_ip FROM servers s LEFT JOIN dns_domains d ON d.id = s.dns_domain_id WHERE s.id = $1",
    )
    .bind(id)
    .fetch_optional(&state.db)
    .await?
    .unwrap_or_default();

    if let Ok(driver) = state.drivers.get(server.runtime) {
        match driver.delete_server(&server).await {
            Ok(()) | Err(RuntimeError::ClusterUnavailable(_) | RuntimeError::NotImplemented(_)) => {
            }
            Err(e) => return Err(AppError::from(e)),
        }
    }

    sqlx::query("DELETE FROM servers WHERE id = $1")
        .bind(id)
        .execute(&state.db)
        .await?;

    // Problems are logged there; the server is gone either way.
    state
        .dns_sync
        .sync_server(
            old_fqdn.as_deref(),
            old_srv_name.as_deref(),
            None,
            cf_zone_id.as_deref(),
            home_ip.as_deref(),
        )
        .await;
    state.dns_problems.remove(&id);

    record_audit(
        &state.db,
        Some(principal.user_id),
        "server.delete",
        "server",
        Some(&id.to_string()),
        serde_json::json!({ "name": server.name }),
    )
    .await;

    Ok(Json(serde_json::json!({ "deleted": true })))
}

pub async fn power_server(
    CurrentUser(principal): CurrentUser,
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
    Json(req): Json<PowerRequest>,
) -> Result<Json<ServerResponse>, AppError> {
    let (mut server, ctx) = load_server_with_ctx(&state.db, id).await?;
    let grants = load_server_grants(&state.db, id).await?;
    if !can_access_server(&principal, &server, "server.power", &grants) {
        return Err(AppError::Forbidden(
            "missing permission server.power".to_string(),
        ));
    }

    let mut quota_lock = None;
    if matches!(req.action, PowerAction::Start | PowerAction::Restart) {
        if let Some(owner) = server.owner_user_id.or(server.owner_group_id) {
            quota_lock = Some(state.quota_lock(owner).await);
        }
        let already_running = matches!(
            server.status,
            ServerStatus::Running | ServerStatus::Starting | ServerStatus::Degraded
        );
        check_start_quota(
            &state.db,
            &principal,
            server.owner_type,
            server.owner_user_id,
            server.owner_group_id,
            server.id,
            &server.resource_limits,
            server.quota_exempt,
            already_running,
        )
        .await?;
    }

    let (_, tpl) = load_template_by_id_or_slug(&state.db, Some(server.template_id), None).await?;
    let driver = state.drivers.get(server.runtime)?;

    let next_status = match req.action {
        PowerAction::Start | PowerAction::Restart => ServerStatus::Starting,
        PowerAction::Stop | PowerAction::Kill => ServerStatus::Stopping,
    };

    if matches!(req.action, PowerAction::Start | PowerAction::Restart) {
        prepare(&state, driver.as_ref(), &server, &tpl).await;
    }
    let cluster_warning = match driver.power_action(&server, &tpl, req.action).await {
        Ok(()) => None,
        Err(RuntimeError::ClusterUnavailable(msg)) => Some(msg),
        Err(err) => return Err(AppError::from(err)),
    };

    sqlx::query("UPDATE servers SET status = $2, updated_at = NOW() WHERE id = $1")
        .bind(id)
        .bind(status_to_str(next_status))
        .execute(&state.db)
        .await?;

    drop(quota_lock);
    server.status = next_status;
    let _ = enrich_live_status(&state, &mut server).await;

    let action_name = match req.action {
        PowerAction::Start => "start",
        PowerAction::Stop => "stop",
        PowerAction::Restart => "restart",
        PowerAction::Kill => "kill",
    };
    record_audit(
        &state.db,
        Some(principal.user_id),
        &format!("server.power.{action_name}"),
        "server",
        Some(&id.to_string()),
        serde_json::json!({}),
    )
    .await;

    Ok(Json(ServerResponse::with_ctx(
        &state,
        server,
        cluster_warning,
        &principal,
        &grants,
        &ctx,
    )))
}

pub async fn get_server_yaml(
    CurrentUser(principal): CurrentUser,
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
) -> Result<Json<serde_json::Value>, AppError> {
    let mut server = load_server_record(&state.db, id).await?;
    let grants = load_server_grants(&state.db, id).await?;
    if !can_access_server(&principal, &server, "server.view", &grants) {
        return Err(AppError::Forbidden("cannot view this server".to_string()));
    }
    hide_secrets(&mut server, &principal, &grants);
    let (_, tpl) = load_template_by_id_or_slug(&state.db, Some(server.template_id), None).await?;
    let driver = state.drivers.get(server.runtime)?;
    let yaml = driver.render_manifests_yaml(&server, &tpl)?;
    Ok(Json(serde_json::json!({ "yaml": yaml })))
}

pub async fn get_server_logs(
    CurrentUser(principal): CurrentUser,
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
    Query(query): Query<LogsQuery>,
) -> Result<Json<serde_json::Value>, AppError> {
    let server = load_server_record(&state.db, id).await?;
    let grants = load_server_grants(&state.db, id).await?;
    if !can_access_server(&principal, &server, "server.console.read", &grants) {
        return Err(AppError::Forbidden(
            "missing permission server.console.read".to_string(),
        ));
    }
    let tail_lines = query.tail_lines.unwrap_or(200).clamp(1, 5000);
    let driver = state.drivers.get(server.runtime)?;
    let logs = driver.get_logs(&server, tail_lines).await?;
    Ok(Json(serde_json::json!({
        "serverId": id,
        "tailLines": tail_lines,
        "logs": logs,
    })))
}

pub async fn send_console_command(
    CurrentUser(principal): CurrentUser,
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
    Json(req): Json<ConsoleCommandRequest>,
) -> Result<Json<serde_json::Value>, AppError> {
    let server = load_server_record(&state.db, id).await?;
    let grants = load_server_grants(&state.db, id).await?;
    if !can_access_server(&principal, &server, "server.console.write", &grants) {
        return Err(AppError::Forbidden(
            "missing permission server.console.write".to_string(),
        ));
    }
    let cmd = req.command.trim();
    if cmd.is_empty() || cmd.len() > 4096 {
        return Err(AppError::BadRequest(
            "command must be 1 to 4096 characters".to_string(),
        ));
    }
    let driver = state.drivers.get(server.runtime)?;
    driver.send_stdin(&server, cmd).await?;

    record_audit(
        &state.db,
        Some(principal.user_id),
        "server.console.command",
        "server",
        Some(&id.to_string()),
        serde_json::json!({ "command": cmd }),
    )
    .await;

    Ok(Json(serde_json::json!({ "sent": true, "command": cmd })))
}

pub async fn console_ws(
    CurrentUser(principal): CurrentUser,
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
    ws: WebSocketUpgrade,
) -> Result<Response, AppError> {
    let server = load_server_record(&state.db, id).await?;
    let grants = load_server_grants(&state.db, id).await?;
    if !can_access_server(&principal, &server, "server.console.read", &grants) {
        return Err(AppError::Forbidden(
            "missing permission server.console.read".to_string(),
        ));
    }
    let can_write = can_access_server(&principal, &server, "server.console.write", &grants);

    Ok(ws.on_upgrade(move |socket| handle_console_socket(socket, state, server, can_write)))
}

async fn handle_console_socket(
    mut socket: WebSocket,
    state: AppState,
    server: Server,
    can_write: bool,
) {
    let Ok(driver) = state.drivers.get(server.runtime) else {
        let _ = socket
            .send(Message::Text(
                "No driver available for this runtime.\n".into(),
            ))
            .await;
        return;
    };

    let mut log_stream = match driver.stream_logs(&server, LogStart::Tail(200)).await {
        Ok(s) => Some(s),
        // Said once; the retry below attaches as soon as there is output.
        Err(RuntimeError::WorkloadNotReady(why)) => {
            let _ = socket
                .send(Message::Text(format!("[halcyon] {why}\n").into()))
                .await;
            None
        }
        Err(err) => {
            let _ = socket
                .send(Message::Text(
                    format!("[halcyon] console offline: {err}\n").into(),
                ))
                .await;
            None
        }
    };

    let mut ping_interval = tokio::time::interval(Duration::from_secs(25));
    ping_interval.tick().await;
    let mut retry_interval = tokio::time::interval(Duration::from_secs(3));
    retry_interval.tick().await;
    // When the stream ended. Re-attaching only asks for lines written since then, so a stopped
    // container's output is not replayed every few seconds; and the "ended" marker is sent once
    // per stretch of output instead of on every retry.
    let mut ended_at: Option<std::time::Instant> = None;
    let mut sent_since_end = true;

    loop {
        tokio::select! {
            maybe_chunk = async {
                match log_stream.as_mut() {
                    Some(s) => s.next().await,
                    None => std::future::pending().await,
                }
            } => {
                match maybe_chunk {
                    Some(Ok(chunk)) => {
                        sent_since_end = true;
                        if socket.send(Message::Text(chunk.into())).await.is_err() {
                            break;
                        }
                    }
                    Some(Err(err)) => {
                        let _ = socket.send(Message::Text(format!("[halcyon] stream error: {err}\n").into())).await;
                        log_stream = None;
                        ended_at = Some(std::time::Instant::now());
                    }
                    None => {
                        if sent_since_end {
                            let _ = socket.send(Message::Text("[halcyon] log stream ended.\n".into())).await;
                            sent_since_end = false;
                        }
                        log_stream = None;
                        ended_at = Some(std::time::Instant::now());
                    }
                }
            }
            _ = retry_interval.tick(), if log_stream.is_none() => {
                let start = match ended_at {
                    // Seconds since the end, rounded down, so lines from before it stay out.
                    Some(at) => LogStart::SinceSeconds(i64::try_from(at.elapsed().as_secs()).unwrap_or(i64::MAX)),
                    None => LogStart::Tail(200),
                };
                if let Ok(stream) = driver.stream_logs(&server, start).await {
                    log_stream = Some(stream);
                }
            }
            _ = ping_interval.tick() => {
                if socket.send(Message::Ping(Vec::new().into())).await.is_err() {
                    break;
                }
            }
            incoming = socket.recv() => {
                match incoming {
                    Some(Ok(Message::Text(cmd))) => {
                        let trimmed = cmd.trim();
                        if trimmed.is_empty() {
                            continue;
                        }
                        if !can_write {
                            let _ = socket.send(Message::Text("[halcyon] missing server.console.write permission\n".into())).await;
                            continue;
                        }
                        if let Err(err) = driver.send_stdin(&server, trimmed).await {
                            let _ = socket.send(Message::Text(format!("[halcyon] stdin error: {err}\n").into())).await;
                        }
                    }
                    Some(Ok(Message::Close(_))) | None => break,
                    _ => {}
                }
            }
        }
    }
}

#[derive(Serialize)]
#[serde(untagged)]
pub enum FilesGetResponse {
    Entries {
        path: String,
        entries: Vec<FileEntry>,
    },
    Content {
        path: String,
        content: String,
    },
}

pub async fn get_files(
    CurrentUser(principal): CurrentUser,
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
    Query(query): Query<FilePathQuery>,
) -> Result<Json<FilesGetResponse>, AppError> {
    let server = load_server_record(&state.db, id).await?;
    let grants = load_server_grants(&state.db, id).await?;
    if !can_access_server(&principal, &server, "server.files.read", &grants) {
        return Err(AppError::Forbidden(
            "missing permission server.files.read".to_string(),
        ));
    }
    let (_, tpl) = load_template_by_id_or_slug(&state.db, Some(server.template_id), None).await?;
    let driver = state.drivers.get(server.runtime)?;

    if query.raw {
        let content = driver.read_file(&server, &tpl, &query.path).await?;
        Ok(Json(FilesGetResponse::Content {
            path: query.path,
            content,
        }))
    } else {
        let entries = driver.list_files(&server, &tpl, &query.path).await?;
        Ok(Json(FilesGetResponse::Entries {
            path: query.path,
            entries,
        }))
    }
}

pub async fn put_file(
    CurrentUser(principal): CurrentUser,
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
    Json(req): Json<WriteFileRequest>,
) -> Result<Json<serde_json::Value>, AppError> {
    let server = load_server_record(&state.db, id).await?;
    let grants = load_server_grants(&state.db, id).await?;
    if !can_access_server(&principal, &server, "server.files.write", &grants) {
        return Err(AppError::Forbidden(
            "missing permission server.files.write".to_string(),
        ));
    }
    let (_, tpl) = load_template_by_id_or_slug(&state.db, Some(server.template_id), None).await?;
    let driver = state.drivers.get(server.runtime)?;
    driver
        .write_file(&server, &tpl, &req.path, &req.content)
        .await?;
    Ok(Json(serde_json::json!({ "saved": true, "path": req.path })))
}

pub async fn delete_file(
    CurrentUser(principal): CurrentUser,
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
    Query(query): Query<FilePathQuery>,
) -> Result<Json<serde_json::Value>, AppError> {
    let server = load_server_record(&state.db, id).await?;
    let grants = load_server_grants(&state.db, id).await?;
    if !can_access_server(&principal, &server, "server.files.write", &grants) {
        return Err(AppError::Forbidden(
            "missing permission server.files.write".to_string(),
        ));
    }
    let (_, tpl) = load_template_by_id_or_slug(&state.db, Some(server.template_id), None).await?;
    let driver = state.drivers.get(server.runtime)?;
    driver.delete_file(&server, &tpl, &query.path).await?;
    Ok(Json(serde_json::json!({ "deleted": true })))
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ServerGrantRecord {
    pub id: Uuid,
    pub principal_type: OwnerType,
    pub principal_id: Uuid,
    pub principal_name: String,
    pub role: ServerRole,
    pub permissions: Vec<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpsertServerGrantRequest {
    pub principal_type: OwnerType,
    pub principal_id: Uuid,
    pub role: Option<ServerRole>,
    #[serde(default)]
    pub permissions: Vec<String>,
}

pub async fn list_server_permissions(
    CurrentUser(principal): CurrentUser,
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
) -> Result<Json<Vec<ServerGrantRecord>>, AppError> {
    let server = load_server_record(&state.db, id).await?;
    let grants = load_server_grants(&state.db, id).await?;
    if !can_access_server(&principal, &server, "server.view", &grants) {
        return Err(AppError::Forbidden("cannot view this server".to_string()));
    }
    let rows = sqlx::query(
        r"
        SELECT sp.id, sp.principal_type, sp.principal_id, sp.role, sp.permissions,
               COALESCE(u.username, g.authentik_group_name, sp.principal_id::text) AS principal_name
        FROM server_permissions sp
        LEFT JOIN users u ON sp.principal_type = 'user' AND u.id = sp.principal_id
        LEFT JOIN groups g ON sp.principal_type = 'group' AND g.id = sp.principal_id
        WHERE sp.server_id = $1
        ORDER BY sp.principal_type, principal_name
        ",
    )
    .bind(id)
    .fetch_all(&state.db)
    .await?;

    let mut out = Vec::with_capacity(rows.len());
    for r in rows {
        let ptype_str: String = r.get("principal_type");
        let Some(principal_type) = OwnerType::parse(&ptype_str) else {
            continue;
        };
        let role_str: String = r.try_get("role").unwrap_or_else(|_| "custom".to_string());
        let role = ServerRole::parse(&role_str).unwrap_or(ServerRole::Custom);
        let perms_val: serde_json::Value = r.get("permissions");
        let permissions: Vec<String> = serde_json::from_value(perms_val).unwrap_or_default();
        out.push(ServerGrantRecord {
            id: r.get("id"),
            principal_type,
            principal_id: r.get("principal_id"),
            principal_name: r.get("principal_name"),
            role,
            permissions,
        });
    }
    Ok(Json(out))
}

pub async fn upsert_server_permission(
    CurrentUser(principal): CurrentUser,
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
    Json(req): Json<UpsertServerGrantRequest>,
) -> Result<Json<serde_json::Value>, AppError> {
    let server = load_server_record(&state.db, id).await?;
    let grants = load_server_grants(&state.db, id).await?;
    if !can_manage_server_access(&principal, &server, &grants) {
        return Err(AppError::Forbidden(
            "only the server owner, co-owner, or an admin can manage server permissions"
                .to_string(),
        ));
    }

    let role = req.role.unwrap_or(ServerRole::Custom);
    let candidate_perms: Vec<String> = if role == ServerRole::Custom {
        req.permissions
    } else {
        role.permissions().iter().map(ToString::to_string).collect()
    };

    let caller_is_co_owner = !principal.is_admin()
        && !is_server_owner(&principal, &server)
        && can_access_server(&principal, &server, "server.access.manage", &grants);

    let mut clean_perms = BTreeSet::new();
    for p in &candidate_perms {
        let perm = p.trim();
        if !SERVER_GRANTABLE_PERMISSIONS.contains(&perm) {
            return Err(AppError::BadRequest(format!(
                "permission '{perm}' is not grantable at server scope"
            )));
        }
        if !(principal.is_admin()
            || principal.permissions.contains(perm)
            || caller_is_co_owner && can_access_server(&principal, &server, perm, &grants))
        {
            return Err(AppError::Forbidden(format!(
                "cannot grant permission '{perm}' that you do not hold"
            )));
        }
        clean_perms.insert(perm.to_string());
    }
    if clean_perms.is_empty() {
        return Err(AppError::BadRequest(
            "at least one valid permission must be provided".to_string(),
        ));
    }
    let perms_vec: Vec<String> = clean_perms.into_iter().collect();

    let ptype = match req.principal_type {
        OwnerType::User => "user",
        OwnerType::Group => "group",
    };
    let perms_json =
        serde_json::to_value(&perms_vec).map_err(|e| AppError::BadRequest(e.to_string()))?;
    let row = sqlx::query(
        r"
        INSERT INTO server_permissions (server_id, principal_type, principal_id, role, permissions)
        VALUES ($1, $2, $3, $4, $5)
        ON CONFLICT (server_id, principal_type, principal_id) DO UPDATE
        SET role = EXCLUDED.role,
            permissions = EXCLUDED.permissions
        RETURNING id
        ",
    )
    .bind(id)
    .bind(ptype)
    .bind(req.principal_id)
    .bind(role.as_str())
    .bind(perms_json)
    .fetch_one(&state.db)
    .await?;
    let grant_id: Uuid = row.get("id");

    record_audit(
        &state.db,
        Some(principal.user_id),
        "server.permission.upsert",
        "server",
        Some(&id.to_string()),
        serde_json::json!({
            "grantId": grant_id,
            "principalType": ptype,
            "principalId": req.principal_id,
            "role": role.as_str(),
            "permissions": perms_vec,
        }),
    )
    .await;

    Ok(Json(serde_json::json!({ "id": grant_id, "saved": true })))
}

pub async fn delete_server_permission(
    CurrentUser(principal): CurrentUser,
    State(state): State<AppState>,
    Path((id, grant_id)): Path<(Uuid, Uuid)>,
) -> Result<Json<serde_json::Value>, AppError> {
    let server = load_server_record(&state.db, id).await?;
    let grants = load_server_grants(&state.db, id).await?;
    if !can_manage_server_access(&principal, &server, &grants) {
        return Err(AppError::Forbidden(
            "only the server owner, co-owner, or an admin can delete server permissions"
                .to_string(),
        ));
    }
    let res = sqlx::query("DELETE FROM server_permissions WHERE id = $1 AND server_id = $2")
        .bind(grant_id)
        .bind(id)
        .execute(&state.db)
        .await?;
    if res.rows_affected() == 0 {
        return Err(AppError::NotFound(
            "server permission grant not found".to_string(),
        ));
    }

    record_audit(
        &state.db,
        Some(principal.user_id),
        "server.permission.delete",
        "server",
        Some(&id.to_string()),
        serde_json::json!({ "grantId": grant_id }),
    )
    .await;

    Ok(Json(serde_json::json!({ "deleted": true })))
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ShareTargetUser {
    pub id: Uuid,
    pub username: String,
    pub display_name: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ShareTargetsResponse {
    pub users: Vec<ShareTargetUser>,
    pub groups: Vec<Group>,
}

pub async fn list_share_targets(
    CurrentUser(principal): CurrentUser,
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
) -> Result<Json<ShareTargetsResponse>, AppError> {
    let server = load_server_record(&state.db, id).await?;
    let grants = load_server_grants(&state.db, id).await?;
    if !can_manage_server_access(&principal, &server, &grants) {
        return Err(AppError::Forbidden(
            "only the server owner, co-owner, or an admin can share this server".to_string(),
        ));
    }

    let user_rows = sqlx::query("SELECT id, username, display_name FROM users ORDER BY username")
        .fetch_all(&state.db)
        .await?;
    let users = user_rows
        .into_iter()
        .map(|r| ShareTargetUser {
            id: r.get("id"),
            username: r.get("username"),
            display_name: r.get("display_name"),
        })
        .collect();

    let group_rows = sqlx::query(
        "SELECT id, authentik_group_name, display_name, synced_at FROM groups ORDER BY authentik_group_name",
    )
    .fetch_all(&state.db)
    .await?;
    let groups = group_rows
        .into_iter()
        .map(|r| Group {
            id: r.get("id"),
            authentik_group_name: r.get("authentik_group_name"),
            display_name: r.get("display_name"),
            synced_at: r.get("synced_at"),
        })
        .collect();

    Ok(Json(ShareTargetsResponse { users, groups }))
}
