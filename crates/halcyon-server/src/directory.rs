//! Copies the people and groups of the identity provider into the database, so rights and
//! contingents can be given to someone who never signed in. Rows only get added and renamed:
//! whoever left the provider keeps their servers but is not offered any more.

use std::sync::Arc;

use kronos_rbac::DirectoryData;
use tracing::warn;

use crate::state::AppState;

/// Reads the directory and stores what is new. `None` when the application has none.
pub async fn sync(state: &AppState) -> Option<Arc<DirectoryData>> {
    let data = state.rbac.directory()?.get().await?;
    if let Err(err) = store(state, &data).await {
        warn!(error = %err, "could not store the directory of the identity provider");
    }
    Some(data)
}

async fn store(state: &AppState, data: &DirectoryData) -> sqlx::Result<()> {
    sqlx::query(
        r"
        INSERT INTO groups (authentik_group_name, display_name, synced_at)
        SELECT name, name, NOW() FROM UNNEST($1::text[]) AS name
        ON CONFLICT (authentik_group_name) DO NOTHING
        ",
    )
    .bind(&data.groups)
    .execute(&state.db)
    .await?;

    let column = |f: fn(&kronos_rbac::DirectoryUser) -> &str| -> Vec<&str> {
        data.users.iter().map(f).collect()
    };
    // A username that belongs to another uid (an account made anew) stays with its first owner
    // until the person signs in; ON CONFLICT DO NOTHING covers both unique columns.
    sqlx::query(
        r"
        INSERT INTO users (authentik_uid, username, email, display_name, last_login_at)
        SELECT uid, username, NULLIF(email, ''), NULLIF(name, ''), NULL
        FROM UNNEST($1::text[], $2::text[], $3::text[], $4::text[]) AS u(uid, username, email, name)
        ON CONFLICT DO NOTHING
        ",
    )
    .bind(column(|u| &u.uid))
    .bind(column(|u| &u.username))
    .bind(column(|u| &u.email))
    .bind(column(|u| &u.name))
    .execute(&state.db)
    .await?;
    Ok(())
}
