pub mod access;
pub mod nodes;
pub mod ops;
pub mod rbac;
pub mod servers;
pub mod templates;
pub mod tokens;

use axum::Router;
use axum::extract::DefaultBodyLimit;
use axum::routing::{delete, get, patch, post};
use halcyon_core::DEFAULT_BODY_LIMIT_BYTES;

use crate::openapi;
use crate::state::AppState;

/// Builds the API router (wrap it with `Auth::install` and serve it with `kronos_http::Server`).
pub fn router(state: AppState) -> Router {
    let rbac_service = state.rbac.clone();
    Router::new()
        .route("/api/v1/openapi.json", get(openapi::get_openapi))
        .route("/api/v1/access", get(access::get_access))
        .route(
            "/api/v1/tokens",
            get(tokens::list_tokens).post(tokens::create_token),
        )
        .route("/api/v1/tokens/{id}", delete(tokens::delete_token))
        .route("/api/v1/nodes", get(nodes::list_nodes))
        .route("/api/v1/dns", get(servers::dns_info))
        .route("/api/v1/dns/check", get(servers::dns_check))
        .route("/api/v1/audit-logs", get(ops::list_global_audit_logs))
        .route(
            "/api/v1/templates",
            get(templates::list_templates).post(templates::create_template),
        )
        .route(
            "/api/v1/templates/{id}",
            get(templates::get_template).delete(templates::delete_template),
        )
        .route(
            "/api/v1/templates/import/pterodactyl",
            post(templates::import_pterodactyl),
        )
        .route(
            "/api/v1/servers",
            get(servers::list_servers).post(servers::create_server),
        )
        .route(
            "/api/v1/servers/{id}",
            get(servers::get_server)
                .patch(servers::update_server)
                .delete(servers::delete_server),
        )
        .route("/api/v1/servers/{id}/power", post(servers::power_server))
        .route(
            "/api/v1/servers/{id}/reinstall",
            post(ops::reinstall_server),
        )
        .route("/api/v1/servers/{id}/stats", get(ops::get_server_stats))
        .route("/api/v1/servers/{id}/yaml", get(servers::get_server_yaml))
        .route("/api/v1/servers/{id}/logs", get(servers::get_server_logs))
        .route(
            "/api/v1/servers/{id}/console/command",
            post(servers::send_console_command),
        )
        .route("/api/v1/servers/{id}/console", get(servers::console_ws))
        .route(
            "/api/v1/servers/{id}/ports",
            get(ops::list_server_ports).post(ops::add_server_port),
        )
        .route(
            "/api/v1/servers/{id}/ports/{port_id}",
            delete(ops::delete_server_port),
        )
        .route(
            "/api/v1/servers/{id}/files",
            get(servers::get_files)
                .put(servers::put_file)
                .delete(servers::delete_file)
                .layer(DefaultBodyLimit::max(DEFAULT_BODY_LIMIT_BYTES)),
        )
        .route("/api/v1/servers/{id}/files/mkdir", post(ops::mkdir_file))
        .route("/api/v1/servers/{id}/files/rename", post(ops::rename_file))
        .route(
            "/api/v1/servers/{id}/files/compress",
            post(ops::compress_files),
        )
        .route(
            "/api/v1/servers/{id}/files/extract",
            post(ops::extract_archive),
        )
        .route(
            "/api/v1/servers/{id}/files/download",
            get(ops::download_file),
        )
        .route(
            "/api/v1/servers/{id}/files/upload",
            post(ops::upload_file).layer(DefaultBodyLimit::max(DEFAULT_BODY_LIMIT_BYTES)),
        )
        .route(
            "/api/v1/servers/{id}/config/apply",
            post(ops::apply_config_files),
        )
        .route("/api/v1/servers/{id}/mods", get(ops::list_mods))
        .route("/api/v1/servers/{id}/mods/{name}", delete(ops::delete_mod))
        .route(
            "/api/v1/servers/{id}/backups",
            get(ops::list_backups).post(ops::create_backup),
        )
        .route(
            "/api/v1/servers/{id}/backups/{backup_id}",
            delete(ops::delete_backup),
        )
        .route(
            "/api/v1/servers/{id}/schedules",
            get(ops::list_schedules).post(ops::create_schedule),
        )
        .route(
            "/api/v1/servers/{id}/schedules/{schedule_id}",
            patch(ops::update_schedule).delete(ops::delete_schedule),
        )
        .route(
            "/api/v1/servers/{id}/audit-logs",
            get(ops::list_server_audit_logs),
        )
        .route(
            "/api/v1/servers/{id}/permissions",
            get(servers::list_server_permissions).post(servers::upsert_server_permission),
        )
        .route(
            "/api/v1/servers/{id}/permissions/{grant_id}",
            delete(servers::delete_server_permission),
        )
        .route(
            "/api/v1/servers/{id}/share-targets",
            get(servers::list_share_targets),
        )
        .route("/api/v1/rbac/synced-groups", get(rbac::list_groups))
        .route("/api/v1/rbac/users", get(rbac::list_users))
        .with_state(state)
        .merge(kronos_rbac::router(rbac_service))
}
