use axum::Json;
use axum::extract::{Path, State};
use chrono::{DateTime, Utc};
use halcyon_core::game_settings::{FIELDS, Field, Values, field_of, has_game_settings};
use halcyon_core::{GameTemplate, Server, can_access_server};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::actor::CurrentUser;
use crate::audit::record_audit;
use crate::error::AppError;
use crate::game_settings::{Stored, prepare, refresh, want};
use crate::routes::servers::{load_server_grants, load_server_record, load_template_by_id_or_slug};
use crate::state::AppState;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FieldView {
    #[serde(flatten)]
    field: Field,
    /// What the file says, or the default of the game.
    value: String,
    /// What the next start takes over.
    #[serde(skip_serializing_if = "Option::is_none")]
    wanted: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GameSettingsView {
    supported: bool,
    /// The file was read just now.
    live: bool,
    /// `None`: nobody has looked into the file yet, the values are the defaults of the game.
    seen_at: Option<DateTime<Utc>>,
    fields: Vec<FieldView>,
}

#[derive(Deserialize)]
pub struct UpdateGameSettings {
    values: Values,
}

/// Versions of the game differ: only settings its file has, all common ones before that is known.
fn offered(field: &Field, stored: &Stored) -> bool {
    if stored.seen.is_empty() {
        field.always
    } else {
        stored.seen.contains_key(field.key)
    }
}

fn view(stored: &Stored, live: bool) -> GameSettingsView {
    GameSettingsView {
        supported: true,
        live,
        seen_at: stored.seen_at.filter(|_| !stored.seen.is_empty()),
        fields: FIELDS
            .iter()
            .filter(|f| offered(f, stored))
            .map(|f| {
                let value = stored
                    .seen
                    .get(f.key)
                    .cloned()
                    .unwrap_or_else(|| f.default.to_string());
                FieldView {
                    field: *f,
                    wanted: stored
                        .wanted
                        .get(f.key)
                        .filter(|w| !live || **w != value)
                        .cloned(),
                    value,
                }
            })
            .collect(),
    }
}

async fn open(
    state: &AppState,
    principal: &halcyon_core::Actor,
    id: Uuid,
    permission: &str,
) -> Result<(Server, GameTemplate), AppError> {
    let server = load_server_record(&state.db, id).await?;
    let grants = load_server_grants(&state.db, id).await?;
    if !can_access_server(principal, &server, permission, &grants) {
        return Err(AppError::Forbidden(format!(
            "missing permission {permission}"
        )));
    }
    let (_, template) =
        load_template_by_id_or_slug(&state.db, Some(server.template_id), None).await?;
    Ok((server, template))
}

pub async fn get_game_settings(
    CurrentUser(principal): CurrentUser,
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
) -> Result<Json<GameSettingsView>, AppError> {
    let (server, template) = open(&state, &principal, id, "server.view").await?;
    if !has_game_settings(&template) {
        return Ok(Json(GameSettingsView {
            supported: false,
            live: false,
            seen_at: None,
            fields: Vec::new(),
        }));
    }
    let (stored, live) = refresh(&state, &server, &template).await?;
    Ok(Json(view(&stored, live)))
}

pub async fn update_game_settings(
    CurrentUser(principal): CurrentUser,
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
    Json(req): Json<UpdateGameSettings>,
) -> Result<Json<GameSettingsView>, AppError> {
    let (server, template) = open(&state, &principal, id, "server.config.edit").await?;
    if !has_game_settings(&template) {
        return Err(AppError::BadRequest(
            "this game has no settings Halcyon can change".to_string(),
        ));
    }
    let (stored, live) = refresh(&state, &server, &template).await?;
    let mut values = Values::new();
    for (key, value) in &req.values {
        let field = field_of(key)
            .filter(|f| offered(f, &stored))
            .ok_or_else(|| AppError::BadRequest(format!("this server has no setting '{key}'")))?;
        let value = field
            .check(value)
            .map_err(|e| AppError::BadRequestField(field.key, e))?;
        values.insert(key.clone(), value);
    }
    let changed: Vec<String> = values.keys().cloned().collect();
    let stored = want(&state, id, values, live).await?;
    let driver = state.drivers.get(server.runtime)?;
    prepare(&state, driver.as_ref(), &server, &template).await;
    record_audit(
        &state.db,
        Some(principal.user_id),
        "server.game.update",
        "server",
        Some(&id.to_string()),
        serde_json::json!({ "name": server.name, "settings": changed }),
    )
    .await;
    Ok(Json(view(&stored, live)))
}
