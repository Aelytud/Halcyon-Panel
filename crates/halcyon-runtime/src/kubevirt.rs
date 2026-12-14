use async_trait::async_trait;
use halcyon_core::{ClusterNode, FileEntry, GameTemplate, PowerAction, RuntimeKind, Server};
use serde::{Deserialize, Serialize};

use crate::driver::{LogByteStream, LogStart, RuntimeError, ServerRuntimeState, WorkloadDriver};

/// `KubeVirt` `VirtualMachine` CRD manifest stub (Phase 3 full implementation).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KubeVirtVmManifest {
    pub api_version: String,
    pub kind: String,
    pub name: String,
    pub namespace: String,
    pub image: String,
    pub preferred_node: Option<String>,
    pub running: bool,
}

#[derive(Default)]
pub struct KubeVirtDriver;

impl KubeVirtDriver {
    pub fn new() -> Self {
        Self
    }

    pub fn build_vm_stub(server: &Server, template: &GameTemplate) -> KubeVirtVmManifest {
        KubeVirtVmManifest {
            api_version: "kubevirt.io/v1".to_string(),
            kind: "VirtualMachine".to_string(),
            name: format!("halcyon-vm-{}", server.slug),
            namespace: server.k8s_namespace.clone(),
            image: template.spec.image.default.clone(),
            preferred_node: server.preferred_node.clone(),
            running: false,
        }
    }
}

#[async_trait]
impl WorkloadDriver for KubeVirtDriver {
    fn kind(&self) -> RuntimeKind {
        RuntimeKind::KubeVirt
    }

    fn is_implemented(&self) -> bool {
        false
    }

    async fn ensure_server(&self, _s: &Server, _t: &GameTemplate) -> Result<(), RuntimeError> {
        Err(RuntimeError::NotImplemented(
            "Phase 3: KubeVirt VirtualMachine + CDI + noVNC driver".to_string(),
        ))
    }

    async fn delete_server(&self, _s: &Server) -> Result<(), RuntimeError> {
        Err(RuntimeError::NotImplemented(
            "Phase 3: KubeVirt VirtualMachine deletion".to_string(),
        ))
    }

    async fn power_action(
        &self,
        _s: &Server,
        _t: &GameTemplate,
        _a: PowerAction,
    ) -> Result<(), RuntimeError> {
        Err(RuntimeError::NotImplemented(
            "Phase 3: KubeVirt VM power actions".to_string(),
        ))
    }

    async fn get_status(&self, _s: &Server) -> Result<ServerRuntimeState, RuntimeError> {
        Err(RuntimeError::NotImplemented(
            "Phase 3: KubeVirt VM status".to_string(),
        ))
    }

    async fn list_nodes(&self) -> Result<Vec<ClusterNode>, RuntimeError> {
        Ok(Vec::new())
    }

    async fn stream_logs(
        &self,
        _s: &Server,
        _start: LogStart,
    ) -> Result<LogByteStream, RuntimeError> {
        Err(RuntimeError::NotImplemented(
            "Phase 3: KubeVirt serial console streaming".to_string(),
        ))
    }

    async fn send_stdin(&self, _s: &Server, _c: &str) -> Result<(), RuntimeError> {
        Err(RuntimeError::NotImplemented(
            "Phase 3: KubeVirt serial stdin".to_string(),
        ))
    }

    async fn list_files(
        &self,
        _s: &Server,
        _t: &GameTemplate,
        _p: &str,
    ) -> Result<Vec<FileEntry>, RuntimeError> {
        Err(RuntimeError::NotImplemented(
            "Phase 3: KubeVirt guest agent file access".to_string(),
        ))
    }

    async fn read_file(
        &self,
        _s: &Server,
        _t: &GameTemplate,
        _p: &str,
    ) -> Result<String, RuntimeError> {
        Err(RuntimeError::NotImplemented(
            "Phase 3: KubeVirt guest file read".to_string(),
        ))
    }

    async fn write_file(
        &self,
        _s: &Server,
        _t: &GameTemplate,
        _p: &str,
        _c: &str,
    ) -> Result<(), RuntimeError> {
        Err(RuntimeError::NotImplemented(
            "Phase 3: KubeVirt guest file write".to_string(),
        ))
    }

    async fn delete_file(
        &self,
        _s: &Server,
        _t: &GameTemplate,
        _p: &str,
    ) -> Result<(), RuntimeError> {
        Err(RuntimeError::NotImplemented(
            "Phase 3: KubeVirt guest file delete".to_string(),
        ))
    }

    fn render_manifests_yaml(
        &self,
        server: &Server,
        template: &GameTemplate,
    ) -> Result<String, RuntimeError> {
        serde_yaml_ng::to_string(&Self::build_vm_stub(server, template))
            .map_err(|e| RuntimeError::InvalidState(e.to_string()))
    }
}
