use std::collections::BTreeSet;

use anyhow::Result;
use async_trait::async_trait;
use chrono::{DateTime, Utc};
use kronos_rbac::{PermissionGroup, RbacStore};
use sqlx::{PgPool, Row};

/// PostgreSQL-backed [`RbacStore`] storing group permission sets in `permission_groups`.
pub struct PostgresRbacStore {
    db: PgPool,
}

impl PostgresRbacStore {
    pub fn new(db: PgPool) -> Self {
        Self { db }
    }
}

#[async_trait]
impl RbacStore for PostgresRbacStore {
    async fn list_groups(&self) -> Result<Vec<PermissionGroup>> {
        let rows = sqlx::query(
            "SELECT name, description, permissions, builtin, auto_discovered, updated_at
             FROM permission_groups
             ORDER BY builtin DESC, name ASC",
        )
        .fetch_all(&self.db)
        .await?;
        Ok(rows.iter().map(row_to_group).collect())
    }

    async fn get_group(&self, name: &str) -> Result<Option<PermissionGroup>> {
        let row = sqlx::query(
            "SELECT name, description, permissions, builtin, auto_discovered, updated_at
             FROM permission_groups
             WHERE name = $1",
        )
        .bind(name)
        .fetch_optional(&self.db)
        .await?;
        Ok(row.as_ref().map(row_to_group))
    }

    async fn upsert_group(&self, group: &PermissionGroup) -> Result<PermissionGroup> {
        let perms: Vec<String> = group.permissions.iter().cloned().collect();
        let desc = group.description.as_deref().unwrap_or("");
        let row = sqlx::query(
            "INSERT INTO permission_groups (name, description, permissions, builtin, auto_discovered, updated_at)
             VALUES ($1, $2, $3, $4, $5, $6)
             ON CONFLICT (name) DO UPDATE SET
               description = EXCLUDED.description,
               permissions = EXCLUDED.permissions,
               builtin = EXCLUDED.builtin,
               auto_discovered = EXCLUDED.auto_discovered,
               updated_at = EXCLUDED.updated_at
             RETURNING name, description, permissions, builtin, auto_discovered, updated_at",
        )
        .bind(&group.name)
        .bind(desc)
        .bind(&perms)
        .bind(group.builtin)
        .bind(group.auto_discovered)
        .bind(group.updated_at)
        .fetch_one(&self.db)
        .await?;
        Ok(row_to_group(&row))
    }

    async fn delete_group(&self, name: &str) -> Result<bool> {
        let res = sqlx::query("DELETE FROM permission_groups WHERE name = $1")
            .bind(name)
            .execute(&self.db)
            .await?;
        Ok(res.rows_affected() > 0)
    }
}

fn row_to_group(row: &sqlx::postgres::PgRow) -> PermissionGroup {
    let description: String = row.get("description");
    let permissions: Vec<String> = row.get("permissions");
    let updated_at: DateTime<Utc> = row.get("updated_at");
    PermissionGroup {
        name: row.get("name"),
        description: if description.is_empty() {
            None
        } else {
            Some(description)
        },
        permissions: permissions.into_iter().collect::<BTreeSet<_>>(),
        builtin: row.get("builtin"),
        auto_discovered: row.get("auto_discovered"),
        updated_at,
    }
}
