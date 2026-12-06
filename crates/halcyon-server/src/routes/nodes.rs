use axum::Json;
use axum::extract::State;
use halcyon_core::{ClusterNode, RuntimeKind};
use halcyon_runtime::RuntimeError;
use serde::Serialize;

use crate::actor::CurrentUser;
use crate::error::AppError;
use crate::state::AppState;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NodesResponse {
    pub cluster_connected: bool,
    pub message: Option<String>,
    pub nodes: Vec<ClusterNode>,
}

pub async fn list_nodes(
    CurrentUser(_principal): CurrentUser,
    State(state): State<AppState>,
) -> Result<Json<NodesResponse>, AppError> {
    let driver = state.drivers.get(RuntimeKind::K8sPod)?;
    match driver.list_nodes().await {
        Ok(nodes) => Ok(Json(NodesResponse {
            cluster_connected: true,
            message: None,
            nodes,
        })),
        Err(RuntimeError::ClusterUnavailable(msg)) => Ok(Json(NodesResponse {
            cluster_connected: false,
            message: Some(msg),
            nodes: Vec::new(),
        })),
        Err(err) => Err(AppError::from(err)),
    }
}
