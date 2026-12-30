use std::collections::{BTreeMap, HashMap};
use std::time::Duration;

use async_trait::async_trait;
use chrono::DateTime;
use futures::io::{AsyncBufReadExt as _, AsyncReadExt as _};
use futures::stream;
use halcyon_core::dns::{DnsConfig, DnsScope};
use halcyon_core::game_settings::has_game_settings;
use halcyon_core::{
    ClusterNode, FileEntry, GameTemplate, NodeCondition, NodeWorkload, PortExposure, PortProtocol,
    PowerAction, RuntimeKind, SchedulingMode, Server, ServerStats, ServerStatus, memory_to_mib,
    parse_memory_bytes, port_env_key,
};
use k8s_openapi::ByteString;
use k8s_openapi::api::apps::v1::{StatefulSet, StatefulSetSpec};
use k8s_openapi::api::batch::v1::{Job, JobSpec};
use k8s_openapi::api::core::v1::{
    Affinity, ConfigMap, ConfigMapVolumeSource, Container, ContainerPort, ContainerStateTerminated,
    EnvVar, Event, Node, NodeAffinity, NodeSelector, NodeSelectorRequirement, NodeSelectorTerm,
    PersistentVolumeClaim, PersistentVolumeClaimSpec, PersistentVolumeClaimVolumeSource, Pod,
    PodSecurityContext, PodSpec, PodTemplateSpec, PreferredSchedulingTerm, Probe,
    ResourceRequirements, Service, ServicePort, ServiceSpec, TCPSocketAction, Volume, VolumeMount,
    VolumeResourceRequirements,
};
use k8s_openapi::apimachinery::pkg::api::resource::Quantity;
use k8s_openapi::apimachinery::pkg::apis::meta::v1::{LabelSelector, ObjectMeta};
use k8s_openapi::apimachinery::pkg::util::intstr::IntOrString;
use kube::api::{
    ApiResource, AttachParams, DeleteParams, DynamicObject, ListParams, LogParams, Patch,
    PatchParams, PostParams, Preconditions,
};
use kube::{Api, Client};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::sync::RwLock;
use tracing::{info, warn};
use uuid::Uuid;

use crate::driver::{
    GameFiles, LogByteStream, LogStart, RuntimeError, RuntimePortStatus, ServerRuntimeState,
    VolumeSnapshotStatus, WorkloadDriver,
};

const MAX_READ_FILE_BYTES: u64 = 2 * 1024 * 1024;
const MAX_WRITE_FILE_BYTES: usize = 5 * 1024 * 1024;

pub struct K8sPodDriver {
    client: RwLock<Option<Client>>,
    default_namespace: String,
    dns: DnsConfig,
    shared_load_balancer_ip: Option<String>,
    use_external_dns_crds: bool,
}

/// Annotation the two external-dns instances filter on (`internal` / `public`).
const DNS_SCOPE_ANNOTATION: &str = "halcyon.io/dns-scope";

fn dns_endpoint_resource() -> ApiResource {
    ApiResource {
        group: "externaldns.k8s.io".to_string(),
        version: "v1alpha1".to_string(),
        api_version: "externaldns.k8s.io/v1alpha1".to_string(),
        kind: "DNSEndpoint".to_string(),
        plural: "dnsendpoints".to_string(),
    }
}

impl K8sPodDriver {
    pub fn new(default_namespace: String) -> Self {
        Self {
            client: RwLock::new(None),
            default_namespace,
            dns: DnsConfig::default(),
            shared_load_balancer_ip: None,
            use_external_dns_crds: true,
        }
    }

    /// Publish server names (see `halcyon_core::dns`).
    #[must_use]
    pub fn with_dns(mut self, dns: DnsConfig) -> Self {
        self.dns = dns;
        self
    }

    /// Fallback shared `LoadBalancer` IP for servers without an explicit `load_balancer_internal_ip`.
    #[must_use]
    pub fn with_shared_lb_ip(mut self, ip: Option<String>) -> Self {
        self.shared_load_balancer_ip = ip.filter(|s| !s.trim().is_empty());
        self
    }

    /// Enable or disable writing `externaldns.k8s.io/v1alpha1` `DNSEndpoint` objects.
    #[must_use]
    pub fn with_external_dns_crds(mut self, enabled: bool) -> Self {
        self.use_external_dns_crds = enabled;
        self
    }

    /// The `DNSEndpoint` objects for a server: `-dns-in` for internal SRV records (the internal A
    /// record comes from the `LoadBalancer` Service annotation, so it follows the assigned IP) and
    /// `-dns-pub` for everything public. Records nobody needs are not written.
    fn dns_endpoints(&self, server: &Server) -> Vec<DynamicObject> {
        let Some(plan) = halcyon_core::dns::plan(server, &self.dns) else {
            return Vec::new();
        };
        if plan.problem.is_some() {
            return Vec::new();
        }
        let base = Self::resource_name(server);
        let ar = dns_endpoint_resource();
        let mut out = Vec::new();
        for (scope, suffix) in [
            (DnsScope::Internal, "dns-in"),
            (DnsScope::Public, "dns-pub"),
        ] {
            // Halcyon writes this scope itself; the other one still goes through external-dns.
            let direct = match scope {
                DnsScope::Internal => self.dns.unifi.enabled,
                DnsScope::Public => self.dns.cloudflare.enabled,
            };
            if direct {
                continue;
            }
            let endpoints: Vec<serde_json::Value> = plan
                .records
                .iter()
                .filter(|r| r.scope == scope)
                .filter(|r| !(scope == DnsScope::Internal && r.kind != "SRV"))
                .filter_map(|r| {
                    let target = r.value.clone()?;
                    let mut ep = serde_json::json!({
                        "dnsName": r.name,
                        "recordType": r.kind,
                        "targets": [target],
                        "recordTTL": r.ttl,
                    });
                    if scope == DnsScope::Public {
                        // Game traffic is not HTTP: never through Cloudflare's proxy.
                        ep["providerSpecific"] = serde_json::json!([
                            { "name": "external-dns.alpha.kubernetes.io/cloudflare-proxied", "value": "false" }
                        ]);
                    }
                    Some(ep)
                })
                .collect();
            if endpoints.is_empty() {
                continue;
            }
            let mut obj =
                DynamicObject::new(&format!("{base}-{suffix}"), &ar).within(&server.k8s_namespace);
            obj.metadata.labels = Some(Self::base_labels(server));
            obj.metadata.annotations = Some(BTreeMap::from([(
                DNS_SCOPE_ANNOTATION.to_string(),
                scope.as_str().to_string(),
            )]));
            obj.data = serde_json::json!({ "spec": { "endpoints": endpoints } });
            out.push(obj);
        }
        out
    }

    /// Writes the server's DNS objects and removes the ones it no longer needs. DNS never blocks
    /// a server from starting: failures (for example the `DNSEndpoint` CRD is missing) are logged.
    async fn sync_dns(&self, client: &Client, server: &Server) {
        let ns = self.namespace(server);
        let api: Api<DynamicObject> =
            Api::namespaced_with(client.clone(), &ns, &dns_endpoint_resource());
        let apply = PatchParams::apply("halcyon-controller").force();
        let desired = self.dns_endpoints(server);
        let base = Self::resource_name(server);
        for suffix in ["dns-in", "dns-pub"] {
            let name = format!("{base}-{suffix}");
            let result = match desired
                .iter()
                .find(|o| o.metadata.name.as_deref() == Some(&name))
            {
                Some(obj) => api
                    .patch(&name, &apply, &Patch::Apply(obj))
                    .await
                    .map(|_| ())
                    .map_err(|e| e.to_string()),
                None => ignore_not_found(api.delete(&name, &DeleteParams::default()).await)
                    .map_err(|e| e.to_string()),
            };
            if let Err(err) = result {
                warn!(server = %server.name, record = %name, error = %err, "could not sync DNS records (is external-dns with the DNSEndpoint CRD installed?)");
            }
        }
    }

    pub async fn try_client(&self) -> Result<Client, RuntimeError> {
        {
            let guard = self.client.read().await;
            if let Some(client) = guard.as_ref() {
                return Ok(client.clone());
            }
        }

        let mut guard = self.client.write().await;
        if let Some(client) = guard.as_ref() {
            return Ok(client.clone());
        }

        match Client::try_default().await {
            Ok(client) => {
                *guard = Some(client.clone());
                Ok(client)
            }
            Err(err) => {
                warn!("kubernetes client not configured (running in degraded/offline mode): {err}");
                Err(RuntimeError::ClusterUnavailable(
                    "no in-cluster config or kubeconfig available".to_string(),
                ))
            }
        }
    }

    /// Generates a Kubernetes-safe base resource name of at most 54 characters so suffixes
    /// (`-internal`, `-lb-tcp`, `-lb-udp`, `-data`, `-0`, `-reinstall`) never exceed 63 chars
    /// and the 8-character UUID prefix is always preserved.
    pub fn resource_name(server: &Server) -> String {
        let short_id = server.id.to_string();
        let prefix = &short_id[..8];
        let mut slug_part: String = server.slug.chars().take(37).collect();
        while slug_part.ends_with('-') {
            slug_part.pop();
        }
        if slug_part.is_empty() {
            slug_part = "srv".to_string();
        }
        format!("halcyon-{slug_part}-{prefix}")
    }

    fn pod_name(server: &Server) -> String {
        format!("{}-0", Self::resource_name(server))
    }

    fn selector_labels(server: &Server) -> BTreeMap<String, String> {
        let mut labels = BTreeMap::new();
        labels.insert(
            "app.kubernetes.io/managed-by".to_string(),
            "halcyon".to_string(),
        );
        labels.insert("halcyon.io/server-id".to_string(), server.id.to_string());
        labels
    }

