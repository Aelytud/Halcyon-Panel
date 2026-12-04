use std::collections::BTreeMap;

use async_trait::async_trait;
use futures::{AsyncBufReadExt, TryStreamExt};
use halcyon_core::{
    ClusterNode, FileEntry, GameTemplate, PortExposure, PowerAction, RuntimeKind, SchedulingMode,
    Server, ServerStatus,
};
use k8s_openapi::api::apps::v1::{StatefulSet, StatefulSetSpec};
use k8s_openapi::api::core::v1::{
    Affinity, Container, ContainerPort, EnvVar, Node, NodeAffinity, NodeSelector,
    NodeSelectorRequirement, NodeSelectorTerm, PersistentVolumeClaim, PersistentVolumeClaimSpec,
    Pod, PodSpec, PodTemplateSpec, PreferredSchedulingTerm, ResourceRequirements, Service,
    ServicePort, ServiceSpec, Volume, VolumeMount, VolumeResourceRequirements,
};
use k8s_openapi::apimachinery::pkg::api::resource::Quantity;
use k8s_openapi::apimachinery::pkg::apis::meta::v1::{LabelSelector, ObjectMeta};
use k8s_openapi::apimachinery::pkg::util::intstr::IntOrString;
use kube::api::{AttachParams, DeleteParams, ListParams, LogParams, Patch, PatchParams};
use kube::{Api, Client};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::sync::OnceCell;
use tracing::{info, warn};

use crate::driver::{
    LogByteStream, RuntimeError, RuntimePortStatus, ServerRuntimeState, WorkloadDriver,
};

pub struct K8sPodDriver {
    client: OnceCell<Option<Client>>,
    default_namespace: String,
}

impl K8sPodDriver {
    pub fn new(default_namespace: String) -> Self {
        Self {
            client: OnceCell::new(),
            default_namespace,
        }
    }

    pub async fn try_client(&self) -> Result<Client, RuntimeError> {
        let maybe_client = self
            .client
            .get_or_init(|| async {
                match Client::try_default().await {
                    Ok(c) => Some(c),
                    Err(err) => {
                        warn!("kubernetes client not configured (running in degraded/offline mode): {err}");
                        None
                    }
                }
            })
            .await;

        maybe_client.clone().ok_or_else(|| {
            RuntimeError::ClusterUnavailable(
                "no in-cluster config or kubeconfig available".to_string(),
            )
        })
    }

    fn resource_name(server: &Server) -> String {
        let short_id = server.id.to_string();
        let prefix = &short_id[..8];
        let mut name = format!("halcyon-{}-{}", server.slug, prefix);
        if name.len() > 63 {
            name.truncate(63);
            while name.ends_with('-') {
                name.pop();
            }
        }
        name
    }

    fn pod_name(server: &Server) -> String {
        format!("{}-0", Self::resource_name(server))
    }

    fn base_labels(server: &Server) -> BTreeMap<String, String> {
        let mut labels = BTreeMap::new();
        labels.insert(
            "app.kubernetes.io/managed-by".to_string(),
            "halcyon".to_string(),
        );
        labels.insert("halcyon.io/server-id".to_string(), server.id.to_string());
        labels.insert("halcyon.io/server-slug".to_string(), server.slug.clone());
        labels.insert(
            "halcyon.io/template".to_string(),
            server.template_slug.clone(),
        );
        labels
    }

    fn namespace(&self, server: &Server) -> String {
        if server.k8s_namespace.trim().is_empty() {
            self.default_namespace.clone()
        } else {
            server.k8s_namespace.clone()
        }
    }
}

pub fn build_pvc(server: &Server, template: &GameTemplate) -> PersistentVolumeClaim {
    let name = format!("{}-data", K8sPodDriver::resource_name(server));
    let labels = K8sPodDriver::base_labels(server);
    let storage_class = if server.storage_class.trim().is_empty() {
        template.spec.storage.storage_class.clone()
    } else {
        server.storage_class.clone()
    };
    let size_gi = server.storage_size_gi.max(1);

    let mut requests = BTreeMap::new();
    requests.insert("storage".to_string(), Quantity(format!("{size_gi}Gi")));

    PersistentVolumeClaim {
        metadata: ObjectMeta {
            name: Some(name),
            namespace: Some(server.k8s_namespace.clone()),
            labels: Some(labels),
            ..Default::default()
        },
        spec: Some(PersistentVolumeClaimSpec {
            access_modes: Some(vec!["ReadWriteOnce".to_string()]),
            storage_class_name: Some(storage_class),
            resources: Some(VolumeResourceRequirements {
                requests: Some(requests),
                ..Default::default()
            }),
            ..Default::default()
        }),
        ..Default::default()
    }
}

