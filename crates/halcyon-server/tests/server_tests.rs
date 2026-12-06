#![allow(clippy::unwrap_used)]

use std::net::SocketAddr;
use std::sync::Arc;

use axum::body::{Body, to_bytes};
use axum::extract::ConnectInfo;
use axum::http::{Request, StatusCode, header};
use halcyon_core::Config;
use halcyon_runtime::{DriverRegistry, K8sPodDriver};
use halcyon_server::{AppState, router};
use serde_json::Value;
use sqlx::postgres::PgPoolOptions;
use tower::ServiceExt as _;

/// The production stack (Kronos middleware + auth + Halcyon routes) with a lazy, unused pool.
fn app(cfg: Config) -> axum::Router {
    let db = PgPoolOptions::new()
        .connect_lazy("postgres://halcyon:halcyon@127.0.0.1:1/halcyon")
        .unwrap();
    let mut drivers = DriverRegistry::new();
    drivers.register(Arc::new(K8sPodDriver::new("halcyon-games".into())));
    let auth = kronos_auth::Auth::builder(cfg.auth.clone(), &cfg.server)
        .build()
        .unwrap();
    let server = kronos_http::Server::new(cfg.server.clone());
    server.app(auth.install(router(AppState::new(db, Arc::new(cfg), drivers))))
}

fn forward_auth_config() -> Config {
    let mut cfg = Config::default();
    cfg.auth.forward_auth.enabled = true;
    cfg.auth.forward_auth.trusted_proxies = vec!["10.0.0.0/8".parse().unwrap()];
    cfg
}

fn request(uri: &str, peer: [u8; 4]) -> Request<Body> {
    let mut req = Request::get(uri)
        .header("x-authentik-uid", "u-1")
        .header("x-authentik-username", "mallory")
        .header("x-authentik-groups", "halcyon-admins")
        .body(Body::empty())
        .unwrap();
    req.extensions_mut()
        .insert(ConnectInfo(SocketAddr::from((peer, 4000))));
    req
}

#[tokio::test]
async fn identity_headers_from_untrusted_peer_are_rejected_as_problem_json() {
    let resp = app(forward_auth_config())
        .oneshot(request("/api/v1/servers", [192, 168, 1, 50]))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);
    assert_eq!(
        resp.headers()[header::CONTENT_TYPE],
        "application/problem+json"
    );
    let body: Value =
        serde_json::from_slice(&to_bytes(resp.into_body(), 1 << 20).await.unwrap()).unwrap();
    assert_eq!(body["code"], "unauthenticated");
}

#[tokio::test]
async fn every_domain_route_requires_authentication() {
    let app = app(forward_auth_config());
    for uri in [
        "/api/v1/access",
        "/api/v1/nodes",
        "/api/v1/templates",
        "/api/v1/servers",
        "/api/v1/rbac/roles",
    ] {
        let mut req = Request::get(uri).body(Body::empty()).unwrap();
        req.extensions_mut()
            .insert(ConnectInfo(SocketAddr::from(([10, 0, 0, 5], 4000))));
        let resp = app.clone().oneshot(req).await.unwrap();
        assert_eq!(resp.status(), StatusCode::UNAUTHORIZED, "{uri}");
    }
}

#[tokio::test]
async fn platform_auth_endpoints_are_mounted() {
    let mut req = Request::get("/api/v1/auth/config")
        .body(Body::empty())
        .unwrap();
    req.extensions_mut()
        .insert(ConnectInfo(SocketAddr::from(([192, 168, 1, 50], 4000))));
    let resp = app(forward_auth_config()).oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
}
