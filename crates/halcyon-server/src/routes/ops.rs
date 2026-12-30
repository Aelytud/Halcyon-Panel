use axum::Json;
use axum::body::Bytes;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use chrono::Utc;
use halcyon_core::{
    AuditLogRecord, BackupRecord, CronSchedule, ModEntry, PortExposure, PortProtocol,
    ScheduleRecord, ServerPort, ServerStats, ServerStatus, apply_config_patch, build_template_vars,
    can_access_server, validate_timezone,
};
use halcyon_runtime::{RuntimeError, VolumeSnapshotStatus};
use serde::Deserialize;
use sqlx::{PgPool, Row};
use uuid::Uuid;

use crate::actor::CurrentUser;
use crate::audit::record_audit;
use crate::error::{AppError, is_pg_error_code};
use crate::game_query::game_info;
use crate::routes::servers::{
    FilePathQuery, ServerResponse, enrich_live_status, load_server_grants, load_server_ports,
    load_server_record, load_template_by_id_or_slug, status_to_str,
};
use crate::state::AppState;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AddPortRequest {
    pub name: String,
    pub port: i32,
    pub protocol: PortProtocol,
    #[serde(default)]
    pub exposure: PortExposure,
    pub external_port: Option<i32>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MkdirRequest {
    pub path: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RenameFileRequest {
    pub from: String,
    pub to: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CompressFilesRequest {
    pub paths: Vec<String>,
    pub dest: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExtractArchiveRequest {
    pub archive: String,
    #[serde(default)]
    pub dest: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateBackupRequest {
    #[serde(default)]
    pub name: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateScheduleRequest {
    #[serde(default)]
    pub name: String,
    pub cron_expr: String,
    #[serde(default = "default_timezone")]
    pub timezone: String,
    pub action: String,
    #[serde(default)]
    pub payload: serde_json::Value,
    #[serde(default = "default_true")]
    pub enabled: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateScheduleRequest {
    pub name: Option<String>,
    pub cron_expr: Option<String>,
    pub timezone: Option<String>,
    pub action: Option<String>,
    pub payload: Option<serde_json::Value>,
    pub enabled: Option<bool>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AuditQuery {
    pub limit: Option<i64>,
}

fn default_true() -> bool {
    true
}

fn default_timezone() -> String {
    "UTC".to_string()
}

pub async fn reinstall_server(
    CurrentUser(principal): CurrentUser,
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
) -> Result<Json<ServerResponse>, AppError> {
    let mut server = load_server_record(&state.db, id).await?;
    let grants = load_server_grants(&state.db, id).await?;
    if !can_access_server(&principal, &server, "server.config.edit", &grants)
        && !can_access_server(&principal, &server, "server.power", &grants)
    {
        return Err(AppError::Forbidden(
            "missing permission server.config.edit or server.power".to_string(),
        ));
    }
    let (_, tpl) = load_template_by_id_or_slug(&state.db, Some(server.template_id), None).await?;
    let driver = state.drivers.get(server.runtime)?;
    crate::game_settings::prepare(&state, driver.as_ref(), &server, &tpl).await;
    let cluster_warning = match driver.reinstall_server(&server, &tpl).await {
        Ok(()) => None,
        Err(RuntimeError::ClusterUnavailable(msg)) => Some(msg),
        Err(err) => return Err(AppError::from(err)),
    };

    sqlx::query("UPDATE servers SET status = $2, updated_at = NOW() WHERE id = $1")
        .bind(id)
        .bind(status_to_str(ServerStatus::Starting))
        .execute(&state.db)
        .await?;
    server.status = ServerStatus::Starting;
    let _ = enrich_live_status(&state, &mut server).await;

    record_audit(
        &state.db,
        Some(principal.user_id),
        "server.reinstall",
        "server",
        Some(&id.to_string()),
        serde_json::json!({}),
    )
    .await;

    Ok(Json(ServerResponse::new(
        &state,
        server,
        cluster_warning,
        &principal,
        &grants,
    )))
}

pub async fn get_server_stats(
    CurrentUser(principal): CurrentUser,
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
) -> Result<Json<ServerStats>, AppError> {
    let server = load_server_record(&state.db, id).await?;
    let grants = load_server_grants(&state.db, id).await?;
    if !can_access_server(&principal, &server, "server.view", &grants) {
        return Err(AppError::Forbidden("cannot view this server".to_string()));
    }
    let driver = state.drivers.get(server.runtime)?;
    match driver.get_stats(&server).await {
        Ok(mut stats) => {
            if let Some(ip) = stats.game_ip.take() {
                stats.game = game_info(&state, id, &ip, &server.ports).await;
            }
            Ok(Json(stats))
        }
        Err(RuntimeError::ClusterUnavailable(msg)) => Ok(Json(ServerStats {
            available: false,
            message: Some(msg),
            ..Default::default()
        })),
        Err(err) => Err(AppError::from(err)),
    }
}

pub async fn list_server_ports(
    CurrentUser(principal): CurrentUser,
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
) -> Result<Json<Vec<ServerPort>>, AppError> {
    let server = load_server_record(&state.db, id).await?;
    let grants = load_server_grants(&state.db, id).await?;
    if !can_access_server(&principal, &server, "server.view", &grants) {
        return Err(AppError::Forbidden("cannot view this server".to_string()));
    }
    Ok(Json(load_server_ports(&state.db, id).await?))
}

pub async fn add_server_port(
    CurrentUser(principal): CurrentUser,
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
    Json(req): Json<AddPortRequest>,
) -> Result<(StatusCode, Json<ServerPort>), AppError> {
    let mut server = load_server_record(&state.db, id).await?;
    let grants = load_server_grants(&state.db, id).await?;
    if !can_access_server(&principal, &server, "server.config.edit", &grants) {
        return Err(AppError::Forbidden(
            "missing permission server.config.edit".to_string(),
        ));
    }
    let name = req.name.trim();
    if name.is_empty() {
        return Err(AppError::BadRequest(
            "port name must not be empty".to_string(),
        ));
    }
    if !(1..=65535).contains(&req.port) {
        return Err(AppError::BadRequest(
            "port must be in range 1..=65535".to_string(),
        ));
    }

    let mut tx = state.db.begin().await?;
    let allocated_port = if req.exposure == PortExposure::Internal {
        None
    } else {
        let (start, end) = if let Some(lb_id) = server.load_balancer_id
            && let Some(lb) =
                crate::networking::load_load_balancer_internal(&state.db, lb_id).await?
        {
            (lb.port_range_start, lb.port_range_end)
        } else {
            let net = crate::networking::load_networking_settings(&state.db, &state).await?;
            (net.port_range_start, net.port_range_end)
        };
        Some(
            crate::networking::allocate_port_in_tx(
                &mut tx,
                server.load_balancer_id,
                req.protocol,
                req.port,
                start,
                end,
                req.external_port,
            )
            .await?,
        )
    };

    let row = match sqlx::query(
        r"
        INSERT INTO server_ports (server_id, name, port, protocol, exposure, load_balancer_id, allocated_port, external_port)
        VALUES ($1, $2, $3, $4, $5, $6, $7, $7)
        RETURNING id
        ",
    )
    .bind(id)
    .bind(name)
    .bind(req.port)
    .bind(req.protocol.as_k8s_str())
    .bind(req.exposure.as_str())
    .bind(server.load_balancer_id)
    .bind(allocated_port)
    .fetch_one(&mut *tx)
    .await
    {
        Ok(r) => r,
        Err(err) if is_pg_error_code(&err, "23505") => {
            return Err(AppError::Conflict(format!(
                "port {}/{} is already configured on this server",
                req.port,
                req.protocol.as_k8s_str()
            )));
        }
        Err(err) => return Err(err.into()),
    };

    let port_id: Uuid = row.get("id");
    tx.commit().await?;
    let (_, tpl) = load_template_by_id_or_slug(&state.db, Some(server.template_id), None).await?;
    server.ports = load_server_ports(&state.db, id).await?;
    if let Ok(driver) = state.drivers.get(server.runtime) {
        match driver.ensure_server(&server, &tpl).await {
            Ok(()) | Err(RuntimeError::ClusterUnavailable(_)) => {}
            Err(err) => {
                let _ = sqlx::query("DELETE FROM server_ports WHERE id = $1")
                    .bind(port_id)
                    .execute(&state.db)
                    .await;
                return Err(AppError::from(err));
            }
        }
    }
    let _ = crate::routes::servers::sync_dns_for_server(&state, &server, None, None).await;

    let created = load_server_ports(&state.db, id)
        .await?
        .into_iter()
        .find(|p| p.id == port_id)
        .ok_or_else(|| AppError::NotFound("port not found after insert".to_string()))?;

    record_audit(
        &state.db,
        Some(principal.user_id),
        "server.port.add",
        "server",
        Some(&id.to_string()),
        serde_json::json!({ "port": req.port, "protocol": req.protocol.as_k8s_str() }),
    )
    .await;

    Ok((StatusCode::CREATED, Json(created)))
}

pub async fn delete_server_port(
    CurrentUser(principal): CurrentUser,
    State(state): State<AppState>,
    Path((id, port_id)): Path<(Uuid, Uuid)>,
) -> Result<Json<serde_json::Value>, AppError> {
    let mut server = load_server_record(&state.db, id).await?;
    let grants = load_server_grants(&state.db, id).await?;
    if !can_access_server(&principal, &server, "server.config.edit", &grants) {
        return Err(AppError::Forbidden(
            "missing permission server.config.edit".to_string(),
        ));
    }

    let res = sqlx::query("DELETE FROM server_ports WHERE id = $1 AND server_id = $2")
        .bind(port_id)
        .bind(id)
        .execute(&state.db)
        .await?;
    if res.rows_affected() == 0 {
        return Err(AppError::NotFound("server port not found".to_string()));
    }

    let (_, tpl) = load_template_by_id_or_slug(&state.db, Some(server.template_id), None).await?;
    server.ports = load_server_ports(&state.db, id).await?;
    if let Ok(driver) = state.drivers.get(server.runtime) {
        match driver.ensure_server(&server, &tpl).await {
            Ok(()) | Err(RuntimeError::ClusterUnavailable(_)) => {}
            Err(err) => return Err(AppError::from(err)),
        }
    }

    record_audit(
        &state.db,
        Some(principal.user_id),
        "server.port.delete",
        "server",
        Some(&id.to_string()),
        serde_json::json!({ "portId": port_id }),
    )
    .await;

    Ok(Json(serde_json::json!({ "deleted": true })))
}

pub async fn mkdir_file(
    CurrentUser(principal): CurrentUser,
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
    Json(req): Json<MkdirRequest>,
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
    driver.mkdir(&server, &tpl, &req.path).await?;
    Ok(Json(
        serde_json::json!({ "created": true, "path": req.path }),
    ))
}

pub async fn rename_file(
    CurrentUser(principal): CurrentUser,
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
    Json(req): Json<RenameFileRequest>,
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
        .rename_file(&server, &tpl, &req.from, &req.to)
        .await?;
    Ok(Json(serde_json::json!({ "renamed": true })))
}

pub async fn compress_files(
    CurrentUser(principal): CurrentUser,
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
    Json(req): Json<CompressFilesRequest>,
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
        .compress_files(&server, &tpl, &req.paths, &req.dest)
        .await?;
    Ok(Json(
        serde_json::json!({ "compressed": true, "dest": req.dest }),
    ))
}

pub async fn extract_archive(
    CurrentUser(principal): CurrentUser,
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
    Json(req): Json<ExtractArchiveRequest>,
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
        .extract_archive(&server, &tpl, &req.archive, &req.dest)
        .await?;
    Ok(Json(serde_json::json!({ "extracted": true })))
}

pub async fn download_file(
    CurrentUser(principal): CurrentUser,
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
    Query(query): Query<FilePathQuery>,
) -> Result<Response, AppError> {
    let server = load_server_record(&state.db, id).await?;
    let grants = load_server_grants(&state.db, id).await?;
    if !can_access_server(&principal, &server, "server.files.read", &grants) {
        return Err(AppError::Forbidden(
            "missing permission server.files.read".to_string(),
        ));
    }
    let (_, tpl) = load_template_by_id_or_slug(&state.db, Some(server.template_id), None).await?;
    let driver = state.drivers.get(server.runtime)?;
    let bytes = driver.read_file_bytes(&server, &tpl, &query.path).await?;
    let filename = query
        .path
        .rsplit('/')
        .next()
        .filter(|s| !s.is_empty())
        .unwrap_or("download.bin")
        .replace('"', "");

    let mut resp = (StatusCode::OK, bytes).into_response();
    resp.headers_mut().insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/octet-stream"),
    );
    if let Ok(val) = HeaderValue::from_str(&format!("attachment; filename=\"{filename}\"")) {
        resp.headers_mut().insert(header::CONTENT_DISPOSITION, val);
    }
    Ok(resp)
}

pub async fn upload_file(
    CurrentUser(principal): CurrentUser,
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
    Query(query): Query<FilePathQuery>,
    body: Bytes,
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
        .write_file_bytes(&server, &tpl, &query.path, &body)
        .await?;
    Ok(Json(
        serde_json::json!({ "saved": true, "path": query.path, "bytes": body.len() }),
    ))
}

pub async fn apply_config_files(
    CurrentUser(principal): CurrentUser,
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
) -> Result<Json<serde_json::Value>, AppError> {
    let server = load_server_record(&state.db, id).await?;
    let grants = load_server_grants(&state.db, id).await?;
    if !can_access_server(&principal, &server, "server.config.edit", &grants) {
        return Err(AppError::Forbidden(
            "missing permission server.config.edit".to_string(),
        ));
    }
    let (_, tpl) = load_template_by_id_or_slug(&state.db, Some(server.template_id), None).await?;
    let driver = state.drivers.get(server.runtime)?;
    let vars = build_template_vars(&server.env_vars, &server.ports);

    let mut updated = Vec::new();
    for cf in &tpl.spec.config_files {
        let current = match driver.read_file(&server, &tpl, &cf.path).await {
            Ok(s) => s,
            Err(RuntimeError::NotFound(_)) => String::new(),
            Err(err) => return Err(AppError::from(err)),
        };
        let patched = apply_config_patch(&cf.parser, &current, &cf.find, &vars)
            .map_err(AppError::BadRequest)?;
        driver.write_file(&server, &tpl, &cf.path, &patched).await?;
        updated.push(cf.path.clone());
    }

    record_audit(
        &state.db,
        Some(principal.user_id),
        "server.config.apply",
        "server",
        Some(&id.to_string()),
        serde_json::json!({ "files": updated }),
    )
    .await;

    Ok(Json(serde_json::json!({ "updated": updated })))
}

pub async fn list_mods(
    CurrentUser(principal): CurrentUser,
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
) -> Result<Json<Vec<ModEntry>>, AppError> {
    let server = load_server_record(&state.db, id).await?;
    let grants = load_server_grants(&state.db, id).await?;
    if !can_access_server(&principal, &server, "server.view", &grants) {
        return Err(AppError::Forbidden("cannot view this server".to_string()));
    }
    let (_, tpl) = load_template_by_id_or_slug(&state.db, Some(server.template_id), None).await?;
    let driver = state.drivers.get(server.runtime)?;

    let mut mods = Vec::new();
    for dir in ["plugins", "mods"] {
        match driver.list_files(&server, &tpl, dir).await {
            Ok(entries) => {
                for entry in entries {
                    if !entry.is_dir {
                        mods.push(ModEntry {
                            name: entry.name,
                            path: entry.path,
                            size: entry.size,
                            modified: entry.modified,
                        });
                    }
                }
            }
            Err(RuntimeError::NotFound(_)) => {}
            Err(err) => return Err(AppError::from(err)),
        }
    }
    Ok(Json(mods))
}

pub async fn delete_mod(
    CurrentUser(principal): CurrentUser,
    State(state): State<AppState>,
    Path((id, name)): Path<(Uuid, String)>,
) -> Result<Json<serde_json::Value>, AppError> {
    let server = load_server_record(&state.db, id).await?;
    let grants = load_server_grants(&state.db, id).await?;
    if !can_access_server(&principal, &server, "server.mods.manage", &grants) {
        return Err(AppError::Forbidden(
            "missing permission server.mods.manage".to_string(),
        ));
    }
    if name.contains('/') || name.contains("..") || name.trim().is_empty() {
        return Err(AppError::BadRequest("invalid mod filename".to_string()));
    }
    let (_, tpl) = load_template_by_id_or_slug(&state.db, Some(server.template_id), None).await?;
    let driver = state.drivers.get(server.runtime)?;

    for dir in ["plugins", "mods"] {
        if let Ok(entries) = driver.list_files(&server, &tpl, dir).await
            && let Some(found) = entries.into_iter().find(|e| !e.is_dir && e.name == name)
        {
            driver.delete_file(&server, &tpl, &found.path).await?;
            record_audit(
                &state.db,
                Some(principal.user_id),
                "server.mod.delete",
                "server",
                Some(&id.to_string()),
                serde_json::json!({ "path": found.path }),
            )
            .await;
            return Ok(Json(serde_json::json!({ "deleted": true })));
        }
    }
    Err(AppError::NotFound(format!("mod '{name}' not found")))
}

/// What a backup is by now, from the snapshot the cluster reports for it. An order whose snapshot
/// never showed up counts as failed after ten minutes instead of being "creating" for good.
fn backup_status<'a>(
    known: &'a str,
    snap: Option<&VolumeSnapshotStatus>,
    age: chrono::Duration,
) -> &'a str {
    match snap {
        Some(s) if s.error.is_some() => "failed",
        Some(s) if s.ready_to_use => "completed",
        None if known == "creating" && age > chrono::Duration::minutes(10) => "failed",
        _ => known,
    }
}

pub async fn list_backups(
    CurrentUser(principal): CurrentUser,
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
) -> Result<Json<Vec<BackupRecord>>, AppError> {
    let server = load_server_record(&state.db, id).await?;
    let grants = load_server_grants(&state.db, id).await?;
    if !can_access_server(&principal, &server, "server.backups.manage", &grants) {
        return Err(AppError::Forbidden(
            "missing permission server.backups.manage".to_string(),
        ));
    }
    let rows = sqlx::query(
        "SELECT id, server_id, name, backend, snapshot_name, size_bytes, status, created_at FROM backups WHERE server_id = $1 ORDER BY created_at DESC",
    )
    .bind(id)
    .fetch_all(&state.db)
    .await?;

    let mut records: Vec<BackupRecord> = rows
        .into_iter()
        .map(|r| BackupRecord {
            id: r.get("id"),
            server_id: r.get("server_id"),
            name: r.get("name"),
            backend: r.get("backend"),
            snapshot_name: r.get("snapshot_name"),
            size_bytes: r.get("size_bytes"),
            status: r.get("status"),
            created_at: r.get("created_at"),
        })
        .collect();

    let needs_refresh = records
        .iter()
        .any(|b| b.status == "creating" || b.size_bytes.is_none());
    if needs_refresh
        && let Ok(driver) = state.drivers.get(server.runtime)
        && let Ok(snaps) = driver.list_volume_snapshots(&server).await
    {
        for rec in &mut records {
            let Some(snap_name) = rec.snapshot_name.as_deref() else {
                continue;
            };
            let snap = snaps.get(snap_name);
            let next_status = backup_status(&rec.status, snap, Utc::now() - rec.created_at);
            let next_size = snap.and_then(|s| s.restore_size_bytes).or(rec.size_bytes);
            if next_status != rec.status || next_size != rec.size_bytes {
                let _ =
                    sqlx::query("UPDATE backups SET status = $2, size_bytes = $3 WHERE id = $1")
                        .bind(rec.id)
                        .bind(next_status)
                        .bind(next_size)
                        .execute(&state.db)
                        .await;
                rec.status = next_status.to_string();
                rec.size_bytes = next_size;
            }
        }
    }

    Ok(Json(records))
}

const MAX_BACKUPS: i64 = 100;
const MAX_SCHEDULES: i64 = 50;

/// Every backup stays on the disk of the server and makes it slower.
pub async fn check_backup_count(db: &PgPool, server_id: Uuid) -> Result<(), AppError> {
    let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM backups WHERE server_id = $1")
        .bind(server_id)
        .fetch_one(db)
        .await?;
    if count >= MAX_BACKUPS {
        return Err(AppError::Conflict(format!(
            "this server already has {count} backups, delete old ones first"
        )));
    }
    Ok(())
}

pub async fn create_backup(
    CurrentUser(principal): CurrentUser,
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
    Json(req): Json<CreateBackupRequest>,
) -> Result<(StatusCode, Json<BackupRecord>), AppError> {
    let server = load_server_record(&state.db, id).await?;
    let grants = load_server_grants(&state.db, id).await?;
    if !can_access_server(&principal, &server, "server.backups.manage", &grants) {
        return Err(AppError::Forbidden(
            "missing permission server.backups.manage".to_string(),
        ));
    }
    check_backup_count(&state.db, id).await?;
    let driver = state.drivers.get(server.runtime)?;
    let snap_name = format!(
        "halcyon-{}-{}",
        &server.id.to_string()[..8],
        Utc::now().timestamp()
    );
    let backup_name = if req.name.trim().is_empty() {
        format!("Backup {}", Utc::now().format("%Y-%m-%d %H:%M"))
    } else {
        req.name.trim().to_string()
    };

    let row = sqlx::query(
        r"
        INSERT INTO backups (server_id, name, backend, snapshot_name, status)
        VALUES ($1, $2, 'longhorn-snapshot', $3, 'creating')
        RETURNING id, created_at
        ",
    )
    .bind(id)
    .bind(&backup_name)
    .bind(&snap_name)
    .fetch_one(&state.db)
    .await?;
    let backup_id: Uuid = row.get("id");
    let created_at = row.get("created_at");

    // Kubernetes only took the order here. `list_backups` marks it completed once the snapshot can
    // be restored, or failed when the storage reports an error.
    if let Err(err) = driver.create_volume_snapshot(&server, &snap_name).await {
        let _ = sqlx::query("UPDATE backups SET status = 'failed' WHERE id = $1")
            .bind(backup_id)
            .execute(&state.db)
            .await;
        return Err(AppError::from(err));
    }

    record_audit(
        &state.db,
        Some(principal.user_id),
        "server.backup.create",
        "backup",
        Some(&backup_id.to_string()),
        serde_json::json!({ "serverId": id, "snapshotName": snap_name }),
    )
    .await;

    Ok((
        StatusCode::CREATED,
        Json(BackupRecord {
            id: backup_id,
            server_id: id,
            name: backup_name,
            backend: "longhorn-snapshot".to_string(),
            snapshot_name: Some(snap_name),
            size_bytes: None,
            status: "creating".to_string(),
            created_at,
        }),
    ))
}

pub async fn delete_backup(
    CurrentUser(principal): CurrentUser,
    State(state): State<AppState>,
    Path((id, backup_id)): Path<(Uuid, Uuid)>,
) -> Result<Json<serde_json::Value>, AppError> {
    let server = load_server_record(&state.db, id).await?;
    let grants = load_server_grants(&state.db, id).await?;
    if !can_access_server(&principal, &server, "server.backups.manage", &grants) {
        return Err(AppError::Forbidden(
            "missing permission server.backups.manage".to_string(),
        ));
    }

    let row = sqlx::query("SELECT snapshot_name FROM backups WHERE id = $1 AND server_id = $2")
        .bind(backup_id)
        .bind(id)
        .fetch_optional(&state.db)
        .await?
        .ok_or_else(|| AppError::NotFound("backup not found".to_string()))?;

    let snapshot_name: Option<String> = row.get("snapshot_name");
    if let Some(snap) = snapshot_name
        && let Ok(driver) = state.drivers.get(server.runtime)
    {
        match driver.delete_volume_snapshot(&server, &snap).await {
            Ok(()) | Err(RuntimeError::ClusterUnavailable(_) | RuntimeError::NotImplemented(_)) => {
            }
            Err(err) => return Err(AppError::from(err)),
        }
    }

    sqlx::query("DELETE FROM backups WHERE id = $1 AND server_id = $2")
        .bind(backup_id)
        .bind(id)
        .execute(&state.db)
        .await?;

    record_audit(
        &state.db,
        Some(principal.user_id),
        "server.backup.delete",
        "backup",
        Some(&backup_id.to_string()),
        serde_json::json!({ "serverId": id }),
    )
    .await;

    Ok(Json(serde_json::json!({ "deleted": true })))
}

fn validate_schedule_action(action: &str) -> Result<(), AppError> {
    if matches!(action, "start" | "stop" | "restart" | "command" | "backup") {
        Ok(())
    } else {
        Err(AppError::BadRequest(format!(
            "invalid schedule action '{action}' (expected start|stop|restart|command|backup)"
        )))
    }
}

const DEFAULT_BACKUPS_KEPT: usize = 30;
/// Leaves room below [`MAX_BACKUPS`] for the backups people make themselves.
const MAX_BACKUPS_KEPT: u64 = 60;

/// How many of its backups a schedule keeps, from `payload.keep`.
pub fn backups_kept(payload: &serde_json::Value) -> usize {
    payload
        .get("keep")
        .and_then(serde_json::Value::as_u64)
        .filter(|n| (1..=MAX_BACKUPS_KEPT).contains(n))
        .and_then(|n| usize::try_from(n).ok())
        .unwrap_or(DEFAULT_BACKUPS_KEPT)
}

fn validate_schedule_payload(action: &str, payload: &serde_json::Value) -> Result<(), AppError> {
    let valid = match payload.get("keep") {
        Some(keep) if action == "backup" => keep
            .as_u64()
            .is_some_and(|n| (1..=MAX_BACKUPS_KEPT).contains(&n)),
        _ => true,
    };
    if valid {
        Ok(())
    } else {
        Err(AppError::BadRequest(format!(
            "payload.keep must be a whole number from 1 to {MAX_BACKUPS_KEPT}"
        )))
    }
}

pub async fn list_schedules(
    CurrentUser(principal): CurrentUser,
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
) -> Result<Json<Vec<ScheduleRecord>>, AppError> {
    let server = load_server_record(&state.db, id).await?;
    let grants = load_server_grants(&state.db, id).await?;
    if !can_access_server(&principal, &server, "server.schedules.manage", &grants) {
        return Err(AppError::Forbidden(
            "missing permission server.schedules.manage".to_string(),
        ));
    }
    let rows = sqlx::query(
        "SELECT id, server_id, name, cron_expr, timezone, action, payload, enabled, last_run_at, created_at FROM schedules WHERE server_id = $1 ORDER BY created_at DESC",
    )
    .bind(id)
    .fetch_all(&state.db)
    .await?;

    Ok(Json(
        rows.into_iter()
            .map(|r| ScheduleRecord {
                id: r.get("id"),
                server_id: r.get("server_id"),
                name: r.get("name"),
                cron_expr: r.get("cron_expr"),
                timezone: r.get("timezone"),
                action: r.get("action"),
                payload: r.get("payload"),
                enabled: r.get("enabled"),
                last_run_at: r.get("last_run_at"),
                created_at: r.get("created_at"),
            })
            .collect(),
    ))
}

pub async fn create_schedule(
    CurrentUser(principal): CurrentUser,
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
    Json(req): Json<CreateScheduleRequest>,
) -> Result<(StatusCode, Json<ScheduleRecord>), AppError> {
    let server = load_server_record(&state.db, id).await?;
    let grants = load_server_grants(&state.db, id).await?;
    if !can_access_server(&principal, &server, "server.schedules.manage", &grants) {
        return Err(AppError::Forbidden(
            "missing permission server.schedules.manage".to_string(),
        ));
    }
    CronSchedule::parse(&req.cron_expr).map_err(AppError::BadRequest)?;
    validate_timezone(&req.timezone).map_err(AppError::BadRequest)?;
    validate_schedule_action(&req.action)?;
    validate_schedule_payload(&req.action, &req.payload)?;
    let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM schedules WHERE server_id = $1")
        .bind(id)
        .fetch_one(&state.db)
        .await?;
    if count >= MAX_SCHEDULES {
        return Err(AppError::Conflict(format!(
            "this server already has {count} schedules, delete old ones first"
        )));
    }

    let row = sqlx::query(
        r"
        INSERT INTO schedules (server_id, name, cron_expr, action, payload, enabled, timezone)
        VALUES ($1, $2, $3, $4, $5, $6, $7)
        RETURNING id, server_id, name, cron_expr, timezone, action, payload, enabled, last_run_at, created_at
        ",
    )
    .bind(id)
    .bind(req.name.trim())
    .bind(req.cron_expr.trim())
    .bind(&req.action)
    .bind(&req.payload)
    .bind(req.enabled)
    .bind(&req.timezone)
    .fetch_one(&state.db)
    .await?;

    let record = ScheduleRecord {
        id: row.get("id"),
        server_id: row.get("server_id"),
        name: row.get("name"),
        cron_expr: row.get("cron_expr"),
        timezone: row.get("timezone"),
        action: row.get("action"),
        payload: row.get("payload"),
        enabled: row.get("enabled"),
        last_run_at: row.get("last_run_at"),
        created_at: row.get("created_at"),
    };

    record_audit(
        &state.db,
        Some(principal.user_id),
        "server.schedule.create",
        "schedule",
        Some(&record.id.to_string()),
        serde_json::json!({ "serverId": id, "cron": record.cron_expr, "action": record.action }),
    )
    .await;

    Ok((StatusCode::CREATED, Json(record)))
}

pub async fn update_schedule(
    CurrentUser(principal): CurrentUser,
    State(state): State<AppState>,
    Path((id, schedule_id)): Path<(Uuid, Uuid)>,
    Json(req): Json<UpdateScheduleRequest>,
) -> Result<Json<ScheduleRecord>, AppError> {
    let server = load_server_record(&state.db, id).await?;
    let grants = load_server_grants(&state.db, id).await?;
    if !can_access_server(&principal, &server, "server.schedules.manage", &grants) {
        return Err(AppError::Forbidden(
            "missing permission server.schedules.manage".to_string(),
        ));
    }

    let existing = sqlx::query(
        "SELECT id, server_id, name, cron_expr, timezone, action, payload, enabled, last_run_at, created_at FROM schedules WHERE id = $1 AND server_id = $2",
    )
    .bind(schedule_id)
    .bind(id)
    .fetch_optional(&state.db)
    .await?
    .ok_or_else(|| AppError::NotFound("schedule not found".to_string()))?;

    let name = req
        .name
        .map_or_else(|| existing.get("name"), |s| s.trim().to_string());
    let cron_expr = match req.cron_expr {
        Some(c) => {
            CronSchedule::parse(&c).map_err(AppError::BadRequest)?;
            c.trim().to_string()
        }
        None => existing.get("cron_expr"),
    };
    let timezone: String = match req.timezone {
        Some(tz) => {
            validate_timezone(&tz).map_err(AppError::BadRequest)?;
            tz
        }
        None => existing.get("timezone"),
    };
    let action = match req.action {
        Some(a) => {
            validate_schedule_action(&a)?;
            a
        }
        None => existing.get("action"),
    };
    let payload = req.payload.unwrap_or_else(|| existing.get("payload"));
    validate_schedule_payload(&action, &payload)?;
    let enabled = req.enabled.unwrap_or_else(|| existing.get("enabled"));

    let row = sqlx::query(
        r"
        UPDATE schedules
        SET name = $3, cron_expr = $4, action = $5, payload = $6, enabled = $7, timezone = $8
        WHERE id = $1 AND server_id = $2
        RETURNING id, server_id, name, cron_expr, timezone, action, payload, enabled, last_run_at, created_at
        ",
    )
    .bind(schedule_id)
    .bind(id)
    .bind(&name)
    .bind(&cron_expr)
    .bind(&action)
    .bind(&payload)
    .bind(enabled)
    .bind(&timezone)
    .fetch_one(&state.db)
    .await?;

    Ok(Json(ScheduleRecord {
        id: row.get("id"),
        server_id: row.get("server_id"),
        name: row.get("name"),
        cron_expr: row.get("cron_expr"),
        timezone: row.get("timezone"),
        action: row.get("action"),
        payload: row.get("payload"),
        enabled: row.get("enabled"),
        last_run_at: row.get("last_run_at"),
        created_at: row.get("created_at"),
    }))
}

pub async fn delete_schedule(
    CurrentUser(principal): CurrentUser,
    State(state): State<AppState>,
    Path((id, schedule_id)): Path<(Uuid, Uuid)>,
) -> Result<Json<serde_json::Value>, AppError> {
    let server = load_server_record(&state.db, id).await?;
    let grants = load_server_grants(&state.db, id).await?;
    if !can_access_server(&principal, &server, "server.schedules.manage", &grants) {
        return Err(AppError::Forbidden(
            "missing permission server.schedules.manage".to_string(),
        ));
    }
    let res = sqlx::query("DELETE FROM schedules WHERE id = $1 AND server_id = $2")
        .bind(schedule_id)
        .bind(id)
        .execute(&state.db)
        .await?;
    if res.rows_affected() == 0 {
        return Err(AppError::NotFound("schedule not found".to_string()));
    }
    Ok(Json(serde_json::json!({ "deleted": true })))
}

pub async fn list_global_audit_logs(
    CurrentUser(principal): CurrentUser,
    State(state): State<AppState>,
    Query(query): Query<AuditQuery>,
) -> Result<Json<Vec<AuditLogRecord>>, AppError> {
    if !principal.is_admin() {
        return Err(AppError::Forbidden(
            "admin permission required to view global audit logs".to_string(),
        ));
    }
    let limit = query.limit.unwrap_or(100).clamp(1, 500);
    let rows = sqlx::query(
        r"
        SELECT a.id, a.actor_user_id, u.username AS actor_username, a.action, a.target_type,
               a.target_id, a.metadata, a.created_at
        FROM audit_logs a
        LEFT JOIN users u ON u.id = a.actor_user_id
        ORDER BY a.created_at DESC
        LIMIT $1
        ",
    )
    .bind(limit)
    .fetch_all(&state.db)
    .await?;

    Ok(Json(rows_to_audit_logs(&rows)))
}

pub async fn list_server_audit_logs(
    CurrentUser(principal): CurrentUser,
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
    Query(query): Query<AuditQuery>,
) -> Result<Json<Vec<AuditLogRecord>>, AppError> {
    let server = load_server_record(&state.db, id).await?;
    let grants = load_server_grants(&state.db, id).await?;
    if !can_access_server(&principal, &server, "server.view", &grants) {
        return Err(AppError::Forbidden("cannot view this server".to_string()));
    }
    let limit = query.limit.unwrap_or(100).clamp(1, 500);
    let sid = id.to_string();
    let rows = sqlx::query(
        r"
        SELECT a.id, a.actor_user_id, u.username AS actor_username, a.action, a.target_type,
               a.target_id, a.metadata, a.created_at
        FROM audit_logs a
        LEFT JOIN users u ON u.id = a.actor_user_id
        WHERE a.target_id = $1 OR a.metadata->>'serverId' = $1
        ORDER BY a.created_at DESC
        LIMIT $2
        ",
    )
    .bind(&sid)
    .bind(limit)
    .fetch_all(&state.db)
    .await?;

    Ok(Json(rows_to_audit_logs(&rows)))
}

fn rows_to_audit_logs(rows: &[sqlx::postgres::PgRow]) -> Vec<AuditLogRecord> {
    rows.iter()
        .map(|r| AuditLogRecord {
            id: r.get("id"),
            actor_user_id: r.get("actor_user_id"),
            actor_username: r.get("actor_username"),
            action: r.get("action"),
            target_type: r.get("target_type"),
            target_id: r.get("target_id"),
            metadata: r.get("metadata"),
            created_at: r.get("created_at"),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use chrono::Duration;

    use super::*;

    #[test]
    fn a_schedule_keeps_what_it_says() {
        use serde_json::json;
        assert_eq!(backups_kept(&json!({ "keep": 7 })), 7);
        for old in [json!({}), json!(null), json!({ "keep": 0 })] {
            assert_eq!(backups_kept(&old), DEFAULT_BACKUPS_KEPT);
        }
        assert!(validate_schedule_payload("backup", &json!({ "keep": 60 })).is_ok());
        assert!(validate_schedule_payload("backup", &json!({})).is_ok());
        for bad in [json!(0), json!(61), json!(-1), json!("7"), json!(1.5)] {
            assert!(validate_schedule_payload("backup", &json!({ "keep": bad })).is_err());
        }
    }

    #[test]
    fn a_backup_is_done_only_when_its_snapshot_is_usable() {
        let snap = |ready_to_use, error: Option<&str>| VolumeSnapshotStatus {
            ready_to_use,
            error: error.map(str::to_string),
            ..Default::default()
        };
        let fresh = Duration::seconds(5);
        let status =
            |snap: Option<&VolumeSnapshotStatus>, age| backup_status("creating", snap, age);
        assert_eq!(status(Some(&snap(false, None)), fresh), "creating");
        assert_eq!(status(Some(&snap(true, None)), fresh), "completed");
        assert_eq!(status(Some(&snap(false, Some("full"))), fresh), "failed");
        assert_eq!(status(None, fresh), "creating");
        assert_eq!(status(None, Duration::hours(1)), "failed");
        assert_eq!(
            backup_status("completed", None, Duration::hours(1)),
            "completed"
        );
    }
}
