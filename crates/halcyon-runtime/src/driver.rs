use std::collections::HashMap;
use std::pin::Pin;
use std::sync::Arc;

use async_trait::async_trait;
use futures::Stream;
use halcyon_core::{
    ClusterNode, FileEntry, GameTemplate, PowerAction, RuntimeKind, Server, ServerStatus,
};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum RuntimeError {
    #[error("kubernetes client unavailable: {0}")]
    ClusterUnavailable(String),
    #[error("kubernetes API error: {0}")]
    Kube(#[from] kube::Error),
    #[error("not implemented yet: {0}")]
    NotImplemented(String),
    #[error("invalid runtime state: {0}")]
    InvalidState(String),
    #[error("io error: {0}")]
    Io(String),
}

#[derive(Debug, Clone)]
pub struct RuntimePortStatus {
    pub name: String,
    pub port: i32,
    pub external_ip: Option<String>,
    pub external_port: Option<i32>,
}

#[derive(Debug, Clone)]
pub struct ServerRuntimeState {
    pub status: ServerStatus,
    pub active_node: Option<String>,
    pub ports: Vec<RuntimePortStatus>,
}

pub type LogByteStream = Pin<Box<dyn Stream<Item = Result<String, RuntimeError>> + Send>>;

#[async_trait]
pub trait WorkloadDriver: Send + Sync {
    fn kind(&self) -> RuntimeKind;

    async fn ensure_server(
        &self,
        server: &Server,
        template: &GameTemplate,
    ) -> Result<(), RuntimeError>;

    async fn delete_server(&self, server: &Server) -> Result<(), RuntimeError>;

    async fn power_action(
        &self,
        server: &Server,
        template: &GameTemplate,
        action: PowerAction,
    ) -> Result<(), RuntimeError>;

    async fn get_status(&self, server: &Server) -> Result<ServerRuntimeState, RuntimeError>;

    async fn list_nodes(&self) -> Result<Vec<ClusterNode>, RuntimeError>;

    async fn stream_logs(
        &self,
        server: &Server,
        tail_lines: i64,
    ) -> Result<LogByteStream, RuntimeError>;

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

    async fn write_file(
        &self,
        server: &Server,
        template: &GameTemplate,
        rel_path: &str,
        content: &str,
    ) -> Result<(), RuntimeError>;

    async fn delete_file(
        &self,
        server: &Server,
        template: &GameTemplate,
        rel_path: &str,
    ) -> Result<(), RuntimeError>;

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
