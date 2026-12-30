use std::collections::HashMap;
use std::pin::Pin;
use std::sync::Arc;

use async_trait::async_trait;
use futures::Stream;
use halcyon_core::{
    ClusterNode, FileEntry, GameTemplate, PortProtocol, PowerAction, RuntimeKind, Server,
    ServerStats, ServerStatus,
};
use thiserror::Error;
use uuid::Uuid;

#[derive(Debug, Error)]
pub enum RuntimeError {
    #[error("kubernetes client unavailable: {0}")]
    ClusterUnavailable(String),
    #[error("kubernetes API error: {0}")]
    Kube(#[from] kube::Error),
    #[error("not implemented yet: {0}")]
    NotImplemented(String),
    #[error("workload not ready: {0}")]
    WorkloadNotReady(String),
    #[error("not found: {0}")]
    NotFound(String),
    #[error("payload too large: {0}")]
    PayloadTooLarge(String),
    #[error("invalid runtime state: {0}")]
    InvalidState(String),
    #[error("io error: {0}")]
    Io(String),
}

impl RuntimeError {
    /// Returns `(http_status_code, message)` when this error wraps a Kubernetes API error response.
    pub fn kube_api_status(&self) -> Option<(u16, &str)> {
        if let Self::Kube(kube::Error::Api(ae)) = self {
            Some((ae.code, ae.message.as_str()))
        } else {
            None
        }
    }
}

#[derive(Debug, Clone)]
pub struct RuntimePortStatus {
    pub name: String,
    pub port: i32,
    pub protocol: PortProtocol,
    pub external_ip: Option<String>,
    pub external_port: Option<i32>,
}

#[derive(Debug, Clone)]
pub struct ServerRuntimeState {
    pub status: ServerStatus,
    pub status_message: Option<String>,
    pub active_node: Option<String>,
    pub ports: Vec<RuntimePortStatus>,
}

#[derive(Debug, Clone, Default)]
pub struct VolumeSnapshotStatus {
    pub ready_to_use: bool,
    pub restore_size_bytes: Option<i64>,
    pub error: Option<String>,
}

/// What a game takes over from Halcyon right before it starts. `None` leaves that part alone.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GameFiles {
    pub settings: Option<GameSettingsFile>,
    pub icon: Option<GameIcon>,
}

/// Lines for the settings file of the game, written once per revision.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GameSettingsFile {
    pub revision: Uuid,
    pub content: String,
}

/// Picture for the server list of the game.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GameIcon {
    /// `None` is the default picture, which never replaces one somebody put there.
    pub revision: Option<Uuid>,
    pub png: Vec<u8>,
}

pub type LogByteStream = Pin<Box<dyn Stream<Item = Result<String, RuntimeError>> + Send>>;

/// Where a console log stream starts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LogStart {
    /// The last `n` lines, then follow. Used when a console first attaches.
    Tail(i64),
    /// Only lines written in the last `n` seconds, then follow. Used to re-attach after a
    /// stream ended, so a stopped container's output is not replayed again.
    SinceSeconds(i64),
}

#[async_trait]
pub trait WorkloadDriver: Send + Sync {
    fn kind(&self) -> RuntimeKind;

    fn is_implemented(&self) -> bool {
        true
    }

    async fn ensure_server(
        &self,
        server: &Server,
        template: &GameTemplate,
    ) -> Result<(), RuntimeError>;

    async fn delete_server(&self, server: &Server) -> Result<(), RuntimeError>;

    /// Puts these files ready for the next start of the game; a running game does not notice.
    async fn put_game_files(
        &self,
        _server: &Server,
        _files: &GameFiles,
    ) -> Result<(), RuntimeError> {
        Ok(())
    }

    async fn power_action(
        &self,
        server: &Server,
        template: &GameTemplate,
        action: PowerAction,
    ) -> Result<(), RuntimeError>;

    async fn reinstall_server(
        &self,
        _server: &Server,
        _template: &GameTemplate,
    ) -> Result<(), RuntimeError> {
        Err(RuntimeError::NotImplemented(format!(
            "reinstall not implemented for {}",
            self.kind().as_str()
        )))
    }

    async fn get_status(&self, server: &Server) -> Result<ServerRuntimeState, RuntimeError>;

    async fn list_namespace_runtime_states(
        &self,
        _namespace: &str,
    ) -> Result<HashMap<Uuid, ServerRuntimeState>, RuntimeError> {
        Ok(HashMap::new())
    }

    async fn get_stats(&self, _server: &Server) -> Result<ServerStats, RuntimeError> {
        Err(RuntimeError::NotImplemented(format!(
            "stats not implemented for {}",
            self.kind().as_str()
        )))
    }

    async fn list_nodes(&self) -> Result<Vec<ClusterNode>, RuntimeError>;

