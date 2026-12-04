use std::collections::HashSet;

use halcyon_core::Principal;
use sqlx::{PgPool, Row};
use uuid::Uuid;

use crate::error::ApiError;

#[derive(Debug, Clone)]
pub struct ExternalIdentity {
    pub authentik_uid: String,
    pub username: String,
    pub email: Option<String>,
    pub display_name: Option<String>,
    pub groups: Vec<String>,
}

/// Upserts the Authentik user and synced groups into PostgreSQL and resolves
/// effective Halcyon permissions via `authentik_role_mappings`.
pub async fn jit_sync_principal(
    db: &PgPool,
    identity: ExternalIdentity,
) -> Result<Principal, ApiError> {
    let mut tx = db.begin().await?;

    let user_row = sqlx::query(
        r#"
        INSERT INTO users (authentik_uid, username, email, display_name, last_login_at)
        VALUES ($1, $2, $3, $4, NOW())
        ON CONFLICT (authentik_uid) DO UPDATE
        SET username = EXCLUDED.username,
            email = EXCLUDED.email,
            display_name = EXCLUDED.display_name,
            last_login_at = NOW()
        RETURNING id
        "#,
    )
    .bind(&identity.authentik_uid)
    .bind(&identity.username)
    .bind(&identity.email)
    .bind(&identity.display_name)
    .fetch_one(&mut *tx)
    .await?;

    let user_id: Uuid = user_row.get("id");

    let mut group_ids = HashSet::new();
    for gname in &identity.groups {
        let grow = sqlx::query(
            r#"
            INSERT INTO groups (authentik_group_name, display_name, synced_at)
            VALUES ($1, $1, NOW())
            ON CONFLICT (authentik_group_name) DO UPDATE
            SET synced_at = NOW()
            RETURNING id
            "#,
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

    load_principal_by_user_id(db, user_id).await
}

pub async fn load_principal_by_user_id(db: &PgPool, user_id: Uuid) -> Result<Principal, ApiError> {
    let urow = sqlx::query("SELECT id, username, email FROM users WHERE id = $1")
        .bind(user_id)
        .fetch_optional(db)
        .await?
        .ok_or_else(|| ApiError::Unauthorized("user session no longer exists".to_string()))?;

    let username: String = urow.get("username");
    let email: Option<String> = urow.get("email");

    let grows = sqlx::query(
        r#"
        SELECT g.id, g.authentik_group_name
        FROM groups g
        INNER JOIN user_groups ug ON ug.group_id = g.id
        WHERE ug.user_id = $1
        ORDER BY g.authentik_group_name
        "#,
    )
    .bind(user_id)
    .fetch_all(db)
    .await?;

    let mut group_ids = HashSet::new();
    let mut group_names = Vec::new();
    for r in grows {
        group_ids.insert(r.get::<Uuid, _>("id"));
        group_names.push(r.get::<String, _>("authentik_group_name"));
    }

    let rrows = sqlx::query(
        r#"
        SELECT DISTINCT r.name, r.permissions
        FROM roles r
        INNER JOIN authentik_role_mappings m ON m.role_id = r.id
        WHERE m.authentik_group_name = ANY($1)
        "#,
    )
    .bind(&group_names)
    .fetch_all(db)
    .await?;

    let mut role_names = Vec::new();
    let mut permissions = HashSet::new();
    for r in rrows {
        role_names.push(r.get::<String, _>("name"));
        let perms_val: serde_json::Value = r.get("permissions");
        if let Some(arr) = perms_val.as_array() {
            for item in arr {
                if let Some(p) = item.as_str() {
                    permissions.insert(p.to_string());
                }
            }
        }
    }

    Ok(Principal {
        user_id,
        username,
        email,
        group_ids,
        group_names,
        role_names,
        permissions,
    })
}
