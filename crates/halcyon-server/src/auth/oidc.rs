use aes_gcm::aead::{Aead, KeyInit};
use aes_gcm::{Aes256Gcm, Nonce};
use axum::http::{HeaderMap, header};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use chrono::Utc;
use hmac::{Hmac, Mac};
use rand::RngCore;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;
use uuid::Uuid;

use crate::error::ApiError;

type HmacSha256 = Hmac<Sha256>;

pub const SESSION_COOKIE_NAME: &str = "halcyon_session";
pub const OIDC_TX_COOKIE_NAME: &str = "halcyon_oidc_tx";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionPayload {
    pub user_id: Uuid,
    pub exp: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OidcTxPayload {
    pub state: String,
    pub nonce: String,
    pub pkce_verifier: String,
    pub exp: i64,
}

#[derive(Debug, Deserialize)]
pub struct OidcDiscovery {
    pub authorization_endpoint: String,
    pub token_endpoint: String,
    pub userinfo_endpoint: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct OidcTokenResponse {
    pub access_token: String,
}

#[derive(Debug, Deserialize)]
pub struct OidcUserInfo {
    pub sub: String,
    pub preferred_username: Option<String>,
    pub email: Option<String>,
    pub name: Option<String>,
    #[serde(default)]
    pub groups: Vec<String>,
}

pub fn generate_pkce_pair() -> (String, String) {
    let mut buf = [0u8; 32];
    rand::thread_rng().fill_bytes(&mut buf);
    let verifier = URL_SAFE_NO_PAD.encode(buf);
    let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));
    (verifier, challenge)
}

pub fn generate_random_state() -> String {
    let mut buf = [0u8; 24];
    rand::thread_rng().fill_bytes(&mut buf);
    URL_SAFE_NO_PAD.encode(buf)
}

pub fn seal_json<T: Serialize>(key: &[u8; 32], value: &T) -> Result<String, ApiError> {
    let cipher = Aes256Gcm::new_from_slice(key).map_err(|e| ApiError::Internal(e.to_string()))?;
    let mut nonce_bytes = [0u8; 12];
    rand::thread_rng().fill_bytes(&mut nonce_bytes);
    let nonce = Nonce::from(nonce_bytes);
    let plaintext = serde_json::to_vec(value).map_err(|e| ApiError::Internal(e.to_string()))?;
    let ciphertext = cipher
        .encrypt(&nonce, plaintext.as_ref())
        .map_err(|e| ApiError::Internal(e.to_string()))?;
    let mut combined = Vec::with_capacity(12 + ciphertext.len());
    combined.extend_from_slice(&nonce_bytes);
    combined.extend_from_slice(&ciphertext);
    Ok(URL_SAFE_NO_PAD.encode(combined))
}

pub fn open_json<T: DeserializeOwned>(key: &[u8; 32], token: &str) -> Option<T> {
    let raw = URL_SAFE_NO_PAD.decode(token).ok()?;
    if raw.len() <= 12 {
        return None;
    }
    let (nonce_bytes, ciphertext) = raw.split_at(12);
    let cipher = Aes256Gcm::new_from_slice(key).ok()?;
    let nonce_arr: [u8; 12] = nonce_bytes.try_into().ok()?;
    let nonce = Nonce::from(nonce_arr);
    let plaintext = cipher.decrypt(&nonce, ciphertext).ok()?;
    serde_json::from_slice(&plaintext).ok()
}

pub fn constant_time_eq(a: &str, b: &str) -> bool {
    a.len() == b.len() && bool::from(a.as_bytes().ct_eq(b.as_bytes()))
}

pub fn extract_cookie(headers: &HeaderMap, name: &str) -> Option<String> {
    let cookie_hdr = headers.get(header::COOKIE)?.to_str().ok()?;
    for pair in cookie_hdr.split(';') {
        if let Some((k, v)) = pair.trim().split_once('=')
            && k.trim() == name
        {
            return Some(v.trim().to_string());
        }
    }
    None
}

