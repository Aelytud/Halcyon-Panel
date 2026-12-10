use std::collections::{HashMap, HashSet};

use axum::Json;
use axum::extract::ws::{Message, WebSocket};
use axum::extract::{Path, Query, State, WebSocketUpgrade};
use axum::response::Response;
use futures::StreamExt;
use halcyon_core::{
    FileEntry, GameTemplate, OwnerType, PortExposure, PortProtocol, PowerAction, ResourceLimits,
    RuntimeKind, SchedulingMode, Server, ServerPermissionGrant, ServerPort, ServerStatus,
    can_access_server, slugify,
};
use halcyon_runtime::RuntimeError;
use serde::{Deserialize, Serialize};
use sqlx::Row;
use uuid::Uuid;

use crate::actor::CurrentUser;
use crate::error::AppError;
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
    #[serde(default)]
    pub env_vars: HashMap<String, String>,
    pub resource_limits: Option<ResourceLimits>,
    #[serde(default)]
    pub start_immediately: bool,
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
    pub env_vars: Option<HashMap<String, String>>,
    pub resource_limits: Option<ResourceLimits>,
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

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ServerResponse {
    #[serde(flatten)]
    pub server: Server,
    pub cluster_warning: Option<String>,
}

async fn load_template_by_id_or_slug(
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

async fn load_server_grants(
    db: &sqlx::PgPool,
    server_id: Uuid,
) -> Result<Vec<ServerPermissionGrant>, AppError> {
    let rows = sqlx::query(
        "SELECT principal_type, principal_id, permissions FROM server_permissions WHERE server_id = $1",
    )
    .bind(server_id)
    .fetch_all(db)
    .await?;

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
    Ok(grants)
}

async fn load_server_ports(
    db: &sqlx::PgPool,
    server_id: Uuid,
) -> Result<Vec<ServerPort>, AppError> {
    let rows = sqlx::query(
        "SELECT id, server_id, name, port, protocol, exposure, external_ip, external_port FROM server_ports WHERE server_id = $1 ORDER BY port",
    )
    .bind(server_id)
    .fetch_all(db)
    .await?;

    let mut ports = Vec::with_capacity(rows.len());
    for r in rows {
        let proto_str: String = r.get("protocol");
        let exp_str: String = r.get("exposure");
        ports.push(ServerPort {
            id: r.get("id"),
            server_id: r.get("server_id"),
            name: r.get("name"),
            port: r.get("port"),
            protocol: PortProtocol::parse(&proto_str).unwrap_or(PortProtocol::Tcp),
            exposure: PortExposure::parse(&exp_str).unwrap_or(PortExposure::LoadBalancer),
            external_ip: r.get("external_ip"),
            external_port: r.get("external_port"),
        });
    }
    Ok(ports)
}

fn status_from_str(s: &str) -> ServerStatus {
    match s {
        "running" => ServerStatus::Running,
        "starting" => ServerStatus::Starting,
        "degraded" => ServerStatus::Degraded,
        "failed" => ServerStatus::Failed,
        "stopped" => ServerStatus::Stopped,
        _ => ServerStatus::Unknown,
    }
}

fn status_to_str(s: ServerStatus) -> &'static str {
    match s {
        ServerStatus::Stopped => "stopped",
        ServerStatus::Starting => "starting",
        ServerStatus::Running => "running",
        ServerStatus::Degraded => "degraded",
        ServerStatus::Failed => "failed",
        ServerStatus::Unknown => "unknown",
    }
}

async fn load_server_record(db: &sqlx::PgPool, server_id: Uuid) -> Result<Server, AppError> {
    let row = sqlx::query(
        r"
        SELECT s.*,
               t.slug AS template_slug,
               COALESCE(u.username, g.authentik_group_name) AS owner_name
        FROM servers s
        INNER JOIN templates t ON t.id = s.template_id
        LEFT JOIN users u ON u.id = s.owner_user_id
        LEFT JOIN groups g ON g.id = s.owner_group_id
        WHERE s.id = $1
        ",
    )
    .bind(server_id)
    .fetch_optional(db)
    .await?
    .ok_or_else(|| AppError::NotFound("server not found".to_string()))?;

    row_to_server(db, &row).await
}

