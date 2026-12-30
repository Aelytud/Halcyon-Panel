use std::collections::HashMap;

use chrono::{DateTime, Utc};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum RuntimeKind {
    K8sPod,
    #[serde(rename = "kubevirt")]
    KubeVirt,
    Proxmox,
}

impl RuntimeKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::K8sPod => "k8s-pod",
            Self::KubeVirt => "kubevirt",
            Self::Proxmox => "proxmox",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "k8s-pod" => Some(Self::K8sPod),
            "kubevirt" => Some(Self::KubeVirt),
            "proxmox" => Some(Self::Proxmox),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum SchedulingMode {
    #[default]
    Preferred,
    Pinned,
}

impl SchedulingMode {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Preferred => "preferred",
            Self::Pinned => "pinned",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "preferred" => Some(Self::Preferred),
            "pinned" => Some(Self::Pinned),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "UPPERCASE")]
pub enum PortProtocol {
    #[serde(alias = "tcp")]
    Tcp,
    #[serde(alias = "udp")]
    Udp,
}

impl PortProtocol {
    pub fn as_k8s_str(&self) -> &'static str {
        match self {
            Self::Tcp => "TCP",
            Self::Udp => "UDP",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s.to_ascii_uppercase().as_str() {
            "TCP" => Some(Self::Tcp),
            "UDP" => Some(Self::Udp),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum PortExposure {
    #[default]
    LoadBalancer,
    NodePort,
    HostPort,
    Internal,
}

impl PortExposure {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::LoadBalancer => "loadbalancer",
            Self::NodePort => "nodeport",
            Self::HostPort => "hostport",
            Self::Internal => "internal",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s.to_ascii_lowercase().as_str() {
            "loadbalancer" => Some(Self::LoadBalancer),
            "nodeport" => Some(Self::NodePort),
            "hostport" => Some(Self::HostPort),
            "internal" => Some(Self::Internal),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum OwnerType {
    User,
    Group,
}

impl OwnerType {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::User => "user",
            Self::Group => "group",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "user" => Some(Self::User),
            "group" => Some(Self::Group),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum ServerStatus {
    #[default]
    Stopped,
    Starting,
    Stopping,
    Running,
    Degraded,
    Failed,
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PowerAction {
    Start,
    Stop,
    Restart,
    Kill,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResourceLimits {
    pub cpu_request: String,
    pub memory_request: String,
    pub cpu_limit: String,
    pub memory_limit: String,
}

impl Default for ResourceLimits {
    fn default() -> Self {
        Self {
            cpu_request: "1000m".to_string(),
            memory_request: "2Gi".to_string(),
            cpu_limit: "4000m".to_string(),
            memory_limit: "4Gi".to_string(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ServerPort {
    pub id: Uuid,
    pub server_id: Uuid,
    pub name: String,
    pub port: i32,
    pub protocol: PortProtocol,
    pub exposure: PortExposure,
    pub external_ip: Option<String>,
    pub external_port: Option<i32>,
    #[serde(default)]
    pub load_balancer_id: Option<Uuid>,
    #[serde(default)]
    pub allocated_port: Option<i32>,
}

impl ServerPort {
    /// Permanent public/Service port players connect to (falling back to container port).
    pub fn effective_external_port(&self) -> i32 {
        self.allocated_port
            .or(self.external_port)
            .unwrap_or(self.port)
    }
}

/// Role presets for sharing a server with a user or group without building permission lists by hand.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ServerRole {
    Viewer,
    Operator,
    CoOwner,
    #[default]
    Custom,
}

impl ServerRole {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Viewer => "viewer",
            Self::Operator => "operator",
            Self::CoOwner => "co_owner",
            Self::Custom => "custom",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "viewer" => Some(Self::Viewer),
            "operator" | "admin" => Some(Self::Operator),
            "co_owner" | "coowner" | "superuser" | "owner" => Some(Self::CoOwner),
            "custom" => Some(Self::Custom),
            _ => None,
        }
    }

    /// Concrete permissions expanded for built-in role presets.
    pub fn permissions(self) -> &'static [&'static str] {
        match self {
            Self::Viewer => &["server.view", "server.console.read", "server.files.read"],
            Self::Operator => &[
                "server.view",
                "server.power",
                "server.console.read",
                "server.console.write",
                "server.files.read",
                "server.files.write",
                "server.backups.manage",
                "server.schedules.manage",
                "server.config.edit",
                "server.mods.manage",
                "vm.vnc",
                "vm.snapshot",
            ],
            Self::CoOwner => &[
                "server.view",
                "server.power",
                "server.delete",
                "server.console.read",
                "server.console.write",
                "server.files.read",
                "server.files.write",
                "server.backups.manage",
                "server.schedules.manage",
                "server.config.edit",
                "server.mods.manage",
                "server.access.manage",
                "vm.vnc",
                "vm.snapshot",
                "tokens.manage",
            ],
            Self::Custom => &[],
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Server {
    pub id: Uuid,
    pub name: String,
    pub slug: String,
    pub template_id: Uuid,
    pub template_slug: String,
    pub runtime: RuntimeKind,
    pub owner_type: OwnerType,
    pub owner_user_id: Option<Uuid>,
    pub owner_group_id: Option<Uuid>,
    pub owner_name: Option<String>,
    pub preferred_node: Option<String>,
    pub scheduling_mode: SchedulingMode,
    pub k8s_namespace: String,
    pub storage_class: String,
    pub storage_size_gi: i32,
    pub env_vars: HashMap<String, String>,
    pub resource_limits: ResourceLimits,
    pub status: ServerStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status_message: Option<String>,
    #[serde(default)]
    pub banner_revision: Option<Uuid>,
    #[serde(default)]
    pub icon_revision: Option<Uuid>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image: Option<String>,
    pub active_node: Option<String>,
    pub ports: Vec<ServerPort>,
    /// Name under the DNS zone (`survival` → `survival.play.example.com`).
    #[serde(default)]
    pub dns_name: Option<String>,
    /// Also publish the name on the internet (Cloudflare).
    #[serde(default)]
    pub dns_public: bool,
    /// SRV service from the template (`minecraft` → `_minecraft._tcp`).
    #[serde(default)]
    pub dns_srv_service: Option<String>,
    /// Port (by name) the SRV record points at.
    #[serde(default)]
    pub dns_srv_port: Option<String>,
    /// Selected `LoadBalancer` endpoint ID when using multi-LB pools.
    #[serde(default)]
    pub load_balancer_id: Option<Uuid>,
    #[serde(default)]
    pub load_balancer_name: Option<String>,
    /// Internal IP + sharing key passed to the Kubernetes driver (never serialized into player responses when internal IPs are hidden).
    #[serde(default, skip_serializing)]
    pub load_balancer_internal_ip: Option<String>,
    #[serde(default, skip_serializing)]
    pub load_balancer_sharing_key: Option<String>,
    #[serde(default)]
    pub dns_domain_id: Option<Uuid>,
    #[serde(default)]
    pub dns_fqdn: Option<String>,
    #[serde(default)]
    pub quota_exempt: bool,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ServerStats {
    pub available: bool,
    pub message: Option<String>,
    pub cpu_millicores: Option<u64>,
    pub memory_bytes: Option<u64>,
    pub restart_count: i32,
    pub started_at: Option<DateTime<Utc>>,
    /// Address inside the cluster to ask the game at; not for clients.
    #[serde(skip)]
    pub game_ip: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub game: Option<GameInfo>,
}

/// What a running game says about itself, as in its own server list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct GameInfo {
    pub version: Option<String>,
    pub players: Option<u32>,
    pub max_players: Option<u32>,
    pub map: Option<String>,
    pub description: Option<String>,
    /// Names of players that are on; games name only some of them, or none.
    pub online: Vec<String>,
    pub mods: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BackupRecord {
    pub id: Uuid,
    pub server_id: Uuid,
    pub name: String,
    pub backend: String,
    pub snapshot_name: Option<String>,
    pub size_bytes: Option<i64>,
    pub status: String,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScheduleRecord {
    pub id: Uuid,
    pub server_id: Uuid,
    pub name: String,
    pub cron_expr: String,
    /// IANA time zone whose clock the schedule follows.
    pub timezone: String,
    pub action: String,
    pub payload: serde_json::Value,
    pub enabled: bool,
    pub last_run_at: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AuditLogRecord {
    pub id: Uuid,
    pub actor_user_id: Option<Uuid>,
    pub actor_username: Option<String>,
    pub action: String,
    pub target_type: String,
    pub target_id: Option<String>,
    pub metadata: serde_json::Value,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModEntry {
    pub name: String,
    pub path: String,
    pub size: u64,
    pub modified: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct User {
    pub id: Uuid,
    pub authentik_uid: String,
    pub username: String,
    pub email: Option<String>,
    pub display_name: Option<String>,
    /// `None` for someone who never signed in.
    pub last_login_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Group {
    pub id: Uuid,
    pub authentik_group_name: String,
    pub display_name: String,
    pub synced_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Role {
    pub id: Uuid,
    pub name: String,
    pub description: Option<String>,
    pub permissions: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AuthentikRoleMapping {
    pub id: Uuid,
    pub authentik_group_name: String,
    pub role_id: Uuid,
    pub role_name: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClusterNode {
    pub name: String,
    pub ready: bool,
    pub roles: Vec<String>,
    pub labels: HashMap<String, String>,
    pub cpu_capacity: String,
    pub memory_capacity: String,
    pub kubelet_version: Option<String>,
    pub os_image: Option<String>,
    /// What the scheduler may hand out (capacity minus system reservations), in millicores.
    #[serde(default)]
    pub cpu_allocatable_milli: u64,
    #[serde(default)]
    pub memory_allocatable_bytes: u64,
    /// Sum of the requests of every running or pending pod on the node. This, not live use,
    /// decides whether another server fits ("Insufficient cpu").
    #[serde(default)]
    pub cpu_requested_milli: u64,
    #[serde(default)]
    pub memory_requested_bytes: u64,
    /// Live use from metrics-server, when it is installed.
    #[serde(default)]
    pub cpu_usage_milli: Option<u64>,
    #[serde(default)]
    pub memory_usage_bytes: Option<u64>,
    /// Pods on the node, largest CPU reservation first.
    #[serde(default)]
    pub workloads: Vec<NodeWorkload>,
    /// Address the node is reached at inside the network.
    #[serde(default)]
    pub internal_ip: Option<String>,
    #[serde(default)]
    pub kernel_version: Option<String>,
    #[serde(default)]
    pub container_runtime: Option<String>,
    #[serde(default)]
    pub architecture: Option<String>,
    /// When the node joined the cluster (RFC 3339).
    #[serde(default)]
    pub created_at: Option<String>,
    /// When the node last turned Ready (RFC 3339): roughly its uptime.
    #[serde(default)]
    pub ready_since: Option<String>,
    /// How many pods the node accepts.
    #[serde(default)]
    pub pods_allocatable: u64,
    #[serde(default)]
    pub ephemeral_storage_capacity_bytes: Option<u64>,
    #[serde(default)]
    pub ephemeral_storage_allocatable_bytes: Option<u64>,
    /// Pressure and readiness conditions as Kubernetes reports them.
    #[serde(default)]
    pub conditions: Vec<NodeCondition>,
    /// Taints, as `key=value:Effect`.
    #[serde(default)]
    pub taints: Vec<String>,
}

/// One node condition, such as `Ready`, `MemoryPressure`, `DiskPressure` or `PIDPressure`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NodeCondition {
    pub kind: String,
    pub status: String,
    pub reason: Option<String>,
    pub message: Option<String>,
    pub since: Option<String>,
}

/// One pod on a node and what it reserves.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NodeWorkload {
    pub name: String,
    pub namespace: String,
    /// Set when the pod belongs to a Halcyon server.
    pub server_id: Option<String>,
    pub server_slug: Option<String>,
    pub phase: String,
    pub cpu_request_milli: u64,
    pub memory_request_bytes: u64,
    pub cpu_limit_milli: u64,
    pub memory_limit_bytes: u64,
    /// Container restarts summed over the pod.
    #[serde(default)]
    pub restarts: u32,
    /// When the pod started (RFC 3339).
    #[serde(default)]
    pub started_at: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FileEntry {
    pub name: String,
    pub path: String,
    pub is_dir: bool,
    pub size: u64,
    pub modified: Option<String>,
}

/// Converts an arbitrary name into a Kubernetes-safe DNS label slug.
pub fn slugify(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut prev_dash = false;
    for ch in input.chars() {
        let lower = ch.to_ascii_lowercase();
        if lower.is_ascii_alphanumeric() {
            out.push(lower);
            prev_dash = false;
        } else if !prev_dash && !out.is_empty() {
            out.push('-');
            prev_dash = true;
        }
    }
    while out.ends_with('-') {
        out.pop();
    }
    if out.len() > 48 {
        out.truncate(48);
        while out.ends_with('-') {
            out.pop();
        }
    }
    if out.is_empty() {
        "server".to_string()
    } else {
        out
    }
}