pub fn session_cookie_header(token: &str, ttl_secs: i64, secure: bool) -> String {
    let sec = if secure { "; Secure" } else { "" };
    format!(
        "{SESSION_COOKIE_NAME}={token}; Path=/; HttpOnly; SameSite=Lax; Max-Age={ttl_secs}{sec}"
    )
}

pub fn clear_cookie_header(name: &str, secure: bool) -> String {
    let sec = if secure { "; Secure" } else { "" };
    format!("{name}=; Path=/; HttpOnly; SameSite=Lax; Max-Age=0{sec}")
}

pub fn validate_logout_origin(headers: &HeaderMap) -> Result<(), ApiError> {
    let host = headers
        .get(header::HOST)
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default();
    if let Some(origin) = headers.get(header::ORIGIN).and_then(|v| v.to_str().ok()) {
        if host_matches_url(origin, host) {
            return Ok(());
        }
        return Err(ApiError::Forbidden(
            "cross-origin logout rejected".to_string(),
        ));
    }
    if let Some(referer) = headers.get(header::REFERER).and_then(|v| v.to_str().ok()) {
        if host_matches_url(referer, host) {
            return Ok(());
        }
        return Err(ApiError::Forbidden(
            "cross-origin logout rejected".to_string(),
        ));
    }
    Err(ApiError::Forbidden(
        "missing Origin or Referer header on logout".to_string(),
    ))
}

fn host_matches_url(raw_url: &str, expected_host: &str) -> bool {
    let Ok(parsed) = reqwest::Url::parse(raw_url) else {
        return false;
    };
    let Some(url_host) = parsed.host_str() else {
        return false;
    };
    let expected_host_only = expected_host
        .split(':')
        .next()
        .unwrap_or(expected_host)
        .trim_start_matches('[')
        .trim_end_matches(']');
    if let Some(port) = parsed.port() {
        format!("{url_host}:{port}").eq_ignore_ascii_case(expected_host)
            || url_host.eq_ignore_ascii_case(expected_host_only)
    } else {
        url_host.eq_ignore_ascii_case(expected_host_only)
    }
}

pub fn sign_session_cookie(
    user_id: Uuid,
    secret: &str,
    ttl_seconds: i64,
) -> Result<String, ApiError> {
    let payload = SessionPayload {
        user_id,
        exp: Utc::now().timestamp() + ttl_seconds,
    };
    let encoded = URL_SAFE_NO_PAD
        .encode(serde_json::to_vec(&payload).map_err(|e| ApiError::Internal(e.to_string()))?);
    let mut mac = HmacSha256::new_from_slice(secret.as_bytes())
        .map_err(|e| ApiError::Internal(e.to_string()))?;
    mac.update(encoded.as_bytes());
    let sig = URL_SAFE_NO_PAD.encode(mac.finalize().into_bytes());
    Ok(format!("{encoded}.{sig}"))
}

pub fn verify_session_cookie(
    token: &str,
    secret: &str,
) -> Result<Option<SessionPayload>, ApiError> {
    let Some((encoded, sig_b64)) = token.split_once('.') else {
        return Ok(None);
    };
    let Ok(sig_bytes) = URL_SAFE_NO_PAD.decode(sig_b64) else {
        return Ok(None);
    };
    let mut mac = HmacSha256::new_from_slice(secret.as_bytes())
        .map_err(|e| ApiError::Internal(e.to_string()))?;
    mac.update(encoded.as_bytes());
    if mac.verify_slice(&sig_bytes).is_err() {
        return Ok(None);
    }
    let Ok(json_bytes) = URL_SAFE_NO_PAD.decode(encoded) else {
        return Ok(None);
    };
    let Ok(payload) = serde_json::from_slice::<SessionPayload>(&json_bytes) else {
        return Ok(None);
    };
    if payload.exp < Utc::now().timestamp() {
        return Ok(None);
    }
    Ok(Some(payload))
}

pub fn extract_session_from_headers(
    headers: &HeaderMap,
    secret: &str,
) -> Result<Option<SessionPayload>, ApiError> {
    let Some(val) = extract_cookie(headers, SESSION_COOKIE_NAME) else {
        return Ok(None);
    };
    verify_session_cookie(&val, secret)
}