pub fn build_services(server: &Server, template: &GameTemplate) -> Vec<Service> {
    let base_name = K8sPodDriver::resource_name(server);
    let mut selector = BTreeMap::new();
    selector.insert("halcyon.io/server-id".to_string(), server.id.to_string());
    let labels = K8sPodDriver::base_labels(server);

    let ports_source: Vec<(String, i32, String, PortExposure)> = if server.ports.is_empty() {
        template
            .spec
            .ports
            .iter()
            .map(|p| {
                (
                    p.name.clone(),
                    p.port,
                    p.protocol.as_k8s_str().to_string(),
                    p.exposure,
                )
            })
            .collect()
    } else {
        server
            .ports
            .iter()
            .map(|p| {
                (
                    p.name.clone(),
                    p.port,
                    p.protocol.as_k8s_str().to_string(),
                    p.exposure,
                )
            })
            .collect()
    };

    let mut external_ports = Vec::new();
    let mut nodeport_ports = Vec::new();
    let mut internal_ports = Vec::new();

    for (name, port, proto, exposure) in ports_source {
        let sp = ServicePort {
            name: Some(name),
            port,
            target_port: Some(IntOrString::Int(port)),
            protocol: Some(proto),
            ..Default::default()
        };
        match exposure {
            PortExposure::LoadBalancer => external_ports.push(sp),
            PortExposure::NodePort | PortExposure::HostPort => nodeport_ports.push(sp),
            PortExposure::Internal => internal_ports.push(sp),
        }
    }

    let mut services = Vec::new();
    if !external_ports.is_empty() {
        services.push(Service {
            metadata: ObjectMeta {
                name: Some(format!("{base_name}-lb")),
                namespace: Some(server.k8s_namespace.clone()),
                labels: Some(labels.clone()),
                ..Default::default()
            },
            spec: Some(ServiceSpec {
                type_: Some("LoadBalancer".to_string()),
                selector: Some(selector.clone()),
                ports: Some(external_ports),
                external_traffic_policy: Some("Local".to_string()),
                ..Default::default()
            }),
            ..Default::default()
        });
    }

    if !nodeport_ports.is_empty() {
        services.push(Service {
            metadata: ObjectMeta {
                name: Some(format!("{base_name}-np")),
                namespace: Some(server.k8s_namespace.clone()),
                labels: Some(labels.clone()),
                ..Default::default()
            },
            spec: Some(ServiceSpec {
                type_: Some("NodePort".to_string()),
                selector: Some(selector.clone()),
                ports: Some(nodeport_ports),
                ..Default::default()
            }),
            ..Default::default()
        });
    }

    if !internal_ports.is_empty() {
        services.push(Service {
            metadata: ObjectMeta {
                name: Some(format!("{base_name}-internal")),
                namespace: Some(server.k8s_namespace.clone()),
                labels: Some(labels),
                ..Default::default()
            },
            spec: Some(ServiceSpec {
                type_: Some("ClusterIP".to_string()),
                selector: Some(selector),
                ports: Some(internal_ports),
                ..Default::default()
            }),
            ..Default::default()
        });
    }

    services
}