    fn base_labels(server: &Server) -> BTreeMap<String, String> {
        let mut labels = Self::selector_labels(server);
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

fn ignore_not_found<T>(res: Result<T, kube::Error>) -> Result<(), RuntimeError> {
    match res {
        Ok(_) => Ok(()),
        Err(kube::Error::Api(ae)) if ae.code == 404 => Ok(()),
        Err(err) => Err(RuntimeError::Kube(err)),
    }
}

pub fn build_pvc(server: &Server, template: &GameTemplate) -> PersistentVolumeClaim {
    let name = format!("{}-data", K8sPodDriver::resource_name(server));
    let labels = K8sPodDriver::base_labels(server);
    let storage_class = if server.storage_class.trim().is_empty() {
        template
            .spec
            .storage
            .effective_storage_class()
            .map(ToString::to_string)
    } else {
        Some(server.storage_class.trim().to_string())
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
            storage_class_name: storage_class,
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
    build_services_with_lb(server, template, None)
}

pub fn build_services_with_lb(
    server: &Server,
    template: &GameTemplate,
    fallback_lb_ip: Option<&str>,
) -> Vec<Service> {
    let base_name = K8sPodDriver::resource_name(server);
    let selector = K8sPodDriver::selector_labels(server);
    let labels = K8sPodDriver::base_labels(server);

    let ports_source: Vec<(String, i32, i32, PortProtocol, PortExposure)> =
        if server.ports.is_empty() {
            template
                .spec
                .ports
                .iter()
                .map(|p| (p.name.clone(), p.port, p.port, p.protocol, p.exposure))
                .collect()
        } else {
            server
                .ports
                .iter()
                .map(|p| {
                    (
                        p.name.clone(),
                        p.effective_external_port(),
                        p.port,
                        p.protocol,
                        p.exposure,
                    )
                })
                .collect()
        };

    let mut lb_tcp_ports = Vec::new();
    let mut lb_udp_ports = Vec::new();
    let mut nodeport_ports = Vec::new();
    let mut internal_ports = Vec::new();

    for (name, ext_port, target_port, proto, exposure) in ports_source {
        let sp = ServicePort {
            name: Some(name),
            port: ext_port,
            target_port: Some(IntOrString::Int(target_port)),
            protocol: Some(proto.as_k8s_str().to_string()),
            ..Default::default()
        };
        match exposure {
            PortExposure::LoadBalancer => match proto {
                PortProtocol::Tcp => lb_tcp_ports.push(sp),
                PortProtocol::Udp => lb_udp_ports.push(sp),
            },
            PortExposure::NodePort => nodeport_ports.push(sp),
            PortExposure::HostPort => {}
            PortExposure::Internal => internal_ports.push(sp),
        }
    }

    let lb_ip = server
        .load_balancer_internal_ip
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .or_else(|| fallback_lb_ip.map(str::trim).filter(|s| !s.is_empty()));
    let mixed_lb = !lb_tcp_ports.is_empty() && !lb_udp_ports.is_empty();
    let sharing_key = server
        .load_balancer_sharing_key
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map_or_else(
            || {
                if lb_ip.is_some() {
                    "halcyon-games".to_string()
                } else {
                    base_name.clone()
                }
            },
            ToString::to_string,
        );
    let lb_annotations = if mixed_lb || lb_ip.is_some() {
        let mut annotations = BTreeMap::new();
        annotations.insert(
            "io.cilium/lb-ipam-sharing-key".to_string(),
            sharing_key.clone(),
        );
        annotations.insert(
            "metallb.universe.tf/allow-shared-ip".to_string(),
            sharing_key,
        );
        if let Some(ip) = lb_ip {
            annotations.insert("lbipam.cilium.io/ips".to_string(), ip.to_string());
        }
        Some(annotations)
    } else {
        None
    };
    let lb_traffic_policy = if lb_ip.is_some() {
        "Cluster".to_string()
    } else {
        "Local".to_string()
    };

    let mut services = Vec::new();
    if mixed_lb {
        services.push(Service {
            metadata: ObjectMeta {
                name: Some(format!("{base_name}-lb-tcp")),
                namespace: Some(server.k8s_namespace.clone()),
                labels: Some(labels.clone()),
                annotations: lb_annotations.clone(),
                ..Default::default()
            },
            spec: Some(ServiceSpec {
                type_: Some("LoadBalancer".to_string()),
                selector: Some(selector.clone()),
                ports: Some(lb_tcp_ports),
                external_traffic_policy: Some(lb_traffic_policy.clone()),
                ..Default::default()
            }),
            ..Default::default()
        });
        services.push(Service {
            metadata: ObjectMeta {
                name: Some(format!("{base_name}-lb-udp")),
                namespace: Some(server.k8s_namespace.clone()),
                labels: Some(labels.clone()),
                annotations: lb_annotations,
                ..Default::default()
            },
            spec: Some(ServiceSpec {
                type_: Some("LoadBalancer".to_string()),
                selector: Some(selector.clone()),
                ports: Some(lb_udp_ports),
                external_traffic_policy: Some(lb_traffic_policy),
                ..Default::default()
            }),
            ..Default::default()
        });
    } else if !lb_tcp_ports.is_empty() || !lb_udp_ports.is_empty() {
        let ports = if lb_tcp_ports.is_empty() {
            lb_udp_ports
        } else {
            lb_tcp_ports
        };
        services.push(Service {
            metadata: ObjectMeta {
                name: Some(format!("{base_name}-lb")),
                namespace: Some(server.k8s_namespace.clone()),
                labels: Some(labels.clone()),
                annotations: lb_annotations,
                ..Default::default()
            },
            spec: Some(ServiceSpec {
                type_: Some("LoadBalancer".to_string()),
                selector: Some(selector.clone()),
                ports: Some(ports),
                external_traffic_policy: Some(lb_traffic_policy),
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

pub const GAME_FILES_VOLUME: &str = "halcyon-game";

/// Runs in the container of the game before the game itself, so it also counts when only the game
/// restarts. Settings are written once per revision: later changes in the file stay. A picture
/// somebody put there is only replaced by one chosen in Halcyon, and kept as `server-icon.old.png`.
/// `exec` keeps the game the first process, which gets the signal to stop.
const TAKE_GAME_FILES: &str = r#"(
src=/halcyon-game
mark=.halcyon
[ -d "$src" ] || exit 0
mkdir -p "$mark" || exit 0
nl='
'
if [ -f "$src/server.properties" ]; then
  want=$(cat "$src/settings-revision")
  if [ -n "$want" ] && [ "$want" != "$(cat "$mark/settings-revision")" ]; then
    keys=$nl
    while IFS= read -r l || [ -n "$l" ]; do keys="$keys${l%%=*}$nl"; done < "$src/server.properties"
    [ -f server.properties ] || : > server.properties
    {
      while IFS= read -r l || [ -n "$l" ]; do
        case "$keys" in *"$nl${l%%=*}$nl"*) ;; *) printf '%s\n' "$l" ;; esac
      done < server.properties && cat "$src/server.properties"
    } > "$mark/server.properties.new" &&
      mv -f "$mark/server.properties.new" server.properties &&
      printf '%s' "$want" > "$mark/settings-revision"
  fi
fi
if [ -f "$src/server-icon.png" ]; then
  want=$(cat "$src/icon-revision")
  if [ -f server-icon.png ]; then
    now=$(cksum < server-icon.png)
    if [ -n "$now" ] && [ -f "$mark/server-icon.png" ] && [ "$now" = "$(cksum < "$mark/server-icon.png")" ]; then
      :
    elif [ "$want" = default ] || [ "$want" = "$(cat "$mark/icon-revision")" ]; then
      exit 0
    else
      mv -f server-icon.png server-icon.old.png || exit 0
    fi
  fi
  cp "$src/server-icon.png" "$mark/server-icon.png" &&
    cp "$mark/server-icon.png" server-icon.png &&
    printf '%s' "$want" > "$mark/icon-revision"
fi
) < /dev/null > /dev/null 2>&1
exec /bin/sh -c "$1"
"#;

fn build_game_files(server: &Server, files: &GameFiles) -> ConfigMap {
    let mut data = BTreeMap::new();
    let mut binary_data = BTreeMap::new();
    if let Some(settings) = &files.settings {
        data.insert(
            "settings-revision".to_string(),
            settings.revision.to_string(),
        );
        data.insert("server.properties".to_string(), settings.content.clone());
    }
    if let Some(icon) = &files.icon {
        let revision = icon
            .revision
            .map_or_else(|| "default".to_string(), |r| r.to_string());
        data.insert("icon-revision".to_string(), revision);
        binary_data.insert("server-icon.png".to_string(), ByteString(icon.png.clone()));
    }
    ConfigMap {
        metadata: ObjectMeta {
            name: Some(game_files_name(server)),
            labels: Some(K8sPodDriver::base_labels(server)),
            ..Default::default()
        },
        data: Some(data),
        binary_data: Some(binary_data),
        ..Default::default()
    }
}

fn game_files_name(server: &Server) -> String {
    format!("{}-game", K8sPodDriver::resource_name(server))
}

fn takes_game_files(sts: &StatefulSet) -> bool {
    sts.spec
        .template
        .spec
        .as_ref()
        .and_then(|p| p.volumes.as_ref())
        .is_some_and(|v| v.iter().any(|v| v.name == GAME_FILES_VOLUME))
}

fn add_game_files(sts: &mut StatefulSet, server: &Server) {
    let Some(pod) = sts.spec.template.spec.as_mut() else {
        return;
    };
    let Some(game) = pod.containers.first_mut() else {
        return;
    };
    let startup = game.args.take().unwrap_or_default();
    game.args = Some(
        [TAKE_GAME_FILES.to_string(), "halcyon".to_string()]
            .into_iter()
            .chain(startup)
            .collect(),
    );
    game.volume_mounts
        .get_or_insert_with(Vec::new)
        .push(VolumeMount {
            name: GAME_FILES_VOLUME.to_string(),
            mount_path: "/halcyon-game".to_string(),
            read_only: Some(true),
            ..Default::default()
        });
    pod.volumes.get_or_insert_with(Vec::new).push(Volume {
        name: GAME_FILES_VOLUME.to_string(),
        config_map: Some(ConfigMapVolumeSource {
            name: game_files_name(server),
            optional: Some(true),
            ..Default::default()
        }),
        ..Default::default()
    });
}

fn build_statefulset(
    server: &Server,
    template: &GameTemplate,
    desired_replicas: i32,
) -> StatefulSet {
    let name = K8sPodDriver::resource_name(server);
    let pvc_name = format!("{name}-data");
    let selector_labels = K8sPodDriver::selector_labels(server);
    let labels = K8sPodDriver::base_labels(server);
    let mount_path = template.spec.storage.mount_path.clone();

    let mut env_map: BTreeMap<String, String> = BTreeMap::new();
    for var in &template.spec.variables {
        let val = server
            .env_vars
            .get(&var.key)
            .cloned()
            .unwrap_or_else(|| var.default.clone());
        env_map.insert(var.key.clone(), val);
    }
    for (k, v) in &server.env_vars {
        env_map.insert(k.clone(), v.clone());
    }

    let ports_slice: Vec<(String, i32, PortProtocol, PortExposure)> = if server.ports.is_empty() {
        template
            .spec
            .ports
            .iter()
            .map(|p| (p.name.clone(), p.port, p.protocol, p.exposure))
            .collect()
    } else {
        server
            .ports
            .iter()
            .map(|p| (p.name.clone(), p.port, p.protocol, p.exposure))
            .collect()
    };

    for (pname, pport, _, _) in &ports_slice {
        env_map
            .entry(port_env_key(pname))
            .or_insert_with(|| pport.to_string());
    }
    if let Some((_, first_port, _, _)) = ports_slice.first() {
        env_map
            .entry("SERVER_PORT".to_string())
            .or_insert_with(|| first_port.to_string());
    }
    env_map
        .entry("SERVER_MEMORY".to_string())
        .or_insert_with(|| {
            memory_to_mib(&server.resource_limits.memory_limit)
                .unwrap_or(2048)
                .to_string()
        });
    env_map
        .entry("SERVER_IP".to_string())
        .or_insert_with(|| "0.0.0.0".to_string());

    let env_vars: Vec<EnvVar> = env_map
        .into_iter()
        .map(|(key, value)| EnvVar {
            name: key,
            value: Some(value),
            ..Default::default()
        })
        .collect();

    let mut has_internal_ports = false;
    let mut first_tcp_port: Option<i32> = None;
    let container_ports: Vec<ContainerPort> = ports_slice
        .into_iter()
        .map(|(pname, pport, pproto, pexposure)| {
            if pexposure == PortExposure::Internal {
                has_internal_ports = true;
            }
            if pproto == PortProtocol::Tcp && first_tcp_port.is_none() {
                first_tcp_port = Some(pport);
            }
            ContainerPort {
                name: Some(pname),
                container_port: pport,
                protocol: Some(pproto.as_k8s_str().to_string()),
                host_port: (pexposure == PortExposure::HostPort).then_some(pport),
                ..Default::default()
            }
        })
        .collect();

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

    let startup_script = template.render_safe_startup_script(&server.ports);
    let container_image = server
        .image
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(&template.spec.image.default)
        .to_string();

    let readiness_probe = first_tcp_port.map(|port| Probe {
        tcp_socket: Some(TCPSocketAction {
            port: IntOrString::Int(port),
            host: None,
        }),
        initial_delay_seconds: Some(5),
        period_seconds: Some(5),
        timeout_seconds: Some(2),
        failure_threshold: Some(6),
        ..Default::default()
    });

    let main_container = Container {
        name: "game".to_string(),
        image: Some(container_image),
        command: Some(vec!["/bin/sh".to_string(), "-c".to_string()]),
        args: Some(vec![startup_script]),
        working_dir: Some(mount_path.clone()),
        stdin: Some(true),
        tty: Some(true),
        env: Some(env_vars.clone()),
        ports: (!container_ports.is_empty()).then_some(container_ports),
        readiness_probe,
        resources: Some(ResourceRequirements {
            requests: Some(requests),
            limits: Some(limits),
            ..Default::default()
        }),
        volume_mounts: Some(vec![VolumeMount {
            name: "data".to_string(),
            mount_path,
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
            // The last lines of the script become the message of a failed installation.
            termination_message_policy: Some("FallbackToLogsOnError".to_string()),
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
            service_name: has_internal_ports.then(|| format!("{name}-internal")),
            selector: LabelSelector {
                match_labels: Some(selector_labels),
                ..Default::default()
            },
            template: PodTemplateSpec {
                metadata: Some(ObjectMeta {
                    labels: Some(labels),
                    ..Default::default()
                }),
                spec: Some(PodSpec {
                    automount_service_account_token: Some(false),
                    security_context: Some(PodSecurityContext {
                        fs_group: Some(1000),
                        ..Default::default()
                    }),
                    init_containers,
                    containers: vec![main_container],
                    affinity,
                    node_selector,
                    termination_grace_period_seconds: Some(i64::from(
                        template.spec.startup.stop.timeout_seconds,
                    )),
                    volumes: Some(vec![Volume {
                        name: "data".to_string(),
                        persistent_volume_claim: Some(PersistentVolumeClaimVolumeSource {
                            claim_name: pvc_name,
                            ..Default::default()
                        }),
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

/// A waiting reason of Kubernetes in plain words, with its own message where that says more.
fn waiting_text(reason: &str, message: Option<&str>) -> String {
    let text = match reason {
        "PodInitializing" | "ContainerCreating" => "Getting the volume and the image ready",
        "ImagePullBackOff" | "ErrImagePull" => "The image cannot be downloaded",
        "InvalidImageName" => "The name of the image is not valid",
        "CrashLoopBackOff" => "It stopped right after starting and is started again shortly",
        "CreateContainerConfigError" | "CreateContainerError" => "The container cannot be created",
        other => other,
    };
    match message.map(str::trim).filter(|m| !m.is_empty()) {
        Some(m) if reason != "CrashLoopBackOff" => format!("{text}: {m}"),
        _ => text.to_string(),
    }
}

/// Exit code of the install script and the last thing it said.
fn install_failure(term: &ContainerStateTerminated) -> String {
    let last = term
        .message
        .as_deref()
        .and_then(|m| m.lines().map(str::trim).rfind(|l| !l.is_empty()));
    last.map_or_else(
        || format!("The installation failed with code {}.", term.exit_code),
        |l| format!("The installation failed with code {}: {l}", term.exit_code),
    )
}

/// Derives `(ServerStatus, active_node, status_message)` from a Kubernetes `Pod`.
pub fn derive_pod_state(pod: &Pod) -> (ServerStatus, Option<String>, Option<String>) {
    let node = pod.spec.as_ref().and_then(|s| s.node_name.clone());
    if pod.metadata.deletion_timestamp.is_some() {
        return (
            ServerStatus::Stopping,
            node,
            Some("Pod terminating".to_string()),
        );
    }

    let Some(status) = pod.status.as_ref() else {
        return (ServerStatus::Starting, node, None);
    };

    if let Some(init_statuses) = status.init_container_statuses.as_ref() {
        for ic in init_statuses {
            if let Some(state) = ic.state.as_ref() {
                if let Some(wait) = state.waiting.as_ref() {
                    let reason = wait.reason.as_deref().unwrap_or("");
                    if matches!(
                        reason,
                        "ImagePullBackOff"
                            | "ErrImagePull"
                            | "CrashLoopBackOff"
                            | "CreateContainerConfigError"
                            | "InvalidImageName"
                    ) {
                        let failed = ic
                            .last_state
                            .as_ref()
                            .and_then(|s| s.terminated.as_ref())
                            .filter(|_| reason == "CrashLoopBackOff");
                        let msg = failed.map_or_else(
                            || waiting_text(reason, wait.message.as_deref()),
                            |t| format!("{} Trying again shortly.", install_failure(t)),
                        );
                        return (ServerStatus::Degraded, node, Some(msg));
                    }
                }
                if let Some(term) = state.terminated.as_ref()
                    && term.exit_code != 0
                {
                    return (ServerStatus::Failed, node, Some(install_failure(term)));
                }
                if state.running.is_some() {
                    return (
                        ServerStatus::Starting,
                        node,
                        Some("Installing the server files".to_string()),
                    );
                }
            }
        }
    }

    if let Some(game) = status
        .container_statuses
        .as_ref()
        .and_then(|cs| cs.iter().find(|c| c.name == "game"))
    {
        if let Some(state) = game.state.as_ref() {
            if let Some(wait) = state.waiting.as_ref() {
                let reason = wait.reason.as_deref().unwrap_or("Waiting");
                if matches!(
                    reason,
                    "CrashLoopBackOff"
                        | "ImagePullBackOff"
                        | "ErrImagePull"
                        | "CreateContainerConfigError"
                        | "CreateContainerError"
                        | "InvalidImageName"
                ) {
                    let msg = waiting_text(reason, wait.message.as_deref());
                    return (ServerStatus::Degraded, node, Some(msg));
                }
                if !reason.is_empty() {
                    return (
                        ServerStatus::Starting,
                        node,
                        Some(waiting_text(reason, None)),
                    );
                }
            }
            if let Some(term) = state.terminated.as_ref() {
                if term.reason.as_deref() == Some("OOMKilled") || term.exit_code != 0 {
                    let reason = term.reason.as_deref().unwrap_or("Exited");
                    let msg = format!(
                        "{reason} (exit {}): {}",
                        term.exit_code,
                        term.message.as_deref().unwrap_or("")
                    )
                    .trim()
                    .trim_end_matches(':')
                    .to_string();
                    return (ServerStatus::Failed, node, Some(msg));
                }
                return (ServerStatus::Stopped, node, term.reason.clone());
            }
        }
        if game.ready {
            return (ServerStatus::Running, node, None);
        }
    }

    if let Some(conds) = status.conditions.as_ref()
        && let Some(sched) = conds
            .iter()
            .find(|c| c.type_ == "PodScheduled" && c.status == "False")
    {
        let msg = sched
            .message
            .clone()
            .or_else(|| sched.reason.clone())
            .unwrap_or_else(|| "Unschedulable".to_string());
        return (ServerStatus::Degraded, node, Some(msg));
    }

    let phase = status.phase.as_deref().unwrap_or("Unknown");
    let st = match phase {
        "Running" | "Pending" => ServerStatus::Starting,
        "Failed" => ServerStatus::Failed,
        "Succeeded" => ServerStatus::Stopped,
        _ => ServerStatus::Unknown,
    };
    (st, node, status.message.clone())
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

fn require_non_empty_rel_path(rel_path: &str) -> Result<String, RuntimeError> {
    let clean = sanitize_rel_path(rel_path)?;
    if clean.is_empty() {
        return Err(RuntimeError::InvalidState(
            "file path must not be empty".to_string(),
        ));
    }
    Ok(clean)
}

impl K8sPodDriver {
    /// `starting`: the game starts anew anyway, so everything may change.
    async fn apply_server(
        &self,
        server: &Server,
        template: &GameTemplate,
        starting: bool,
    ) -> Result<(), RuntimeError> {
        let client = self.try_client().await?;
        let ns = self.namespace(server);
        let apply = PatchParams::apply("halcyon-controller").force();

        let pvc = build_pvc(server, template);
        let pvc_name = pvc.metadata.name.clone().unwrap_or_default();
        let pvcs: Api<PersistentVolumeClaim> = Api::namespaced(client.clone(), &ns);
        if let Some(existing_pvc) = pvcs.get_opt(&pvc_name).await? {
            let requested_gi = u64::try_from(server.storage_size_gi.max(1)).unwrap_or(1);
            let existing_bytes = existing_pvc
                .spec
                .as_ref()
                .and_then(|s| s.resources.as_ref())
                .and_then(|r| r.requests.as_ref())
                .and_then(|req| req.get("storage"))
                .and_then(|q| parse_memory_bytes(&q.0).ok())
                .unwrap_or(0);
            let desired_bytes = requested_gi.saturating_mul(1024 * 1024 * 1024);
            if desired_bytes > existing_bytes {
                let resize_patch = serde_json::json!({
                    "spec": { "resources": { "requests": { "storage": format!("{requested_gi}Gi") } } }
                });
                pvcs.patch(
                    &pvc_name,
                    &PatchParams::default(),
                    &Patch::Merge(&resize_patch),
                )
                .await?;
            }
        } else {
            pvcs.patch(&pvc_name, &apply, &Patch::Apply(&pvc)).await?;
        }

        let svcs: Api<Service> = Api::namespaced(client.clone(), &ns);
        let mut desired_services =
            build_services_with_lb(server, template, self.shared_load_balancer_ip.as_deref());
        if self.use_external_dns_crds {
            let internal_name = halcyon_core::dns::plan(server, &self.dns)
                .filter(|p| p.problem.is_none() && self.dns.internal && !self.dns.unifi.enabled)
                .map(|p| p.hostname);
            if let Some(hostname) = internal_name
                && let Some(svc) = desired_services.iter_mut().find(|s| {
                    s.spec.as_ref().and_then(|sp| sp.type_.as_deref()) == Some("LoadBalancer")
                })
            {
                let ann = svc.metadata.annotations.get_or_insert_with(BTreeMap::new);
                ann.insert(
                    "external-dns.alpha.kubernetes.io/hostname".to_string(),
                    hostname,
                );
                ann.insert(
                    "external-dns.alpha.kubernetes.io/ttl".to_string(),
                    self.dns.ttl.to_string(),
                );
                ann.insert(DNS_SCOPE_ANNOTATION.to_string(), "internal".to_string());
            }
        }
        let mut desired_names = Vec::with_capacity(desired_services.len());
        for svc in desired_services {
            let svc_name = svc.metadata.name.clone().unwrap_or_default();
            desired_names.push(svc_name.clone());
            svcs.patch(&svc_name, &apply, &Patch::Apply(&svc)).await?;
        }

        let base_name = Self::resource_name(server);
        let dp = DeleteParams::default();
        for suffix in ["lb", "lb-tcp", "lb-udp", "np", "internal"] {
            let candidate = format!("{base_name}-{suffix}");
            if !desired_names.contains(&candidate) {
                ignore_not_found(svcs.delete(&candidate, &dp).await)?;
            }
        }

        let desired_replicas = match server.status {
            ServerStatus::Running | ServerStatus::Starting | ServerStatus::Degraded => 1,
            _ => 0,
        };
        let mut sts = build_statefulset(server, template, desired_replicas);
        let sts_name = sts.metadata.name.clone().unwrap_or_default();
        let stss: Api<StatefulSet> = Api::namespaced(client, &ns);
        if has_game_settings(template) {
            // A game that runs since before Halcyon 0.9.40 would restart only to get the files.
            let runs_without = !starting
                && desired_replicas > 0
                && stss
                    .get_opt(&sts_name)
                    .await?
                    .is_some_and(|old| old.spec.replicas != Some(0) && !takes_game_files(&old));
            if !runs_without {
                add_game_files(&mut sts, server);
            }
        }
        stss.patch(&sts_name, &apply, &Patch::Apply(&sts)).await?;

        if self.use_external_dns_crds
            && let Ok(client) = self.try_client().await
        {
            self.sync_dns(&client, server).await;
        }

        info!(server = %server.name, namespace = %ns, "reconciled k8s-pod workload");
        Ok(())
    }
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
        self.apply_server(server, template, false).await
    }

    async fn put_game_files(&self, server: &Server, files: &GameFiles) -> Result<(), RuntimeError> {
        let client = self.try_client().await?;
        let maps: Api<ConfigMap> = Api::namespaced(client, &self.namespace(server));
        let map = build_game_files(server, files);
        maps.patch(
            &game_files_name(server),
            &PatchParams::apply("halcyon-controller").force(),
            &Patch::Apply(&map),
        )
        .await?;
        Ok(())
    }

    async fn delete_server(&self, server: &Server) -> Result<(), RuntimeError> {
        let client = self.try_client().await?;
        let ns = self.namespace(server);
        let base_name = Self::resource_name(server);
        let dp = DeleteParams::default();

        let stss: Api<StatefulSet> = Api::namespaced(client.clone(), &ns);
        ignore_not_found(stss.delete(&base_name, &dp).await)?;

        let svcs: Api<Service> = Api::namespaced(client.clone(), &ns);
        for suffix in ["lb", "lb-tcp", "lb-udp", "np", "internal"] {
            ignore_not_found(svcs.delete(&format!("{base_name}-{suffix}"), &dp).await)?;
        }

        let jobs: Api<Job> = Api::namespaced(client.clone(), &ns);
        ignore_not_found(jobs.delete(&format!("{base_name}-reinstall"), &dp).await)?;

        let dns: Api<DynamicObject> =
            Api::namespaced_with(client.clone(), &ns, &dns_endpoint_resource());
        for suffix in ["dns-in", "dns-pub"] {
            if let Err(err) =
                ignore_not_found(dns.delete(&format!("{base_name}-{suffix}"), &dp).await)
            {
                warn!(server = %server.name, error = %err, "could not remove DNS records");
            }
        }

        let maps: Api<ConfigMap> = Api::namespaced(client.clone(), &ns);
        if let Err(err) = ignore_not_found(maps.delete(&game_files_name(server), &dp).await) {
            warn!(server = %server.name, error = %err, "could not remove the game settings");
        }

        let pvcs: Api<PersistentVolumeClaim> = Api::namespaced(client, &ns);
        ignore_not_found(pvcs.delete(&format!("{base_name}-data"), &dp).await)?;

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
        let pods: Api<Pod> = Api::namespaced(client, &ns);

        match action {
            PowerAction::Start => {
                let mut srv = server.clone();
                srv.status = ServerStatus::Starting;
                self.apply_server(&srv, template, true).await?;
            }
            PowerAction::Stop => {
                if template.spec.startup.stop.method == "stdin"
                    && !template.spec.startup.stop.command.is_empty()
                    && self
                        .send_stdin(server, &template.spec.startup.stop.command)
                        .await
                        .is_ok()
                {
                    tokio::time::sleep(Duration::from_secs(2)).await;
                }
                let patch = serde_json::json!({ "spec": { "replicas": 0 } });
                ignore_not_found(
                    stss.patch(&sts_name, &PatchParams::default(), &Patch::Merge(&patch))
                        .await,
                )?;
            }
            PowerAction::Kill => {
                let patch = serde_json::json!({ "spec": { "replicas": 0 } });
                ignore_not_found(
                    stss.patch(&sts_name, &PatchParams::default(), &Patch::Merge(&patch))
                        .await,
                )?;
                ignore_not_found(
                    pods.delete(
                        &Self::pod_name(server),
                        &DeleteParams::background().grace_period(0),
                    )
                    .await,
                )?;
            }
            PowerAction::Restart => {
                if stss.get_opt(&sts_name).await?.is_none() {
                    let mut srv = server.clone();
                    srv.status = ServerStatus::Starting;
                    self.apply_server(&srv, template, true).await?;
                    return Ok(());
                }
                let pod_name = Self::pod_name(server);
                let old = pods.get_opt(&pod_name).await?.and_then(|p| p.metadata.uid);
                if template.spec.startup.stop.method == "stdin"
                    && !template.spec.startup.stop.command.is_empty()
                    && self
                        .send_stdin(server, &template.spec.startup.stop.command)
                        .await
                        .is_ok()
                {
                    tokio::time::sleep(Duration::from_secs(2)).await;
                }
                let mut srv = server.clone();
                srv.status = ServerStatus::Starting;
                self.apply_server(&srv, template, true).await?;
                // A changed pod is replaced by Kubernetes already; the new one must stay.
                if let Some(uid) = old {
                    let only_old = DeleteParams {
                        preconditions: Some(Preconditions {
                            uid: Some(uid),
                            resource_version: None,
                        }),
                        ..DeleteParams::default()
                    };
                    match pods.delete(&pod_name, &only_old).await {
                        Err(kube::Error::Api(e)) if e.code == 409 => {}
                        other => ignore_not_found(other)?,
                    }
                }
            }
        }
        Ok(())
    }

    async fn reinstall_server(
        &self,
        server: &Server,
        template: &GameTemplate,
    ) -> Result<(), RuntimeError> {
        if template.spec.install.is_none() {
            return Err(RuntimeError::InvalidState(
                "template has no install step configured".to_string(),
            ));
        }
        let client = self.try_client().await?;
        let ns = self.namespace(server);
        let base_name = Self::resource_name(server);
        let pod_name = Self::pod_name(server);
        let pods: Api<Pod> = Api::namespaced(client.clone(), &ns);

        if self.ensure_game_container_running(server).await.is_ok() {
            self.exec_command_bytes(
                server,
                vec![
                    "rm".to_string(),
                    "-f".to_string(),
                    "/mnt/server/.halcyon-installed".to_string(),
                    format!(
                        "{}/.halcyon-installed",
                        template.spec.storage.mount_path.trim_end_matches('/')
                    ),
                ],
                16 * 1024,
            )
            .await?;
            ignore_not_found(pods.delete(&pod_name, &DeleteParams::default()).await)?;
            let mut srv = server.clone();
            srv.status = ServerStatus::Starting;
            return self.apply_server(&srv, template, true).await;
        }

        // Pod is not running: scale down to release RWO PVC, run a quick marker-cleanup Job,
        // then scale back up so the initContainer runs on boot.
        let stss: Api<StatefulSet> = Api::namespaced(client.clone(), &ns);
        let scale_down = serde_json::json!({ "spec": { "replicas": 0 } });
        ignore_not_found(
            stss.patch(
                &base_name,
                &PatchParams::default(),
                &Patch::Merge(&scale_down),
            )
            .await,
        )?;
        ignore_not_found(pods.delete(&pod_name, &DeleteParams::default()).await)?;

        let jobs: Api<Job> = Api::namespaced(client.clone(), &ns);
        let job_name = format!("{base_name}-reinstall");
        ignore_not_found(jobs.delete(&job_name, &DeleteParams::background()).await)?;

        let job = Job {
            metadata: ObjectMeta {
                name: Some(job_name.clone()),
                namespace: Some(ns),
                labels: Some(Self::base_labels(server)),
                ..Default::default()
            },
            spec: Some(JobSpec {
                ttl_seconds_after_finished: Some(60),
                backoff_limit: Some(1),
                template: PodTemplateSpec {
                    metadata: None,
                    spec: Some(PodSpec {
                        restart_policy: Some("Never".to_string()),
                        automount_service_account_token: Some(false),
                        security_context: Some(PodSecurityContext {
                            fs_group: Some(1000),
                            ..Default::default()
                        }),
                        containers: vec![Container {
                            name: "clear-marker".to_string(),
                            image: Some("busybox:1.36".to_string()),
                            command: Some(vec![
                                "sh".to_string(),
                                "-c".to_string(),
                                "rm -f /mnt/server/.halcyon-installed".to_string(),
                            ]),
                            volume_mounts: Some(vec![VolumeMount {
                                name: "data".to_string(),
                                mount_path: "/mnt/server".to_string(),
                                ..Default::default()
                            }]),
                            ..Default::default()
                        }],
                        volumes: Some(vec![Volume {
                            name: "data".to_string(),
                            persistent_volume_claim: Some(PersistentVolumeClaimVolumeSource {
                                claim_name: format!("{base_name}-data"),
                                ..Default::default()
                            }),
                            ..Default::default()
                        }]),
                        ..Default::default()
                    }),
                },
                ..Default::default()
            }),
            ..Default::default()
        };

        jobs.create(&PostParams::default(), &job).await?;
        let mut completed = false;
        for _ in 0..15 {
            tokio::time::sleep(Duration::from_secs(1)).await;
            if let Some(j) = jobs.get_opt(&job_name).await?
                && let Some(st) = j.status.as_ref()
            {
                if st.succeeded.unwrap_or(0) > 0 {
                    completed = true;
                    break;
                }
                if st.failed.unwrap_or(0) > 0 {
                    ignore_not_found(jobs.delete(&job_name, &DeleteParams::background()).await)?;
                    return Err(RuntimeError::Io(
                        "reinstall marker cleanup job failed".to_string(),
                    ));
                }
            }
        }
        if !completed {
            // Long PVC detach or cold busybox pull: finish watching in the background so the
            // HTTP handler returns before kronos-http's 30s request timeout.
            let bg_driver = Self {
                client: RwLock::new(Some(client)),
                default_namespace: self.default_namespace.clone(),
                dns: self.dns.clone(),
                shared_load_balancer_ip: self.shared_load_balancer_ip.clone(),
                use_external_dns_crds: self.use_external_dns_crds,
            };
            let bg_server = server.clone();
            let bg_template = template.clone();
            let bg_ns = bg_driver.namespace(server);
            tokio::spawn(async move {
                let Ok(bg_client) = bg_driver.try_client().await else {
                    return;
                };
                let bg_jobs: Api<Job> = Api::namespaced(bg_client, &bg_ns);
                for _ in 0..120 {
                    tokio::time::sleep(Duration::from_secs(1)).await;
                    match bg_jobs.get_opt(&job_name).await {
                        Ok(Some(j)) => {
                            if let Some(st) = j.status.as_ref() {
                                if st.succeeded.unwrap_or(0) > 0 {
                                    break;
                                }
                                if st.failed.unwrap_or(0) > 0 {
                                    warn!(server = %bg_server.name, "reinstall marker cleanup job failed");
                                    let _ = bg_jobs
                                        .delete(&job_name, &DeleteParams::background())
                                        .await;
                                    return;
                                }
                            }
                        }
                        Ok(None) => break,
                        Err(err) => {
                            warn!(server = %bg_server.name, error = %err, "failed polling reinstall job");
                            return;
                        }
                    }
                }
                let _ = bg_jobs.delete(&job_name, &DeleteParams::background()).await;
                let mut srv = bg_server;
                srv.status = ServerStatus::Starting;
                if let Err(err) = bg_driver.ensure_server(&srv, &bg_template).await {
                    warn!(server = %srv.name, error = %err, "failed scaling server back up after reinstall");
                }
            });
            return Ok(());
        }
        ignore_not_found(jobs.delete(&job_name, &DeleteParams::background()).await)?;

        let mut srv = server.clone();
        srv.status = ServerStatus::Starting;
        self.apply_server(&srv, template, true).await
    }

    async fn get_status(&self, server: &Server) -> Result<ServerRuntimeState, RuntimeError> {
        let client = self.try_client().await?;
        let ns = self.namespace(server);
        let pod_name = Self::pod_name(server);
        let pods: Api<Pod> = Api::namespaced(client.clone(), &ns);

        let (status, active_node, mut status_message) = match pods.get_opt(&pod_name).await? {
            None => (ServerStatus::Stopped, None, None),
            Some(pod) => derive_pod_state(&pod),
        };

        if matches!(
            status,
            ServerStatus::Starting | ServerStatus::Degraded | ServerStatus::Failed
        ) && status_message.is_none()
        {
            let events: Api<Event> = Api::namespaced(client.clone(), &ns);
            let lp = ListParams::default().fields(&format!("involvedObject.name={pod_name}"));
            if let Ok(ev_list) = events.list(&lp).await {
                status_message = ev_list
                    .items
                    .into_iter()
                    .rev()
                    .find(|e| e.type_.as_deref() == Some("Warning"))
                    .and_then(|e| e.message);
            }
        }

        let svcs: Api<Service> = Api::namespaced(client, &ns);
        let lp = ListParams::default().labels(&format!("halcyon.io/server-id={}", server.id));
        let svc_list = svcs.list(&lp).await?;
        let ports = extract_ports_from_services(&svc_list.items);

        Ok(ServerRuntimeState {
            status,
            status_message,
            active_node,
            ports,
        })
    }

    async fn list_namespace_runtime_states(
        &self,
        namespace: &str,
    ) -> Result<HashMap<Uuid, ServerRuntimeState>, RuntimeError> {
        let client = self.try_client().await?;
        let lp = ListParams::default().labels("app.kubernetes.io/managed-by=halcyon");

        let pods: Api<Pod> = Api::namespaced(client.clone(), namespace);
        let pod_list = pods.list(&lp).await?;
        let svcs: Api<Service> = Api::namespaced(client, namespace);
        let svc_list = svcs.list(&lp).await?;

        let mut states: HashMap<Uuid, ServerRuntimeState> = HashMap::new();
        for pod in pod_list.items {
            let Some(sid) = pod
                .metadata
                .labels
                .as_ref()
                .and_then(|l| l.get("halcyon.io/server-id"))
                .and_then(|s| Uuid::parse_str(s).ok())
            else {
                continue;
            };
            let (status, active_node, status_message) = derive_pod_state(&pod);
            states.insert(
                sid,
                ServerRuntimeState {
                    status,
                    status_message,
                    active_node,
                    ports: Vec::new(),
                },
            );
        }

        for svc in svc_list.items {
            let Some(sid) = svc
                .metadata
                .labels
                .as_ref()
                .and_then(|l| l.get("halcyon.io/server-id"))
                .and_then(|s| Uuid::parse_str(s).ok())
            else {
                continue;
            };
            let svc_ports = extract_ports_from_services(std::slice::from_ref(&svc));
            let entry = states.entry(sid).or_insert(ServerRuntimeState {
                status: ServerStatus::Stopped,
                status_message: None,
                active_node: None,
                ports: Vec::new(),
            });
            entry.ports.extend(svc_ports);
        }

        Ok(states)
    }

    async fn get_stats(&self, server: &Server) -> Result<ServerStats, RuntimeError> {
        let client = self.try_client().await?;
        let ns = self.namespace(server);
        let pod_name = Self::pod_name(server);
        let pods: Api<Pod> = Api::namespaced(client.clone(), &ns);

        let Some(pod) = pods.get_opt(&pod_name).await? else {
            return Ok(ServerStats {
                available: false,
                message: Some("server is stopped".to_string()),
                ..Default::default()
            });
        };

        let game_status = pod
            .status
            .as_ref()
            .and_then(|s| s.container_statuses.as_ref())
            .and_then(|cs| cs.iter().find(|c| c.name == "game"));
        let restart_count = game_status.map_or(0, |c| c.restart_count);
        let started_at = game_status
            .and_then(|c| c.state.as_ref())
            .and_then(|s| s.running.as_ref())
            .and_then(|r| r.started_at.as_ref())
            .and_then(|t| DateTime::parse_from_rfc3339(&t.0.to_string()).ok())
            .map(|dt| dt.with_timezone(&chrono::Utc));
        // Asked only while the game runs, not during the installation
        let game_ip = started_at
            .and(pod.status.as_ref())
            .and_then(|s| s.pod_ip.clone());

        let ar = ApiResource {
            group: "metrics.k8s.io".to_string(),
            version: "v1beta1".to_string(),
            api_version: "metrics.k8s.io/v1beta1".to_string(),
            kind: "PodMetrics".to_string(),
            plural: "pods".to_string(),
        };
        let metrics_api: Api<DynamicObject> = Api::namespaced_with(client, &ns, &ar);
        match metrics_api.get_opt(&pod_name).await {
            Ok(Some(obj)) => {
                let mut cpu_millicores = None;
                let mut memory_bytes = None;
                if let Some(containers) = obj.data.get("containers").and_then(|v| v.as_array()) {
                    let target = containers
                        .iter()
                        .find(|c| c.get("name").and_then(|n| n.as_str()) == Some("game"))
                        .or_else(|| containers.first());
                    if let Some(usage) = target.and_then(|c| c.get("usage")) {
                        cpu_millicores = usage
                            .get("cpu")
                            .and_then(|v| v.as_str())
                            .and_then(parse_metrics_cpu_millicores);
                        memory_bytes = usage
                            .get("memory")
                            .and_then(|v| v.as_str())
                            .and_then(|s| parse_memory_bytes(s).ok());
                    }
                }
                Ok(ServerStats {
                    available: cpu_millicores.is_some() || memory_bytes.is_some(),
                    message: None,
                    cpu_millicores,
                    memory_bytes,
                    restart_count,
                    started_at,
                    game_ip,
                    game: None,
                })
            }
            Ok(None) | Err(kube::Error::Api(_)) => Ok(ServerStats {
                available: false,
                message: Some("metrics-server data unavailable for pod".to_string()),
                cpu_millicores: None,
                memory_bytes: None,
                restart_count,
                started_at,
                game_ip,
                game: None,
            }),
            Err(err) => Err(RuntimeError::Kube(err)),
        }
    }

    async fn list_nodes(&self) -> Result<Vec<ClusterNode>, RuntimeError> {
        let client = self.try_client().await?;
        let nodes: Api<Node> = Api::all(client.clone());
        let list = nodes.list(&ListParams::default()).await?;

        // Reservations per node: every pod that still holds its slot (not Succeeded/Failed).
        // Listing pods cluster-wide needs the nodes-reader ClusterRole; without it the page
        // still shows capacity, just no breakdown.
        let mut workloads: HashMap<String, Vec<NodeWorkload>> = HashMap::new();
        match Api::<Pod>::all(client.clone())
            .list(&ListParams::default())
            .await
        {
            Ok(pods) => {
                for pod in pods.items {
                    let Some(node_name) = pod.spec.as_ref().and_then(|s| s.node_name.clone())
                    else {
                        continue;
                    };
                    let phase = pod
                        .status
                        .as_ref()
                        .and_then(|s| s.phase.clone())
                        .unwrap_or_default();
                    if phase == "Succeeded" || phase == "Failed" {
                        continue;
                    }
                    let (cpu_req, mem_req, cpu_lim, mem_lim) = pod_resources(&pod);
                    let labels = pod.metadata.labels.clone().unwrap_or_default();
                    let restarts = pod
                        .status
                        .as_ref()
                        .and_then(|s| s.container_statuses.as_ref())
                        .map_or(0, |cs| {
                            cs.iter()
                                .map(|c| u32::try_from(c.restart_count).unwrap_or(0))
                                .sum()
                        });
                    let started_at = pod
                        .status
                        .as_ref()
                        .and_then(|s| s.start_time.as_ref())
                        .map(|t| t.0.to_string());
                    workloads.entry(node_name).or_default().push(NodeWorkload {
                        name: pod.metadata.name.clone().unwrap_or_default(),
                        namespace: pod.metadata.namespace.clone().unwrap_or_default(),
                        server_id: labels.get("halcyon.io/server-id").cloned(),
                        server_slug: labels.get("halcyon.io/server-slug").cloned(),
                        phase,
                        cpu_request_milli: cpu_req,
                        memory_request_bytes: mem_req,
                        cpu_limit_milli: cpu_lim,
                        memory_limit_bytes: mem_lim,
                        restarts,
                        started_at,
                    });
                }
            }
            Err(err) => warn!(error = %err, "listing pods for node usage failed"),
        }

        // Live use, when metrics-server is there.
        let mut usage: HashMap<String, (Option<u64>, Option<u64>)> = HashMap::new();
        let ar = ApiResource {
            group: "metrics.k8s.io".to_string(),
            version: "v1beta1".to_string(),
            api_version: "metrics.k8s.io/v1beta1".to_string(),
            kind: "NodeMetrics".to_string(),
            plural: "nodes".to_string(),
        };
        if let Ok(metrics) = Api::<DynamicObject>::all_with(client, &ar)
            .list(&ListParams::default())
            .await
        {
            for m in metrics.items {
                let Some(name) = m.metadata.name.clone() else {
                    continue;
                };
                let u = m.data.get("usage");
                let cpu = u
                    .and_then(|v| v.get("cpu"))
                    .and_then(|v| v.as_str())
                    .and_then(parse_metrics_cpu_millicores);
                let mem = u
                    .and_then(|v| v.get("memory"))
                    .and_then(|v| v.as_str())
                    .and_then(|s| parse_memory_bytes(s).ok());
                usage.insert(name, (cpu, mem));
            }
        }

        let mut out = Vec::with_capacity(list.items.len());
        for node in list.items {
            let created_at = node
                .metadata
                .creation_timestamp
                .as_ref()
                .map(|t| t.0.to_string());
            let status = node.status.as_ref();
            let internal_ip = status
                .and_then(|s| s.addresses.as_ref())
                .and_then(|a| a.iter().find(|a| a.type_ == "InternalIP"))
                .map(|a| a.address.clone());
            let conditions: Vec<NodeCondition> = status
                .and_then(|s| s.conditions.as_ref())
                .map_or_else(Vec::new, |cs| {
                    cs.iter()
                        .map(|c| NodeCondition {
                            kind: c.type_.clone(),
                            status: c.status.clone(),
                            reason: c.reason.clone(),
                            message: c.message.clone(),
                            since: c.last_transition_time.as_ref().map(|t| t.0.to_string()),
                        })
                        .collect()
                });
            let ready_since = conditions
                .iter()
                .find(|c| c.kind == "Ready" && c.status == "True")
                .and_then(|c| c.since.clone());
            let pods_allocatable = status
                .and_then(|s| s.allocatable.as_ref())
                .and_then(|a| a.get("pods"))
                .and_then(|q| q.0.parse::<u64>().ok())
                .unwrap_or(0);
            let storage = |key: &str, cap: bool| {
                status
                    .and_then(|s| {
                        if cap {
                            s.capacity.as_ref()
                        } else {
                            s.allocatable.as_ref()
                        }
                    })
                    .and_then(|a| a.get(key))
                    .and_then(|q| parse_memory_bytes(&q.0).ok())
            };
            let ephemeral_storage_capacity_bytes = storage("ephemeral-storage", true);
            let ephemeral_storage_allocatable_bytes = storage("ephemeral-storage", false);
            let taints = node
                .spec
                .as_ref()
                .and_then(|s| s.taints.as_ref())
                .map_or_else(Vec::new, |ts| {
                    ts.iter()
                        .map(|t| match &t.value {
                            Some(v) if !v.is_empty() => format!("{}={}:{}", t.key, v, t.effect),
                            _ => format!("{}:{}", t.key, t.effect),
                        })
                        .collect()
                });
            let name = node.metadata.name.unwrap_or_default();
            let labels = node
                .metadata
                .labels
                .unwrap_or_default()
                .into_iter()
                .collect::<HashMap<_, _>>();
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
                .is_some_and(|c| c.status == "True");
            let cpu_capacity = node
                .status
                .as_ref()
                .and_then(|s| s.capacity.as_ref())
                .and_then(|c| c.get("cpu"))
                .map_or_else(|| "0".to_string(), |q| q.0.clone());
            let memory_capacity = node
                .status
                .as_ref()
                .and_then(|s| s.capacity.as_ref())
                .and_then(|c| c.get("memory"))
                .map_or_else(|| "0".to_string(), |q| q.0.clone());
            let node_info = node.status.as_ref().and_then(|s| s.node_info.as_ref());
            let allocatable = node.status.as_ref().and_then(|s| s.allocatable.as_ref());
            let cpu_allocatable_milli = allocatable
                .and_then(|a| a.get("cpu"))
                .and_then(|q| halcyon_core::parse_cpu_millicores(&q.0).ok())
                .or_else(|| halcyon_core::parse_cpu_millicores(&cpu_capacity).ok())
                .unwrap_or(0);
            let memory_allocatable_bytes = allocatable
                .and_then(|a| a.get("memory"))
                .and_then(|q| parse_memory_bytes(&q.0).ok())
                .or_else(|| parse_memory_bytes(&memory_capacity).ok())
                .unwrap_or(0);
            let mut pods = workloads.remove(&name).unwrap_or_default();
            pods.sort_by(|a, b| {
                b.cpu_request_milli
                    .cmp(&a.cpu_request_milli)
                    .then(b.memory_request_bytes.cmp(&a.memory_request_bytes))
            });
            let cpu_requested_milli = pods.iter().map(|p| p.cpu_request_milli).sum();
            let memory_requested_bytes = pods.iter().map(|p| p.memory_request_bytes).sum();
            let (cpu_usage_milli, memory_usage_bytes) =
                usage.get(&name).copied().unwrap_or((None, None));

            out.push(ClusterNode {
                name,
                ready,
                roles,
                labels,
                cpu_capacity,
                memory_capacity,
                kubelet_version: node_info.map(|i| i.kubelet_version.clone()),
                os_image: node_info.map(|i| i.os_image.clone()),
                cpu_allocatable_milli,
                memory_allocatable_bytes,
                cpu_requested_milli,
                memory_requested_bytes,
                cpu_usage_milli,
                memory_usage_bytes,
                workloads: pods,
                internal_ip,
                kernel_version: node_info.map(|i| i.kernel_version.clone()),
                container_runtime: node_info.map(|i| i.container_runtime_version.clone()),
                architecture: node_info.map(|i| i.architecture.clone()),
                created_at,
                ready_since,
                pods_allocatable,
                ephemeral_storage_capacity_bytes,
                ephemeral_storage_allocatable_bytes,
                conditions,
                taints,
            });
        }
        Ok(out)
    }

    async fn stream_logs(
        &self,
        server: &Server,
        start: LogStart,
    ) -> Result<LogByteStream, RuntimeError> {
        let client = self.try_client().await?;
        let ns = self.namespace(server);
        let pods: Api<Pod> = Api::namespaced(client, &ns);
        let pod_name = Self::pod_name(server);

        let pod = pods
            .get_opt(&pod_name)
            .await?
            .ok_or_else(|| RuntimeError::WorkloadNotReady("server is stopped".to_string()))?;
        let container_name = resolve_log_container(&pod)?;

        let (tail_lines, since_seconds) = match start {
            LogStart::Tail(n) => (Some(n), None),
            LogStart::SinceSeconds(s) => (None, Some(s.max(1))),
        };
        let params = LogParams {
            follow: true,
            tail_lines,
            since_seconds,
            container: Some(container_name.to_string()),
            ..Default::default()
        };
        let reader = match pods.log_stream(&pod_name, &params).await {
            Err(kube::Error::Api(e)) if e.message.contains("is waiting to start") => {
                return Err(RuntimeError::WorkloadNotReady(
                    "the server is still getting ready".to_string(),
                ));
            }
            other => other?,
        };
        let chunk_stream = stream::try_unfold(reader, |mut r| async move {
            let mut buf = Vec::new();
            match (&mut r).take(65_536).read_until(b'\n', &mut buf).await {
                Ok(0) => Ok(None),
                Ok(_) => Ok(Some((String::from_utf8_lossy(&buf).into_owned(), r))),
                Err(err) => Err(RuntimeError::Io(err.to_string())),
            }
        });
        Ok(Box::pin(chunk_stream))
    }

    async fn get_logs(&self, server: &Server, tail_lines: i64) -> Result<String, RuntimeError> {
        let client = self.try_client().await?;
        let ns = self.namespace(server);
        let pods: Api<Pod> = Api::namespaced(client, &ns);
        let pod_name = Self::pod_name(server);

        let pod = pods
            .get_opt(&pod_name)
            .await?
            .ok_or_else(|| RuntimeError::WorkloadNotReady("server is stopped".to_string()))?;
        let container_name = resolve_log_container(&pod)?;

        let params = LogParams {
            follow: false,
            tail_lines: Some(tail_lines.clamp(1, 5000)),
            container: Some(container_name.to_string()),
            ..Default::default()
        };
        Ok(pods.logs(&pod_name, &params).await?)
    }

    async fn send_stdin(&self, server: &Server, command: &str) -> Result<(), RuntimeError> {
        self.ensure_game_container_running(server).await?;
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
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        drop(attached);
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

        let script = r#"
ROOT="$1"
REL="$2"
R=$(cd -P -- "$ROOT" 2>/dev/null && pwd -P) || { echo "server root unavailable" >&2; exit 2; }
if [ -z "$REL" ]; then
  T="$R"
else
  T=$(cd -P -- "$ROOT/$REL" 2>/dev/null && pwd -P) || { echo "directory not found" >&2; exit 2; }
fi
case "$T" in
  "$R"|"$R"/*) ;;
  *) echo "path escapes server root" >&2; exit 3 ;;
esac
for f in "$T"/* "$T"/.[!.]* "$T"/..?*; do
  [ -e "$f" ] || [ -L "$f" ] || continue
  base=$(basename -- "$f")
  if [ -d "$f" ]; then
    kind="d"
  else
    kind="f"
  fi
  if meta=$(stat -c '%s	%Y' -- "$f" 2>/dev/null); then
    printf '%s\t%s\t%s\n' "$kind" "$meta" "$base"
  else
    size=$(wc -c < "$f" 2>/dev/null || echo 0)
    printf '%s\t%s\t0\t%s\n' "$kind" "$size" "$base"
  fi
done
"#;

        let raw = self
            .exec_command_bytes(
                server,
                vec![
                    "sh".to_string(),
                    "-c".to_string(),
                    script.to_string(),
                    "_".to_string(),
                    root.to_string(),
                    rel.clone(),
                ],
                MAX_READ_FILE_BYTES,
            )
            .await?;

        let output = String::from_utf8_lossy(&raw);
        let mut entries = Vec::new();
        for line in output.lines() {
            if line.trim().is_empty() {
                continue;
            }
            let parts: Vec<&str> = line.splitn(4, '\t').collect();
            if parts.len() != 4 {
                continue;
            }
            let is_dir = parts[0] == "d";
            let size = parts[1].trim().parse::<u64>().unwrap_or(0);
            let mtime_secs = parts[2].trim().parse::<i64>().unwrap_or(0);
            let modified = (mtime_secs > 0)
                .then(|| DateTime::from_timestamp(mtime_secs, 0))
                .flatten()
                .map(|dt| dt.to_rfc3339());
            let name = parts[3].to_string();
            if name == "." || name == ".." {
                continue;
            }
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
                modified,
            });
        }
        entries.sort_by(|a, b| b.is_dir.cmp(&a.is_dir).then_with(|| a.name.cmp(&b.name)));
        Ok(entries)
    }

    async fn read_file(
        &self,
        server: &Server,
        template: &GameTemplate,
        rel_path: &str,
    ) -> Result<String, RuntimeError> {
        let bytes = self.read_file_bytes(server, template, rel_path).await?;
        String::from_utf8(bytes).map_err(|_| {
            RuntimeError::InvalidState(
                "file contains binary data; use binary download endpoint".to_string(),
            )
        })
    }

    async fn read_file_bytes(
        &self,
        server: &Server,
        template: &GameTemplate,
        rel_path: &str,
    ) -> Result<Vec<u8>, RuntimeError> {
        let rel = require_non_empty_rel_path(rel_path)?;
        let root = template.spec.storage.mount_path.trim_end_matches('/');

        let script = r#"
ROOT="$1"
REL="$2"
R=$(cd -P -- "$ROOT" 2>/dev/null && pwd -P) || { echo "server root unavailable" >&2; exit 2; }
TARGET="$ROOT/$REL"
[ -f "$TARGET" ] || { echo "file not found" >&2; exit 2; }
PARENT=$(cd -P -- "$(dirname -- "$TARGET")" 2>/dev/null && pwd -P) || { echo "invalid parent" >&2; exit 2; }
case "$PARENT" in
  "$R"|"$R"/*) ;;
  *) echo "path escapes server root" >&2; exit 3 ;;
esac
if [ -L "$TARGET" ]; then
  RP=$(readlink -f -- "$TARGET" 2>/dev/null || true)
  case "$RP" in
    "$R"/*) ;;
    *) echo "symlink escapes server root" >&2; exit 3 ;;
  esac
fi
cat -- "$TARGET"
"#;

        self.exec_command_bytes(
            server,
            vec![
                "sh".to_string(),
                "-c".to_string(),
                script.to_string(),
                "_".to_string(),
                root.to_string(),
                rel,
            ],
            MAX_READ_FILE_BYTES,
        )
        .await
    }

    async fn write_file(
        &self,
        server: &Server,
        template: &GameTemplate,
        rel_path: &str,
        content: &str,
    ) -> Result<(), RuntimeError> {
        self.write_file_bytes(server, template, rel_path, content.as_bytes())
            .await
    }

    async fn write_file_bytes(
        &self,
        server: &Server,
        template: &GameTemplate,
        rel_path: &str,
        data: &[u8],
    ) -> Result<(), RuntimeError> {
        if data.len() > MAX_WRITE_FILE_BYTES {
            return Err(RuntimeError::PayloadTooLarge(format!(
                "file size {} exceeds 5 MiB limit",
                data.len()
            )));
        }
        let rel = require_non_empty_rel_path(rel_path)?;
        let root = template.spec.storage.mount_path.trim_end_matches('/');
        self.ensure_game_container_running(server).await?;

        let client = self.try_client().await?;
        let ns = self.namespace(server);
        let pods: Api<Pod> = Api::namespaced(client, &ns);
        let pod_name = Self::pod_name(server);
        let ap = AttachParams::default()
            .container("game")
            .stdin(true)
            .stdout(true)
            .stderr(true);

        let script = r#"
ROOT="$1"
REL="$2"
R=$(cd -P -- "$ROOT" 2>/dev/null && pwd -P) || { echo "server root unavailable" >&2; exit 2; }
TARGET="$ROOT/$REL"
DIR=$(dirname -- "$TARGET")
mkdir -p -- "$DIR"
PARENT=$(cd -P -- "$DIR" 2>/dev/null && pwd -P) || { echo "invalid parent" >&2; exit 2; }
case "$PARENT" in
  "$R"|"$R"/*) ;;
  *) echo "path escapes server root" >&2; exit 3 ;;
esac
if [ -L "$TARGET" ]; then
  echo "refusing to overwrite symlink" >&2
  exit 3
fi
cat > "$TARGET"
"#;

        let mut attached = pods
            .exec(&pod_name, ["sh", "-c", script, "_", root, &rel], &ap)
            .await?;
        if let Some(mut stdin) = attached.stdin() {
            stdin
                .write_all(data)
                .await
                .map_err(|e| RuntimeError::Io(e.to_string()))?;
            stdin
                .shutdown()
                .await
                .map_err(|e| RuntimeError::Io(e.to_string()))?;
        }
        let stdout_opt = attached.stdout();
        let stderr_opt = attached.stderr();
        let (stdout_res, stderr_res) = tokio::join!(
            read_capped(stdout_opt, 64 * 1024),
            read_capped(stderr_opt, 64 * 1024),
        );
        let _ = stdout_res?;
        let stderr_buf = stderr_res?;

        let status = match attached.take_status() {
            Some(fut) => fut.await,
            None => None,
        };
        if let Some(st) = status
            && st.status.as_deref() == Some("Failure")
        {
            let err_txt = String::from_utf8_lossy(&stderr_buf);
            let msg = st.message.unwrap_or_else(|| "write failed".to_string());
            return Err(map_exec_failure(&msg, &err_txt));
        }
        Ok(())
    }

    async fn delete_file(
        &self,
        server: &Server,
        template: &GameTemplate,
        rel_path: &str,
    ) -> Result<(), RuntimeError> {
        let rel = require_non_empty_rel_path(rel_path)?;
        let root = template.spec.storage.mount_path.trim_end_matches('/');
        let script = r#"
ROOT="$1"
REL="$2"
R=$(cd -P -- "$ROOT" 2>/dev/null && pwd -P) || { echo "server root unavailable" >&2; exit 2; }
TARGET="$ROOT/$REL"
PARENT=$(cd -P -- "$(dirname -- "$TARGET")" 2>/dev/null && pwd -P) || { echo "invalid parent" >&2; exit 2; }
case "$PARENT" in
  "$R"|"$R"/*) ;;
  *) echo "path escapes server root" >&2; exit 3 ;;
esac
rm -rf -- "$TARGET"
"#;
        self.exec_command_bytes(
            server,
            vec![
                "sh".to_string(),
                "-c".to_string(),
                script.to_string(),
                "_".to_string(),
                root.to_string(),
                rel,
            ],
            64 * 1024,
        )
        .await?;
        Ok(())
    }

    async fn mkdir(
        &self,
        server: &Server,
        template: &GameTemplate,
        rel_path: &str,
    ) -> Result<(), RuntimeError> {
        let rel = require_non_empty_rel_path(rel_path)?;
        let root = template.spec.storage.mount_path.trim_end_matches('/');
        let script = r#"
ROOT="$1"
REL="$2"
R=$(cd -P -- "$ROOT" 2>/dev/null && pwd -P) || exit 2
mkdir -p -- "$ROOT/$REL"
T=$(cd -P -- "$ROOT/$REL" 2>/dev/null && pwd -P) || exit 2
case "$T" in
  "$R"|"$R"/*) ;;
  *) echo "path escapes server root" >&2; exit 3 ;;
esac
"#;
        self.exec_command_bytes(
            server,
            vec![
                "sh".to_string(),
                "-c".to_string(),
                script.to_string(),
                "_".to_string(),
                root.to_string(),
                rel,
            ],
            64 * 1024,
        )
        .await?;
        Ok(())
    }

    async fn rename_file(
        &self,
        server: &Server,
        template: &GameTemplate,
        from: &str,
        to: &str,
    ) -> Result<(), RuntimeError> {
        let src = require_non_empty_rel_path(from)?;
        let dst = require_non_empty_rel_path(to)?;
        let root = template.spec.storage.mount_path.trim_end_matches('/');
        let script = r#"
ROOT="$1"
SRC="$2"
DST="$3"
R=$(cd -P -- "$ROOT" 2>/dev/null && pwd -P) || exit 2
[ -e "$ROOT/$SRC" ] || { echo "source not found" >&2; exit 2; }
SP=$(cd -P -- "$(dirname -- "$ROOT/$SRC")" 2>/dev/null && pwd -P) || exit 2
mkdir -p -- "$(dirname -- "$ROOT/$DST")"
DP=$(cd -P -- "$(dirname -- "$ROOT/$DST")" 2>/dev/null && pwd -P) || exit 2
case "$SP" in "$R"|"$R"/*) ;; *) echo "source escapes root" >&2; exit 3 ;; esac
case "$DP" in "$R"|"$R"/*) ;; *) echo "destination escapes root" >&2; exit 3 ;; esac
mv -- "$ROOT/$SRC" "$ROOT/$DST"
"#;
        self.exec_command_bytes(
            server,
            vec![
                "sh".to_string(),
                "-c".to_string(),
                script.to_string(),
                "_".to_string(),
                root.to_string(),
                src,
                dst,
            ],
            64 * 1024,
        )
        .await?;
        Ok(())
    }

    async fn compress_files(
        &self,
        server: &Server,
        template: &GameTemplate,
        paths: &[String],
        dest: &str,
    ) -> Result<(), RuntimeError> {
        if paths.is_empty() {
            return Err(RuntimeError::InvalidState(
                "at least one path is required to compress".to_string(),
            ));
        }
        let dest_rel = require_non_empty_rel_path(dest)?;
        let mut clean_paths = Vec::with_capacity(paths.len());
        for p in paths {
            clean_paths.push(require_non_empty_rel_path(p)?);
        }
        let root = template.spec.storage.mount_path.trim_end_matches('/');
        let script = r#"
ROOT="$1"
DEST="$2"
shift 2
R=$(cd -P -- "$ROOT" 2>/dev/null && pwd -P) || exit 2
mkdir -p -- "$(dirname -- "$ROOT/$DEST")"
DP=$(cd -P -- "$(dirname -- "$ROOT/$DEST")" 2>/dev/null && pwd -P) || exit 2
case "$DP" in "$R"|"$R"/*) ;; *) echo "destination escapes root" >&2; exit 3 ;; esac
case "$DEST" in
  *.zip)
    if command -v zip >/dev/null 2>&1; then
      cd -- "$R" && zip -rq -- "$ROOT/$DEST" "$@"
    else
      echo "zip utility is not installed in this container; use a .tar.gz archive name instead" >&2
      exit 4
    fi
    ;;
  *)
    cd -- "$R" && tar -czf "$ROOT/$DEST" -- "$@"
    ;;
esac
"#;
        let mut cmd = vec![
            "sh".to_string(),
            "-c".to_string(),
            script.to_string(),
            "_".to_string(),
            root.to_string(),
            dest_rel,
        ];
        cmd.extend(clean_paths);
        self.exec_command_bytes(server, cmd, 64 * 1024).await?;
        Ok(())
    }

    async fn extract_archive(
        &self,
        server: &Server,
        template: &GameTemplate,
        archive: &str,
        dest: &str,
    ) -> Result<(), RuntimeError> {
        let arch_rel = require_non_empty_rel_path(archive)?;
        let dest_rel = sanitize_rel_path(dest)?;
        let root = template.spec.storage.mount_path.trim_end_matches('/');
        let script = r#"
ROOT="$1"
ARCH="$2"
DEST="$3"
R=$(cd -P -- "$ROOT" 2>/dev/null && pwd -P) || exit 2
[ -f "$ROOT/$ARCH" ] || { echo "archive not found" >&2; exit 2; }
TARGET_DIR="$R"
if [ -n "$DEST" ]; then
  mkdir -p -- "$ROOT/$DEST"
  TARGET_DIR=$(cd -P -- "$ROOT/$DEST" 2>/dev/null && pwd -P) || exit 2
fi
case "$TARGET_DIR" in "$R"|"$R"/*) ;; *) echo "destination escapes root" >&2; exit 3 ;; esac
case "$ARCH" in
  *.zip) unzip -o -- "$ROOT/$ARCH" -d "$TARGET_DIR" ;;
  *) tar -xf "$ROOT/$ARCH" -C "$TARGET_DIR" ;;
esac
"#;
        self.exec_command_bytes(
            server,
            vec![
                "sh".to_string(),
                "-c".to_string(),
                script.to_string(),
                "_".to_string(),
                root.to_string(),
                arch_rel,
                dest_rel,
            ],
            64 * 1024,
        )
        .await?;
        Ok(())
    }

    async fn create_volume_snapshot(
        &self,
        server: &Server,
        snapshot_name: &str,
    ) -> Result<(), RuntimeError> {
        let client = self.try_client().await?;
        let ns = self.namespace(server);
        let pvc_name = format!("{}-data", Self::resource_name(server));
        let ar = volume_snapshot_api_resource();
        let api: Api<DynamicObject> = Api::namespaced_with(client, &ns, &ar);

        let obj: DynamicObject = serde_json::from_value(serde_json::json!({
            "apiVersion": "snapshot.storage.k8s.io/v1",
            "kind": "VolumeSnapshot",
            "metadata": {
                "name": snapshot_name,
                "namespace": ns,
                "labels": Self::base_labels(server)
            },
            "spec": {
                "source": {
                    "persistentVolumeClaimName": pvc_name
                }
            }
        }))
        .map_err(|e| RuntimeError::InvalidState(e.to_string()))?;

        api.create(&PostParams::default(), &obj).await?;
        Ok(())
    }

    async fn delete_volume_snapshot(
        &self,
        server: &Server,
        snapshot_name: &str,
    ) -> Result<(), RuntimeError> {
        let client = self.try_client().await?;
        let ns = self.namespace(server);
        let ar = volume_snapshot_api_resource();
        let api: Api<DynamicObject> = Api::namespaced_with(client, &ns, &ar);
        ignore_not_found(api.delete(snapshot_name, &DeleteParams::default()).await)
    }

    async fn list_volume_snapshots(
        &self,
        server: &Server,
    ) -> Result<HashMap<String, VolumeSnapshotStatus>, RuntimeError> {
        let client = self.try_client().await?;
        let ns = self.namespace(server);
        let ar = volume_snapshot_api_resource();
        let api: Api<DynamicObject> = Api::namespaced_with(client, &ns, &ar);
        let lp = ListParams::default().labels(&format!("halcyon.io/server-id={}", server.id));
        let list = api.list(&lp).await?;
        let mut out = HashMap::with_capacity(list.items.len());
        for obj in list.items {
            let Some(name) = obj.metadata.name else {
                continue;
            };
            let status = obj.data.get("status");
            let ready_to_use = status
                .and_then(|s| s.get("readyToUse"))
                .and_then(serde_json::Value::as_bool)
                .unwrap_or(false);
            let restore_size_bytes = status
                .and_then(|s| s.get("restoreSize"))
                .and_then(serde_json::Value::as_str)
                .and_then(|raw| parse_memory_bytes(raw).ok())
                .and_then(|b| i64::try_from(b).ok());
            let error = status
                .and_then(|s| s.get("error"))
                .and_then(|e| e.get("message"))
                .and_then(serde_json::Value::as_str)
                .map(ToString::to_string);
            out.insert(
                name,
                VolumeSnapshotStatus {
                    ready_to_use,
                    restore_size_bytes,
                    error,
                },
            );
        }
        Ok(out)
    }

    fn render_manifests_yaml(
        &self,
        server: &Server,
        template: &GameTemplate,
    ) -> Result<String, RuntimeError> {
        let pvc = serde_yaml_ng::to_string(&build_pvc(server, template))
            .map_err(|e| RuntimeError::InvalidState(e.to_string()))?;
        let mut docs = vec![pvc];
        for svc in build_services_with_lb(server, template, self.shared_load_balancer_ip.as_deref())
        {
            let s = serde_yaml_ng::to_string(&svc)
                .map_err(|e| RuntimeError::InvalidState(e.to_string()))?;
            docs.push(s);
        }
        let mut sts = build_statefulset(server, template, 1);
        if has_game_settings(template) {
            add_game_files(&mut sts, server);
        }
        let sts = serde_yaml_ng::to_string(&sts)
            .map_err(|e| RuntimeError::InvalidState(e.to_string()))?;
        docs.push(sts);
        Ok(docs.join("---\n"))
    }
}

impl K8sPodDriver {
    async fn ensure_game_container_running(&self, server: &Server) -> Result<(), RuntimeError> {
        let client = self.try_client().await?;
        let ns = self.namespace(server);
        let pods: Api<Pod> = Api::namespaced(client, &ns);
        let pod_name = Self::pod_name(server);
        let Some(pod) = pods.get_opt(&pod_name).await? else {
            return Err(RuntimeError::WorkloadNotReady(
                "server is stopped; start the server before accessing files or console".to_string(),
            ));
        };
        let is_running = pod
            .status
            .as_ref()
            .and_then(|s| s.container_statuses.as_ref())
            .and_then(|cs| cs.iter().find(|c| c.name == "game"))
            .and_then(|c| c.state.as_ref())
            .is_some_and(|st| st.running.is_some());
        if is_running {
            return Ok(());
        }
        let (_, _, msg) = derive_pod_state(&pod);
        Err(RuntimeError::WorkloadNotReady(msg.unwrap_or_else(|| {
            "game container is not running yet".to_string()
        })))
    }

    async fn exec_command_bytes(
        &self,
        server: &Server,
        cmd: Vec<String>,
        max_stdout_bytes: u64,
    ) -> Result<Vec<u8>, RuntimeError> {
        self.ensure_game_container_running(server).await?;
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
        let stdout_opt = attached.stdout();
        let stderr_opt = attached.stderr();
        let (stdout_res, stderr_res) = tokio::join!(
            read_capped(stdout_opt, max_stdout_bytes.saturating_add(1)),
            read_capped(stderr_opt, 64 * 1024),
        );
        let stdout_buf = stdout_res?;
        let stderr_buf = stderr_res?;

        if (stdout_buf.len() as u64) > max_stdout_bytes {
            return Err(RuntimeError::PayloadTooLarge(format!(
                "file exceeds {max_stdout_bytes} byte limit"
            )));
        }

        let status = match attached.take_status() {
            Some(fut) => fut.await,
            None => None,
        };
        if let Some(st) = status
            && st.status.as_deref() == Some("Failure")
        {
            let err_txt = String::from_utf8_lossy(&stderr_buf);
            let msg = st.message.unwrap_or_else(|| "pod exec failed".to_string());
            return Err(map_exec_failure(&msg, &err_txt));
        }
        Ok(stdout_buf)
    }
}

async fn read_capped<R: tokio::io::AsyncRead + Unpin>(
    reader_opt: Option<R>,
    limit: u64,
) -> Result<Vec<u8>, RuntimeError> {
    let Some(reader) = reader_opt else {
        return Ok(Vec::new());
    };
    let mut buf = Vec::new();
    let mut limited = reader.take(limit);
    limited
        .read_to_end(&mut buf)
        .await
        .map_err(|e| RuntimeError::Io(e.to_string()))?;
    Ok(buf)
}

fn map_exec_failure(msg: &str, stderr: &str) -> RuntimeError {
    let lower = stderr.to_ascii_lowercase();
    if lower.contains("not found") || lower.contains("no such file") {
        RuntimeError::NotFound(stderr.trim().to_string())
    } else if lower.contains("escapes") || lower.contains("symlink") {
        RuntimeError::InvalidState(stderr.trim().to_string())
    } else {
        RuntimeError::Io(format!("{msg}: {stderr}"))
    }
}

fn extract_ports_from_services(services: &[Service]) -> Vec<RuntimePortStatus> {
    let mut ports = Vec::new();
    for svc in services {
        let lb_ip = svc
            .status
            .as_ref()
            .and_then(|s| s.load_balancer.as_ref())
            .and_then(|lb| lb.ingress.as_ref())
            .and_then(|ing| ing.first())
            .and_then(|i| i.ip.clone().or_else(|| i.hostname.clone()));
        if let Some(spec) = svc.spec.as_ref() {
            let is_load_balancer = spec.type_.as_deref() == Some("LoadBalancer");
            for p in spec.ports.as_deref().unwrap_or(&[]) {
                let protocol = p
                    .protocol
                    .as_deref()
                    .and_then(PortProtocol::parse)
                    .unwrap_or(PortProtocol::Tcp);
                let external_port = if is_load_balancer {
                    Some(p.port)
                } else {
                    p.node_port.or(Some(p.port))
                };
                ports.push(RuntimePortStatus {
                    name: p.name.clone().unwrap_or_default(),
                    port: p.port,
                    protocol,
                    external_ip: lb_ip.clone(),
                    external_port,
                });
            }
        }
    }
    ports
}

/// What a pod reserves, the way the scheduler counts it: the sum over its containers, or the
/// largest init container when that is bigger (they run one at a time, before the rest).
/// Returns (cpu request m, memory request bytes, cpu limit m, memory limit bytes).
fn pod_resources(pod: &Pod) -> (u64, u64, u64, u64) {
    fn of(c: &Container) -> (u64, u64, u64, u64) {
        let res = c.resources.as_ref();
        let get = |map: Option<&BTreeMap<String, Quantity>>, key: &str, cpu: bool| -> u64 {
            map.and_then(|m| m.get(key)).map_or(0, |q| {
                if cpu {
                    halcyon_core::parse_cpu_millicores(&q.0).unwrap_or(0)
                } else {
                    parse_memory_bytes(&q.0).unwrap_or(0)
                }
            })
        };
        let req = res.and_then(|r| r.requests.as_ref());
        let lim = res.and_then(|r| r.limits.as_ref());
        // Kubernetes uses the limit as the request when only a limit is set.
        let cpu_lim = get(lim, "cpu", true);
        let mem_lim = get(lim, "memory", false);
        let cpu_req = match get(req, "cpu", true) {
            0 => cpu_lim,
            v => v,
        };
        let mem_req = match get(req, "memory", false) {
            0 => mem_lim,
            v => v,
        };
        (cpu_req, mem_req, cpu_lim, mem_lim)
    }
    let Some(spec) = pod.spec.as_ref() else {
        return (0, 0, 0, 0);
    };
    let mut sum = (0u64, 0u64, 0u64, 0u64);
    for c in &spec.containers {
        let r = of(c);
        sum = (sum.0 + r.0, sum.1 + r.1, sum.2 + r.2, sum.3 + r.3);
    }
    for c in spec.init_containers.iter().flatten() {
        let r = of(c);
        sum = (
            sum.0.max(r.0),
            sum.1.max(r.1),
            sum.2.max(r.2),
            sum.3.max(r.3),
        );
    }
    sum
}

fn parse_metrics_cpu_millicores(raw: &str) -> Option<u64> {
    let s = raw.trim();
    if let Some(n) = s.strip_suffix('n') {
        let nanos: u64 = n.parse().ok()?;
        return Some((nanos / 1_000_000).max(1));
    }
    if let Some(u) = s.strip_suffix('u') {
        let micros: u64 = u.parse().ok()?;
        return Some((micros / 1_000).max(1));
    }
    halcyon_core::parse_cpu_millicores(s).ok()
}

fn resolve_log_container(pod: &Pod) -> Result<&'static str, RuntimeError> {
    let game_started = pod
        .status
        .as_ref()
        .and_then(|s| s.container_statuses.as_ref())
        .and_then(|cs| cs.iter().find(|c| c.name == "game"))
        .and_then(|c| c.state.as_ref())
        .is_some_and(|st| st.running.is_some() || st.terminated.is_some());
    let has_install_init = pod
        .status
        .as_ref()
        .and_then(|s| s.init_container_statuses.as_ref())
        .is_some_and(|ics| ics.iter().any(|c| c.name == "halcyon-install"));

    if !game_started && has_install_init {
        Ok("halcyon-install")
    } else if game_started {
        Ok("game")
    } else {
        let (_, _, msg) = derive_pod_state(pod);
        Err(RuntimeError::WorkloadNotReady(
            msg.unwrap_or_else(|| "container is starting".to_string()),
        ))
    }
}

fn volume_snapshot_api_resource() -> ApiResource {
    ApiResource {
        group: "snapshot.storage.k8s.io".to_string(),
        version: "v1".to_string(),
        api_version: "snapshot.storage.k8s.io/v1".to_string(),
        kind: "VolumeSnapshot".to_string(),
        plural: "volumesnapshots".to_string(),
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use chrono::Utc;
    use halcyon_core::{OwnerType, PortProtocol, ResourceLimits, ServerPort};
    use k8s_openapi::api::core::v1::{
        ContainerState, ContainerStateRunning, ContainerStateWaiting, ContainerStatus,
        PodCondition, PodStatus,
    };
    use uuid::Uuid;

    use super::*;
    use crate::driver::{GameIcon, GameSettingsFile};

    #[test]
    fn cloudflare_leaves_the_home_names_to_external_dns() {
        let (mut server, _) = test_server(SchedulingMode::Preferred, None);
        server.dns_fqdn = Some("pioneers.play.example.com".to_string());
        server.dns_public = true;
        server.dns_srv_service = Some("game".to_string());
        for p in &mut server.ports {
            p.exposure = PortExposure::LoadBalancer;
        }
        let mut dns = DnsConfig {
            enabled: true,
            zone: "play.example.com".to_string(),
            ..DnsConfig::default()
        };
        dns.public.enabled = true;
        dns.public.target = "home.example.net".to_string();
        let scopes = |dns: &DnsConfig| -> Vec<String> {
            K8sPodDriver::new("games".to_string())
                .with_dns(dns.clone())
                .dns_endpoints(&server)
                .iter()
                .filter_map(|o| {
                    o.metadata
                        .annotations
                        .as_ref()?
                        .get(DNS_SCOPE_ANNOTATION)
                        .cloned()
                })
                .collect()
        };
        assert_eq!(scopes(&dns), ["internal", "public"]);
        dns.cloudflare.enabled = true;
        assert_eq!(scopes(&dns), ["internal"]);
        dns.unifi.enabled = true;
        assert_eq!(scopes(&dns), Vec::<String>::new());
    }

    fn test_server(mode: SchedulingMode, node: Option<&str>) -> (Server, GameTemplate) {
        let tpl = GameTemplate::from_yaml(include_str!(
            "../../../examples/templates/satisfactory.yaml"
        ))
        .unwrap();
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
            storage_class: String::new(),
            storage_size_gi: 30,
            env_vars: HashMap::from([("MAXPLAYERS".to_string(), "8".to_string())]),
            resource_limits: ResourceLimits::default(),
            status: ServerStatus::Running,
            status_message: None,
            banner_revision: None,
            icon_revision: None,
            image: None,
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
                    load_balancer_id: None,
                    allocated_port: None,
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
                    load_balancer_id: None,
                    allocated_port: None,
                },
            ],
            dns_name: None,
            dns_public: false,
            dns_srv_service: None,
            dns_srv_port: None,
            load_balancer_id: None,
            load_balancer_name: None,
            load_balancer_internal_ip: None,
            load_balancer_sharing_key: None,
            dns_domain_id: None,
            dns_fqdn: None,
            quota_exempt: false,
            created_at: Utc::now(),
            updated_at: Utc::now(),
        };
        (server, tpl)
    }

    #[test]
    fn resource_name_never_exceeds_63_chars_with_suffixes() {
        let (mut server, _) = test_server(SchedulingMode::Preferred, None);
        server.slug = "a-very-long-kubernetes-server-slug-that-could-overflow-63-chars".to_string();
        let base = K8sPodDriver::resource_name(&server);
        assert!(base.len() <= 54, "base len {} > 54 ({base})", base.len());
        assert!(format!("{base}-internal").len() <= 63);
        assert!(format!("{base}-lb-udp").len() <= 63);
        assert!(format!("{base}-data").len() <= 63);
        assert!(format!("{base}-0").len() <= 63);
        let short_id = server.id.to_string();
        assert!(base.ends_with(&short_id[..8]));
    }

    #[test]
    fn builds_pvc_with_none_storage_class_when_unset() {
        let (server, tpl) = test_server(SchedulingMode::Preferred, Some("pve-02"));
        let pvc = build_pvc(&server, &tpl);
        let spec = pvc.spec.unwrap();
        assert_eq!(spec.storage_class_name, None);
        assert_eq!(
            spec.resources.unwrap().requests.unwrap()["storage"].0,
            "30Gi"
        );
    }

    #[test]
    fn builds_split_loadbalancer_services_for_mixed_tcp_and_udp() {
        let (server, tpl) = test_server(SchedulingMode::Preferred, None);
        let svcs = build_services(&server, &tpl);
        assert_eq!(svcs.len(), 2);
        let tcp_spec = svcs[0].spec.as_ref().unwrap();
        let udp_spec = svcs[1].spec.as_ref().unwrap();
        assert_eq!(tcp_spec.type_.as_deref(), Some("LoadBalancer"));
        assert_eq!(udp_spec.type_.as_deref(), Some("LoadBalancer"));
        assert!(
            svcs[0]
                .metadata
                .annotations
                .as_ref()
                .unwrap()
                .contains_key("io.cilium/lb-ipam-sharing-key")
        );
        assert_eq!(
            tcp_spec.ports.as_ref().unwrap()[0].protocol.as_deref(),
            Some("TCP")
        );
        assert_eq!(
            udp_spec.ports.as_ref().unwrap()[0].protocol.as_deref(),
            Some("UDP")
        );
    }

    #[test]
    fn hostport_does_not_create_nodeport_service() {
        let (mut server, tpl) = test_server(SchedulingMode::Preferred, None);
        server.ports[0].exposure = PortExposure::HostPort;
        server.ports[1].exposure = PortExposure::HostPort;
        let svcs = build_services(&server, &tpl);
        assert_eq!(svcs.len(), 0);
    }

    #[test]
    fn builds_preferred_and_pinned_node_affinity_and_hardened_pod() {
        let (pref_srv, tpl) = test_server(SchedulingMode::Preferred, Some("k8s-node-1"));
        let pref_sts = build_statefulset(&pref_srv, &tpl, 1);
        assert_eq!(pref_sts.spec.service_name, None);
        let selector_labels = pref_sts.spec.selector.match_labels.as_ref().unwrap();
        assert_eq!(selector_labels.len(), 2);
        assert!(!selector_labels.contains_key("halcyon.io/server-slug"));

        let pod_spec = pref_sts.spec.template.spec.unwrap();
        assert_eq!(pod_spec.automount_service_account_token, Some(false));
        assert_eq!(pod_spec.security_context.unwrap().fs_group, Some(1000));
        let pref_aff = pod_spec.affinity.unwrap().node_affinity.unwrap();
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
        let tpl = GameTemplate::from_yaml(include_str!(
            "../../../examples/templates/minecraft-paper.yaml"
        ))
        .unwrap();
        let (mut srv, _) = test_server(SchedulingMode::Preferred, Some("pve-01"));
        srv.template_slug = "minecraft-paper".to_string();
        let sts = build_statefulset(&srv, &tpl, 1);
        let pod_spec = sts.spec.template.spec.unwrap();
        let init = pod_spec.init_containers.unwrap();
        assert_eq!(init.len(), 1);
        assert_eq!(init[0].name, "halcyon-install");
        assert!(pod_spec.containers[0].args.as_ref().unwrap()[0].contains("exec java"));
    }

    #[test]
    fn game_files_leave_the_start_command_alone() {
        let tpl = GameTemplate::from_yaml(include_str!(
            "../../../examples/templates/minecraft-paper.yaml"
        ))
        .unwrap();
        let (srv, _) = test_server(SchedulingMode::Preferred, None);
        let mut sts = build_statefulset(&srv, &tpl, 1);
        let before = game_args(&sts);
        assert!(!takes_game_files(&sts));
        add_game_files(&mut sts, &srv);
        assert!(takes_game_files(&sts));
        assert_eq!(game_args(&sts)[2..], before);

        let map = build_game_files(&srv, &GameFiles::default());
        assert_eq!(map.metadata.name, Some(game_files_name(&srv)));
        assert_eq!(map.data, Some(BTreeMap::new()));
    }

    fn game_args(sts: &StatefulSet) -> Vec<String> {
        let pod = sts.spec.template.spec.as_ref().unwrap();
        pod.containers[0].args.clone().unwrap()
    }

    /// A volume and the files of Halcyon in a temporary folder, started with the real script.
    struct TestVolume {
        root: std::path::PathBuf,
    }

    impl TestVolume {
        fn new() -> Self {
            let root = std::env::temp_dir().join(format!("halcyon-{}", Uuid::new_v4()));
            std::fs::create_dir_all(root.join("data")).unwrap();
            Self { root }
        }
        fn put(&self, files: &GameFiles) {
            let (srv, _) = test_server(SchedulingMode::Preferred, None);
            let src = self.root.join("src");
            let _ = std::fs::remove_dir_all(&src);
            std::fs::create_dir_all(&src).unwrap();
            let map = build_game_files(&srv, files);
            for (k, v) in map.data.unwrap() {
                std::fs::write(src.join(k), v).unwrap();
            }
            for (k, v) in map.binary_data.unwrap() {
                std::fs::write(src.join(k), v.0).unwrap();
            }
        }
        fn start(&self) -> String {
            let src = self.root.join("src");
            let out = std::process::Command::new("/bin/sh")
                .current_dir(self.root.join("data"))
                .arg("-c")
                .arg(TAKE_GAME_FILES.replace("/halcyon-game", src.to_str().unwrap()))
                .args(["halcyon", "exec echo \"started $WORLD\""])
                .env("WORLD", "one two")
                .output()
                .unwrap();
            assert_eq!(String::from_utf8_lossy(&out.stderr), "");
            String::from_utf8(out.stdout).unwrap()
        }
        fn write(&self, name: &str, text: &str) {
            std::fs::write(self.root.join("data").join(name), text).unwrap();
        }
        fn read(&self, name: &str) -> String {
            std::fs::read_to_string(self.root.join("data").join(name)).unwrap_or_default()
        }
    }

    impl Drop for TestVolume {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.root);
        }
    }

    fn settings(content: &str) -> GameFiles {
        GameFiles {
            settings: Some(GameSettingsFile {
                revision: Uuid::new_v4(),
                content: content.to_string(),
            }),
            icon: None,
        }
    }

    fn icon(revision: Option<Uuid>, png: &str) -> GameFiles {
        GameFiles {
            settings: None,
            icon: Some(GameIcon {
                revision,
                png: png.as_bytes().to_vec(),
            }),
        }
    }

    #[test]
    fn settings_are_taken_over_once_per_change() {
        let v = TestVolume::new();
        // Nothing prepared: the game starts all the same and nothing is touched.
        assert_eq!(v.start(), "started one two\n");
        assert_eq!(v.read("server.properties"), "");

        v.write(
            "server.properties",
            "#Minecraft\nview-distance=10\nlevel-type=minecraft\\:normal\nmotd=A $HOME `x` \\u00A7a\nview-distance-x=1",
        );
        v.put(&settings("max-players=5\nview-distance=12\n"));
        assert_eq!(v.start(), "started one two\n");
        assert_eq!(
            v.read("server.properties"),
            "#Minecraft\nlevel-type=minecraft\\:normal\nmotd=A $HOME `x` \\u00A7a\nview-distance-x=1\nmax-players=5\nview-distance=12\n"
        );

        // Somebody edits the file: the same change does not come back.
        v.write("server.properties", "view-distance=20\n");
        v.start();
        assert_eq!(v.read("server.properties"), "view-distance=20\n");

        // The next change does, also without a file.
        std::fs::remove_file(v.root.join("data/server.properties")).unwrap();
        v.put(&settings("view-distance=7\n"));
        v.start();
        assert_eq!(v.read("server.properties"), "view-distance=7\n");
    }

    #[test]
    fn own_pictures_are_never_lost() {
        let v = TestVolume::new();
        v.put(&icon(None, "logo"));
        v.start();
        assert_eq!(v.read("server-icon.png"), "logo");
        // Ours is replaced by a chosen one and comes back when that is removed.
        v.put(&icon(Some(Uuid::new_v4()), "chosen"));
        v.start();
        assert_eq!(v.read("server-icon.png"), "chosen");
        v.put(&icon(None, "logo"));
        v.start();
        assert_eq!(v.read("server-icon.png"), "logo");
        assert_eq!(v.read("server-icon.old.png"), "");

        // One put into the files stays, until another one is chosen in Halcyon.
        v.write("server-icon.png", "by hand");
        v.start();
        assert_eq!(v.read("server-icon.png"), "by hand");
        let chosen = icon(Some(Uuid::new_v4()), "chosen");
        v.put(&chosen);
        v.start();
        assert_eq!(v.read("server-icon.png"), "chosen");
        assert_eq!(v.read("server-icon.old.png"), "by hand");
        v.write("server-icon.png", "by hand again");
        v.start();
        assert_eq!(v.read("server-icon.png"), "by hand again");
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
    fn derive_pod_state_reports_unschedulable_crashloop_and_running() {
        let unsched = Pod {
            status: Some(PodStatus {
                phase: Some("Pending".to_string()),
                conditions: Some(vec![PodCondition {
                    type_: "PodScheduled".to_string(),
                    status: "False".to_string(),
                    reason: Some("Unschedulable".to_string()),
                    message: Some(
                        "0/1 nodes are available: persistentvolumeclaim not bound".to_string(),
                    ),
                    ..Default::default()
                }]),
                ..Default::default()
            }),
            ..Default::default()
        };
        let (st, _, msg) = derive_pod_state(&unsched);
        assert_eq!(st, ServerStatus::Degraded);
        assert!(msg.unwrap().contains("persistentvolumeclaim"));

        let crash = Pod {
            status: Some(PodStatus {
                phase: Some("Running".to_string()),
                container_statuses: Some(vec![ContainerStatus {
                    name: "game".to_string(),
                    ready: false,
                    state: Some(ContainerState {
                        waiting: Some(ContainerStateWaiting {
                            reason: Some("CrashLoopBackOff".to_string()),
                            message: Some("back-off 40s restarting failed container".to_string()),
                        }),
                        ..Default::default()
                    }),
                    ..Default::default()
                }]),
                ..Default::default()
            }),
            ..Default::default()
        };
        let (st2, _, msg2) = derive_pod_state(&crash);
        assert_eq!(st2, ServerStatus::Degraded);
        assert!(msg2.unwrap().starts_with("It stopped right after starting"));

        let install = |state: ContainerState, last: Option<ContainerState>| Pod {
            status: Some(PodStatus {
                init_container_statuses: Some(vec![ContainerStatus {
                    name: "halcyon-install".to_string(),
                    state: Some(state),
                    last_state: last,
                    ..Default::default()
                }]),
                ..Default::default()
            }),
            ..Default::default()
        };
        let ended = ContainerState {
            terminated: Some(ContainerStateTerminated {
                exit_code: 100,
                message: Some("Get:1 jq\nE: Failed to fetch jq  404\n\n".to_string()),
                ..Default::default()
            }),
            ..Default::default()
        };
        let (st, _, msg) = derive_pod_state(&install(ended.clone(), None));
        assert_eq!(st, ServerStatus::Failed);
        assert_eq!(
            msg.as_deref(),
            Some("The installation failed with code 100: E: Failed to fetch jq  404")
        );
        let waiting = ContainerState {
            waiting: Some(ContainerStateWaiting {
                reason: Some("CrashLoopBackOff".to_string()),
                message: Some("back-off 10s".to_string()),
            }),
            ..Default::default()
        };
        let (st, _, msg) = derive_pod_state(&install(waiting, Some(ended)));
        assert_eq!(st, ServerStatus::Degraded);
        assert!(msg.unwrap().ends_with("Trying again shortly."));

        let running = Pod {
            status: Some(PodStatus {
                phase: Some("Running".to_string()),
                container_statuses: Some(vec![ContainerStatus {
                    name: "game".to_string(),
                    ready: true,
                    state: Some(ContainerState {
                        running: Some(ContainerStateRunning::default()),
                        ..Default::default()
                    }),
                    ..Default::default()
                }]),
                ..Default::default()
            }),
            ..Default::default()
        };
        let (st3, _, msg3) = derive_pod_state(&running);
        assert_eq!(st3, ServerStatus::Running);
        assert!(msg3.is_none());

        let terminating = Pod {
            metadata: ObjectMeta {
                deletion_timestamp: Some(k8s_openapi::apimachinery::pkg::apis::meta::v1::Time(
                    k8s_openapi::jiff::Timestamp::now(),
                )),
                ..Default::default()
            },
            ..Default::default()
        };
        let (st4, _, msg4) = derive_pod_state(&terminating);
        assert_eq!(st4, ServerStatus::Stopping);
        assert_eq!(msg4.as_deref(), Some("Pod terminating"));
    }

    #[test]
    fn extract_ports_uses_service_port_for_loadbalancer_and_nodeport_for_nodeport() {
        let lb_svc = Service {
            spec: Some(ServiceSpec {
                type_: Some("LoadBalancer".to_string()),
                ports: Some(vec![ServicePort {
                    name: Some("game".to_string()),
                    port: 25565,
                    node_port: Some(32495),
                    protocol: Some("TCP".to_string()),
                    ..Default::default()
                }]),
                ..Default::default()
            }),
            ..Default::default()
        };
        let np_svc = Service {
            spec: Some(ServiceSpec {
                type_: Some("NodePort".to_string()),
                ports: Some(vec![ServicePort {
                    name: Some("query".to_string()),
                    port: 27015,
                    node_port: Some(30123),
                    protocol: Some("UDP".to_string()),
                    ..Default::default()
                }]),
                ..Default::default()
            }),
            ..Default::default()
        };
        let ports = extract_ports_from_services(&[lb_svc, np_svc]);
        assert_eq!(ports.len(), 2);
        assert_eq!(ports[0].external_port, Some(25565));
        assert_eq!(ports[1].external_port, Some(30123));
    }

    #[test]
    fn shared_multi_lb_pins_ip_sharing_key_and_allocated_port() {
        let (mut srv_a, tpl) = test_server(SchedulingMode::Preferred, None);
        srv_a.load_balancer_internal_ip = Some("10.10.14.201".to_string());
        srv_a.load_balancer_sharing_key = Some("halcyon-lb-primary".to_string());
        srv_a.ports[0].allocated_port = Some(25510);
        srv_a.ports[1].allocated_port = Some(25510);

        let (mut srv_b, _) = test_server(SchedulingMode::Preferred, None);
        srv_b.load_balancer_internal_ip = Some("10.10.14.202".to_string());
        srv_b.load_balancer_sharing_key = Some("halcyon-lb-vps".to_string());
        srv_b.ports[0].allocated_port = Some(25510);
        srv_b.ports[1].allocated_port = Some(25510);

        let svcs_a = build_services(&srv_a, &tpl);
        let svcs_b = build_services(&srv_b, &tpl);

        let ann_a = svcs_a[0].metadata.annotations.as_ref().unwrap();
        assert_eq!(ann_a["lbipam.cilium.io/ips"], "10.10.14.201");
        assert_eq!(ann_a["io.cilium/lb-ipam-sharing-key"], "halcyon-lb-primary");
        assert_eq!(
            svcs_a[0].spec.as_ref().unwrap().ports.as_ref().unwrap()[0].port,
            25510
        );
        assert_eq!(
            svcs_a[0].spec.as_ref().unwrap().ports.as_ref().unwrap()[0].target_port,
            Some(IntOrString::Int(7777))
        );
        assert_eq!(
            svcs_a[0]
                .spec
                .as_ref()
                .unwrap()
                .external_traffic_policy
                .as_deref(),
            Some("Cluster")
        );

        let ann_b = svcs_b[0].metadata.annotations.as_ref().unwrap();
        assert_eq!(ann_b["lbipam.cilium.io/ips"], "10.10.14.202");
        assert_eq!(ann_b["io.cilium/lb-ipam-sharing-key"], "halcyon-lb-vps");
    }
}
