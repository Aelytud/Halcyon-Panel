use std::collections::HashSet;

use axum::Json;
use axum::extract::State;
use halcyon_core::{ClusterNode, RuntimeKind};
use halcyon_runtime::RuntimeError;
use serde::Serialize;

use crate::actor::CurrentUser;
use crate::error::AppError;
use crate::routes::servers::list_servers;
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
                let Json(servers) =
                    list_servers(CurrentUser(principal), State(state.clone())).await?;
                let visible: HashSet<String> =
                    servers.iter().map(|s| s.server.id.to_string()).collect();
                for node in &mut nodes {
                    hide_internals(node, &visible);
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

/// Whoever is no administrator sees how big and how busy a node is and their own servers on it,
/// not what others run there or how the machine is set up.
fn hide_internals(node: &mut ClusterNode, visible: &HashSet<String>) {
    node.workloads
        .retain(|w| w.server_id.as_ref().is_some_and(|id| visible.contains(id)));
    node.internal_ip = None;
    node.labels.clear();
    node.taints.clear();
    node.kubelet_version = None;
    node.os_image = None;
    node.kernel_version = None;
    node.container_runtime = None;
    node.created_at = None;
    for condition in &mut node.conditions {
        condition.reason = None;
        condition.message = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn others_and_the_machine_stay_hidden() {
        let pod = |name: &str, server: Option<&str>| {
            serde_json::json!({
                "name": name, "namespace": "games", "serverId": server, "serverSlug": null,
                "phase": "Running", "cpuRequestMilli": 1, "memoryRequestBytes": 1,
                "cpuLimitMilli": 1, "memoryLimitBytes": 1
            })
        };
        let mut node: ClusterNode = serde_json::from_value(serde_json::json!({
            "name": "n1", "ready": true, "roles": [], "labels": { "a": "b" },
            "cpuCapacity": "8", "memoryCapacity": "16Gi", "kubeletVersion": "v1",
            "osImage": "os", "internalIp": "10.0.0.1", "cpuRequestedMilli": 3000,
            "workloads": [pod("mine", Some("s1")), pod("theirs", Some("s2")), pod("dns", None)]
        }))
        .unwrap();
        hide_internals(&mut node, &HashSet::from(["s1".to_owned()]));
        let names: Vec<_> = node.workloads.iter().map(|w| w.name.as_str()).collect();
        assert_eq!(names, ["mine"]);
        assert_eq!(node.cpu_requested_milli, 3000);
        assert!(node.labels.is_empty() && node.internal_ip.is_none() && node.os_image.is_none());
    }
}