pub fn build_statefulset(
    server: &Server,
    template: &GameTemplate,
    desired_replicas: i32,
) -> StatefulSet {
    let name = K8sPodDriver::resource_name(server);
    let pvc_name = format!("{name}-data");
    let labels = K8sPodDriver::base_labels(server);
    let mount_path = template.spec.storage.mount_path.clone();

    let mut env_vars = Vec::new();
    for var in &template.spec.variables {
        let val = server
            .env_vars
            .get(&var.key)
            .cloned()
            .unwrap_or_else(|| var.default.clone());
        env_vars.push(EnvVar {
            name: var.key.clone(),
            value: Some(val),
            ..Default::default()
        });
    }
    for (k, v) in &server.env_vars {
        if !template.spec.variables.iter().any(|tv| &tv.key == k) {
            env_vars.push(EnvVar {
                name: k.clone(),
                value: Some(v.clone()),
                ..Default::default()
            });
        }
    }

    let container_ports: Vec<ContainerPort> = if server.ports.is_empty() {
        template
            .spec
            .ports
            .iter()
            .map(|p| ContainerPort {
                name: Some(p.name.clone()),
                container_port: p.port,
                protocol: Some(p.protocol.as_k8s_str().to_string()),
                host_port: if p.exposure == PortExposure::HostPort {
                    Some(p.port)
                } else {
                    None
                },
                ..Default::default()
            })
            .collect()
    } else {
        server
            .ports
            .iter()
            .map(|p| ContainerPort {
                name: Some(p.name.clone()),
                container_port: p.port,
                protocol: Some(p.protocol.as_k8s_str().to_string()),
                host_port: if p.exposure == PortExposure::HostPort {
                    Some(p.port)
                } else {
                    None
                },
                ..Default::default()
            })
            .collect()
    };

    let mut requests = BTreeMap::new();
    requests.insert(
        "cpu".to_string(),
        Quantity(server.resource_limits.cpu_request.clone()),
    );
    requests.insert(
        "memory".to_string(),
        Quantity(server.resource_limits.memory_request.clone()),
    );

    let mut limits = BTreeMap::new();
    limits.insert(
        "cpu".to_string(),
        Quantity(server.resource_limits.cpu_limit.clone()),
    );
    limits.insert(
        "memory".to_string(),
        Quantity(server.resource_limits.memory_limit.clone()),
    );

    let startup_cmd = template.render_startup(&server.env_vars);

    let main_container = Container {
        name: "game".to_string(),
        image: Some(template.spec.image.default.clone()),
        command: Some(vec!["/bin/sh".to_string(), "-c".to_string()]),
        args: Some(vec![startup_cmd]),
        working_dir: Some(mount_path.clone()),
        stdin: Some(true),
        tty: Some(true),
        env: Some(env_vars.clone()),
        ports: if container_ports.is_empty() {
            None
        } else {
            Some(container_ports)
        },
        resources: Some(ResourceRequirements {
            requests: Some(requests),
            limits: Some(limits),
            ..Default::default()
        }),
        volume_mounts: Some(vec![VolumeMount {
            name: "data".to_string(),
            mount_path: mount_path.clone(),
            ..Default::default()
        }]),
        ..Default::default()
    };

    let init_containers = template.spec.install.as_ref().map(|install| {
        let wrapped_script = format!(
            "if [ ! -f /mnt/server/.halcyon-installed ]; then\n{}\ntouch /mnt/server/.halcyon-installed\nfi",
            install.script
        );
        vec![Container {
            name: "halcyon-install".to_string(),
            image: Some(install.image.clone()),
            command: Some(vec![install.entrypoint.clone(), "-c".to_string()]),
            args: Some(vec![wrapped_script]),
            env: Some(env_vars),
            volume_mounts: Some(vec![VolumeMount {
                name: "data".to_string(),
                mount_path: "/mnt/server".to_string(),
                ..Default::default()
            }]),
            ..Default::default()
        }]
    });

    let affinity = server.preferred_node.as_ref().and_then(|node_name| {
        let trimmed = node_name.trim();
        if trimmed.is_empty() {
            return None;
        }
        let req = NodeSelectorRequirement {
            key: "kubernetes.io/hostname".to_string(),
            operator: "In".to_string(),
            values: Some(vec![trimmed.to_string()]),
        };
        let term = NodeSelectorTerm {
            match_expressions: Some(vec![req]),
            ..Default::default()
        };
        let node_affinity = match server.scheduling_mode {
            SchedulingMode::Preferred => NodeAffinity {
                preferred_during_scheduling_ignored_during_execution: Some(vec![
                    PreferredSchedulingTerm {
                        weight: 100,
                        preference: term,
                    },
                ]),
                ..Default::default()
            },
            SchedulingMode::Pinned => NodeAffinity {
                required_during_scheduling_ignored_during_execution: Some(NodeSelector {
                    node_selector_terms: vec![term],
                }),
                ..Default::default()
            },
        };
        Some(Affinity {
            node_affinity: Some(node_affinity),
            ..Default::default()
        })
    });

    let node_selector = if template.spec.scheduling.node_selector_labels.is_empty() {
        None
    } else {
        Some(
            template
                .spec
                .scheduling
                .node_selector_labels
                .iter()
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect(),
        )
    };

    StatefulSet {
        metadata: ObjectMeta {
            name: Some(name.clone()),
            namespace: Some(server.k8s_namespace.clone()),
            labels: Some(labels.clone()),
            ..Default::default()
        },
        spec: StatefulSetSpec {
            replicas: Some(desired_replicas),
            service_name: Some(format!("{name}-internal")),
            selector: LabelSelector {
                match_labels: Some(labels.clone()),
                ..Default::default()
            },
            template: PodTemplateSpec {
                metadata: Some(ObjectMeta {
                    labels: Some(labels),
                    ..Default::default()
                }),
                spec: Some(PodSpec {
                    init_containers,
                    containers: vec![main_container],
                    affinity,
                    node_selector,
                    termination_grace_period_seconds: Some(
                        template.spec.startup.stop.timeout_seconds as i64,
                    ),
                    volumes: Some(vec![Volume {
                        name: "data".to_string(),
                        persistent_volume_claim: Some(
                            k8s_openapi::api::core::v1::PersistentVolumeClaimVolumeSource {
                                claim_name: pvc_name,
                                ..Default::default()
                            },
                        ),
                        ..Default::default()
                    }]),
                    ..Default::default()
                }),
            },
            ..Default::default()
        },
        ..Default::default()
    }
}

