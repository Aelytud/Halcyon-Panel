pub mod access;
pub mod game_settings;
pub mod nodes;
pub mod ops;
pub mod players;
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
use crate::{domains, networking, quotas};

/// Builds the API router (wrap it with `Auth::install` and serve it with `kronos_http::Server`).
pub fn router(state: AppState) -> Router {
    let rbac_service = state.rbac.clone();
    Router::new()
        .route("/api/v1/openapi.json", get(openapi::get_openapi))
        .route("/api/v1/access", get(access::get_access))
        .route("/api/v1/quotas/me", get(quotas::get_my_quotas))
        .route(
            "/api/v1/load-balancers",
            get(networking::list_load_balancers),
        )
        .route(
            "/api/v1/admin/networking",
            get(networking::admin_get_networking).put(networking::admin_update_networking),
        )
        .route(
            "/api/v1/admin/load-balancers",
            get(networking::admin_list_load_balancers).post(networking::admin_create_load_balancer),
        )
        .route(
            "/api/v1/admin/load-balancers/{id}",
            patch(networking::admin_update_load_balancer)
                .delete(networking::admin_delete_load_balancer),
        )
        .route(
            "/api/v1/admin/load-balancers/{id}/permissions",
            axum::routing::put(networking::admin_upsert_load_balancer_permission),
        )
        .route(
            "/api/v1/admin/load-balancers/{id}/permissions/{perm_id}",
            delete(networking::admin_delete_load_balancer_permission),
        )
        .route(
            "/api/v1/admin/domains",
            get(domains::admin_list_domains).post(domains::admin_create_domain),
        )
        .route(
            "/api/v1/admin/cloudflare/zones",
            get(domains::admin_list_cloudflare_zones),
        )
        .route(
            "/api/v1/admin/domains/{id}",
            patch(domains::admin_update_domain).delete(domains::admin_delete_domain),
        )
        .route(
            "/api/v1/admin/domains/{id}/permissions",
            axum::routing::put(domains::admin_upsert_domain_permission),
        )
        .route(
            "/api/v1/admin/domains/{id}/permissions/{perm_id}",
            delete(domains::admin_delete_domain_permission),
        )
        .route(
            "/api/v1/admin/quotas",
            get(quotas::admin_list_quotas).put(quotas::admin_upsert_quota),
        )
        .route(
            "/api/v1/admin/quotas/{id}",
            delete(quotas::admin_delete_quota),
        )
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
        .route(
            "/api/v1/servers/{id}/banner",
            get(servers::get_banner).put(servers::put_banner),
        )
        .route(
            "/api/v1/servers/{id}/icon",
            get(servers::get_icon).put(servers::put_icon),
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
        .route(
            "/api/v1/player-groups",
            get(players::list_groups).post(players::create_group),
        )
        .route(
            "/api/v1/player-groups/{id}",
            axum::routing::put(players::update_group).delete(players::delete_group),
        )
        .route(
            "/api/v1/servers/{id}/game-settings",
            get(game_settings::get_game_settings).patch(game_settings::update_game_settings),
        )
        .route(
            "/api/v1/servers/{id}/players",
            get(players::get_players).patch(players::update_players),
        )
        .route(
            "/api/v1/servers/{id}/players/retry",
            post(players::retry_players),
        )
        .route(
            "/api/v1/servers/{id}/players/{list}",
            post(players::add_players),
        )
        .route(
            "/api/v1/servers/{id}/players/{list}/{name}",
            delete(players::remove_player),
        )
        .route(
            "/api/v1/servers/{id}/players/{list}/groups/{group_id}",
            axum::routing::put(players::add_list_group).delete(players::remove_list_group),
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
