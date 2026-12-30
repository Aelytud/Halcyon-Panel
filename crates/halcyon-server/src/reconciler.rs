use std::collections::HashMap;
use std::time::Duration;

use chrono::{Datelike, Timelike, Utc};
use halcyon_core::{CronSchedule, GameTemplate, PortProtocol, PowerAction, RuntimeKind, Server};
use halcyon_runtime::{RuntimeError, RuntimePortStatus, ServerRuntimeState, WorkloadDriver};
use kronos_http::CancellationToken;
use sqlx::Row;
use tracing::{debug, warn};
use uuid::Uuid;

use crate::audit::record_audit;
use crate::quotas::check_unattended_start_quota;
use crate::routes::ops::{backups_kept, check_backup_count};
use crate::routes::servers::{load_server_record, load_template_by_id_or_slug, status_to_str};
use crate::state::AppState;

/// Spawns a background task every 10s to synchronize Kubernetes pod/service runtime state
/// into `servers` and `server_ports` without N+1 API storms during `GET /api/v1/servers`.
pub fn spawn_status_reconciler(state: AppState, shutdown: CancellationToken) {
    tokio::spawn(async move {
        let mut interval = tokio::time::interval(Duration::from_secs(10));
        loop {
            tokio::select! {
                () = shutdown.cancelled() => break,
                _ = interval.tick() => {
                    if let Err(err) = reconcile_once(&state).await {
                        debug!(error = %err, "status reconciler tick skipped");
                    }
                }
            }
        }
    });
}

async fn reconcile_once(state: &AppState) -> Result<(), String> {
    let driver = state
        .drivers
        .get(RuntimeKind::K8sPod)
        .map_err(|e| e.to_string())?;
    let runtime_states = match driver
        .list_namespace_runtime_states(&state.config.kubernetes.namespace)
        .await
    {
        Ok(s) => s,
        Err(RuntimeError::ClusterUnavailable(msg)) => return Err(msg),
        Err(err) => {
            warn!(error = %err, "failed to list namespace runtime states");
            return Err(err.to_string());
        }
    };

    let server_rows = sqlx::query(
        "SELECT id, status, active_node, status_message FROM servers WHERE runtime = 'k8s-pod' AND k8s_namespace = $1",
    )
    .bind(&state.config.kubernetes.namespace)
    .fetch_all(&state.db)
    .await
    .map_err(|e| e.to_string())?;

    if server_rows.is_empty() {
        return Ok(());
    }

    let port_rows = sqlx::query(
        "SELECT id, server_id, name, port, protocol, external_ip, external_port, allocated_port FROM server_ports WHERE server_id = ANY($1)",
    )
    .bind(
        server_rows
            .iter()
            .map(|r| r.get::<Uuid, _>("id"))
            .collect::<Vec<_>>(),
    )
    .fetch_all(&state.db)
    .await
    .map_err(|e| e.to_string())?;

    let mut ports_by_server: HashMap<Uuid, Vec<DbPortRow>> = HashMap::new();
    for pr in port_rows {
        let sid: Uuid = pr.get("server_id");
        let proto_str: String = pr.get("protocol");
        ports_by_server.entry(sid).or_default().push(DbPortRow {
            id: pr.get("id"),
            name: pr.get("name"),
            port: pr.get("port"),
            protocol: PortProtocol::parse(&proto_str).unwrap_or(PortProtocol::Tcp),
            external_ip: pr.get("external_ip"),
            external_port: pr.get("external_port"),
            allocated_port: pr.get("allocated_port"),
        });
    }

    for sr in server_rows {
        let sid: Uuid = sr.get("id");
        let old_status: String = sr.get("status");
        let old_node: Option<String> = sr.get("active_node");
        let old_msg: Option<String> = sr.get("status_message");

        let (new_status, new_node, new_msg, live_ports): (
            &'static str,
            Option<String>,
            Option<String>,
            Vec<RuntimePortStatus>,
        ) = if let Some(ServerRuntimeState {
            status,
            status_message,
            active_node,
            ports,
        }) = runtime_states.get(&sid)
        {
            (
                status_to_str(*status),
                active_node.clone(),
                status_message.clone(),
                ports.clone(),
            )
        } else {
            if old_status == "stopped" && old_node.is_none() && old_msg.is_none() {
                continue;
            }
            ("stopped", None, None, Vec::new())
        };

        if old_status != new_status || old_node != new_node || old_msg != new_msg {
            let _ = sqlx::query(
                "UPDATE servers SET status = $2, active_node = $3, status_message = $4, updated_at = NOW() WHERE id = $1",
            )
            .bind(sid)
            .bind(new_status)
            .bind(&new_node)
            .bind(&new_msg)
            .execute(&state.db)
            .await;
        }

        if let Some(db_ports) = ports_by_server.get(&sid) {
            for dbp in db_ports {
                let matched = match_runtime_port(dbp, &live_ports);
                let (ext_ip, ext_port) = matched.map_or((None, dbp.allocated_port), |lp| {
                    (
                        lp.external_ip.clone(),
                        dbp.allocated_port.or(lp.external_port),
                    )
                });
                if dbp.external_ip != ext_ip || dbp.external_port != ext_port {
                    let _ = sqlx::query(
                        "UPDATE server_ports SET external_ip = $2, external_port = $3 WHERE id = $1",
                    )
                    .bind(dbp.id)
                    .bind(&ext_ip)
                    .bind(ext_port)
                    .execute(&state.db)
                    .await;
                }
            }
        }
    }

    Ok(())
}