pub fn sanitize_rel_path(rel_path: &str) -> Result<String, RuntimeError> {
    if rel_path.contains('\0') || rel_path.chars().any(char::is_control) {
        return Err(RuntimeError::InvalidState(
            "path contains invalid control characters".to_string(),
        ));
    }
    let mut parts = Vec::new();
    for seg in rel_path.split('/') {
        if seg.is_empty() || seg == "." {
            continue;
        }
        if seg == ".." {
            return Err(RuntimeError::InvalidState(
                "path traversal ('..') is forbidden".to_string(),
            ));
        }
        parts.push(seg);
    }
    Ok(parts.join("/"))
}

#[async_trait]
impl WorkloadDriver for K8sPodDriver {
    fn kind(&self) -> RuntimeKind {
        RuntimeKind::K8sPod
    }

    async fn ensure_server(
        &self,
        server: &Server,
        template: &GameTemplate,
    ) -> Result<(), RuntimeError> {
        let client = self.try_client().await?;
        let ns = self.namespace(server);
        let apply = PatchParams::apply("halcyon-controller").force();

        let pvc = build_pvc(server, template);
        let pvc_name = pvc.metadata.name.clone().unwrap_or_default();
        let pvcs: Api<PersistentVolumeClaim> = Api::namespaced(client.clone(), &ns);
        pvcs.patch(&pvc_name, &apply, &Patch::Apply(&pvc)).await?;

        let svcs: Api<Service> = Api::namespaced(client.clone(), &ns);
        for svc in build_services(server, template) {
            let svc_name = svc.metadata.name.clone().unwrap_or_default();
            svcs.patch(&svc_name, &apply, &Patch::Apply(&svc)).await?;
        }

        let desired_replicas = match server.status {
            ServerStatus::Running | ServerStatus::Starting | ServerStatus::Degraded => 1,
            _ => 0,
        };
        let sts = build_statefulset(server, template, desired_replicas);
        let sts_name = sts.metadata.name.clone().unwrap_or_default();
        let stss: Api<StatefulSet> = Api::namespaced(client, &ns);
        stss.patch(&sts_name, &apply, &Patch::Apply(&sts)).await?;

        info!(server = %server.name, namespace = %ns, "reconciled k8s-pod workload");
        Ok(())
    }

    async fn delete_server(&self, server: &Server) -> Result<(), RuntimeError> {
        let client = self.try_client().await?;
        let ns = self.namespace(server);
        let base_name = Self::resource_name(server);
        let dp = DeleteParams::default();

        let stss: Api<StatefulSet> = Api::namespaced(client.clone(), &ns);
        let _ = stss.delete(&base_name, &dp).await;

        let svcs: Api<Service> = Api::namespaced(client.clone(), &ns);
        for suffix in ["lb", "np", "internal"] {
            let _ = svcs.delete(&format!("{base_name}-{suffix}"), &dp).await;
        }

        let pvcs: Api<PersistentVolumeClaim> = Api::namespaced(client, &ns);
        let _ = pvcs.delete(&format!("{base_name}-data"), &dp).await;

        Ok(())
    }

    async fn power_action(
        &self,
        server: &Server,
        template: &GameTemplate,
        action: PowerAction,
    ) -> Result<(), RuntimeError> {
        let client = self.try_client().await?;
        let ns = self.namespace(server);
        let sts_name = Self::resource_name(server);
        let stss: Api<StatefulSet> = Api::namespaced(client.clone(), &ns);

        match action {
            PowerAction::Start => {
                let mut srv = server.clone();
                srv.status = ServerStatus::Starting;
                self.ensure_server(&srv, template).await?;
            }
            PowerAction::Stop => {
                if template.spec.startup.stop.method == "stdin"
                    && !template.spec.startup.stop.command.is_empty()
                {
                    let _ = self
                        .send_stdin(server, &template.spec.startup.stop.command)
                        .await;
                }
                let patch = serde_json::json!({ "spec": { "replicas": 0 } });
                stss.patch(&sts_name, &PatchParams::default(), &Patch::Merge(&patch))
                    .await?;
            }
            PowerAction::Kill => {
                let pods: Api<Pod> = Api::namespaced(client, &ns);
                let _ = pods
                    .delete(
                        &Self::pod_name(server),
                        &DeleteParams::background().grace_period(0),
                    )
                    .await;
                let patch = serde_json::json!({ "spec": { "replicas": 0 } });
                stss.patch(&sts_name, &PatchParams::default(), &Patch::Merge(&patch))
                    .await?;
            }
            PowerAction::Restart => {
                if template.spec.startup.stop.method == "stdin"
                    && !template.spec.startup.stop.command.is_empty()
                {
                    let _ = self
                        .send_stdin(server, &template.spec.startup.stop.command)
                        .await;
                }
                let pods: Api<Pod> = Api::namespaced(client, &ns);
                let _ = pods
                    .delete(&Self::pod_name(server), &DeleteParams::default())
                    .await;
                let patch = serde_json::json!({ "spec": { "replicas": 1 } });
                stss.patch(&sts_name, &PatchParams::default(), &Patch::Merge(&patch))
                    .await?;
            }
        }
        Ok(())
    }

