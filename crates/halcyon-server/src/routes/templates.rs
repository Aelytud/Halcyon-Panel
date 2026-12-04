use axum::Json;
use axum::extract::{Path, State};
use chrono::{DateTime, Utc};
use halcyon_core::{GameTemplate, convert_pterodactyl_egg_to_template};
use serde::{Deserialize, Serialize};
use sqlx::Row;
use uuid::Uuid;

use crate::auth::AuthPrincipal;
use crate::error::ApiError;
use crate::state::AppState;

#[derive(Serialize)]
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
pub struct CreateTemplateRequest {
    pub yaml: String,
}

#[derive(Deserialize)]
pub struct ImportPterodactylRequest {
    pub egg_json: String,
}

fn row_to_template(row: &sqlx::postgres::PgRow) -> Result<TemplateRecord, ApiError> {
    let yaml_spec: String = row.get("yaml_spec");
    let parsed_val: serde_json::Value = row.get("parsed_spec");
    let spec: GameTemplate = serde_json::from_value(parsed_val)
        .map_err(|e| ApiError::Internal(format!("corrupt template JSON: {e}")))?;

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
) -> Result<TemplateRecord, ApiError> {
    let parsed_json = serde_json::to_value(tpl).map_err(|e| ApiError::Internal(e.to_string()))?;
    let row = sqlx::query(
        r#"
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
        "#,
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
    AuthPrincipal(_principal): AuthPrincipal,
    State(state): State<AppState>,
) -> Result<Json<Vec<TemplateRecord>>, ApiError> {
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

pub async fn create_template(
    AuthPrincipal(principal): AuthPrincipal,
    State(state): State<AppState>,
    Json(req): Json<CreateTemplateRequest>,
) -> Result<Json<TemplateRecord>, ApiError> {
    if !principal.has_global_permission("template.manage") {
        return Err(ApiError::Forbidden(
            "missing permission template.manage".to_string(),
        ));
    }
    let tpl = GameTemplate::from_yaml(&req.yaml)?;
    let record = upsert_template(&state.db, &req.yaml, &tpl).await?;
    Ok(Json(record))
}

pub async fn import_pterodactyl(
    AuthPrincipal(principal): AuthPrincipal,
    State(state): State<AppState>,
    Json(req): Json<ImportPterodactylRequest>,
) -> Result<Json<TemplateRecord>, ApiError> {
    if !principal.has_global_permission("egg.import")
        && !principal.has_global_permission("template.manage")
    {
        return Err(ApiError::Forbidden(
            "missing permission egg.import".to_string(),
        ));
    }
    let tpl = convert_pterodactyl_egg_to_template(&req.egg_json)?;
    let yaml_spec = tpl.to_yaml()?;
    let record = upsert_template(&state.db, &yaml_spec, &tpl).await?;
    Ok(Json(record))
}

pub async fn delete_template(
    AuthPrincipal(principal): AuthPrincipal,
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
) -> Result<Json<serde_json::Value>, ApiError> {
    if !principal.has_global_permission("template.manage") {
        return Err(ApiError::Forbidden(
            "missing permission template.manage".to_string(),
        ));
    }
    let res = sqlx::query("DELETE FROM templates WHERE id = $1")
        .bind(id)
        .execute(&state.db)
        .await?;
    if res.rows_affected() == 0 {
        return Err(ApiError::NotFound("template not found".to_string()));
    }
    Ok(Json(serde_json::json!({ "deleted": true })))
}
