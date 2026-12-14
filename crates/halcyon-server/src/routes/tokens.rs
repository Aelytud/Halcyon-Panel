//! Personal API tokens (`Authorization: Bearer kt_…`).

use std::collections::BTreeSet;

use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use chrono::{Duration, Utc};
use halcyon_core::catalog;
use kronos_auth::{AuthMethod, Principal, generate_api_token};
use kronos_http::ApiError;
use serde::Deserialize;
use serde_json::{Value, json};
use uuid::Uuid;

use crate::actor::CurrentUser;
use crate::audit::record_audit;
use crate::error::AppError;
use crate::state::AppState;
use crate::tokens::{ApiTokenRecord, token_from_row};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateTokenBody {
    pub name: String,
    #[serde(default)]
    pub scopes: Option<Vec<String>>,
    #[serde(default)]
    pub expires_in_days: Option<i64>,
}

pub async fn list_tokens(
    CurrentUser(actor): CurrentUser,
    principal: Principal,
    State(state): State<AppState>,
) -> Result<Json<Value>, AppError> {
    if !actor.has_global_permission("tokens.manage") {
        return Err(AppError::Forbidden(
            "missing permission tokens.manage".to_string(),
        ));
    }
    let rows = sqlx::query(
        "SELECT id, subject, username, display_name, groups, name, token_prefix, scopes, expires_at, last_used_at, created_at
         FROM api_tokens WHERE subject = $1 ORDER BY created_at DESC",
    )
    .bind(&principal.subject)
    .fetch_all(&state.db)
    .await?;

    let tokens: Vec<ApiTokenRecord> = rows
        .iter()
        .map(token_from_row)
        .collect::<Result<Vec<_>, _>>()?;
    Ok(Json(json!({ "tokens": tokens })))
}

/// A checked token request: `(clean_name, scopes, expires_at)`.
pub type ValidTokenRequest = (String, Option<Vec<String>>, Option<chrono::DateTime<Utc>>);

/// Validates requested token parameters and resolves `(clean_name, scopes, expires_at)`.
pub fn validate_token_request(
    principal: &Principal,
    body: CreateTokenBody,
) -> Result<ValidTokenRequest, AppError> {
    if principal.method == AuthMethod::ApiToken {
        return Err(AppError::Forbidden(
            "API tokens cannot create tokens".to_string(),
        ));
    }
    let name = body.name.trim().to_string();
    if name.is_empty() || name.len() > 64 {
        return Err(ApiError::validation("name must be 1 to 64 characters")
            .field("name", "invalid")
            .into());
    }

    let expires_at = match body.expires_in_days {
        Some(days) => {
            if !(1..=3650).contains(&days) {
                return Err(
                    ApiError::validation("expiresInDays must be between 1 and 3650")
                        .field("expiresInDays", "out of range")
                        .into(),
                );
            }
            Some(Utc::now() + Duration::days(days))
        }
        None => None,
    };

    let scopes = match body.scopes {
        Some(raw) => {
            let cat = catalog();
            let mut clean = BTreeSet::new();
            for item in raw {
                let key = item.trim();
                if key.is_empty() {
                    continue;
                }
                if !cat.is_valid(key) {
                    return Err(
                        ApiError::validation(format!("unknown permission scope '{key}'"))
                            .field("scopes", "unknown permission")
                            .into(),
                    );
                }
                if !principal.is_admin() && !principal.has_permission(key) {
                    return Err(AppError::Forbidden(format!(
                        "cannot delegate permission '{key}' that you do not hold"
                    )));
                }
                clean.insert(key.to_string());
            }
            if clean.is_empty() {
                return Err(
                    ApiError::validation("scopes must contain at least one permission")
                        .field("scopes", "empty")
                        .into(),
                );
            }
            Some(clean.into_iter().collect::<Vec<_>>())
        }
        None => None,
    };

    Ok((name, scopes, expires_at))
}

pub async fn create_token(
    CurrentUser(actor): CurrentUser,
    principal: Principal,
    State(state): State<AppState>,
    Json(body): Json<CreateTokenBody>,
) -> Result<(StatusCode, Json<Value>), AppError> {
    if !actor.has_global_permission("tokens.manage") {
        return Err(AppError::Forbidden(
            "missing permission tokens.manage".to_string(),
        ));
    }
    let (name, scopes, expires_at) = validate_token_request(&principal, body)?;

    let (token, hash) = generate_api_token();
    let id = Uuid::new_v4();
    let token_prefix: String = token.chars().take(10).collect();
    let created_at = Utc::now();

    sqlx::query(
        "INSERT INTO api_tokens
           (id, subject, username, display_name, groups, name, token_prefix, token_hash, scopes, expires_at, created_at)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11)",
    )
    .bind(id)
    .bind(&principal.subject)
    .bind(&principal.username)
    .bind(&principal.display_name)
    .bind(&principal.groups)
    .bind(&name)
    .bind(&token_prefix)
    .bind(&hash)
    .bind(&scopes)
    .bind(expires_at)
    .bind(created_at)
    .execute(&state.db)
    .await?;

    let record = ApiTokenRecord {
        id,
        subject: principal.subject.clone(),
        username: principal.username.clone(),
        display_name: principal.display_name.clone(),
        groups: principal.groups.clone(),
        name,
        token_prefix,
        scopes,
        expires_at,
        last_used_at: None,
        created_at,
    };

    record_audit(
        &state.db,
        Some(actor.user_id),
        "token.create",
        "api_token",
        Some(&id.to_string()),
        json!({ "name": record.name, "scoped": record.scopes.is_some() }),
    )
    .await;

    Ok((
        StatusCode::CREATED,
        Json(json!({ "token": token, "record": record })),
    ))
}

pub async fn delete_token(
    CurrentUser(actor): CurrentUser,
    principal: Principal,
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
) -> Result<StatusCode, AppError> {
    if !actor.has_global_permission("tokens.manage") {
        return Err(AppError::Forbidden(
            "missing permission tokens.manage".to_string(),
        ));
    }
    let res = sqlx::query("DELETE FROM api_tokens WHERE id = $1 AND subject = $2")
        .bind(id)
        .bind(&principal.subject)
        .execute(&state.db)
        .await?;
    if res.rows_affected() == 0 {
        return Err(AppError::NotFound("token not found".to_string()));
    }

    record_audit(
        &state.db,
        Some(actor.user_id),
        "token.revoke",
        "api_token",
        Some(&id.to_string()),
        json!({}),
    )
    .await;

    Ok(StatusCode::NO_CONTENT)
}