    async fn get_status(&self, server: &Server) -> Result<ServerRuntimeState, RuntimeError> {
        let client = self.try_client().await?;
        let ns = self.namespace(server);
        let pod_name = Self::pod_name(server);
        let pods: Api<Pod> = Api::namespaced(client.clone(), &ns);

        let (status, active_node) = match pods.get_opt(&pod_name).await? {
            None => (ServerStatus::Stopped, None),
            Some(pod) => {
                let node = pod.spec.as_ref().and_then(|s| s.node_name.clone());
                let phase = pod
                    .status
                    .as_ref()
                    .and_then(|s| s.phase.as_deref())
                    .unwrap_or("Unknown");
                let ready = pod
                    .status
                    .as_ref()
                    .and_then(|s| s.container_statuses.as_ref())
                    .and_then(|cs| cs.first())
                    .map(|c| c.ready)
                    .unwrap_or(false);
                let st = match phase {
                    "Running" if ready => ServerStatus::Running,
                    "Running" | "Pending" => ServerStatus::Starting,
                    "Failed" => ServerStatus::Failed,
                    "Succeeded" => ServerStatus::Stopped,
                    _ => ServerStatus::Unknown,
                };
                (st, node)
            }
        };

        let svcs: Api<Service> = Api::namespaced(client, &ns);
        let lp = ListParams::default().labels(&format!("halcyon.io/server-id={}", server.id));
        let svc_list = svcs.list(&lp).await?;
        let mut ports = Vec::new();
        for svc in svc_list.items {
            let lb_ip = svc
                .status
                .as_ref()
                .and_then(|s| s.load_balancer.as_ref())
                .and_then(|lb| lb.ingress.as_ref())
                .and_then(|ing| ing.first())
                .and_then(|i| i.ip.clone().or_else(|| i.hostname.clone()));
            if let Some(spec) = svc.spec {
                for p in spec.ports.unwrap_or_default() {
                    ports.push(RuntimePortStatus {
                        name: p.name.unwrap_or_default(),
                        port: p.port,
                        external_ip: lb_ip.clone(),
                        external_port: p.node_port.or(Some(p.port)),
                    });
                }
            }
        }

        Ok(ServerRuntimeState {
            status,
            active_node,
            ports,
        })
    }

    async fn list_nodes(&self) -> Result<Vec<ClusterNode>, RuntimeError> {
        let client = self.try_client().await?;
        let nodes: Api<Node> = Api::all(client);
        let list = nodes.list(&ListParams::default()).await?;

        let mut out = Vec::with_capacity(list.items.len());
        for node in list.items {
            let name = node.metadata.name.unwrap_or_default();
            let labels = node
                .metadata
                .labels
                .unwrap_or_default()
                .into_iter()
                .collect::<std::collections::HashMap<_, _>>();
            let roles = labels
                .keys()
                .filter_map(|k| k.strip_prefix("node-role.kubernetes.io/"))
                .map(ToString::to_string)
                .collect();
            let ready = node
                .status
                .as_ref()
                .and_then(|s| s.conditions.as_ref())
                .and_then(|conds| conds.iter().find(|c| c.type_ == "Ready"))
                .map(|c| c.status == "True")
                .unwrap_or(false);
            let cpu_capacity = node
                .status
                .as_ref()
                .and_then(|s| s.capacity.as_ref())
                .and_then(|c| c.get("cpu"))
                .map(|q| q.0.clone())
                .unwrap_or_else(|| "0".to_string());
            let memory_capacity = node
                .status
                .as_ref()
                .and_then(|s| s.capacity.as_ref())
                .and_then(|c| c.get("memory"))
                .map(|q| q.0.clone())
                .unwrap_or_else(|| "0".to_string());
            let node_info = node.status.as_ref().and_then(|s| s.node_info.as_ref());

            out.push(ClusterNode {
                name,
                ready,
                roles,
                labels,
                cpu_capacity,
                memory_capacity,
                kubelet_version: node_info.map(|i| i.kubelet_version.clone()),
                os_image: node_info.map(|i| i.os_image.clone()),
            });
        }
        Ok(out)
    }