struct DbPortRow {
    id: Uuid,
    name: String,
    port: i32,
    protocol: PortProtocol,
    external_ip: Option<String>,
    external_port: Option<i32>,
    allocated_port: Option<i32>,
}

fn match_runtime_port<'a>(
    db_port: &DbPortRow,
    live: &'a [RuntimePortStatus],
) -> Option<&'a RuntimePortStatus> {
    live.iter()
        .find(|p| p.name == db_port.name && p.protocol == db_port.protocol)
        .or_else(|| {
            live.iter()
                .find(|p| p.port == db_port.port && p.protocol == db_port.protocol)
        })
}

/// Spawns a background task every 30s to evaluate enabled cron schedules and execute them.
/// Keeps groups and names in step with what is set: new domains get their group, and records that
/// failed, or whose load balancer address came later, are written again.
pub fn spawn_dns_reconciler(state: AppState, shutdown: CancellationToken) {
    tokio::spawn(async move {
        let mut interval = tokio::time::interval(Duration::from_secs(600));
        loop {
            tokio::select! {
                () = shutdown.cancelled() => break,
                _ = interval.tick() => {
                    crate::authentik::ensure_domain_groups(&state).await;
                    crate::routes::servers::sync_all_dns(&state, None).await;
                }
            }
        }
    });
}

pub fn spawn_schedule_runner(state: AppState, shutdown: CancellationToken) {
    tokio::spawn(async move {
        let mut interval = tokio::time::interval(Duration::from_secs(30));
        loop {
            tokio::select! {
                () = shutdown.cancelled() => break,
                _ = interval.tick() => {
                    run_due_schedules(&state).await;
                }
            }
        }
    });
}

