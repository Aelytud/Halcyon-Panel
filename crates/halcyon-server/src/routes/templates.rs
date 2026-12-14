use axum::Json;
use axum::extract::{Path, State};
use chrono::{DateTime, Utc};
use halcyon_core::{GameTemplate, convert_pterodactyl_egg_to_template};
use serde::{Deserialize, Serialize};
use sqlx::Row;
use uuid::Uuid;

use crate::actor::CurrentUser;
use crate::audit::record_audit;
use crate::error::{AppError, is_pg_error_code};
use crate::state::AppState;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TemplateRecord {
    pub id: Uuid,
    pub slug: String,
    pub name: String,
    pub category: String,
    pub source: String,
    pub yaml_spec: String,
    pub spec: GameTemplate,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateTemplateRequest {
    pub yaml: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportPterodactylRequest {
    pub egg_json: String,
    #[serde(default)]
    pub overwrite: bool,
}

fn row_to_template(row: &sqlx::postgres::PgRow) -> Result<TemplateRecord, AppError> {
    let yaml_spec: String = row.get("yaml_spec");
    let parsed_val: serde_json::Value = row.get("parsed_spec");
    let spec: GameTemplate = serde_json::from_value(parsed_val)
        .map_err(|e| AppError::Internal(format!("corrupt template JSON: {e}")))?;

    Ok(TemplateRecord {
        id: row.get("id"),
        slug: row.get("slug"),
        name: row.get("name"),
        category: row.get("category"),
        source: row.get("source"),
        yaml_spec,
        spec,
        created_at: row.get("created_at"),
        updated_at: row.get("updated_at"),
    })
}

pub async fn upsert_template(
    db: &sqlx::PgPool,
    yaml_spec: &str,
    tpl: &GameTemplate,
) -> Result<TemplateRecord, AppError> {
    let parsed_json = serde_json::to_value(tpl).map_err(|e| AppError::Internal(e.to_string()))?;
    let row = sqlx::query(
        r"
        INSERT INTO templates (slug, name, category, source, yaml_spec, parsed_spec, updated_at)
        VALUES ($1, $2, $3, $4, $5, $6, NOW())
        ON CONFLICT (slug) DO UPDATE
        SET name = EXCLUDED.name,
            category = EXCLUDED.category,
            source = EXCLUDED.source,
            yaml_spec = EXCLUDED.yaml_spec,
            parsed_spec = EXCLUDED.parsed_spec,
            updated_at = NOW()
        RETURNING id, slug, name, category, source, yaml_spec, parsed_spec, created_at, updated_at
        ",
    )
    .bind(&tpl.metadata.id)
    .bind(&tpl.metadata.name)
    .bind(&tpl.metadata.category)
    .bind(&tpl.metadata.source)
    .bind(yaml_spec)
    .bind(parsed_json)
    .fetch_one(db)
    .await?;

    row_to_template(&row)
}

pub async fn list_templates(
    CurrentUser(principal): CurrentUser,
    State(state): State<AppState>,
) -> Result<Json<Vec<TemplateRecord>>, AppError> {
    if !principal.has_global_permission("server.view")
        && !principal.has_global_permission("server.create")
        && !principal.has_global_permission("template.manage")
        && !principal.has_global_permission("egg.import")
    {
        return Err(AppError::Forbidden(
            "missing permission server.view, server.create, template.manage, or egg.import"
                .to_string(),
        ));
    }
    let rows = sqlx::query(
        "SELECT id, slug, name, category, source, yaml_spec, parsed_spec, created_at, updated_at FROM templates ORDER BY name",
    )
    .fetch_all(&state.db)
    .await?;

    rows.iter()
        .map(row_to_template)
        .collect::<Result<Vec<_>, _>>()
        .map(Json)
}

pub async fn get_template(
    CurrentUser(principal): CurrentUser,
    State(state): State<AppState>,
    Path(id_or_slug): Path<String>,
) -> Result<Json<TemplateRecord>, AppError> {
    if !principal.has_global_permission("server.view")
        && !principal.has_global_permission("server.create")
        && !principal.has_global_permission("template.manage")
    {
        return Err(AppError::Forbidden(
            "missing permission server.view, server.create, or template.manage".to_string(),
        ));
    }
    let row = if let Ok(uuid) = Uuid::parse_str(id_or_slug.trim()) {
        sqlx::query(
            "SELECT id, slug, name, category, source, yaml_spec, parsed_spec, created_at, updated_at FROM templates WHERE id = $1",
        )
        .bind(uuid)
        .fetch_optional(&state.db)
        .await?
    } else {
        sqlx::query(
            "SELECT id, slug, name, category, source, yaml_spec, parsed_spec, created_at, updated_at FROM templates WHERE slug = $1",
        )
        .bind(id_or_slug.trim())
        .fetch_optional(&state.db)
        .await?
    }
    .ok_or_else(|| AppError::NotFound("template not found".to_string()))?;

    Ok(Json(row_to_template(&row)?))
}

pub async fn create_template(
    CurrentUser(principal): CurrentUser,
    State(state): State<AppState>,
    Json(req): Json<CreateTemplateRequest>,
) -> Result<Json<TemplateRecord>, AppError> {
    if !principal.has_global_permission("template.manage") {
        return Err(AppError::Forbidden(
            "missing permission template.manage".to_string(),
        ));
    }
    let tpl = GameTemplate::from_yaml(&req.yaml)?;
    let record = upsert_template(&state.db, &req.yaml, &tpl).await?;
    record_audit(
        &state.db,
        Some(principal.user_id),
        "template.upsert",
        "template",
        Some(&record.id.to_string()),
        serde_json::json!({ "slug": record.slug }),
    )
    .await;
    Ok(Json(record))
}

pub async fn import_pterodactyl(
    CurrentUser(principal): CurrentUser,
    State(state): State<AppState>,
    Json(req): Json<ImportPterodactylRequest>,
) -> Result<Json<TemplateRecord>, AppError> {
    if !principal.has_global_permission("egg.import")
        && !principal.has_global_permission("template.manage")
    {
        return Err(AppError::Forbidden(
            "missing permission egg.import".to_string(),
        ));
    }
    let tpl = convert_pterodactyl_egg_to_template(&req.egg_json)?;
    if !req.overwrite {
        let existing = sqlx::query("SELECT id FROM templates WHERE slug = $1")
            .bind(&tpl.metadata.id)
            .fetch_optional(&state.db)
            .await?;
        if existing.is_some() {
            return Err(AppError::Conflict(format!(
                "template '{}' already exists; pass overwrite=true to replace",
                tpl.metadata.id
            )));
        }
    }
    let yaml_spec = tpl.to_yaml()?;
    let record = upsert_template(&state.db, &yaml_spec, &tpl).await?;
    record_audit(
        &state.db,
        Some(principal.user_id),
        "template.import_pterodactyl",
        "template",
        Some(&record.id.to_string()),
        serde_json::json!({ "slug": record.slug }),
    )
    .await;
    Ok(Json(record))
}

pub async fn delete_template(
    CurrentUser(principal): CurrentUser,
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
) -> Result<Json<serde_json::Value>, AppError> {
    if !principal.has_global_permission("template.manage") {
        return Err(AppError::Forbidden(
            "missing permission template.manage".to_string(),
        ));
    }
    let res = match sqlx::query("DELETE FROM templates WHERE id = $1")
        .bind(id)
        .execute(&state.db)
        .await
    {
        Ok(res) => res,
        Err(err) if is_pg_error_code(&err, "23503") => {
            return Err(AppError::Conflict(
                "template is in use by existing servers".to_string(),
            ));
        }
        Err(err) => return Err(err.into()),
    };
    if res.rows_affected() == 0 {
        return Err(AppError::NotFound("template not found".to_string()));
    }
    record_audit(
        &state.db,
        Some(principal.user_id),
        "template.delete",
        "template",
        Some(&id.to_string()),
        serde_json::json!({}),
    )
    .await;
    Ok(Json(serde_json::json!({ "deleted": true })))
}
