# Halcyon Panel

Kubernetes-native game server and virtual machine control plane written in **Rust** (`axum`, `kube-rs`, `sqlx`), **SvelteKit 2** (`@aelytud/kronos-ui`), and **YAML**, backed by **PostgreSQL 17** and **Authentik**.

## Architecture

| Component | Path | Responsibility |
| --- | --- | --- |
| **Domain & Templates** | `crates/halcyon-core` | `GameTemplate` YAML schema + JSON Schema export, Pterodactyl egg converter, RBAC evaluation |
| **Workload Drivers** | `crates/halcyon-runtime` | `K8sPodDriver` (`kube 5.2`: PVC, Services, StatefulSet, WebSocket console, argv-safe exec file manager) + `KubeVirtDriver` / `ProxmoxDriver` stubs |
| **Control Plane & CLI** | `crates/halcyon-server` | `halcyon` binary (`serve`, `validate-config`, `schema`), REST + WebSocket API, `/healthz`, `/readyz`, `/metrics`, fail-closed Outpost + stateless AEAD PKCE OIDC |
| **Web Console** | `web/` | SvelteKit 2 + Svelte 5 static SPA using `@aelytud/kronos-ui` (`KronosShell`, `ThemePicker`, `CommandMenu`, `ShortcutHelp`, `ConfirmDialog`, WebSocket console & file editor) |

## Quick Start

```bash
# Validate templates & run backend (PostgreSQL required via HALCYON_DATABASE_URL)
cargo run --bin halcyon -- validate-config --templates-dir ./templates
cargo run --bin halcyon -- serve

# Run SvelteKit 2 console (proxies /api -> 127.0.0.1:8080)
cd web && npm install && npm run dev
```

## Containers & Helm

- Root `Dockerfile` builds distroless `halcyon`; `web/Dockerfile` builds the static SPA served by `nginx-unprivileged`.
- Least-privilege Helm chart lives in [`deploy/charts/halcyon`](deploy/charts/halcyon) (read-only `ClusterRole` for `nodes` + namespaced `Role` scoped to `halcyon.gamesNamespace`), supporting Ingress, Gateway API `HTTPRoute`, `NetworkPolicy`, and Prometheus `ServiceMonitor`.

## Documentation

- [Architecture](docs/ARCHITECTURE.md)
- [Local Development](docs/local-dev.md)
- [Authentik SSO Setup](docs/authentik-setup.md)
- [GameTemplate JSON Schema](docs/halcyon.schema.json)
