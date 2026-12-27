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
    CurrentUser(principal): CurrentUser,
    State(state): State<AppState>,
) -> Result<Json<NodesResponse>, AppError> {
    if !principal.has_global_permission("node.select")
        && !principal.has_global_permission("server.create")
        && !principal.has_global_permission("server.view")
    {
        return Err(AppError::Forbidden(
            "missing permission node.select, server.create, or server.view".to_string(),
        ));
    }
    let driver = state.drivers.get(RuntimeKind::K8sPod)?;
    match driver.list_nodes().await {
        Ok(mut nodes) => {
            if !principal.is_admin() {
                for node in &mut nodes {
                    hide_internals(node);
                }
            }
            Ok(Json(NodesResponse {
                cluster_connected: true,
                message: None,
                nodes,
            }))
        }
        Err(RuntimeError::ClusterUnavailable(msg)) => Ok(Json(NodesResponse {
            cluster_connected: false,
            message: Some(msg),
            nodes: Vec::new(),
        })),
        Err(err) => Err(AppError::from(err)),
    }
}

/// Choosing a node needs its size and load, not the names of everything else that runs there.
fn hide_internals(node: &mut ClusterNode) {
    node.internal_ip = None;
    node.workloads.retain(|w| w.server_id.is_some());
}
