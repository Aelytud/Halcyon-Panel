#![allow(clippy::unwrap_used)]

use std::net::SocketAddr;
use std::sync::Arc;

use axum::body::{Body, to_bytes};
use axum::extract::ConnectInfo;
use axum::http::{Method, Request, StatusCode, header};
use halcyon_core::{Config, build_rbac_service};
use halcyon_runtime::{DriverRegistry, K8sPodDriver};
use halcyon_server::{AppState, router};
use kronos_rbac::MemoryRbacStore;
use serde_json::{Value, json};
use sqlx::postgres::PgPoolOptions;
use tower::ServiceExt as _;

/// The production stack (Kronos middleware + auth + Halcyon routes) with a lazy, unused pool.
async fn app(cfg: Config) -> axum::Router {
    let db = PgPoolOptions::new()
        .connect_lazy("postgres://halcyon:halcyon@127.0.0.1:1/halcyon")
        .unwrap();
    let rbac = build_rbac_service(Arc::new(MemoryRbacStore::new()), &cfg);
    rbac.ensure_defaults().await.unwrap();
    let mut drivers = DriverRegistry::new();
    drivers.register(Arc::new(K8sPodDriver::new("halcyon-games".into())));
    let auth = kronos_auth::Auth::builder(cfg.auth.clone(), &cfg.server)
        .permission_resolver(Arc::new(rbac.clone()))
        .build()
        .unwrap();
    let server = kronos_http::Server::new(cfg.effective_server_config());
    server.app(auth.install(router(AppState::new(db, Arc::new(cfg), drivers, rbac))))
}

fn forward_auth_config() -> Config {
    let mut cfg = Config::default();
    cfg.auth.forward_auth.enabled = true;
    cfg.auth.forward_auth.trusted_proxies = vec!["10.0.0.0/8".parse().unwrap()];
    cfg
}

fn request(uri: &str, peer: [u8; 4]) -> Request<Body> {
    request_as(Method::GET, uri, peer, "grp-halcyon-admin", None)
}

fn request_as(
    method: Method,
    uri: &str,
    peer: [u8; 4],
    groups: &str,
    body: Option<Value>,
) -> Request<Body> {
    let b = Request::builder()
        .method(method)
        .uri(uri)
        .header("x-authentik-uid", "u-1")
        .header("x-authentik-username", "mallory")
        .header("x-authentik-groups", groups);
    let mut req = match body {
        Some(v) => b
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(v.to_string())),
        None => b.body(Body::empty()),
    }
    .unwrap();
    req.extensions_mut()
        .insert(ConnectInfo(SocketAddr::from((peer, 4000))));
    req
}

