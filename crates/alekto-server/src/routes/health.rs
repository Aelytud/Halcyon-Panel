use axum::Json;
use axum::extract::State;
use serde_json::{Value, json};

use crate::error::ApiError;
use crate::state::AppState;

pub async fn healthz() -> Json<Value> {
    Json(json!({ "status": "ok" }))
}

pub async fn readyz(State(state): State<AppState>) -> Result<Json<Value>, ApiError> {
    sqlx::query("SELECT 1").execute(&state.db).await?;
    Ok(Json(json!({ "status": "ready", "database": "ok" })))
}

pub async fn metrics_endpoint(State(state): State<AppState>) -> String {
    state
        .prom_handle
        .as_ref()
        .map(|h| h.render())
        .unwrap_or_default()
}
