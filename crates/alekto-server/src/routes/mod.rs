pub mod auth;
pub mod health;
pub mod nodes;
pub mod rbac;
pub mod servers;
pub mod templates;

use axum::Router;
use axum::http::{HeaderValue, Method, header};
use axum::routing::{delete, get, post};
use tower_http::cors::{AllowHeaders, AllowMethods, AllowOrigin, CorsLayer};
use tower_http::set_header::SetResponseHeaderLayer;
use tower_http::trace::TraceLayer;
use tracing::warn;

use crate::state::AppState;

pub fn build_cors_layer(origins: &[String]) -> CorsLayer {
    let parsed: Vec<HeaderValue> = origins
        .iter()
        .filter_map(|origin| {
            let trimmed = origin.trim();
            if trimmed.is_empty() || trimmed == "*" {
                if trimmed == "*" {
                    warn!("ignoring wildcard '*' CORS origin; configure explicit origins instead");
                }
                return None;
            }
            HeaderValue::from_str(trimmed).ok()
        })
        .collect();

    if parsed.is_empty() {
        return CorsLayer::new();
    }

    CorsLayer::new()
        .allow_origin(AllowOrigin::list(parsed))
        .allow_methods(AllowMethods::list([
            Method::GET,
            Method::POST,
            Method::PUT,
            Method::PATCH,
            Method::DELETE,
            Method::OPTIONS,
        ]))
        .allow_headers(AllowHeaders::list([
            header::AUTHORIZATION,
            header::CONTENT_TYPE,
            header::ACCEPT,
        ]))
        .allow_credentials(true)
}

pub fn build_router(state: AppState) -> Router {
    let cors = build_cors_layer(&state.config.cors_origins);

    Router::new()
        .route("/healthz", get(health::healthz))
        .route("/readyz", get(health::readyz))
        .route("/metrics", get(health::metrics_endpoint))
        .route("/api/v1/auth/config", get(auth::auth_config))
        .route("/api/v1/auth/me", get(auth::me))
        .route("/api/v1/auth/oidc/login", get(auth::oidc_login))
        .route("/api/v1/auth/oidc/callback", get(auth::oidc_callback))
        .route("/api/v1/auth/logout", post(auth::logout))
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
        .layer(cors)
        .layer(SetResponseHeaderLayer::overriding(
            header::X_CONTENT_TYPE_OPTIONS,
            HeaderValue::from_static("nosniff"),
        ))
        .layer(SetResponseHeaderLayer::overriding(
            header::X_FRAME_OPTIONS,
            HeaderValue::from_static("DENY"),
        ))
        .layer(SetResponseHeaderLayer::overriding(
            header::REFERRER_POLICY,
            HeaderValue::from_static("same-origin"),
        ))
        .layer(TraceLayer::new_for_http())
}