#[tokio::test]
async fn identity_headers_from_untrusted_peer_are_rejected_as_problem_json() {
    let resp = app(forward_auth_config())
        .await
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
    let app = app(forward_auth_config()).await;
    for uri in [
        "/api/v1/access",
        "/api/v1/quotas/me",
        "/api/v1/load-balancers",
        "/api/v1/dns",
        "/api/v1/admin/networking",
        "/api/v1/admin/load-balancers",
        "/api/v1/admin/domains",
        "/api/v1/admin/quotas",
        "/api/v1/nodes",
        "/api/v1/templates",
        "/api/v1/servers",
        "/api/v1/player-groups",
        "/api/v1/servers/00000000-0000-0000-0000-000000000001/players",
        "/api/v1/servers/00000000-0000-0000-0000-000000000001/share-targets",
        "/api/v1/rbac/groups",
        "/api/v1/rbac/permissions",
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
    let resp = app(forward_auth_config()).await.oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
}

#[tokio::test]
async fn grp_halcyon_admin_gets_full_permissions_without_role_mappings_table() {
    let app = app(forward_auth_config()).await;
    let resp = app
        .clone()
        .oneshot(request_as(
            Method::GET,
            "/api/v1/auth/me",
            [10, 0, 0, 5],
            "grp-halcyon-admin",
            None,
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let body: Value =
        serde_json::from_slice(&to_bytes(resp.into_body(), 1 << 20).await.unwrap()).unwrap();
    let perms = body["permissions"].as_array().unwrap();
    assert!(perms.iter().any(|p| p == "server.create"));
    assert!(perms.iter().any(|p| p == "rbac.manage"));

    let resp = app
        .oneshot(request_as(
            Method::PUT,
            "/api/v1/rbac/groups/grp-halcyon-mods",
            [10, 0, 0, 5],
            "grp-halcyon-admin",
            Some(json!({ "description": "Moderators", "permissions": ["server.view", "server.power"] })),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
}

#[tokio::test]
async fn large_file_upload_up_to_5_mib_is_not_rejected_with_413() {
    let app = app(forward_auth_config()).await;
    let payload = vec![b'a'; 3 * 1024 * 1024];
    let mut req = Request::builder()
        .method(Method::POST)
        .uri("/api/v1/servers/00000000-0000-0000-0000-000000000001/files/upload?path=mods/test.jar")
        .header("x-authentik-uid", "u-1")
        .header("x-authentik-username", "mallory")
        .header("x-authentik-groups", "grp-halcyon-admin")
        .header(header::CONTENT_TYPE, "application/octet-stream")
        .body(Body::from(payload))
        .unwrap();
    req.extensions_mut()
        .insert(ConnectInfo(SocketAddr::from(([10, 0, 0, 5], 4000))));
    let resp = app.oneshot(req).await.unwrap();
    assert_ne!(resp.status(), StatusCode::PAYLOAD_TOO_LARGE);
}

#[tokio::test]
async fn openapi_endpoint_is_public_and_complete() {
    let app = app(forward_auth_config()).await;
    let mut req = Request::get("/api/v1/openapi.json")
        .body(Body::empty())
        .unwrap();
    req.extensions_mut()
        .insert(ConnectInfo(SocketAddr::from(([192, 168, 1, 50], 4000))));
    let resp = app.oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let body: Value =
        serde_json::from_slice(&to_bytes(resp.into_body(), 1 << 20).await.unwrap()).unwrap();
    assert_eq!(body["openapi"], "3.1.0");
    for path in [
        "/api/v1/tokens",
        "/api/v1/templates/{id}",
        "/api/v1/servers/{id}/logs",
        "/api/v1/servers/{id}/console/command",
    ] {
        assert!(body["paths"].get(path).is_some(), "missing {path}");
    }
}

#[test]
fn token_validation_and_scoped_actor_checks() {
    use halcyon_core::Actor;
    use halcyon_server::routes::tokens::{CreateTokenBody, validate_token_request};
    use kronos_auth::{AuthMethod, Principal};
    use std::collections::{BTreeMap, HashSet};
    use uuid::Uuid;

    let mut p = Principal::new(
        "u-1",
        "alice",
        vec!["grp-halcyon-access".into()],
        AuthMethod::ForwardAuth,
        &BTreeMap::new(),
    );
    p.permissions.insert("server.view".into());
    p.permissions.insert("tokens.manage".into());

    // Valid scoped request
    let (name, scopes, exp) = validate_token_request(
        &p,
        CreateTokenBody {
            name: "  ci-bot ".into(),
            scopes: Some(vec!["server.view".into()]),
            expires_in_days: Some(30),
        },
    )
    .unwrap();
    assert_eq!(name, "ci-bot");
    assert_eq!(scopes, Some(vec!["server.view".to_string()]));
    assert!(exp.is_some());

    // Escalation rejected
    assert!(
        validate_token_request(
            &p,
            CreateTokenBody {
                name: "esc".into(),
                scopes: Some(vec!["admin.cluster".into()]),
                expires_in_days: None,
            },
        )
        .is_err()
    );

    // Unknown scope rejected
    assert!(
        validate_token_request(
            &p,
            CreateTokenBody {
                name: "unk".into(),
                scopes: Some(vec!["not.a.perm".into()]),
                expires_in_days: None,
            },
        )
        .is_err()
    );

    // Token cannot mint token
    let tok_principal = Principal::new(
        "u-1",
        "alice",
        vec![],
        AuthMethod::ApiToken,
        &BTreeMap::new(),
    );
    assert!(
        validate_token_request(
            &tok_principal,
            CreateTokenBody {
                name: "nested".into(),
                scopes: None,
                expires_in_days: None,
            },
        )
        .is_err()
    );

    // Scoped actor with only server.view is not admin
    let scoped_actor = Actor {
        user_id: Uuid::new_v4(),
        username: "alice".into(),
        email: None,
        group_ids: HashSet::new(),
        group_names: vec![],
        role_names: vec![],
        permissions: ["server.view".to_string()].into_iter().collect(),
        token_scopes: None,
    };
    assert!(!scoped_actor.is_admin());
}