    async fn stream_logs(
        &self,
        server: &Server,
        tail_lines: i64,
    ) -> Result<LogByteStream, RuntimeError> {
        let client = self.try_client().await?;
        let ns = self.namespace(server);
        let pods: Api<Pod> = Api::namespaced(client, &ns);
        let pod_name = Self::pod_name(server);
        let params = LogParams {
            follow: true,
            tail_lines: Some(tail_lines),
            container: Some("game".to_string()),
            ..Default::default()
        };
        let reader = pods.log_stream(&pod_name, &params).await?;
        let stream = reader.lines().map_err(|e| RuntimeError::Io(e.to_string()));
        Ok(Box::pin(stream))
    }

    async fn send_stdin(&self, server: &Server, command: &str) -> Result<(), RuntimeError> {
        let client = self.try_client().await?;
        let ns = self.namespace(server);
        let pods: Api<Pod> = Api::namespaced(client, &ns);
        let pod_name = Self::pod_name(server);

        let ap = AttachParams::default()
            .container("game")
            .stdin(true)
            .stdout(false)
            .stderr(false)
            .tty(true);
        let mut attached = pods.attach(&pod_name, &ap).await?;
        if let Some(mut stdin) = attached.stdin() {
            let line = format!("{command}\n");
            stdin
                .write_all(line.as_bytes())
                .await
                .map_err(|e| RuntimeError::Io(e.to_string()))?;
            stdin
                .flush()
                .await
                .map_err(|e| RuntimeError::Io(e.to_string()))?;
        }
        Ok(())
    }

    async fn list_files(
        &self,
        server: &Server,
        template: &GameTemplate,
        rel_path: &str,
    ) -> Result<Vec<FileEntry>, RuntimeError> {
        let rel = sanitize_rel_path(rel_path)?;
        let root = template.spec.storage.mount_path.trim_end_matches('/');
        let target = if rel.is_empty() {
            root.to_string()
        } else {
            format!("{root}/{rel}")
        };

        let output = self
            .exec_command(
                server,
                vec![
                    "sh".to_string(),
                    "-c".to_string(),
                    "ls -la --time-style=full-iso -- \"$1\" 2>/dev/null || ls -la -- \"$1\""
                        .to_string(),
                    "_".to_string(),
                    target,
                ],
            )
            .await?;

        let mut entries = Vec::new();
        for line in output.lines() {
            if line.starts_with("total ") || line.trim().is_empty() {
                continue;
            }
            let parts: Vec<&str> = line.split_whitespace().collect();
            if parts.len() < 9 {
                continue;
            }
            let perms = parts[0];
            let name = parts[8..].join(" ");
            if name == "." || name == ".." {
                continue;
            }
            let is_dir = perms.starts_with('d');
            let size = parts[4].parse::<u64>().unwrap_or(0);
            let path = if rel.is_empty() {
                name.clone()
            } else {
                format!("{rel}/{name}")
            };
            entries.push(FileEntry {
                name,
                path,
                is_dir,
                size,
                modified: Some(format!("{} {}", parts[5], parts[6])),
            });
        }
        Ok(entries)
    }

    async fn read_file(
        &self,
        server: &Server,
        template: &GameTemplate,
        rel_path: &str,
    ) -> Result<String, RuntimeError> {
        let rel = sanitize_rel_path(rel_path)?;
        let root = template.spec.storage.mount_path.trim_end_matches('/');
        let target = format!("{root}/{rel}");
        self.exec_command(server, vec!["cat".to_string(), "--".to_string(), target])
            .await
    }

    async fn write_file(
        &self,
        server: &Server,
        template: &GameTemplate,
        rel_path: &str,
        content: &str,
    ) -> Result<(), RuntimeError> {
        let rel = sanitize_rel_path(rel_path)?;
        let root = template.spec.storage.mount_path.trim_end_matches('/');
        let target = format!("{root}/{rel}");
        let client = self.try_client().await?;
        let ns = self.namespace(server);
        let pods: Api<Pod> = Api::namespaced(client, &ns);
        let pod_name = Self::pod_name(server);
        let ap = AttachParams::default()
            .container("game")
            .stdin(true)
            .stdout(true)
            .stderr(true);
        let mut attached = pods
            .exec(
                &pod_name,
                [
                    "sh",
                    "-c",
                    "mkdir -p -- \"$(dirname -- \"$1\")\" && cat > \"$1\"",
                    "_",
                    &target,
                ],
                &ap,
            )
            .await?;
        if let Some(mut stdin) = attached.stdin() {
            stdin
                .write_all(content.as_bytes())
                .await
                .map_err(|e| RuntimeError::Io(e.to_string()))?;
            stdin
                .shutdown()
                .await
                .map_err(|e| RuntimeError::Io(e.to_string()))?;
        }
        let mut stderr_buf = Vec::new();
        if let Some(mut stderr) = attached.stderr() {
            let _ = stderr.read_to_end(&mut stderr_buf).await;
        }
        let status = if let Some(status_fut) = attached.take_status() {
            status_fut.await
        } else {
            None
        };
        if let Some(st) = status
            && st.status.as_deref() == Some("Failure")
        {
            let err_txt = String::from_utf8_lossy(&stderr_buf);
            let msg = st.message.unwrap_or_else(|| "write failed".to_string());
            return Err(RuntimeError::Io(format!("{msg}: {err_txt}")));
        }
        Ok(())
    }

