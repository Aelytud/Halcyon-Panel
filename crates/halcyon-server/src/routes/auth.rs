use std::collections::HashMap;

use axum::Json;
use axum::extract::{Query, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Redirect, Response};
use chrono::Utc;
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::auth::AuthPrincipal;
use crate::auth::oidc::{
    OIDC_TX_COOKIE_NAME, OidcDiscovery, OidcTokenResponse, OidcTxPayload, OidcUserInfo,
    SESSION_COOKIE_NAME, clear_cookie_header, constant_time_eq, extract_cookie, generate_pkce_pair,
    generate_random_state, open_json, seal_json, session_cookie_header, sign_session_cookie,
    validate_logout_origin,
};
use crate::auth::sync::{ExternalIdentity, jit_sync_principal};
use crate::error::ApiError;
use crate::state::AppState;

#[derive(Serialize)]
pub struct AuthMeResponse {
    pub user_id: uuid::Uuid,
    pub username: String,
    pub email: Option<String>,
    pub group_ids: Vec<uuid::Uuid>,
    pub group_names: Vec<String>,
    pub role_names: Vec<String>,
    pub permissions: Vec<String>,
    pub is_admin: bool,
}

pub async fn auth_config(State(state): State<AppState>) -> Json<serde_json::Value> {
    Json(json!({
        "auth_mode": state.config.auth_mode,
        "oidc_enabled": state.config.auth_mode.allows_oidc() && state.config.oidc_issuer.is_some(),
        "outpost_enabled": state.config.auth_mode.allows_outpost(),
    }))
}

pub async fn me(AuthPrincipal(principal): AuthPrincipal) -> Json<AuthMeResponse> {
    let mut permissions: Vec<String> = principal.permissions.iter().cloned().collect();
    permissions.sort();
    let mut group_ids: Vec<uuid::Uuid> = principal.group_ids.iter().copied().collect();
    group_ids.sort();
    let is_admin = principal.is_admin();

    Json(AuthMeResponse {
        user_id: principal.user_id,
        username: principal.username,
        email: principal.email,
        group_ids,
        group_names: principal.group_names,
        role_names: principal.role_names,
        permissions,
        is_admin,
    })
}

async fn fetch_discovery(state: &AppState) -> Result<OidcDiscovery, ApiError> {
    let issuer =
        state.config.oidc_issuer.as_deref().ok_or_else(|| {
            ApiError::BadRequest("HALCYON_OIDC_ISSUER is not configured".to_string())
        })?;
    let well_known = format!(
        "{}/.well-known/openid-configuration",
        issuer.trim_end_matches('/')
    );
    let disc = state
        .http
        .get(&well_known)
        .send()
        .await
        .map_err(|e| ApiError::Internal(format!("OIDC discovery failed: {e}")))?
        .error_for_status()
        .map_err(|e| ApiError::Internal(format!("OIDC discovery HTTP error: {e}")))?
        .json::<OidcDiscovery>()
        .await
        .map_err(|e| ApiError::Internal(format!("OIDC discovery parse error: {e}")))?;
    Ok(disc)
}

pub async fn oidc_login(State(state): State<AppState>) -> Result<impl IntoResponse, ApiError> {
    if !state.config.auth_mode.allows_oidc() {
        return Err(ApiError::BadRequest("OIDC login is disabled".to_string()));
    }
    let client_id = state.config.oidc_client_id.as_deref().ok_or_else(|| {
        ApiError::BadRequest("HALCYON_OIDC_CLIENT_ID is not configured".to_string())
    })?;
    let redirect_uri = state.config.oidc_redirect_url.as_deref().ok_or_else(|| {
        ApiError::BadRequest("HALCYON_OIDC_REDIRECT_URL is not configured".to_string())
    })?;

    let disc = fetch_discovery(&state).await?;
    let (verifier, challenge) = generate_pkce_pair();
    let csrf_state = generate_random_state();
    let nonce = generate_random_state();

    let tx_payload = OidcTxPayload {
        state: csrf_state.clone(),
        nonce: nonce.clone(),
        pkce_verifier: verifier,
        exp: (Utc::now() + chrono::Duration::minutes(10)).timestamp(),
    };
    let sealed = seal_json(&state.cookie_key, &tx_payload)?;

    let mut auth_url = reqwest::Url::parse(&disc.authorization_endpoint)
        .map_err(|e| ApiError::Internal(format!("invalid authorization_endpoint: {e}")))?;
    auth_url
        .query_pairs_mut()
        .append_pair("response_type", "code")
        .append_pair("client_id", client_id)
        .append_pair("redirect_uri", redirect_uri)
        .append_pair("scope", "openid profile email groups")
        .append_pair("state", &csrf_state)
        .append_pair("nonce", &nonce)
        .append_pair("code_challenge", &challenge)
        .append_pair("code_challenge_method", "S256");

    let sec = if state.config.cookie_secure {
        "; Secure"
    } else {
        ""
    };
    let cookie =
        format!("{OIDC_TX_COOKIE_NAME}={sealed}; Path=/; HttpOnly; SameSite=Lax; Max-Age=600{sec}");
    let mut headers = HeaderMap::new();
    if let Ok(val) = HeaderValue::from_str(&cookie) {
        headers.insert(header::SET_COOKIE, val);
    }

    Ok((headers, Redirect::temporary(auth_url.as_str())))
}

