use axum::Json;
use serde::Serialize;
use uuid::Uuid;

use crate::actor::CurrentUser;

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
}

/// `GET /api/v1/access` – effective RBAC of the current user (for the UI; the server enforces).
pub async fn get_access(CurrentUser(actor): CurrentUser) -> Json<AccessResponse> {
    let mut permissions: Vec<String> = actor.permissions.iter().cloned().collect();
    permissions.sort();
    let mut group_ids: Vec<Uuid> = actor.group_ids.iter().copied().collect();
    group_ids.sort();
    let is_admin = actor.is_admin();
    Json(AccessResponse {
        user_id: actor.user_id,
        group_ids,
        group_names: actor.group_names,
        role_names: actor.role_names,
        permissions,
        is_admin,
    })
}
