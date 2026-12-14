use async_trait::async_trait;
use halcyon_core::{ClusterNode, FileEntry, GameTemplate, PowerAction, RuntimeKind, Server};

use crate::driver::{LogByteStream, LogStart, RuntimeError, ServerRuntimeState, WorkloadDriver};

/// Optional Proxmox VE native VM driver (Phase 3) to run heavy Windows VMs
/// directly on physical Proxmox hosts without nested KVM overhead.
#[derive(Default)]
pub struct ProxmoxDriver;

impl ProxmoxDriver {
    pub fn new() -> Self {
        Self
    }
}

#[async_trait]
impl WorkloadDriver for ProxmoxDriver {
    fn kind(&self) -> RuntimeKind {
        RuntimeKind::Proxmox
    }

    fn is_implemented(&self) -> bool {
        false
    }

    async fn ensure_server(&self, _s: &Server, _t: &GameTemplate) -> Result<(), RuntimeError> {
        Err(RuntimeError::NotImplemented(
            "Phase 3: Proxmox VE native VM driver".to_string(),
        ))
    }

    async fn delete_server(&self, _s: &Server) -> Result<(), RuntimeError> {
        Err(RuntimeError::NotImplemented(
            "Phase 3: Proxmox VE native VM deletion".to_string(),
        ))
    }

    async fn power_action(
        &self,
        _s: &Server,
        _t: &GameTemplate,
        _a: PowerAction,
    ) -> Result<(), RuntimeError> {
        Err(RuntimeError::NotImplemented(
            "Phase 3: Proxmox VE VM power actions".to_string(),
        ))
    }

    async fn get_status(&self, _s: &Server) -> Result<ServerRuntimeState, RuntimeError> {
        Err(RuntimeError::NotImplemented(
            "Phase 3: Proxmox VE VM status".to_string(),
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
            "Phase 3: Proxmox VE console".to_string(),
        ))
    }

    async fn send_stdin(&self, _s: &Server, _c: &str) -> Result<(), RuntimeError> {
        Err(RuntimeError::NotImplemented(
            "Phase 3: Proxmox VE stdin".to_string(),
        ))
    }

    async fn list_files(
        &self,
        _s: &Server,
        _t: &GameTemplate,
        _p: &str,
    ) -> Result<Vec<FileEntry>, RuntimeError> {
        Err(RuntimeError::NotImplemented(
            "Phase 3: Proxmox VE file access".to_string(),
        ))
    }

    async fn read_file(
        &self,
        _s: &Server,
        _t: &GameTemplate,
        _p: &str,
    ) -> Result<String, RuntimeError> {
        Err(RuntimeError::NotImplemented(
            "Phase 3: Proxmox VE file read".to_string(),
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
            "Phase 3: Proxmox VE file write".to_string(),
        ))
    }

    async fn delete_file(
        &self,
        _s: &Server,
        _t: &GameTemplate,
        _p: &str,
    ) -> Result<(), RuntimeError> {
        Err(RuntimeError::NotImplemented(
            "Phase 3: Proxmox VE file delete".to_string(),
        ))
    }

    fn render_manifests_yaml(
        &self,
        server: &Server,
        _template: &GameTemplate,
    ) -> Result<String, RuntimeError> {
        Ok(format!(
            "# Proxmox VE VM target (Phase 3)\n# server: {}\n# preferredNode: {}\n",
            server.slug,
            server.preferred_node.as_deref().unwrap_or("auto")
        ))
    }
}
