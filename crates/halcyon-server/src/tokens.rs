//! Personal API tokens (`Authorization: Bearer kt_…`), stored in PostgreSQL and verified by `kronos-auth`.

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use kronos_auth::{ApiTokenIdentity, ApiTokenVerifier, hash_api_token};
use serde::{Deserialize, Serialize};
use sqlx::{PgPool, Row};
use uuid::Uuid;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ApiTokenRecord {
    pub id: Uuid,
    pub subject: String,
    pub username: String,
    pub display_name: Option<String>,
    pub groups: Vec<String>,
    pub name: String,
    pub token_prefix: String,
    #[serde(default)]
    pub scopes: Option<Vec<String>>,
    #[serde(default)]
    pub expires_at: Option<DateTime<Utc>>,
    pub last_used_at: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
}

pub fn token_from_row(r: &sqlx::postgres::PgRow) -> Result<ApiTokenRecord, sqlx::Error> {
    Ok(ApiTokenRecord {
        id: r.try_get("id")?,
        subject: r.try_get("subject")?,
        username: r.try_get("username")?,
        display_name: r.try_get("display_name")?,
        groups: r.try_get("groups")?,
        name: r.try_get("name")?,
        token_prefix: r.try_get("token_prefix")?,
        scopes: r.try_get("scopes")?,
        expires_at: r.try_get("expires_at")?,
        last_used_at: r.try_get("last_used_at")?,
        created_at: r.try_get("created_at")?,
    })
}

#[derive(Clone)]
pub struct PostgresTokenVerifier {
    db: PgPool,
}

impl PostgresTokenVerifier {
    #[must_use]
    pub fn new(db: PgPool) -> Self {
        Self { db }
    }
}

#[async_trait]
impl ApiTokenVerifier for PostgresTokenVerifier {
    async fn verify(&self, token: &str) -> anyhow::Result<Option<ApiTokenIdentity>> {
        let hash = hash_api_token(token);
        let row = sqlx::query(
            "UPDATE api_tokens SET last_used_at = NOW()
             WHERE token_hash = $1 AND (expires_at IS NULL OR expires_at > NOW())
             RETURNING id, subject, username, display_name, groups, name, token_prefix, scopes, expires_at, last_used_at, created_at",
        )
        .bind(hash)
        .fetch_optional(&self.db)
        .await?;

        let Some(r) = row else {
            return Ok(None);
        };
        let rec = token_from_row(&r)?;
        Ok(Some(ApiTokenIdentity {
            subject: rec.subject,
            username: rec.username,
            display_name: rec.display_name,
            groups: rec.groups,
            scopes: rec.scopes,
        }))
    }
}
