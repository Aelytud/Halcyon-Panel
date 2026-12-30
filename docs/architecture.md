# Architecture

Halcyon is a Kubernetes-native game server and VM control panel built with **Rust** (`axum`, `kube-rs`, `sqlx`), a **SvelteKit** SPA (`@aelytud/kronos-ui`) and **declarative YAML templates**, backed by **PostgreSQL 17**, **Longhorn** and **Authentik**.

Platform concerns (HTTP stack, auth, config loading, telemetry, error format, database pool) come
from the shared Kronos crates; see
[KronosUI/docs/platform](https://github.com/Aelytud/KronosUI/tree/main/docs/platform).

## 1. System Overview

```text
Browser / Client
   │
   ▼
Authentik Proxy Outpost / Ingress (optional Forward-Auth or direct OIDC)
   │
   ├──► Halcyon Web (SvelteKit SPA, nginx :8080)
   │        │ REST + WebSocket (/api/v1/...)
   │        ▼
   └──► halcyon serve (Rust / axum :8080, admin :9090)
            ├── PostgreSQL 17 (CloudNativePG + sqlx)
            ├── kronos-auth (Authentik OIDC, proxy outpost, local accounts) → JIT user/group sync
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

### Authentication (`kronos-auth`)

Sign-in is handled by the shared Kronos auth crate: Authentik OIDC (Authorization Code + PKCE,
stateless encrypted session cookie), the Authentik proxy outpost (forward-auth headers, accepted
only from `auth.forward_auth.trusted_proxies`, fail closed), local accounts and a dev mode. The
endpoints are `/api/v1/auth/*` ([KronosUI/docs/platform/api.md](https://github.com/Aelytud/KronosUI/blob/main/docs/platform/api.md)).

### From principal to permissions (`CurrentUser`)

Halcyon's permissions live in the database. The `CurrentUser` extractor
(`crates/halcyon-server/src/actor.rs`) takes the Kronos principal and syncs the user (keyed by the
stable `subject` = Authentik uid) and their groups into `users`, `groups` and `user_groups`. It then
resolves roles and permissions through `authentik_role_mappings`. The result is cached for 60 s per
user and cleared on every RBAC change. `GET /api/v1/access` returns it to the UI.

### Role Sync & Server Ownership
- Authentik groups map to Halcyon roles (`admin`, `moderator`, `member`, or custom roles) with granular permissions (`server.view`, `server.power`, `server.console.read`, `server.console.write`, `server.files.read`, `server.files.write`, `server.backups.manage`, `server.schedules.manage`, `server.config.edit`, `server.mods.manage`, `vm.vnc`, `vm.snapshot`, `node.select`, `template.manage`, `egg.import`, `admin.rbac`, `admin.cluster`).
- Every server belongs to either a single **User** (`owner_type: user`) or an **Authentik Group** (`owner_type: group`), plus optional per-server overrides in `server_permissions`.

## 4. Workload Drivers & Proxmox + Kubernetes Considerations

When Kubernetes worker nodes run as VMs on Proxmox VE (1 K8s node VM per Proxmox host), nested virtualization for heavy Windows game VMs can introduce CPU jitter. Halcyon solves this with a unified `WorkloadDriver` trait:

- **`k8s-pod`** *(Phase 1 — Full implementation)*: Manages `PersistentVolumeClaim` (Longhorn), `Service` (MetalLB/Cilium `LoadBalancer`, `NodePort`, or internal `ClusterIP` with TCP + UDP support), and `StatefulSet` (with `preferredDuringSchedulingIgnoredDuringExecution` or `requiredDuringSchedulingIgnoredDuringExecution` node affinity, `stdin/tty` console, and optional install `InitContainer`).
- **`kubevirt`** *(Phase 1 scaffold, Phase 3 full implementation)*: Runs QEMU/KVM VMs as Kubernetes `VirtualMachine` custom resources with CDI disks and browser noVNC/serial console.
- **`proxmox`** *(Phase 1 scaffold, Phase 3 optional driver)*: Speaks directly to the Proxmox VE API on the same physical hosts to avoid nested KVM overhead for heavy Windows VMs while keeping Halcyon RBAC, ownership, and preferred-node placement unified.

## 5. Longhorn Storage Strategy

Three-way synchronous Longhorn replication adds write latency for chunk-heavy game worlds. Halcyon templates default to a selectable `StorageClass` (e.g. `longhorn-game-fast` with `numberOfReplicas: 1` and `dataLocality: strict-local`) paired with Longhorn S3 snapshots/backups. See `examples/kubernetes/longhorn-storageclass.yaml`.

## 6. YAML Templates & Pterodactyl Egg Compatibility

- **Schema**: `apiVersion: halcyon.io/v1alpha1`, `kind: GameTemplate`.
- **Built-in Phase 1 Templates**:
  - `minecraft-paper`: Java 21, `25565/TCP` LoadBalancer + `25575/TCP` RCON internal, `server.properties` patching, graceful `stop`, Modrinth/Hangar provider metadata.
  - `satisfactory`: `7777/TCP+UDP`, `8888/TCP` LoadBalancer, 4–12 GiB RAM profile.
  - `7dtd`: `26900/TCP+UDP`, `26901-26903/UDP` LoadBalancer, `serverconfig.xml` patching, graceful `shutdown`.
  - `vm-ubuntu`: Example `kubevirt` VM template validating VM schema definitions from day 1.
- **Pterodactyl Egg Importer**: Converts Pterodactyl `.json` eggs into Halcyon `GameTemplate` YAML (`docker_images`, `startup`, `variables`, `config.files`, `config.stop`, and `scripts.installation` mapped to a K8s `InitContainer`).

## 7. Roadmap

- **Phase 1 (Current)**: Repo foundation, PostgreSQL + `sqlx` migrations, Authentik OIDC + Outpost auth (Kronos), RBAC & User/Group ownership, `K8sPodDriver`, WebSocket console + files API, YAML templates (Minecraft, Satisfactory, 7DTD, KubeVirt VM stub) + Pterodactyl Egg importer, SvelteKit UI with `@aelytud/kronos-ui`, Helm chart.
- **Phase 2**: Pterodactyl config-file patcher runner at container boot, SFTP gateway, Longhorn `VolumeSnapshot` + S3 backup orchestration, cron Schedules, live game query of Satisfactory (Minecraft, BeamMP and Steam are asked already), audit logs & webhooks.
- **Phase 3**: Full `KubeVirtDriver` (CDI + noVNC/Serial console + VM snapshots) & optional `ProxmoxDriver`, Modrinth/Hangar mod manager, Steam Workshop sync, and **DayZ** support (Linux container + Windows VM option, Steam Workshop `.bikey`/lowercase/-mod automation, BattlEye `BERCon` client).
- **Phase 4**: Auto-Sleep / Scale-to-Zero + Wake-on-Connect, BlueMap/Dynmap auto-Ingress behind Authentik Outpost, shared SteamCMD binary cache, Prometheus metrics.

## 8. HTTP API

All endpoints except `/api/v1/auth/*` require a signed-in user; JSON is camelCase, errors are
RFC 9457 problem+json.

| Method | Path | Purpose |
| --- | --- | --- |
| GET | `/api/v1/access` | Roles, permissions and groups of the current user |
| GET | `/api/v1/nodes` | Cluster nodes (degrades to `clusterConnected: false`) |
| GET, POST | `/api/v1/templates` | List / create game templates (YAML) |
| DELETE | `/api/v1/templates/{id}` | Delete a template |
| POST | `/api/v1/templates/import/pterodactyl` | Convert a Pterodactyl egg (`eggJson`) |
| GET, POST | `/api/v1/servers` | List / create servers (rate limited: `limits.server_creates_per_min`) |
| GET, PATCH, DELETE | `/api/v1/servers/{id}` | Server detail, scheduling changes, delete |
| POST | `/api/v1/servers/{id}/power` | `start`, `stop`, `restart`, `kill` |
| GET | `/api/v1/servers/{id}/yaml` | Rendered Kubernetes manifests |
| GET (WebSocket) | `/api/v1/servers/{id}/console` | Interactive console |
| GET, PUT, DELETE | `/api/v1/servers/{id}/files` | File manager (`?path=`) |
| GET, PATCH | `/api/v1/servers/{id}/game-settings` | Settings of the game itself (`server.properties`), taken over at the next start |
| GET, PATCH | `/api/v1/servers/{id}/players` | Whitelist and blacklist of a Minecraft server, whitelist on or off |
| POST, PUT, DELETE | `/api/v1/servers/{id}/players/{list}/*` | Players and player groups of one list |
| GET, POST, PUT, DELETE | `/api/v1/player-groups` | Groups of players used on several servers |
| GET, POST, DELETE | `/api/v1/rbac/*` | Permissions, roles, groups, users, group → role mappings |
