pub mod access;
pub mod nodes;
pub mod rbac;
pub mod servers;
pub mod templates;

use axum::Router;
use axum::routing::{delete, get, post};

use crate::state::AppState;

/// Builds the API router (wrap it with `Auth::install` and serve it with `kronos_http::Server`).
pub fn router(state: AppState) -> Router {
    Router::new()
        .route("/api/v1/access", get(access::get_access))
        .route("/api/v1/nodes", get(nodes::list_nodes))
        .route(
            "/api/v1/templates",
            get(templates::list_templates).post(templates::create_template),
        )
        .route("/api/v1/templates/{id}", delete(templates::delete_template))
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
        .route("/api/v1/servers/{id}/yaml", get(servers::get_server_yaml))
        .route("/api/v1/servers/{id}/console", get(servers::console_ws))
        .route(
            "/api/v1/servers/{id}/files",
            get(servers::get_files)
                .put(servers::put_file)
                .delete(servers::delete_file),
        )
        .route("/api/v1/rbac/permissions", get(rbac::list_permissions))
        .route(
            "/api/v1/rbac/roles",
            get(rbac::list_roles).post(rbac::create_role),
        )
        .route("/api/v1/rbac/roles/{id}", delete(rbac::delete_role))
        .route("/api/v1/rbac/groups", get(rbac::list_groups))
        .route("/api/v1/rbac/users", get(rbac::list_users))
        .route(
            "/api/v1/rbac/mappings",
            get(rbac::list_mappings).post(rbac::create_mapping),
        )
        .route("/api/v1/rbac/mappings/{id}", delete(rbac::delete_mapping))
        .with_state(state)
}
