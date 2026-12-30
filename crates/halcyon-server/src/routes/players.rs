use std::collections::BTreeMap;

use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use chrono::{DateTime, Utc};
use halcyon_core::{Actor, Server, ServerStatus, can_access_server};
use serde::{Deserialize, Serialize};
use sqlx::{PgConnection, Row};
use uuid::Uuid;

use crate::actor::CurrentUser;
use crate::audit::record_audit;
use crate::error::{AppError, is_pg_error_code};
use crate::players::{
    PlayerList, add_single, grouped_names, is_fresh, mark_changed, names, per_list, remove_single,
    single_names, spawn_sync, supported, valid_name,
};
use crate::routes::servers::{load_server_grants, load_server_record, load_template_by_id_or_slug};
use crate::state::AppState;

const EDIT: &str = "server.console.write";
const MAX_PLAYERS: usize = 1000;
const MAX_GROUPS: i64 = 100;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UsedOn {
    server_id: Uuid,
    server_name: String,
    list: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlayerGroup {
    id: Uuid,
    name: String,
    owner_name: Option<String>,
    players: Vec<String>,
    servers: Vec<UsedOn>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ListGroup {
    id: Uuid,
    name: String,
    owner_name: Option<String>,
    can_edit: bool,
    players: Vec<String>,
}

#[derive(Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ListView {
    /// Added one by one, without those of the groups.
    players: Vec<String>,
    groups: Vec<ListGroup>,
    /// The game did not take these names, or did not let go of them.
    not_added: Vec<String>,
    not_removed: Vec<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ServerPlayers {
    supported: bool,
    /// `None`: the game was not looked at yet.
    whitelist_on: Option<bool>,
    /// Changes the game does not have yet.
    pending: bool,
    checked_at: Option<DateTime<Utc>>,
    whitelist: ListView,
    blacklist: ListView,
}

#[derive(Deserialize)]
pub struct GroupRequest {
    name: String,
    #[serde(default)]
    players: Vec<String>,
}

#[derive(Deserialize)]
pub struct AddPlayersRequest {
    players: Vec<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdatePlayersRequest {
    whitelist_on: bool,
}

/// Trimmed, valid and every name once.
fn checked_names(players: &[String]) -> Result<Vec<String>, AppError> {
    let players: Vec<String> = players.iter().map(|p| p.trim().to_string()).collect();
    if let Some(bad) = players.iter().find(|p| !valid_name(p)) {
        return Err(AppError::BadRequestField(
            "players",
            format!("'{bad}' is not a Minecraft name: letters, digits and _ only, up to 16"),
        ));
    }
    if players.len() > MAX_PLAYERS {
        return Err(AppError::BadRequestField(
            "players",
            format!("at most {MAX_PLAYERS} players"),
        ));
    }
    Ok(names(players).into_values().collect())
}

fn checked_group_name(name: &str) -> Result<String, AppError> {
    let name = name.trim();
    if name.is_empty() || name.chars().count() > 60 || name.chars().any(char::is_control) {
        return Err(AppError::BadRequestField(
            "name",
            "must be 1 to 60 characters".to_string(),
        ));
    }
    Ok(name.to_string())
}

fn name_taken(err: sqlx::Error) -> AppError {
    if is_pg_error_code(&err, "23505") {
        AppError::ConflictField(
            "name",
            "you already have a group with this name".to_string(),
        )
    } else {
        AppError::from(err)
    }
}

fn may_have_groups(principal: &Actor) -> Result<(), AppError> {
    if principal.has_global_permission(EDIT) {
        Ok(())
    } else {
        Err(AppError::Forbidden(format!("missing permission {EDIT}")))
    }
}

/// The group stays locked until the end of the transaction. Groups of others look like missing ones.
async fn lock_own_group(
    db: &mut PgConnection,
    principal: &Actor,
    id: Uuid,
) -> Result<String, AppError> {
    may_have_groups(principal)?;
    let row = sqlx::query("SELECT name, owner_user_id FROM player_groups WHERE id = $1 FOR UPDATE")
        .bind(id)
        .fetch_optional(db)
        .await?;
    match row {
        Some(row)
            if principal.is_admin()
                || row.get::<Option<Uuid>, _>("owner_user_id") == Some(principal.user_id) =>
        {
            Ok(row.get("name"))
        }
        _ => Err(AppError::NotFound("group not found".to_string())),
    }
}

/// Servers whose lists follow the group. Where this person may no longer change the lists, the group
/// is taken off first and its players stay as they are.
async fn servers_to_update(
    state: &AppState,
    db: &mut PgConnection,
    principal: &Actor,
    group_id: Uuid,
) -> Result<Vec<Uuid>, AppError> {
    let ids: Vec<Uuid> = sqlx::query_scalar(
        "SELECT DISTINCT server_id FROM server_player_groups WHERE group_id = $1 ORDER BY server_id",
    )
    .bind(group_id)
    .fetch_all(&mut *db)
    .await?;
    let mut allowed = Vec::with_capacity(ids.len());
    for id in ids {
        let server = load_server_record(&state.db, id).await?;
        let grants = load_server_grants(&state.db, id).await?;
        if can_access_server(principal, &server, EDIT, &grants) {
            allowed.push(id);
            continue;
        }
        sqlx::query(
            "INSERT INTO server_players (server_id, list, name)
             SELECT g.server_id, g.list, m.name FROM server_player_groups g JOIN player_group_members m ON m.group_id = g.group_id
             WHERE g.server_id = $1 AND g.group_id = $2
             ON CONFLICT (server_id, list, LOWER(name)) DO NOTHING",
        )
        .bind(id)
        .bind(group_id)
        .execute(&mut *db)
        .await?;
        sqlx::query("DELETE FROM server_player_groups WHERE server_id = $1 AND group_id = $2")
            .bind(id)
            .bind(group_id)
            .execute(&mut *db)
            .await?;
    }
    Ok(allowed)
}

async fn set_members(
    db: &mut PgConnection,
    group_id: Uuid,
    players: &[String],
) -> Result<(), AppError> {
    sqlx::query("DELETE FROM player_group_members WHERE group_id = $1")
        .bind(group_id)
        .execute(&mut *db)
        .await?;
    sqlx::query("INSERT INTO player_group_members (group_id, name) SELECT $1, UNNEST($2::text[])")
        .bind(group_id)
        .bind(players)
        .execute(db)
        .await?;
    Ok(())
}

pub async fn list_groups(
    CurrentUser(principal): CurrentUser,
    State(state): State<AppState>,
) -> Result<Json<Vec<PlayerGroup>>, AppError> {
    may_have_groups(&principal)?;
    let rows = sqlx::query(
        "SELECT g.id, g.name, u.username AS owner_name,
                ARRAY(SELECT m.name FROM player_group_members m WHERE m.group_id = g.id ORDER BY LOWER(m.name)) AS players
         FROM player_groups g LEFT JOIN users u ON u.id = g.owner_user_id
         WHERE $1 OR g.owner_user_id = $2 ORDER BY LOWER(g.name)",
    )
    .bind(principal.is_admin())
    .bind(principal.user_id)
    .fetch_all(&state.db)
    .await?;
    let ids: Vec<Uuid> = rows.iter().map(|r| r.get("id")).collect();
    let used = sqlx::query(
        "SELECT g.group_id, g.list, s.id, s.name FROM server_player_groups g JOIN servers s ON s.id = g.server_id
         WHERE g.group_id = ANY($1) ORDER BY LOWER(s.name), g.list DESC",
    )
    .bind(&ids)
    .fetch_all(&state.db)
    .await?;
    let mut servers: BTreeMap<Uuid, Vec<UsedOn>> = BTreeMap::new();
    for r in used {
        servers.entry(r.get("group_id")).or_default().push(UsedOn {
            server_id: r.get("id"),
            server_name: r.get("name"),
            list: r.get("list"),
        });
    }
    Ok(Json(
        rows.iter()
            .map(|r| {
                let id = r.get("id");
                PlayerGroup {
                    id,
                    name: r.get("name"),
                    owner_name: r.get("owner_name"),
                    players: r.get("players"),
                    servers: servers.remove(&id).unwrap_or_default(),
                }
            })
            .collect(),
    ))
}

pub async fn create_group(
    CurrentUser(principal): CurrentUser,
    State(state): State<AppState>,
    Json(req): Json<GroupRequest>,
) -> Result<(StatusCode, Json<serde_json::Value>), AppError> {
    may_have_groups(&principal)?;
    let name = checked_group_name(&req.name)?;
    let players = checked_names(&req.players)?;
    let mut tx = state.db.begin().await?;
    let count: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM player_groups WHERE owner_user_id = $1")
            .bind(principal.user_id)
            .fetch_one(&mut *tx)
            .await?;
    if count >= MAX_GROUPS {
        return Err(AppError::Conflict(format!(
            "you already have {count} groups, delete old ones first"
        )));
    }
    let id: Uuid = sqlx::query_scalar(
        "INSERT INTO player_groups (name, owner_user_id) VALUES ($1, $2) RETURNING id",
    )
    .bind(&name)
    .bind(principal.user_id)
    .fetch_one(&mut *tx)
    .await
    .map_err(name_taken)?;
    set_members(&mut tx, id, &players).await?;
    tx.commit().await?;
    audit_group(&state, &principal, "player_group.create", id, &name).await;
    Ok((StatusCode::CREATED, Json(serde_json::json!({ "id": id }))))
}

pub async fn update_group(
    CurrentUser(principal): CurrentUser,
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
    Json(req): Json<GroupRequest>,
) -> Result<Json<serde_json::Value>, AppError> {
    let name = checked_group_name(&req.name)?;
    let players = checked_names(&req.players)?;
    let mut tx = state.db.begin().await?;
    lock_own_group(&mut tx, &principal, id).await?;
    let servers = servers_to_update(&state, &mut tx, &principal, id).await?;
    sqlx::query("UPDATE player_groups SET name = $2, updated_at = NOW() WHERE id = $1")
        .bind(id)
        .bind(&name)
        .execute(&mut *tx)
        .await
        .map_err(name_taken)?;
    set_members(&mut tx, id, &players).await?;
    for server in &servers {
        mark_changed(&mut tx, *server).await?;
    }
    tx.commit().await?;
    for server in servers {
        spawn_sync(&state, server);
    }
    audit_group(&state, &principal, "player_group.update", id, &name).await;
    Ok(Json(serde_json::json!({ "id": id })))
}

pub async fn delete_group(
    CurrentUser(principal): CurrentUser,
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
) -> Result<Json<serde_json::Value>, AppError> {
    let mut tx = state.db.begin().await?;
    let name = lock_own_group(&mut tx, &principal, id).await?;
    let servers = servers_to_update(&state, &mut tx, &principal, id).await?;
    sqlx::query("DELETE FROM player_groups WHERE id = $1")
        .bind(id)
        .execute(&mut *tx)
        .await?;
    for server in &servers {
        mark_changed(&mut tx, *server).await?;
    }
    tx.commit().await?;
    for server in servers {
        spawn_sync(&state, server);
    }
    audit_group(&state, &principal, "player_group.delete", id, &name).await;
    Ok(Json(serde_json::json!({ "deleted": true })))
}

async fn audit_group(state: &AppState, principal: &Actor, action: &str, id: Uuid, name: &str) {
    record_audit(
        &state.db,
        Some(principal.user_id),
        action,
        "player_group",
        Some(&id.to_string()),
        serde_json::json!({ "name": name }),
    )
    .await;
}

/// The server, if this person holds `perm` on it and its game has lists.
async fn server_with_lists(
    state: &AppState,
    principal: &Actor,
    id: Uuid,
    perm: &str,
) -> Result<Option<Server>, AppError> {
    let server = load_server_record(&state.db, id).await?;
    let grants = load_server_grants(&state.db, id).await?;
    if !can_access_server(principal, &server, perm, &grants) {
        return Err(AppError::Forbidden(format!("missing permission {perm}")));
    }
    let (_, template) =
        load_template_by_id_or_slug(&state.db, Some(server.template_id), None).await?;
    Ok(supported(&template).then_some(server))
}

async fn editable_server(state: &AppState, principal: &Actor, id: Uuid) -> Result<(), AppError> {
    server_with_lists(state, principal, id, EDIT)
        .await?
        .map(|_| ())
        .ok_or_else(|| {
            AppError::BadRequest("this game has no whitelist or blacklist here".to_string())
        })
}

async fn list_view(
    db: &mut PgConnection,
    principal: &Actor,
    server_id: Uuid,
    list: PlayerList,
    rejected: &std::collections::BTreeSet<String>,
) -> Result<ListView, AppError> {
    let rows = sqlx::query(
        "SELECT g.id, g.name, g.owner_user_id, u.username AS owner_name,
                ARRAY(SELECT m.name FROM player_group_members m WHERE m.group_id = g.id ORDER BY LOWER(m.name)) AS players
         FROM server_player_groups l JOIN player_groups g ON g.id = l.group_id LEFT JOIN users u ON u.id = g.owner_user_id
         WHERE l.server_id = $1 AND l.list = $2 ORDER BY LOWER(g.name)",
    )
    .bind(server_id)
    .bind(list.as_str())
    .fetch_all(&mut *db)
    .await?;
    let single = single_names(db, server_id, list).await?;
    let grouped = grouped_names(db, server_id, list).await?;
    let (mut not_added, mut not_removed) = (Vec::new(), Vec::new());
    for key in rejected {
        match single.get(key).or_else(|| grouped.get(key)) {
            Some(name) => not_added.push(name.clone()),
            None => not_removed.push(key.clone()),
        }
    }
    Ok(ListView {
        players: single.into_values().collect(),
        groups: rows
            .iter()
            .map(|r| ListGroup {
                id: r.get("id"),
                name: r.get("name"),
                owner_name: r.get("owner_name"),
                can_edit: principal.has_global_permission(EDIT)
                    && (principal.is_admin()
                        || r.get::<Option<Uuid>, _>("owner_user_id") == Some(principal.user_id)),
                players: r.get("players"),
            })
            .collect(),
        not_added,
        not_removed,
    })
}

async fn view(state: &AppState, principal: &Actor, id: Uuid) -> Result<ServerPlayers, AppError> {
    let mut db = state.db.acquire().await?;
    let row = sqlx::query(
        "SELECT COALESCE(whitelist_wanted, whitelist_on) AS whitelist_on, revision <> synced_revision AS pending, rejected, checked_at
         FROM server_player_state WHERE server_id = $1",
    )
    .bind(id)
    .fetch_optional(&mut *db)
    .await?;
    let rejected = row.as_ref().map_or_default(|r| per_list(r.get("rejected")));
    Ok(ServerPlayers {
        supported: true,
        whitelist_on: row.as_ref().and_then(|r| r.get("whitelist_on")),
        pending: row.as_ref().is_some_and(|r| r.get("pending")),
        checked_at: row.as_ref().and_then(|r| r.get("checked_at")),
        whitelist: list_view(
            &mut db,
            principal,
            id,
            PlayerList::Whitelist,
            &rejected.whitelist,
        )
        .await?,
        blacklist: list_view(
            &mut db,
            principal,
            id,
            PlayerList::Blacklist,
            &rejected.blacklist,
        )
        .await?,
    })
}

pub async fn get_players(
    CurrentUser(principal): CurrentUser,
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
) -> Result<Json<ServerPlayers>, AppError> {
    let Some(server) = server_with_lists(&state, &principal, id, "server.view").await? else {
        return Ok(Json(ServerPlayers {
            supported: false,
            whitelist_on: None,
            pending: false,
            checked_at: None,
            whitelist: ListView::default(),
            blacklist: ListView::default(),
        }));
    };
    let view = view(&state, &principal, id).await?;
    if server.status == ServerStatus::Running
        && !is_fresh(view.checked_at)
        && !state.player_sync_busy(id)
    {
        spawn_sync(&state, id);
    }
    Ok(Json(view))
}

/// Ends every change to the lists of one server: count it, write it down, tell the game.
async fn changed(
    state: &AppState,
    principal: &Actor,
    id: Uuid,
    mut tx: sqlx::Transaction<'_, sqlx::Postgres>,
    action: &str,
    metadata: serde_json::Value,
) -> Result<Json<ServerPlayers>, AppError> {
    mark_changed(&mut tx, id).await?;
    tx.commit().await?;
    record_audit(
        &state.db,
        Some(principal.user_id),
        action,
        "server",
        Some(&id.to_string()),
        metadata,
    )
    .await;
    spawn_sync(state, id);
    Ok(Json(view(state, principal, id).await?))
}

pub async fn update_players(
    CurrentUser(principal): CurrentUser,
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
    Json(req): Json<UpdatePlayersRequest>,
) -> Result<Json<ServerPlayers>, AppError> {
    editable_server(&state, &principal, id).await?;
    let mut tx = state.db.begin().await?;
    sqlx::query(
        "INSERT INTO server_player_state (server_id, whitelist_wanted) VALUES ($1, $2)
         ON CONFLICT (server_id) DO UPDATE SET whitelist_wanted = $2",
    )
    .bind(id)
    .bind(req.whitelist_on)
    .execute(&mut *tx)
    .await?;
    let action = if req.whitelist_on {
        "server.whitelist.on"
    } else {
        "server.whitelist.off"
    };
    changed(&state, &principal, id, tx, action, serde_json::json!({})).await
}

/// Tries names again that the game did not take.
pub async fn retry_players(
    CurrentUser(principal): CurrentUser,
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
) -> Result<Json<ServerPlayers>, AppError> {
    editable_server(&state, &principal, id).await?;
    let mut db = state.db.acquire().await?;
    mark_changed(&mut db, id).await?;
    drop(db);
    spawn_sync(&state, id);
    Ok(Json(view(&state, &principal, id).await?))
}

pub async fn add_players(
    CurrentUser(principal): CurrentUser,
    State(state): State<AppState>,
    Path((id, list)): Path<(Uuid, PlayerList)>,
    Json(req): Json<AddPlayersRequest>,
) -> Result<Json<ServerPlayers>, AppError> {
    editable_server(&state, &principal, id).await?;
    let players = checked_names(&req.players)?;
    if players.is_empty() {
        return Err(AppError::BadRequestField(
            "players",
            "enter at least one name".to_string(),
        ));
    }
    let mut tx = state.db.begin().await?;
    add_single(&mut tx, id, list, &players).await?;
    if single_names(&mut tx, id, list).await?.len() > MAX_PLAYERS {
        return Err(AppError::BadRequestField(
            "players",
            format!("at most {MAX_PLAYERS} players"),
        ));
    }
    // Somebody wants them now, even if the game removed them since the last look.
    let keys: Vec<String> = players.iter().map(|p| p.to_lowercase()).collect();
    sqlx::query(
        "UPDATE server_player_state SET known = jsonb_set(known, ARRAY[$2], COALESCE(known->$2, '[]'::jsonb) - $3::text[]) WHERE server_id = $1",
    )
    .bind(id)
    .bind(list.as_str())
    .bind(keys)
    .execute(&mut *tx)
    .await?;
    let metadata = serde_json::json!({ "players": players });
    let action = format!("server.{}.add", list.as_str());
    changed(&state, &principal, id, tx, &action, metadata).await
}

pub async fn remove_player(
    CurrentUser(principal): CurrentUser,
    State(state): State<AppState>,
    Path((id, list, name)): Path<(Uuid, PlayerList, String)>,
) -> Result<Json<ServerPlayers>, AppError> {
    editable_server(&state, &principal, id).await?;
    let mut tx = state.db.begin().await?;
    remove_single(&mut tx, id, list, std::slice::from_ref(&name)).await?;
    let metadata = serde_json::json!({ "players": [name] });
    let action = format!("server.{}.remove", list.as_str());
    changed(&state, &principal, id, tx, &action, metadata).await
}

pub async fn add_list_group(
    CurrentUser(principal): CurrentUser,
    State(state): State<AppState>,
    Path((id, list, group_id)): Path<(Uuid, PlayerList, Uuid)>,
) -> Result<Json<ServerPlayers>, AppError> {
    editable_server(&state, &principal, id).await?;
    let mut tx = state.db.begin().await?;
    let name = lock_own_group(&mut tx, &principal, group_id).await?;
    sqlx::query(
        "INSERT INTO server_player_groups (server_id, group_id, list) VALUES ($1, $2, $3) ON CONFLICT DO NOTHING",
    )
    .bind(id)
    .bind(group_id)
    .bind(list.as_str())
    .execute(&mut *tx)
    .await?;
    let action = format!("server.{}.group.add", list.as_str());
    let metadata = serde_json::json!({ "group": name });
    changed(&state, &principal, id, tx, &action, metadata).await
}

pub async fn remove_list_group(
    CurrentUser(principal): CurrentUser,
    State(state): State<AppState>,
    Path((id, list, group_id)): Path<(Uuid, PlayerList, Uuid)>,
) -> Result<Json<ServerPlayers>, AppError> {
    editable_server(&state, &principal, id).await?;
    let mut tx = state.db.begin().await?;
    let name: Option<String> = sqlx::query_scalar(
        "DELETE FROM server_player_groups l USING player_groups g
         WHERE g.id = l.group_id AND l.server_id = $1 AND l.group_id = $2 AND l.list = $3 RETURNING g.name",
    )
    .bind(id)
    .bind(group_id)
    .bind(list.as_str())
    .fetch_optional(&mut *tx)
    .await?;
    let action = format!("server.{}.group.remove", list.as_str());
    let metadata = serde_json::json!({ "group": name });
    changed(&state, &principal, id, tx, &action, metadata).await
}
