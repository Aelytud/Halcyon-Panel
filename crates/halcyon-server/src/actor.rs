//! The signed-in user as Halcyon sees it.
//!
//! `kronos-auth` authenticates the request (OIDC session, Authentik outpost headers, local
//! account, API token or dev) and provides a [`kronos_auth::Principal`]. [`CurrentUser`] maps it
//! to Halcyon's database RBAC: the user and their groups are synced just in time (keyed by the
//! stable `subject`, i.e. the Authentik uid) and the effective permissions come from
//! `authentik_role_mappings`. Results are cached briefly; RBAC changes clear the cache.

use std::collections::{BTreeSet, HashSet};
use std::sync::Arc;
use std::time::{Duration, Instant};

use axum::extract::FromRequestParts;
use axum::http::request::Parts;
use dashmap::DashMap;
use halcyon_core::Actor;
use kronos_auth::{AuthMethod, Principal};
use sqlx::{PgPool, Row};
use uuid::Uuid;

use crate::error::{AppError, is_pg_error_code};
use crate::state::AppState;

const CACHE_TTL: Duration = Duration::from_secs(60);

/// Extractor for the authenticated Halcyon user (401 when anonymous).
#[derive(Debug, Clone)]
pub struct CurrentUser(pub Actor);

impl FromRequestParts<AppState> for CurrentUser {
    type Rejection = AppError;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &AppState,
    ) -> Result<Self, Self::Rejection> {
        let principal = Principal::from_request_parts(parts, state).await?;
        let actor = state.actors.resolve(&state.db, &principal).await?;
        Ok(Self(actor))
    }
}

/// Short-lived cache `subject → Actor`, so a request does not write to the database every time.
#[derive(Debug, Clone, Default)]
pub struct ActorCache {
    entries: Arc<DashMap<String, CachedActor>>,
}

#[derive(Debug, Clone)]
struct CachedActor {
    at: Instant,
    fingerprint: String,
    actor: Actor,
}

impl ActorCache {
    pub async fn resolve(&self, db: &PgPool, principal: &Principal) -> Result<Actor, AppError> {
        let fingerprint = fingerprint(principal);
        if let Some(hit) = self.entries.get(&principal.subject)
            && hit.fingerprint == fingerprint
            && hit.at.elapsed() < CACHE_TTL
        {
            return Ok(hit.actor.clone());
        }
        let resolved_perms = principal.permissions.clone();
        let actor = if principal.method == AuthMethod::ApiToken {
            if let Some(existing_id) = find_user_id_by_subject(db, &principal.subject).await? {
                load_principal_by_user_id(db, existing_id, resolved_perms, Some(principal)).await?
            } else {
                Actor {
                    token_scopes: principal.token_scopes.clone(),
                    ..jit_sync_principal(db, ExternalIdentity::from(principal), resolved_perms)
                        .await?
                }
            }
        } else {
            jit_sync_principal(db, ExternalIdentity::from(principal), resolved_perms).await?
        };
        if self.entries.len() > 4096 {
            self.entries.retain(|_, e| e.at.elapsed() < CACHE_TTL);
        }
        self.entries.insert(
            principal.subject.clone(),
            CachedActor {
                at: Instant::now(),
                fingerprint,
                actor: actor.clone(),
            },
        );
        Ok(actor)
    }

    /// Drops all cached permissions (call after RBAC changes).
    pub fn clear(&self) {
        self.entries.clear();
    }
}

fn fingerprint(p: &Principal) -> String {
    let perms: Vec<&str> = p.permissions.iter().map(String::as_str).collect();
    format!(
        "{:?}\u{1f}{:?}\u{1f}{}\u{1f}{}\u{1f}{}\u{1f}{}\u{1f}{}",
        p.method,
        p.token_scopes,
        p.username,
        p.email.as_deref().unwrap_or_default(),
        p.display_name.as_deref().unwrap_or_default(),
        p.groups.join("\u{1f}"),
        perms.join(","),
    )
}

async fn find_user_id_by_subject(
    db: &PgPool,
    authentik_uid: &str,
) -> Result<Option<Uuid>, AppError> {
    let row = sqlx::query("SELECT id FROM users WHERE authentik_uid = $1")
        .bind(authentik_uid)
        .fetch_optional(db)
        .await?;
    Ok(row.map(|r| r.get("id")))
}