async fn run_due_schedules(state: &AppState) {
    let rows = match sqlx::query(
        "SELECT id, server_id, name, cron_expr, timezone, action, payload, last_run_at FROM schedules WHERE enabled = TRUE",
    )
    .fetch_all(&state.db)
    .await
    {
        Ok(r) => r,
        Err(err) => {
            warn!(error = %err, "failed to load enabled schedules");
            return;
        }
    };

    let now = Utc::now();
    for r in rows {
        let sched_id: Uuid = r.get("id");
        let server_id: Uuid = r.get("server_id");
        let sched_name: String = r.get("name");
        let cron_expr: String = r.get("cron_expr");
        let timezone: String = r.get("timezone");
        let action: String = r.get("action");
        let payload: serde_json::Value = r.get("payload");
        let last_run_at: Option<chrono::DateTime<Utc>> = r.get("last_run_at");

        if let Some(prev) = last_run_at
            && prev.year() == now.year()
            && prev.month() == now.month()
            && prev.day() == now.day()
            && prev.hour() == now.hour()
            && prev.minute() == now.minute()
        {
            continue;
        }

        let Ok(cron) = CronSchedule::parse(&cron_expr) else {
            continue;
        };
        if !cron.matches(now, &timezone) {
            continue;
        }

        let _ = sqlx::query("UPDATE schedules SET last_run_at = NOW() WHERE id = $1")
            .bind(sched_id)
            .execute(&state.db)
            .await;

        // On its own, so a slow backup or restart cannot make other schedules miss their minute.
        let state = state.clone();
        tokio::spawn(async move {
            let res = execute_scheduled_action(&state, server_id, &action, &payload).await;
            let status_label = if res.is_ok() { "ok" } else { "error" };
            if let Err(err) = &res {
                warn!(schedule_id = %sched_id, server_id = %server_id, action, error = %err, "scheduled task failed");
            }
            record_audit(
                &state.db,
                None,
                &format!("schedule.{action}"),
                "schedule",
                Some(&sched_id.to_string()),
                serde_json::json!({
                    "serverId": server_id,
                    "name": sched_name,
                    "status": status_label,
                    "error": res.err(),
                }),
            )
            .await;
        });
    }
}

async fn execute_scheduled_action(
    state: &AppState,
    server_id: Uuid,
    action: &str,
    payload: &serde_json::Value,
) -> Result<(), String> {
    let server = load_server_record(&state.db, server_id)
        .await
        .map_err(|e| e.to_string())?;
    let (_, tpl): (Uuid, GameTemplate) =
        load_template_by_id_or_slug(&state.db, Some(server.template_id), None)
            .await
            .map_err(|e| e.to_string())?;
    let driver = state
        .drivers
        .get(server.runtime)
        .map_err(|e| e.to_string())?;

    // The contingent counts for a start by schedule as it does for one by hand.
    let mut quota_lock = None;
    if matches!(action, "start" | "restart") {
        if let Some(owner) = server.owner_user_id.or(server.owner_group_id) {
            quota_lock = Some(state.quota_lock(owner).await);
        }
        check_unattended_start_quota(&state.db, &server)
            .await
            .map_err(|e| e.to_string())?;
        crate::game_settings::prepare(state, driver.as_ref(), &server, &tpl).await;
    }

    match action {
        "start" => {
            driver
                .power_action(&server, &tpl, PowerAction::Start)
                .await
                .map_err(|e| e.to_string())?;
            let _ = sqlx::query(
                "UPDATE servers SET status = 'starting', updated_at = NOW() WHERE id = $1",
            )
            .bind(server_id)
            .execute(&state.db)
            .await;
        }
        "stop" => {
            driver
                .power_action(&server, &tpl, PowerAction::Stop)
                .await
                .map_err(|e| e.to_string())?;
            let _ = sqlx::query(
                "UPDATE servers SET status = 'stopped', updated_at = NOW() WHERE id = $1",
            )
            .bind(server_id)
            .execute(&state.db)
            .await;
        }
        "restart" => {
            driver
                .power_action(&server, &tpl, PowerAction::Restart)
                .await
                .map_err(|e| e.to_string())?;
            let _ = sqlx::query(
                "UPDATE servers SET status = 'starting', updated_at = NOW() WHERE id = $1",
            )
            .bind(server_id)
            .execute(&state.db)
            .await;
        }
        "command" => {
            let cmd = payload
                .get("command")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or_else(|| "missing payload.command".to_string())?;
            driver
                .send_stdin(&server, cmd)
                .await
                .map_err(|e| e.to_string())?;
        }
        "backup" => {
            check_backup_count(&state.db, server_id)
                .await
                .map_err(|e| e.to_string())?;
            let snap_name = format!(
                "halcyon-{}-{}",
                &server.id.to_string()[..8],
                Utc::now().timestamp()
            );
            let backup_name = format!("Scheduled backup {}", Utc::now().format("%Y-%m-%d %H:%M"));
            let row = sqlx::query(
                r"
                INSERT INTO backups (server_id, name, backend, snapshot_name, status, scheduled)
                VALUES ($1, $2, 'longhorn-snapshot', $3, 'creating', TRUE)
                RETURNING id
                ",
            )
            .bind(server_id)
            .bind(&backup_name)
            .bind(&snap_name)
            .fetch_one(&state.db)
            .await
            .map_err(|e| e.to_string())?;
            let backup_id: Uuid = row.get("id");
            match driver.create_volume_snapshot(&server, &snap_name).await {
                // `list_backups` marks it completed once the snapshot can be restored.
                Ok(()) => prune_scheduled_backups(state, &server, driver.as_ref()).await?,
                Err(err) => {
                    let _ = sqlx::query("UPDATE backups SET status = 'failed' WHERE id = $1")
                        .bind(backup_id)
                        .execute(&state.db)
                        .await;
                    return Err(err.to_string());
                }
            }
        }
        other => return Err(format!("unknown schedule action '{other}'")),
    }
    drop(quota_lock);
    Ok(())
}

