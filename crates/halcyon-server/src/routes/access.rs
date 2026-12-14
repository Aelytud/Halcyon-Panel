use axum::Json;
use axum::extract::State;
use serde::Serialize;
use uuid::Uuid;

use crate::actor::CurrentUser;
use crate::state::AppState;

/// Halcyon's view of the signed-in user (the identity itself comes from `/api/v1/auth/me`).
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AccessResponse {
    pub user_id: Uuid,
    pub group_ids: Vec<Uuid>,
    pub group_names: Vec<String>,
    pub role_names: Vec<String>,
    pub permissions: Vec<String>,
    pub is_admin: bool,
    pub has_server_grants: bool,
}

/// `GET /api/v1/access` – effective RBAC of the current user (for the UI; the server enforces).
pub async fn get_access(
    CurrentUser(actor): CurrentUser,
    State(state): State<AppState>,
) -> Json<AccessResponse> {
    let mut permissions: Vec<String> = actor.permissions.iter().cloned().collect();
    permissions.sort();
    let mut group_ids: Vec<Uuid> = actor.group_ids.iter().copied().collect();
    group_ids.sort();
    let is_admin = actor.is_admin();
    let has_server_grants = sqlx::query_scalar::<_, bool>(
        r"
        SELECT EXISTS (
            SELECT 1 FROM server_permissions
            WHERE (principal_type = 'user' AND principal_id = $1)
               OR (principal_type = 'group' AND principal_id = ANY($2))
        )
        ",
    )
    .bind(actor.user_id)
    .bind(&group_ids)
    .fetch_one(&state.db)
    .await
    .unwrap_or(false);
    Json(AccessResponse {
        user_id: actor.user_id,
        group_ids,
        group_names: actor.group_names,
        role_names: actor.role_names,
        permissions,
        is_admin,
        has_server_grants,
    })
}
