use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use axum::body::{Body, to_bytes};
use axum::http::{Request, StatusCode, header};
use halcyon_runtime::{DriverRegistry, K8sPodDriver};
use serde_json::Value;
use sqlx::postgres::PgPoolOptions;
use tokio::sync::Mutex;
use tower::ServiceExt;

use halcyon_server::auth::oidc::{
    OidcTxPayload, open_json, seal_json, sign_session_cookie, verify_session_cookie,
};
use halcyon_server::config::{AuthMode, Config};
use halcyon_server::routes;
use halcyon_server::state::AppState;

fn test_config(auth_mode: AuthMode, session_secret: &str) -> Config {
    Config {
        database_url: "postgres://halcyon:halcyon@127.0.0.1:5432/halcyon".into(),
        bind_addr: "127.0.0.1:8080".parse().unwrap(),
        auth_mode,
        trusted_proxy_cidrs: vec!["10.0.0.0/8".parse().unwrap()],
        trusted_proxy_secret: Some("proxy-secret".into()),
        session_secret: session_secret.into(),
        cookie_secure: false,
        cors_origins: vec!["https://halcyon.example.com".into()],
        log_level: "info".into(),
        log_format: "pretty".into(),
        oidc_issuer: Some("https://auth.example.com/application/o/halcyon".into()),
        oidc_client_id: Some("halcyon".into()),
        oidc_client_secret: Some("client-secret".into()),
        oidc_redirect_url: Some("https://halcyon.example.com/api/v1/auth/oidc/callback".into()),
        k8s_namespace: "halcyon-games".into(),
        templates_dir: PathBuf::from("./templates"),
        default_storage_class: "longhorn".into(),
    }
}

fn lazy_router(auth_mode: AuthMode) -> axum::Router {
    let cfg = test_config(auth_mode, "strong-production-secret-key-32-chars!");
    let db = PgPoolOptions::new()
        .connect_lazy("postgres://halcyon:halcyon@127.0.0.1:5432/halcyon")
        .unwrap();
    let mut registry = DriverRegistry::new();
    registry.register(Arc::new(K8sPodDriver::new("halcyon-games".into())));
    let state = AppState {
        db,
        cookie_key: cfg.cookie_key(),
        config: cfg,
        drivers: Arc::new(registry),
        http: reqwest::Client::new(),
        prom_handle: None,
        rate_limits: Arc::new(Mutex::new(HashMap::new())),
    };
    routes::build_router(state)
}

#[test]
fn non_dev_config_rejects_default_or_short_secret() {
    let default_cfg = test_config(
        AuthMode::Outpost,
        "halcyon-change-me-in-production-32-bytes-minimum",
    );
    assert!(default_cfg.validate().is_err());

    let short_cfg = test_config(AuthMode::Outpost, "too-short");
    assert!(short_cfg.validate().is_err());

    let dev_cfg = test_config(
        AuthMode::Dev,
        "halcyon-change-me-in-production-32-bytes-minimum",
    );
    assert!(dev_cfg.validate().is_ok());

    let valid_cfg = test_config(AuthMode::Outpost, "a-very-long-and-random-secret-key");
    assert!(valid_cfg.validate().is_ok());
}

#[test]
fn aead_oidc_tx_and_hmac_session_roundtrip() {
    let key = test_config(AuthMode::Oidc, "0123456789abcdef0123456789abcdef").cookie_key();
    let payload = OidcTxPayload {
        state: "state-1".into(),
        nonce: "nonce-1".into(),
        pkce_verifier: "verifier-1".into(),
        exp: chrono::Utc::now().timestamp() + 300,
    };
    let sealed = seal_json(&key, &payload).unwrap();
    let opened: OidcTxPayload = open_json(&key, &sealed).unwrap();
    assert_eq!(opened.state, "state-1");
    assert_eq!(opened.pkce_verifier, "verifier-1");

    let uid = uuid::Uuid::new_v4();
    let cookie = sign_session_cookie(uid, "0123456789abcdef0123456789abcdef", 3600).unwrap();
    let verified = verify_session_cookie(&cookie, "0123456789abcdef0123456789abcdef")
        .unwrap()
        .unwrap();
    assert_eq!(verified.user_id, uid);
}

#[tokio::test]
async fn unauthenticated_routes_return_flat_error_and_security_headers() {
    let app = lazy_router(AuthMode::Outpost);

    let health = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/healthz")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(health.status(), StatusCode::OK);
    assert_eq!(
        health
            .headers()
            .get(header::X_CONTENT_TYPE_OPTIONS)
            .unwrap(),
        "nosniff"
    );
    assert_eq!(
        health.headers().get(header::X_FRAME_OPTIONS).unwrap(),
        "DENY"
    );

    let unauth = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/servers")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(unauth.status(), StatusCode::UNAUTHORIZED);
    let body: Value =
        serde_json::from_slice(&to_bytes(unauth.into_body(), 1024 * 16).await.unwrap()).unwrap();
    assert_eq!(body["error"], "unauthorized");
    assert!(body["message"].is_string());

    // Logout without Origin/Referer must be rejected as cross-origin CSRF
    let csrf_logout = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/v1/auth/logout")
                .header(header::HOST, "halcyon.example.com")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(csrf_logout.status(), StatusCode::FORBIDDEN);

    let ok_logout = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/v1/auth/logout")
                .header(header::HOST, "halcyon.example.com")
                .header(header::ORIGIN, "https://halcyon.example.com")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(ok_logout.status(), StatusCode::OK);
}