#[derive(Deserialize)]
pub struct OidcCallbackQuery {
    pub code: String,
    pub state: String,
}

pub async fn oidc_callback(
    State(state): State<AppState>,
    req_headers: HeaderMap,
    Query(query): Query<OidcCallbackQuery>,
) -> Result<Response, ApiError> {
    if !state.config.auth_mode.allows_oidc() {
        return Err(ApiError::BadRequest("OIDC login is disabled".to_string()));
    }

    let sealed_tx = extract_cookie(&req_headers, OIDC_TX_COOKIE_NAME)
        .ok_or_else(|| ApiError::Unauthorized("missing OIDC state cookie".to_string()))?;
    let tx: OidcTxPayload = open_json(&state.cookie_key, &sealed_tx)
        .ok_or_else(|| ApiError::Unauthorized("invalid OIDC state cookie".to_string()))?;

    if Utc::now().timestamp() > tx.exp {
        return Err(ApiError::Unauthorized(
            "OIDC login state expired".to_string(),
        ));
    }
    if !constant_time_eq(&tx.state, &query.state) {
        return Err(ApiError::Unauthorized("OIDC state mismatch".to_string()));
    }

    let client_id = state
        .config
        .oidc_client_id
        .as_deref()
        .ok_or_else(|| ApiError::Internal("missing HALCYON_OIDC_CLIENT_ID".to_string()))?;
    let client_secret = state
        .config
        .oidc_client_secret
        .as_deref()
        .unwrap_or_default();
    let redirect_uri = state
        .config
        .oidc_redirect_url
        .as_deref()
        .ok_or_else(|| ApiError::Internal("missing HALCYON_OIDC_REDIRECT_URL".to_string()))?;

    let disc = fetch_discovery(&state).await?;

    let mut form = HashMap::new();
    form.insert("grant_type", "authorization_code");
    form.insert("code", &query.code);
    form.insert("redirect_uri", redirect_uri);
    form.insert("client_id", client_id);
    if !client_secret.is_empty() {
        form.insert("client_secret", client_secret);
    }
    form.insert("code_verifier", &tx.pkce_verifier);

    let token_res = state
        .http
        .post(&disc.token_endpoint)
        .form(&form)
        .send()
        .await
        .map_err(|e| ApiError::Internal(format!("OIDC token exchange failed: {e}")))?
        .error_for_status()
        .map_err(|e| ApiError::Unauthorized(format!("OIDC token error: {e}")))?
        .json::<OidcTokenResponse>()
        .await
        .map_err(|e| ApiError::Internal(format!("OIDC token parse failed: {e}")))?;

    let userinfo_ep = disc.userinfo_endpoint.ok_or_else(|| {
        ApiError::Internal("OIDC discovery missing userinfo_endpoint".to_string())
    })?;

    let userinfo = state
        .http
        .get(&userinfo_ep)
        .bearer_auth(&token_res.access_token)
        .send()
        .await
        .map_err(|e| ApiError::Internal(format!("OIDC userinfo request failed: {e}")))?
        .error_for_status()
        .map_err(|e| ApiError::Unauthorized(format!("OIDC userinfo error: {e}")))?
        .json::<OidcUserInfo>()
        .await
        .map_err(|e| ApiError::Internal(format!("OIDC userinfo parse failed: {e}")))?;

    let username = userinfo
        .preferred_username
        .clone()
        .or_else(|| userinfo.email.clone())
        .unwrap_or_else(|| userinfo.sub.clone());

    let principal = jit_sync_principal(
        &state.db,
        ExternalIdentity {
            authentik_uid: userinfo.sub,
            username,
            email: userinfo.email,
            display_name: userinfo.name,
            groups: userinfo.groups,
        },
    )
    .await?;

    let cookie_val = sign_session_cookie(
        principal.user_id,
        &state.config.session_secret,
        60 * 60 * 24 * 7,
    )?;
    let mut headers = HeaderMap::new();
    let session_cookie =
        session_cookie_header(&cookie_val, 60 * 60 * 24 * 7, state.config.cookie_secure);
    headers.append(
        header::SET_COOKIE,
        session_cookie
            .parse()
            .map_err(|_| ApiError::Internal("invalid session cookie".to_string()))?,
    );
    let clear_tx = clear_cookie_header(OIDC_TX_COOKIE_NAME, state.config.cookie_secure);
    if let Ok(val) = HeaderValue::from_str(&clear_tx) {
        headers.append(header::SET_COOKIE, val);
    }
    headers.insert(header::LOCATION, HeaderValue::from_static("/"));
    Ok((StatusCode::FOUND, headers).into_response())
}

pub async fn logout(
    State(state): State<AppState>,
    req_headers: HeaderMap,
) -> Result<Response, ApiError> {
    validate_logout_origin(&req_headers)?;
    let mut headers = HeaderMap::new();
    let cookie = clear_cookie_header(SESSION_COOKIE_NAME, state.config.cookie_secure);
    headers.insert(
        header::SET_COOKIE,
        cookie
            .parse()
            .map_err(|_| ApiError::Internal("invalid cookie header".to_string()))?,
    );
    Ok((StatusCode::OK, headers, Json(json!({ "ok": true }))).into_response())
}