/// Deletes what is older than the newest usable backups the schedules of the server want kept. They
/// share one pile, so the schedule that keeps the most decides.
/// Broken ones do not count, so they never push out the last good one.
async fn prune_scheduled_backups(
    state: &AppState,
    server: &Server,
    driver: &dyn WorkloadDriver,
) -> Result<(), String> {
    let snapshots = driver
        .list_volume_snapshots(server)
        .await
        .map_err(|e| e.to_string())?;
    let rows: Vec<(Uuid, Option<String>)> = sqlx::query_as(
        "SELECT id, snapshot_name FROM backups WHERE server_id = $1 AND scheduled ORDER BY created_at DESC",
    )
    .bind(server.id)
    .fetch_all(&state.db)
    .await
    .map_err(|e| e.to_string())?;
    let payloads: Vec<serde_json::Value> = sqlx::query_scalar(
        "SELECT payload FROM schedules WHERE server_id = $1 AND action = 'backup' AND enabled",
    )
    .bind(server.id)
    .fetch_all(&state.db)
    .await
    .map_err(|e| e.to_string())?;
    // None left means it was paused or deleted while the backup was made: nothing is cleaned up.
    let Some(keep) = payloads.iter().map(backups_kept).max() else {
        return Ok(());
    };
    let usable = |name: &str| snapshots.get(name).is_some_and(|s| s.ready_to_use);
    for (id, name) in outdated_backups(rows, keep, usable) {
        if let Some(name) = name {
            driver
                .delete_volume_snapshot(server, &name)
                .await
                .map_err(|e| e.to_string())?;
        }
        sqlx::query("DELETE FROM backups WHERE id = $1")
            .bind(id)
            .execute(&state.db)
            .await
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// `rows` start with the newest.
fn outdated_backups(
    rows: Vec<(Uuid, Option<String>)>,
    keep: usize,
    usable: impl Fn(&str) -> bool,
) -> Vec<(Uuid, Option<String>)> {
    let mut kept = 0;
    rows.into_iter()
        .filter(|(_, name)| {
            if kept >= keep {
                return true;
            }
            kept += usize::from(name.as_deref().is_some_and(&usable));
            false
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn broken_backups_never_push_out_good_ones() {
        let row = |n: usize, kind: &str| (Uuid::new_v4(), Some(format!("{kind}-{n}")));
        let good = |name: &str| name.starts_with("good");

        let mut rows: Vec<_> = (0..60).map(|n| row(n, "bad")).collect();
        rows.extend((0..14).map(|n| row(n, "good")));
        assert_eq!(outdated_backups(rows.clone(), 14, good), []);

        let old = [row(98, "bad"), row(99, "good")];
        rows.extend(old.clone());
        assert_eq!(outdated_backups(rows, 14, good), old);
    }
}