    async fn delete_file(
        &self,
        server: &Server,
        template: &GameTemplate,
        rel_path: &str,
    ) -> Result<(), RuntimeError> {
        let rel = sanitize_rel_path(rel_path)?;
        if rel.is_empty() {
            return Err(RuntimeError::InvalidState(
                "refusing to delete server root directory".to_string(),
            ));
        }
        let root = template.spec.storage.mount_path.trim_end_matches('/');
        let target = format!("{root}/{rel}");
        self.exec_command(
            server,
            vec![
                "rm".to_string(),
                "-rf".to_string(),
                "--".to_string(),
                target,
            ],
        )
        .await?;
        Ok(())
    }

    fn render_manifests_yaml(
        &self,
        server: &Server,
        template: &GameTemplate,
    ) -> Result<String, RuntimeError> {
        let pvc = serde_yaml_ng::to_string(&build_pvc(server, template))
            .map_err(|e| RuntimeError::InvalidState(e.to_string()))?;
        let mut docs = vec![pvc];
        for svc in build_services(server, template) {
            let s = serde_yaml_ng::to_string(&svc)
                .map_err(|e| RuntimeError::InvalidState(e.to_string()))?;
            docs.push(s);
        }
        let sts = serde_yaml_ng::to_string(&build_statefulset(server, template, 1))
            .map_err(|e| RuntimeError::InvalidState(e.to_string()))?;
        docs.push(sts);
        Ok(docs.join("---\n"))
    }
}