async fn row_to_server(db: &sqlx::PgPool, row: &sqlx::postgres::PgRow) -> Result<Server, AppError> {
    let id: Uuid = row.get("id");
    let runtime_str: String = row.get("runtime");
    let owner_type_str: String = row.get("owner_type");
    let sched_str: String = row.get("scheduling_mode");
    let status_str: String = row.get("status");
    let env_val: serde_json::Value = row.get("env_vars");
    let limits_val: serde_json::Value = row.get("resource_limits");

    let env_vars: HashMap<String, String> = serde_json::from_value(env_val).unwrap_or_default();
    let resource_limits: ResourceLimits = serde_json::from_value(limits_val).unwrap_or_default();
    let ports = load_server_ports(db, id).await?;

    Ok(Server {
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
        active_node: None,
        ports,
        created_at: row.get("created_at"),
        updated_at: row.get("updated_at"),
    })
}

async fn enrich_live_status(state: &AppState, server: &mut Server) -> Option<String> {
    let Ok(driver) = state.drivers.get(server.runtime) else {
        return None;
    };
    match driver.get_status(server).await {
        Ok(live) => {
            server.status = live.status;
            server.active_node = live.active_node;
            for sp in &mut server.ports {
                if let Some(lp) = live
                    .ports
                    .iter()
                    .find(|p| p.name == sp.name || p.port == sp.port)
                {
                    sp.external_ip = lp.external_ip.clone();
                    sp.external_port = lp.external_port;
                }
            }
            None
        }
        Err(RuntimeError::ClusterUnavailable(msg) | RuntimeError::NotImplemented(msg)) => Some(msg),
        Err(err) => Some(err.to_string()),
    }
}

pub async fn list_servers(
    CurrentUser(principal): CurrentUser,
    State(state): State<AppState>,
) -> Result<Json<Vec<Server>>, AppError> {
    let rows = sqlx::query(
        r"
        SELECT s.*,
               t.slug AS template_slug,
               COALESCE(u.username, g.authentik_group_name) AS owner_name
        FROM servers s
        INNER JOIN templates t ON t.id = s.template_id
        LEFT JOIN users u ON u.id = s.owner_user_id
        LEFT JOIN groups g ON g.id = s.owner_group_id
        ORDER BY s.created_at DESC
        ",
    )
    .fetch_all(&state.db)
    .await?;

    let mut visible = Vec::new();
    for r in rows {
        let mut srv = row_to_server(&state.db, &r).await?;
        let grants = load_server_grants(&state.db, srv.id).await?;
        if can_access_server(&principal, &srv, "server.view", &grants) {
            let _ = enrich_live_status(&state, &mut srv).await;
            visible.push(srv);
        }
    }

    Ok(Json(visible))
}

pub async fn get_server(
    CurrentUser(principal): CurrentUser,
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
) -> Result<Json<ServerResponse>, AppError> {
    let mut server = load_server_record(&state.db, id).await?;
    let grants = load_server_grants(&state.db, server.id).await?;
    if !can_access_server(&principal, &server, "server.view", &grants) {
        return Err(AppError::Forbidden("cannot view this server".to_string()));
    }
    let cluster_warning = enrich_live_status(&state, &mut server).await;
    Ok(Json(ServerResponse {
        server,
        cluster_warning,
    }))
}

