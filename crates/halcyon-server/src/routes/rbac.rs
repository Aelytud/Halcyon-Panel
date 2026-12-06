use axum::Json;
use axum::extract::{Path, State};
use halcyon_core::{ALL_PERMISSIONS, AuthentikRoleMapping, Group, Role};
use serde::{Deserialize, Serialize};
use sqlx::Row;
use uuid::Uuid;

use crate::actor::CurrentUser;
use crate::error::AppError;
use crate::state::AppState;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UserSummary {
    pub id: Uuid,
    pub username: String,
    pub email: Option<String>,
    pub display_name: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateRoleRequest {
    pub name: String,
    pub description: Option<String>,
    pub permissions: Vec<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateMappingRequest {
    pub authentik_group_name: String,
    pub role_id: Uuid,
}

pub async fn list_permissions(CurrentUser(_principal): CurrentUser) -> Json<Vec<&'static str>> {
    Json(ALL_PERMISSIONS.to_vec())
}

pub async fn list_roles(
    CurrentUser(principal): CurrentUser,
    State(state): State<AppState>,
) -> Result<Json<Vec<Role>>, AppError> {
    if !principal.has_global_permission("admin.rbac") {
        return Err(AppError::Forbidden(
            "missing permission admin.rbac".to_string(),
        ));
    }
    let rows = sqlx::query("SELECT id, name, description, permissions FROM roles ORDER BY name")
        .fetch_all(&state.db)
        .await?;
    let roles = rows
        .into_iter()
        .map(|r| {
            let perms_val: serde_json::Value = r.get("permissions");
            let permissions: Vec<String> = serde_json::from_value(perms_val).unwrap_or_default();
            Role {
                id: r.get("id"),
                name: r.get("name"),
                description: r.get("description"),
                permissions,
            }
        })
        .collect();
    Ok(Json(roles))
}

pub async fn create_role(
    CurrentUser(principal): CurrentUser,
    State(state): State<AppState>,
    Json(req): Json<CreateRoleRequest>,
) -> Result<Json<Role>, AppError> {
    if !principal.has_global_permission("admin.rbac") {
        return Err(AppError::Forbidden(
            "missing permission admin.rbac".to_string(),
        ));
    }
    let name = req.name.trim();
    if name.is_empty() {
        return Err(AppError::BadRequest(
            "role name must not be empty".to_string(),
        ));
    }
    let perms_json =
        serde_json::to_value(&req.permissions).map_err(|e| AppError::BadRequest(e.to_string()))?;
    let row = sqlx::query(
        r"
        INSERT INTO roles (name, description, permissions)
        VALUES ($1, $2, $3)
        ON CONFLICT (name) DO UPDATE
        SET description = EXCLUDED.description,
            permissions = EXCLUDED.permissions
        RETURNING id, name, description, permissions
        ",
    )
    .bind(name)
    .bind(&req.description)
    .bind(perms_json)
    .fetch_one(&state.db)
    .await?;

    let perms_val: serde_json::Value = row.get("permissions");
    state.actors.clear(); // permissions changed
    Ok(Json(Role {
        id: row.get("id"),
        name: row.get("name"),
        description: row.get("description"),
        permissions: serde_json::from_value(perms_val).unwrap_or_default(),
    }))
}

pub async fn delete_role(
    CurrentUser(principal): CurrentUser,
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
) -> Result<Json<serde_json::Value>, AppError> {
    if !principal.has_global_permission("admin.rbac") {
        return Err(AppError::Forbidden(
            "missing permission admin.rbac".to_string(),
        ));
    }
    sqlx::query("DELETE FROM roles WHERE id = $1")
        .bind(id)
        .execute(&state.db)
        .await?;
    state.actors.clear(); // permissions changed
    Ok(Json(serde_json::json!({ "deleted": true })))
}

pub async fn list_groups(
    CurrentUser(principal): CurrentUser,
    State(state): State<AppState>,
) -> Result<Json<Vec<Group>>, AppError> {
    let rows = sqlx::query(
        "SELECT id, authentik_group_name, display_name, synced_at FROM groups ORDER BY authentik_group_name",
    )
    .fetch_all(&state.db)
    .await?;
    Ok(Json(
        rows.into_iter()
            .filter_map(|r| {
                let id: Uuid = r.get("id");
                if principal.is_admin() || principal.group_ids.contains(&id) {
                    Some(Group {
                        id,
                        authentik_group_name: r.get("authentik_group_name"),
                        display_name: r.get("display_name"),
                        synced_at: r.get("synced_at"),
                    })
                } else {
                    None
                }
            })
            .collect(),
    ))
}

pub async fn list_users(
    CurrentUser(principal): CurrentUser,
    State(state): State<AppState>,
) -> Result<Json<Vec<UserSummary>>, AppError> {
    let rows = if principal.is_admin() {
        sqlx::query("SELECT id, username, email, display_name FROM users ORDER BY username")
            .fetch_all(&state.db)
            .await?
    } else {
        sqlx::query("SELECT id, username, email, display_name FROM users WHERE id = $1")
            .bind(principal.user_id)
            .fetch_all(&state.db)
            .await?
    };
    Ok(Json(
        rows.into_iter()
            .map(|r| UserSummary {
                id: r.get("id"),
                username: r.get("username"),
                email: r.get("email"),
                display_name: r.get("display_name"),
            })
            .collect(),
    ))
}

pub async fn list_mappings(
    CurrentUser(principal): CurrentUser,
    State(state): State<AppState>,
) -> Result<Json<Vec<AuthentikRoleMapping>>, AppError> {
    if !principal.has_global_permission("admin.rbac") {
        return Err(AppError::Forbidden(
            "missing permission admin.rbac".to_string(),
        ));
    }
    let rows = sqlx::query(
        r"
        SELECT m.id, m.authentik_group_name, m.role_id, r.name AS role_name
        FROM authentik_role_mappings m
        INNER JOIN roles r ON r.id = m.role_id
        ORDER BY m.authentik_group_name, r.name
        ",
    )
    .fetch_all(&state.db)
    .await?;
    Ok(Json(
        rows.into_iter()
            .map(|r| AuthentikRoleMapping {
                id: r.get("id"),
                authentik_group_name: r.get("authentik_group_name"),
                role_id: r.get("role_id"),
                role_name: Some(r.get("role_name")),
            })
            .collect(),
    ))
}

pub async fn create_mapping(
    CurrentUser(principal): CurrentUser,
    State(state): State<AppState>,
    Json(req): Json<CreateMappingRequest>,
) -> Result<Json<AuthentikRoleMapping>, AppError> {
    if !principal.has_global_permission("admin.rbac") {
        return Err(AppError::Forbidden(
            "missing permission admin.rbac".to_string(),
        ));
    }
    let group_name = req.authentik_group_name.trim();
    if group_name.is_empty() {
        return Err(AppError::BadRequest(
            "authentik_group_name must not be empty".to_string(),
        ));
    }

    // Ensure group record exists so servers can also be assigned to it before first user login.
    sqlx::query(
        "INSERT INTO groups (authentik_group_name, display_name, synced_at) VALUES ($1, $1, NOW()) ON CONFLICT DO NOTHING",
    )
    .bind(group_name)
    .execute(&state.db)
    .await?;

    let row = sqlx::query(
        r"
        INSERT INTO authentik_role_mappings (authentik_group_name, role_id)
        VALUES ($1, $2)
        ON CONFLICT (authentik_group_name, role_id) DO UPDATE
        SET role_id = EXCLUDED.role_id
        RETURNING id, authentik_group_name, role_id
        ",
    )
    .bind(group_name)
    .bind(req.role_id)
    .fetch_one(&state.db)
    .await?;

    state.actors.clear(); // permissions changed
    Ok(Json(AuthentikRoleMapping {
        id: row.get("id"),
        authentik_group_name: row.get("authentik_group_name"),
        role_id: row.get("role_id"),
        role_name: None,
    }))
}

pub async fn delete_mapping(
    CurrentUser(principal): CurrentUser,
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
) -> Result<Json<serde_json::Value>, AppError> {
    if !principal.has_global_permission("admin.rbac") {
        return Err(AppError::Forbidden(
            "missing permission admin.rbac".to_string(),
        ));
    }
    sqlx::query("DELETE FROM authentik_role_mappings WHERE id = $1")
        .bind(id)
        .execute(&state.db)
        .await?;
    state.actors.clear(); // permissions changed
    Ok(Json(serde_json::json!({ "deleted": true })))
}