impl From<&Principal> for ExternalIdentity {
    fn from(p: &Principal) -> Self {
        Self {
            authentik_uid: p.subject.clone(),
            username: p.username.clone(),
            email: p.email.clone(),
            display_name: p.display_name.clone(),
            groups: p.groups.clone(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct ExternalIdentity {
    pub authentik_uid: String,
    pub username: String,
    pub email: Option<String>,
    pub display_name: Option<String>,
    pub groups: Vec<String>,
}

/// Upserts the Authentik user and synced groups into PostgreSQL and attaches the
/// effective permissions resolved by `kronos-rbac`.
pub async fn jit_sync_principal(
    db: &PgPool,
    identity: ExternalIdentity,
    permissions: BTreeSet<String>,
) -> Result<Actor, AppError> {
    let user_id = match upsert_user_and_groups(db, &identity, &identity.username).await {
        Ok(id) => id,
        Err(AppError::Database(ref err)) if is_pg_error_code(err, "23505") => {
            let disambiguated = format!(
                "{}-{}",
                identity.username,
                short_uid_suffix(&identity.authentik_uid)
            );
            upsert_user_and_groups(db, &identity, &disambiguated).await?
        }
        Err(err) => return Err(err),
    };

    load_principal_by_user_id(db, user_id, permissions, None).await
}

async fn upsert_user_and_groups(
    db: &PgPool,
    identity: &ExternalIdentity,
    username: &str,
) -> Result<Uuid, AppError> {
    let mut tx = db.begin().await?;

    let user_row = sqlx::query(
        r"
        INSERT INTO users (authentik_uid, username, email, display_name, last_login_at)
        VALUES ($1, $2, $3, $4, NOW())
        ON CONFLICT (authentik_uid) DO UPDATE
        SET username = EXCLUDED.username,
            email = EXCLUDED.email,
            display_name = EXCLUDED.display_name,
            last_login_at = NOW()
        RETURNING id
        ",
    )
    .bind(&identity.authentik_uid)
    .bind(username)
    .bind(&identity.email)
    .bind(&identity.display_name)
    .fetch_one(&mut *tx)
    .await?;

    let user_id: Uuid = user_row.get("id");

    let mut group_ids = HashSet::new();
    for gname in &identity.groups {
        let grow = sqlx::query(
            r"
            INSERT INTO groups (authentik_group_name, display_name, synced_at)
            VALUES ($1, $1, NOW())
            ON CONFLICT (authentik_group_name) DO UPDATE
            SET synced_at = NOW()
            RETURNING id
            ",
        )
        .bind(gname)
        .fetch_one(&mut *tx)
        .await?;
        let gid: Uuid = grow.get("id");
        group_ids.insert(gid);
    }

    // Replace user_groups membership to match Authentik's current group list.
    sqlx::query("DELETE FROM user_groups WHERE user_id = $1")
        .bind(user_id)
        .execute(&mut *tx)
        .await?;

    for gid in &group_ids {
        sqlx::query(
            "INSERT INTO user_groups (user_id, group_id) VALUES ($1, $2) ON CONFLICT DO NOTHING",
        )
        .bind(user_id)
        .bind(gid)
        .execute(&mut *tx)
        .await?;
    }

    tx.commit().await?;
    Ok(user_id)
}

fn short_uid_suffix(uid: &str) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in uid.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    format!("{:06x}", hash & 0x00ff_ffff)
}

pub async fn load_principal_by_user_id(
    db: &PgPool,
    user_id: Uuid,
    permissions: BTreeSet<String>,
    token: Option<&Principal>,
) -> Result<Actor, AppError> {
    let urow = sqlx::query("SELECT id, username, email FROM users WHERE id = $1")
        .bind(user_id)
        .fetch_optional(db)
        .await?
        .ok_or_else(|| AppError::Unauthorized("user session no longer exists".to_string()))?;

    let username: String = urow.get("username");
    let email: Option<String> = urow.get("email");

    let grows = sqlx::query(
        r"
        SELECT g.id, g.authentik_group_name
        FROM groups g
        INNER JOIN user_groups ug ON ug.group_id = g.id
        WHERE ug.user_id = $1
        ORDER BY g.authentik_group_name
        ",
    )
    .bind(user_id)
    .fetch_all(db)
    .await?;

    let mut group_ids = HashSet::new();
    let mut group_names = Vec::new();
    for r in grows {
        let name: String = r.get("authentik_group_name");
        // The groups in the database are from the last sign-in; a token may know that one is gone.
        if token.is_none_or(|t| t.groups.contains(&name)) {
            group_ids.insert(r.get::<Uuid, _>("id"));
            group_names.push(name);
        }
    }

    let role_names = if permissions.contains("admin.cluster")
        || permissions.contains("admin.rbac")
        || permissions.contains("rbac.manage")
    {
        vec!["admin".to_string()]
    } else if !permissions.is_empty() {
        vec!["access".to_string()]
    } else {
        Vec::new()
    };

    Ok(Actor {
        user_id,
        username,
        email,
        group_ids,
        group_names,
        role_names,
        permissions: permissions.into_iter().collect(),
        token_scopes: token.and_then(|t| t.token_scopes.clone()),
    })
}
