pub mod dev;
pub mod oidc;
pub mod outpost;
pub mod sync;

use std::net::SocketAddr;

use axum::extract::{ConnectInfo, FromRequestParts};
use axum::http::request::Parts;
use halcyon_core::Principal;

use crate::config::AuthMode;
use crate::error::ApiError;
use crate::state::AppState;

/// Extractor that resolves the authenticated `Principal` from:
/// 1. Authentik Proxy Outpost headers (only if peer IP is in `HALCYON_TRUSTED_PROXY_CIDRS`),
/// 2. Signed OIDC session cookie,
/// 3. Dev fallback user ONLY when `HALCYON_AUTH_MODE=dev`.
#[derive(Debug, Clone)]
pub struct AuthPrincipal(pub Principal);

impl FromRequestParts<AppState> for AuthPrincipal {
    type Rejection = ApiError;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &AppState,
    ) -> Result<Self, Self::Rejection> {
        let peer_ip = parts
            .extensions
            .get::<ConnectInfo<SocketAddr>>()
            .map(|ci| ci.0.ip());

        if state.config.auth_mode.allows_outpost()
            && let Some(identity) = outpost::extract_outpost_identity(
                &parts.headers,
                peer_ip,
                &state.config.trusted_proxy_cidrs,
                state.config.trusted_proxy_secret.as_deref(),
            )?
        {
            let principal = sync::jit_sync_principal(&state.db, identity).await?;
            return Ok(Self(principal));
        }

        if state.config.auth_mode.allows_oidc()
            && let Some(session) =
                oidc::extract_session_from_headers(&parts.headers, &state.config.session_secret)?
        {
            let principal = sync::load_principal_by_user_id(&state.db, session.user_id).await?;
            return Ok(Self(principal));
        }

        if state.config.auth_mode == AuthMode::Dev {
            let identity = dev::dev_identity();
            let principal = sync::jit_sync_principal(&state.db, identity).await?;
            return Ok(Self(principal));
        }

        Err(ApiError::Unauthorized(
            "authentication required via Authentik Outpost or OIDC".to_string(),
        ))
    }
}