    async fn stream_logs(
        &self,
        server: &Server,
        start: LogStart,
    ) -> Result<LogByteStream, RuntimeError>;

    async fn get_logs(&self, _server: &Server, _tail_lines: i64) -> Result<String, RuntimeError> {
        Err(RuntimeError::NotImplemented(format!(
            "logs fetch not implemented for {}",
            self.kind().as_str()
        )))
    }

    async fn send_stdin(&self, server: &Server, command: &str) -> Result<(), RuntimeError>;

    async fn list_files(
        &self,
        server: &Server,
        template: &GameTemplate,
        rel_path: &str,
    ) -> Result<Vec<FileEntry>, RuntimeError>;

    async fn read_file(
        &self,
        server: &Server,
        template: &GameTemplate,
        rel_path: &str,
    ) -> Result<String, RuntimeError>;

    async fn read_file_bytes(
        &self,
        _server: &Server,
        _template: &GameTemplate,
        _rel_path: &str,
    ) -> Result<Vec<u8>, RuntimeError> {
        Err(RuntimeError::NotImplemented(format!(
            "binary file download not implemented for {}",
            self.kind().as_str()
        )))
    }

    async fn write_file(
        &self,
        server: &Server,
        template: &GameTemplate,
        rel_path: &str,
        content: &str,
    ) -> Result<(), RuntimeError>;

    async fn write_file_bytes(
        &self,
        _server: &Server,
        _template: &GameTemplate,
        _rel_path: &str,
        _data: &[u8],
    ) -> Result<(), RuntimeError> {
        Err(RuntimeError::NotImplemented(format!(
            "binary file upload not implemented for {}",
            self.kind().as_str()
        )))
    }

    async fn delete_file(
        &self,
        server: &Server,
        template: &GameTemplate,
        rel_path: &str,
    ) -> Result<(), RuntimeError>;

    async fn mkdir(
        &self,
        _server: &Server,
        _template: &GameTemplate,
        _rel_path: &str,
    ) -> Result<(), RuntimeError> {
        Err(RuntimeError::NotImplemented(format!(
            "mkdir not implemented for {}",
            self.kind().as_str()
        )))
    }

    async fn rename_file(
        &self,
        _server: &Server,
        _template: &GameTemplate,
        _from: &str,
        _to: &str,
    ) -> Result<(), RuntimeError> {
        Err(RuntimeError::NotImplemented(format!(
            "rename not implemented for {}",
            self.kind().as_str()
        )))
    }

    async fn compress_files(
        &self,
        _server: &Server,
        _template: &GameTemplate,
        _paths: &[String],
        _dest: &str,
    ) -> Result<(), RuntimeError> {
        Err(RuntimeError::NotImplemented(format!(
            "compress not implemented for {}",
            self.kind().as_str()
        )))
    }

    async fn extract_archive(
        &self,
        _server: &Server,
        _template: &GameTemplate,
        _archive: &str,
        _dest: &str,
    ) -> Result<(), RuntimeError> {
        Err(RuntimeError::NotImplemented(format!(
            "extract not implemented for {}",
            self.kind().as_str()
        )))
    }

    async fn create_volume_snapshot(
        &self,
        _server: &Server,
        _snapshot_name: &str,
    ) -> Result<(), RuntimeError> {
        Err(RuntimeError::NotImplemented(format!(
            "volume snapshots not implemented for {}",
            self.kind().as_str()
        )))
    }

    async fn delete_volume_snapshot(
        &self,
        _server: &Server,
        _snapshot_name: &str,
    ) -> Result<(), RuntimeError> {
        Err(RuntimeError::NotImplemented(format!(
            "volume snapshot deletion not implemented for {}",
            self.kind().as_str()
        )))
    }

    async fn list_volume_snapshots(
        &self,
        _server: &Server,
    ) -> Result<HashMap<String, VolumeSnapshotStatus>, RuntimeError> {
        Ok(HashMap::new())
    }

    fn render_manifests_yaml(
        &self,
        server: &Server,
        template: &GameTemplate,
    ) -> Result<String, RuntimeError>;
}

#[derive(Clone, Default)]
pub struct DriverRegistry {
    drivers: HashMap<RuntimeKind, Arc<dyn WorkloadDriver>>,
}

impl DriverRegistry {
    pub fn new() -> Self {
        Self {
            drivers: HashMap::new(),
        }
    }

    pub fn register(&mut self, driver: Arc<dyn WorkloadDriver>) {
        self.drivers.insert(driver.kind(), driver);
    }

    pub fn get(&self, kind: RuntimeKind) -> Result<Arc<dyn WorkloadDriver>, RuntimeError> {
        self.drivers.get(&kind).cloned().ok_or_else(|| {
            RuntimeError::NotImplemented(format!("no driver registered for {}", kind.as_str()))
        })
    }
}
