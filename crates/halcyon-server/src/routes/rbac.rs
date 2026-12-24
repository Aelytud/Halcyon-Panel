use std::collections::HashMap;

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
    /// May open Halcyon; rights of others take effect once they may.
    pub access: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GroupSummary {
    #[serde(flatten)]
    pub group: Group,
    /// Number of members, when the identity provider tells.
    pub members: Option<usize>,
}

/// Someone who owns a server may choose among the people who can open Halcyon.
async fn owns_a_server(state: &AppState, user: Uuid) -> sqlx::Result<bool> {
    sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM servers WHERE owner_user_id = $1)")
        .bind(user)
        .fetch_one(&state.db)
        .await
}

pub async fn list_groups(
    CurrentUser(principal): CurrentUser,
    State(state): State<AppState>,
) -> Result<Json<Vec<GroupSummary>>, AppError> {
    let directory = if principal.is_admin() {
        crate::directory::sync(&state).await
    } else {
        None
    };
    let rows = sqlx::query(
        "SELECT id, authentik_group_name, display_name, synced_at FROM groups ORDER BY authentik_group_name",
    )
    .fetch_all(&state.db)
    .await?;
    Ok(Json(
        rows.into_iter()
            .filter_map(|r| {
                let id: Uuid = r.get("id");
                let name: String = r.get("authentik_group_name");
                let visible = principal.is_admin() || principal.group_ids.contains(&id);
                if !visible
                    || directory
                        .as_ref()
                        .is_some_and(|d| !d.groups.contains(&name))
                {
                    return None;
                }
                Some(GroupSummary {
                    members: directory
                        .as_ref()
                        .map(|d| d.users.iter().filter(|u| u.groups.contains(&name)).count()),
                    group: Group {
                        id,
                        authentik_group_name: name,
                        display_name: r.get("display_name"),
                        synced_at: r.get("synced_at"),
                    },
                })
            })
            .collect(),
    ))
}

pub async fn list_users(
    CurrentUser(principal): CurrentUser,
    State(state): State<AppState>,
) -> Result<Json<Vec<UserSummary>>, AppError> {
    let admin = principal.is_admin();
    let everyone = admin || owns_a_server(&state, principal.user_id).await?;
    let directory = if everyone {
        crate::directory::sync(&state).await
    } else {
        None
    };
    let known: Option<HashMap<&str, bool>> = directory
        .as_ref()
        .map(|d| d.users.iter().map(|u| (u.uid.as_str(), u.access)).collect());
    let rows = sqlx::query(
        "SELECT id, authentik_uid, username, email, display_name FROM users WHERE $1 OR id = $2 ORDER BY username",
    )
    .bind(everyone)
    .bind(principal.user_id)
    .fetch_all(&state.db)
    .await?;
    Ok(Json(
        rows.into_iter()
            .filter_map(|r| {
                let id: Uuid = r.get("id");
                let own = id == principal.user_id;
                let uid: String = r.get("authentik_uid");
                let access = known
                    .as_ref()
                    .map_or(Some(true), |k| k.get(uid.as_str()).copied());
                // Owners only see who can use a share, without addresses.
                if !own && (access.is_none() || (!admin && access != Some(true))) {
                    return None;
                }
                Some(UserSummary {
                    id,
                    username: r.get("username"),
                    email: if admin || own { r.get("email") } else { None },
                    display_name: r.get("display_name"),
                    access: own || access.unwrap_or(true),
                })
            })
            .collect(),
    ))
}