pub async fn create_server(
    CurrentUser(principal): CurrentUser,
    State(state): State<AppState>,
    Json(req): Json<CreateServerRequest>,
) -> Result<Json<ServerResponse>, AppError> {
    if !principal.has_global_permission("server.create") {
        return Err(AppError::Forbidden(
            "missing permission server.create".to_string(),
        ));
    }
    if req.name.trim().is_empty() {
        return Err(AppError::BadRequest(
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

    let base_slug = slugify(&req.name);
    let unique_suffix = &Uuid::new_v4().to_string()[..4];
    let slug = format!("{base_slug}-{unique_suffix}");

    let namespace = req
        .k8s_namespace
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| state.config.kubernetes.namespace.clone());
    let storage_class = req
        .storage_class
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| {
            if tpl.spec.storage.storage_class.trim().is_empty() {
                state.config.kubernetes.default_storage_class.clone()
            } else {
                tpl.spec.storage.storage_class.clone()
            }
        });
    let storage_size_gi = req
        .storage_size_gi
        .unwrap_or(tpl.spec.storage.size_gi)
        .max(1);
    let limits = req.resource_limits.unwrap_or_else(|| ResourceLimits {
        cpu_request: tpl.spec.resources.requests.cpu.clone(),
        memory_request: tpl.spec.resources.requests.memory.clone(),
        cpu_limit: tpl.spec.resources.limits.cpu.clone(),
        memory_limit: tpl.spec.resources.limits.memory.clone(),
    });

    let mut merged_env = HashMap::new();
    for v in &tpl.spec.variables {
        merged_env.insert(v.key.clone(), v.default.clone());
    }
    for (k, v) in req.env_vars {
        merged_env.insert(k, v);
    }

    let initial_status = if req.start_immediately {
        ServerStatus::Starting
    } else {
        ServerStatus::Stopped
    };

    let row = sqlx::query(
        r"
        INSERT INTO servers (
            name, slug, template_id, runtime, owner_type, owner_user_id, owner_group_id,
            preferred_node, scheduling_mode, k8s_namespace, storage_class, storage_size_gi,
            env_vars, resource_limits, status
        )
        VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15)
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
    .fetch_one(&state.db)
    .await?;

    let server_id: Uuid = row.get("id");

    for port in &tpl.spec.ports {
        let exposure = if port.exposure == PortExposure::Internal {
            PortExposure::Internal
        } else {
            req.port_exposure.unwrap_or(port.exposure)
        };
        sqlx::query(
            r"
            INSERT INTO server_ports (server_id, name, port, protocol, exposure)
            VALUES ($1, $2, $3, $4, $5)
            ",
        )
        .bind(server_id)
        .bind(&port.name)
        .bind(port.port)
        .bind(port.protocol.as_k8s_str())
        .bind(exposure.as_str())
        .execute(&state.db)
        .await?;
    }

    let mut server = load_server_record(&state.db, server_id).await?;
    let mut cluster_warning = None;
    if let Ok(driver) = state.drivers.get(server.runtime) {
        if let Err(err) = driver.ensure_server(&server, &tpl).await {
            cluster_warning = Some(err.to_string());
        } else {
            let _ = enrich_live_status(&state, &mut server).await;
        }
    }

    Ok(Json(ServerResponse {
        server,
        cluster_warning,
    }))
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
    let name = req.name.unwrap_or(existing.name);
    let preferred_node = match req.preferred_node {
        Some(n) if n.trim().is_empty() => None,
        Some(n) => Some(n.trim().to_string()),
        None => existing.preferred_node,
    };
    let scheduling_mode = req.scheduling_mode.unwrap_or(existing.scheduling_mode);
    let env_vars = req.env_vars.unwrap_or(existing.env_vars);
    let resource_limits = req.resource_limits.unwrap_or(existing.resource_limits);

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
    .execute(&state.db)
    .await?;

    let mut server = load_server_record(&state.db, id).await?;
    let (_, tpl) = load_template_by_id_or_slug(&state.db, Some(server.template_id), None).await?;
    let mut cluster_warning = None;
    if let Ok(driver) = state.drivers.get(server.runtime) {
        if let Err(err) = driver.ensure_server(&server, &tpl).await {
            cluster_warning = Some(err.to_string());
        } else {
            let _ = enrich_live_status(&state, &mut server).await;
        }
    }

    Ok(Json(ServerResponse {
        server,
        cluster_warning,
    }))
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

    Ok(Json(serde_json::json!({ "deleted": true })))
}

pub async fn power_server(
    CurrentUser(principal): CurrentUser,
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
    Json(req): Json<PowerRequest>,
) -> Result<Json<ServerResponse>, AppError> {
    let mut server = load_server_record(&state.db, id).await?;
    let grants = load_server_grants(&state.db, id).await?;
    if !can_access_server(&principal, &server, "server.power", &grants) {
        return Err(AppError::Forbidden(
            "missing permission server.power".to_string(),
        ));
    }
    let (_, tpl) = load_template_by_id_or_slug(&state.db, Some(server.template_id), None).await?;
    let driver = state.drivers.get(server.runtime)?;

    let next_status = match req.action {
        PowerAction::Start | PowerAction::Restart => ServerStatus::Starting,
        PowerAction::Stop | PowerAction::Kill => ServerStatus::Stopped,
    };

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

    server.status = next_status;
    let _ = enrich_live_status(&state, &mut server).await;

    Ok(Json(ServerResponse {
        server,
        cluster_warning,
    }))
}

pub async fn get_server_yaml(
    CurrentUser(principal): CurrentUser,
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
) -> Result<Json<serde_json::Value>, AppError> {
    let server = load_server_record(&state.db, id).await?;
    let grants = load_server_grants(&state.db, id).await?;
    if !can_access_server(&principal, &server, "server.view", &grants) {
        return Err(AppError::Forbidden("cannot view this server".to_string()));
    }
    let (_, tpl) = load_template_by_id_or_slug(&state.db, Some(server.template_id), None).await?;
    let driver = state.drivers.get(server.runtime)?;
    let yaml = driver.render_manifests_yaml(&server, &tpl)?;
    Ok(Json(serde_json::json!({ "yaml": yaml })))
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
                "No driver available for this runtime.".into(),
            ))
            .await;
        return;
    };

    let mut log_stream = match driver.stream_logs(&server, 200).await {
        Ok(s) => Some(s),
        Err(err) => {
            let _ = socket
                .send(Message::Text(
                    format!("[halcyon] console offline: {err}").into(),
                ))
                .await;
            None
        }
    };

    loop {
        tokio::select! {
            maybe_line = async {
                match log_stream.as_mut() {
                    Some(s) => s.next().await,
                    None => std::future::pending().await,
                }
            } => {
                match maybe_line {
                    Some(Ok(line)) => {
                        if socket.send(Message::Text(line.into())).await.is_err() {
                            break;
                        }
                    }
                    Some(Err(err)) => {
                        let _ = socket.send(Message::Text(format!("[halcyon] stream error: {err}").into())).await;
                        break;
                    }
                    None => {
                        let _ = socket.send(Message::Text("[halcyon] log stream ended.".into())).await;
                        log_stream = None;
                    }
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
                            let _ = socket.send(Message::Text("[halcyon] missing server.console.write permission".into())).await;
                            continue;
                        }
                        if let Err(err) = driver.send_stdin(&server, trimmed).await {
                            let _ = socket.send(Message::Text(format!("[halcyon] stdin error: {err}").into())).await;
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
    pub permissions: Vec<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpsertServerGrantRequest {
    pub principal_type: OwnerType,
    pub principal_id: Uuid,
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
        SELECT sp.id, sp.principal_type, sp.principal_id, sp.permissions,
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
        let perms_val: serde_json::Value = r.get("permissions");
        let permissions: Vec<String> = serde_json::from_value(perms_val).unwrap_or_default();
        out.push(ServerGrantRecord {
            id: r.get("id"),
            principal_type,
            principal_id: r.get("principal_id"),
            principal_name: r.get("principal_name"),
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
    if !can_access_server(&principal, &server, "server.config.edit", &grants)
        && !principal.is_admin()
    {
        return Err(AppError::Forbidden(
            "missing permission server.config.edit or admin".to_string(),
        ));
    }
    let ptype = match req.principal_type {
        OwnerType::User => "user",
        OwnerType::Group => "group",
    };
    let perms_json =
        serde_json::to_value(&req.permissions).map_err(|e| AppError::BadRequest(e.to_string()))?;
    let row = sqlx::query(
        r"
        INSERT INTO server_permissions (server_id, principal_type, principal_id, permissions)
        VALUES ($1, $2, $3, $4)
        ON CONFLICT (server_id, principal_type, principal_id) DO UPDATE
        SET permissions = EXCLUDED.permissions
        RETURNING id
        ",
    )
    .bind(id)
    .bind(ptype)
    .bind(req.principal_id)
    .bind(perms_json)
    .fetch_one(&state.db)
    .await?;
    let grant_id: Uuid = row.get("id");
    Ok(Json(serde_json::json!({ "id": grant_id, "saved": true })))
}

pub async fn delete_server_permission(
    CurrentUser(principal): CurrentUser,
    State(state): State<AppState>,
    Path((id, grant_id)): Path<(Uuid, Uuid)>,
) -> Result<Json<serde_json::Value>, AppError> {
    let server = load_server_record(&state.db, id).await?;
    let grants = load_server_grants(&state.db, id).await?;
    if !can_access_server(&principal, &server, "server.config.edit", &grants)
        && !principal.is_admin()
    {
        return Err(AppError::Forbidden(
            "missing permission server.config.edit or admin".to_string(),
        ));
    }
    sqlx::query("DELETE FROM server_permissions WHERE id = $1 AND server_id = $2")
        .bind(grant_id)
        .bind(id)
        .execute(&state.db)
        .await?;
    Ok(Json(serde_json::json!({ "deleted": true })))
}
