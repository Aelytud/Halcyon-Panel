# Halcyon Architecture & Specification

Halcyon is a Kubernetes-native game server and VM control panel built with **Rust** (`axum`, `kube-rs`, `sqlx`), **Nuxt** (using the [Kronos](https://github.com/Aelytud/KronosUI) design system), and **declarative YAML templates**, backed by **PostgreSQL 17**, **Longhorn**, and **Authentik**.

## 1. System Overview

```text
Browser / Client
   │
   ▼
Authentik Proxy Outpost / Ingress (optional Forward-Auth or direct OIDC)
   │
   ├──► Halcyon Web (Nuxt + Kronos CSS tokens & .u-* primitives)
   │        │ REST + WebSocket (/api/v1/...)
   │        ▼
   └──► Halcyon Core (Rust / Axum)
            ├── PostgreSQL 17 (CloudNativePG + sqlx)
            ├── Authentik (OIDC PKCE + Forward-Auth + Group->Role Sync)
            └── WorkloadDriver Registry
                  ├── k8s-pod   (StatefulSet, PVC, Services, Exec/Logs)
                  ├── kubevirt  (Phase 3: VirtualMachine CRDs + CDI + noVNC)
                  └── proxmox   (Phase 3: Optional direct PVE API for zero nested KVM overhead)
```

## 2. Database Choice: PostgreSQL 17

- **Primary store**: PostgreSQL 17 operated in Kubernetes via **CloudNativePG (CNPG)** with `sqlx` (runtime-checked queries, embedded SQL migrations).
- **Schema highlights**:
  - `users`, `groups`, `user_groups` (synced JIT from Authentik OIDC/Outpost headers)
  - `roles`, `authentik_role_mappings` (maps Authentik group names to Halcyon roles)
  - `templates` (native YAML + converted Pterodactyl eggs stored as both `yaml_spec` and `parsed_spec` JSONB)
  - `servers`, `server_ports`, `server_permissions` (`owner_type` = `user` | `group`, `preferred_node`, `scheduling_mode` = `preferred` | `pinned`)
  - `backups`, `schedules`, `audit_logs`
- Ephemeral runtime state (pod phase, node assignment, logs, metrics) is queried directly from the Kubernetes API via `kube-rs`.

## 3. Authentik Authentication & RBAC

### Dual Auth Mode
1. **Authentik Proxy Outpost (Forward Auth)**:
   - Reads `X-authentik-uid`, `X-authentik-username`, `X-authentik-email`, `X-authentik-name`, and `X-authentik-groups`.
   - **Security invariant**: Forwarded headers are ONLY accepted when the TCP/forwarded peer IP belongs to `HALCYON_TRUSTED_PROXY_CIDRS`. Requests from untrusted IPs never impersonate users.
2. **Authentik OIDC (Authorization Code + PKCE)**:
   - Direct login flow (`/api/v1/auth/oidc/login` -> `/api/v1/auth/oidc/callback`) issuing an HMAC-signed `HttpOnly`, `SameSite=Lax` session cookie.
3. **Dev Mode (`HALCYON_AUTH_MODE=dev`)**:
   - Explicitly opt-in for local UI/API development only; disabled by default.

### Role Sync & Server Ownership
- Authentik groups map to Halcyon roles (`admin`, `moderator`, `member`, or custom roles) with granular permissions (`server.view`, `server.power`, `server.console.read`, `server.console.write`, `server.files.read`, `server.files.write`, `server.backups.manage`, `server.schedules.manage`, `server.config.edit`, `server.mods.manage`, `vm.vnc`, `vm.snapshot`, `node.select`, `template.manage`, `egg.import`, `admin.rbac`, `admin.cluster`).
- Every server belongs to either a single **User** (`owner_type: user`) or an **Authentik Group** (`owner_type: group`), plus optional per-server overrides in `server_permissions`.

## 4. Workload Drivers & Proxmox + Kubernetes Considerations

When Kubernetes worker nodes run as VMs on Proxmox VE (1 K8s node VM per Proxmox host), nested virtualization for heavy Windows game VMs can introduce CPU jitter. Halcyon solves this with a unified `WorkloadDriver` trait:

- **`k8s-pod`** *(Phase 1 — Full implementation)*: Manages `PersistentVolumeClaim` (Longhorn), `Service` (MetalLB/Cilium `LoadBalancer`, `NodePort`, or internal `ClusterIP` with TCP + UDP support), and `StatefulSet` (with `preferredDuringSchedulingIgnoredDuringExecution` or `requiredDuringSchedulingIgnoredDuringExecution` node affinity, `stdin/tty` console, and optional install `InitContainer`).
- **`kubevirt`** *(Phase 1 scaffold, Phase 3 full implementation)*: Runs QEMU/KVM VMs as Kubernetes `VirtualMachine` custom resources with CDI disks and browser noVNC/serial console.
- **`proxmox`** *(Phase 1 scaffold, Phase 3 optional driver)*: Speaks directly to the Proxmox VE API on the same physical hosts to avoid nested KVM overhead for heavy Windows VMs while keeping Halcyon RBAC, ownership, and preferred-node placement unified.

## 5. Longhorn Storage Strategy

Three-way synchronous Longhorn replication adds write latency for chunk-heavy game worlds. Halcyon templates default to a selectable `StorageClass` (e.g. `longhorn-game-fast` with `numberOfReplicas: 1` and `dataLocality: strict-local`) paired with Longhorn S3 snapshots/backups. See `deploy/examples/longhorn-storageclass.yaml`.

## 6. YAML Templates & Pterodactyl Egg Compatibility

- **Schema**: `apiVersion: halcyon.io/v1alpha1`, `kind: GameTemplate`.
- **Built-in Phase 1 Templates**:
  - `minecraft-paper`: Java 21, `25565/TCP` LoadBalancer + `25575/TCP` RCON internal, `server.properties` patching, graceful `stop`, Modrinth/Hangar provider metadata.
  - `satisfactory`: `7777/TCP+UDP`, `8888/TCP` LoadBalancer, 4–12 GiB RAM profile.
  - `7dtd`: `26900/TCP+UDP`, `26901-26903/UDP` LoadBalancer, `serverconfig.xml` patching, graceful `shutdown`.
  - `vm-ubuntu`: Example `kubevirt` VM template validating VM schema definitions from day 1.
- **Pterodactyl Egg Importer**: Converts Pterodactyl `.json` eggs into Halcyon `GameTemplate` YAML (`docker_images`, `startup`, `variables`, `config.files`, `config.stop`, and `scripts.installation` mapped to a K8s `InitContainer`).

## 7. Roadmap

- **Phase 1 (Current)**: Repo foundation, PostgreSQL + `sqlx` migrations, Authentik OIDC + Outpost auth, RBAC & User/Group ownership, `K8sPodDriver`, WebSocket console + files API, YAML templates (Minecraft, Satisfactory, 7DTD, KubeVirt VM stub) + Pterodactyl Egg importer, Nuxt UI with Kronos design system, Helm chart.
- **Phase 2**: Pterodactyl config-file patcher runner at container boot, SFTP gateway, Longhorn `VolumeSnapshot` + S3 backup orchestration, cron Schedules, live game query (Minecraft Status, A2S, Satisfactory HTTPS), audit logs & webhooks.
- **Phase 3**: Full `KubeVirtDriver` (CDI + noVNC/Serial console + VM snapshots) & optional `ProxmoxDriver`, Modrinth/Hangar mod manager, Steam Workshop sync, and **DayZ** support (Linux container + Windows VM option, Steam Workshop `.bikey`/lowercase/-mod automation, BattlEye `BERCon` client).
- **Phase 4**: Auto-Sleep / Scale-to-Zero + Wake-on-Connect, BlueMap/Dynmap auto-Ingress behind Authentik Outpost, shared SteamCMD binary cache, Prometheus metrics.