impl K8sPodDriver {
    async fn exec_command(
        &self,
        server: &Server,
        cmd: Vec<String>,
    ) -> Result<String, RuntimeError> {
        let client = self.try_client().await?;
        let ns = self.namespace(server);
        let pods: Api<Pod> = Api::namespaced(client, &ns);
        let pod_name = Self::pod_name(server);
        let ap = AttachParams::default()
            .container("game")
            .stdin(false)
            .stdout(true)
            .stderr(true);
        let mut attached = pods.exec(&pod_name, cmd, &ap).await?;
        let mut stdout_buf = Vec::new();
        if let Some(mut stdout) = attached.stdout() {
            let _ = stdout.read_to_end(&mut stdout_buf).await;
        }
        let mut stderr_buf = Vec::new();
        if let Some(mut stderr) = attached.stderr() {
            let _ = stderr.read_to_end(&mut stderr_buf).await;
        }
        let status = if let Some(status_fut) = attached.take_status() {
            status_fut.await
        } else {
            None
        };
        if let Some(st) = status
            && st.status.as_deref() == Some("Failure")
        {
            let err_txt = String::from_utf8_lossy(&stderr_buf);
            let msg = st.message.unwrap_or_else(|| "pod exec failed".to_string());
            return Err(RuntimeError::Io(format!("{msg}: {err_txt}")));
        }
        Ok(String::from_utf8_lossy(&stdout_buf).into_owned())
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use chrono::Utc;
    use halcyon_core::{OwnerType, PortProtocol, ResourceLimits, ServerPort};
    use uuid::Uuid;

    use super::*;

    fn test_server(mode: SchedulingMode, node: Option<&str>) -> (Server, GameTemplate) {
        let tpl =
            GameTemplate::from_yaml(include_str!("../../../templates/satisfactory.yaml")).unwrap();
        let server_id = Uuid::new_v4();
        let server = Server {
            id: server_id,
            name: "Pioneer Coop".to_string(),
            slug: "pioneer-coop".to_string(),
            template_id: Uuid::new_v4(),
            template_slug: "satisfactory".to_string(),
            runtime: RuntimeKind::K8sPod,
            owner_type: OwnerType::Group,
            owner_user_id: None,
            owner_group_id: Some(Uuid::new_v4()),
            owner_name: Some("friends".to_string()),
            preferred_node: node.map(ToString::to_string),
            scheduling_mode: mode,
            k8s_namespace: "halcyon-games".to_string(),
            storage_class: "longhorn-game-fast".to_string(),
            storage_size_gi: 30,
            env_vars: HashMap::from([("MAXPLAYERS".to_string(), "8".to_string())]),
            resource_limits: ResourceLimits::default(),
            status: ServerStatus::Running,
            active_node: None,
            ports: vec![
                ServerPort {
                    id: Uuid::new_v4(),
                    server_id,
                    name: "game-tcp".to_string(),
                    port: 7777,
                    protocol: PortProtocol::Tcp,
                    exposure: PortExposure::LoadBalancer,
                    external_ip: None,
                    external_port: None,
                },
                ServerPort {
                    id: Uuid::new_v4(),
                    server_id,
                    name: "game-udp".to_string(),
                    port: 7777,
                    protocol: PortProtocol::Udp,
                    exposure: PortExposure::LoadBalancer,
                    external_ip: None,
                    external_port: None,
                },
            ],
            created_at: Utc::now(),
            updated_at: Utc::now(),
        };
        (server, tpl)
    }

    #[test]
    fn builds_pvc_with_longhorn_storage_class() {
        let (server, tpl) = test_server(SchedulingMode::Preferred, Some("pve-02"));
        let pvc = build_pvc(&server, &tpl);
        let spec = pvc.spec.unwrap();
        assert_eq!(
            spec.storage_class_name.as_deref(),
            Some("longhorn-game-fast")
        );
        assert_eq!(
            spec.resources.unwrap().requests.unwrap()["storage"].0,
            "30Gi"
        );
    }

    #[test]
    fn builds_loadbalancer_service_with_tcp_and_udp() {
        let (server, tpl) = test_server(SchedulingMode::Preferred, None);
        let svcs = build_services(&server, &tpl);
        assert_eq!(svcs.len(), 1);
        let spec = svcs[0].spec.as_ref().unwrap();
        assert_eq!(spec.type_.as_deref(), Some("LoadBalancer"));
        let ports = spec.ports.as_ref().unwrap();
        assert_eq!(ports.len(), 2);
        assert_eq!(ports[0].protocol.as_deref(), Some("TCP"));
        assert_eq!(ports[1].protocol.as_deref(), Some("UDP"));
    }

    #[test]
    fn builds_preferred_and_pinned_node_affinity() {
        let (pref_srv, tpl) = test_server(SchedulingMode::Preferred, Some("k8s-node-1"));
        let pref_sts = build_statefulset(&pref_srv, &tpl, 1);
        let pref_aff = pref_sts
            .spec
            .template
            .spec
            .unwrap()
            .affinity
            .unwrap()
            .node_affinity
            .unwrap();
        assert!(
            pref_aff
                .preferred_during_scheduling_ignored_during_execution
                .is_some()
        );
        assert!(
            pref_aff
                .required_during_scheduling_ignored_during_execution
                .is_none()
        );

        let (pin_srv, _) = test_server(SchedulingMode::Pinned, Some("k8s-node-2"));
        let pin_sts = build_statefulset(&pin_srv, &tpl, 0);
        let pin_spec = pin_sts.spec;
        assert_eq!(pin_spec.replicas, Some(0));
        let pin_aff = pin_spec
            .template
            .spec
            .unwrap()
            .affinity
            .unwrap()
            .node_affinity
            .unwrap();
        assert!(
            pin_aff
                .required_during_scheduling_ignored_during_execution
                .is_some()
        );
    }

    #[test]
    fn builds_install_init_container_for_minecraft_template() {
        let tpl = GameTemplate::from_yaml(include_str!("../../../templates/minecraft-paper.yaml"))
            .unwrap();
        let (mut srv, _) = test_server(SchedulingMode::Preferred, Some("pve-01"));
        srv.template_slug = "minecraft-paper".to_string();
        let sts = build_statefulset(&srv, &tpl, 1);
        let init = sts.spec.template.spec.unwrap().init_containers.unwrap();
        assert_eq!(init.len(), 1);
        assert_eq!(init[0].name, "halcyon-install");
    }

    #[test]
    fn sanitize_rel_path_blocks_traversal_and_control_chars() {
        assert!(sanitize_rel_path("../etc/passwd").is_err());
        assert!(sanitize_rel_path("mods/../../secret").is_err());
        assert!(sanitize_rel_path("server.properties\0rm").is_err());
        assert_eq!(
            sanitize_rel_path("/config/server.properties").unwrap(),
            "config/server.properties"
        );
    }

    #[test]
    fn statefulset_uses_server_ports_override() {
        let (mut srv, tpl) = test_server(SchedulingMode::Preferred, None);
        srv.ports = vec![ServerPort {
            id: Uuid::new_v4(),
            server_id: srv.id,
            name: "custom-port".to_string(),
            port: 19999,
            protocol: PortProtocol::Udp,
            exposure: PortExposure::LoadBalancer,
            external_ip: None,
            external_port: None,
        }];
        let sts = build_statefulset(&srv, &tpl, 1);
        let ports = sts.spec.template.spec.unwrap().containers[0]
            .ports
            .clone()
            .unwrap();
        assert_eq!(ports.len(), 1);
        assert_eq!(ports[0].container_port, 19999);
    }
}
