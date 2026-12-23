use axum::Json;
use axum::extract::State;
use halcyon_core::Group;
use serde::Serialize;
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

pub async fn list_groups(
    CurrentUser(principal): CurrentUser,
    State(state): State<AppState>,
) -> Result<Json<Vec<Group>>, AppError> {
    if principal.is_admin() {
        crate::directory::sync_groups(&state).await;
    }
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
