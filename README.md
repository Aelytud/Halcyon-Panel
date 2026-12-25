# Halcyon Panel

Kubernetes-native game server and virtual machine control plane: game templates in YAML
(Pterodactyl eggs importable), user and group ownership with database RBAC mapped from Authentik
groups, web console and file manager.

## Architecture

Built on the [Kronos platform](https://github.com/Aelytud/KronosUI/tree/main/docs/platform):
Rust (axum, kube-rs, sqlx/PostgreSQL) with the shared `kronos-*` crates for HTTP, auth (Authentik
OIDC, Authentik proxy outpost, local accounts), config and telemetry; SvelteKit SPA with
`@aelytud/kronos-ui`. Details in [docs/architecture.md](docs/architecture.md).

```text
crates/halcyon-core      config, game templates, Pterodactyl import, RBAC
crates/halcyon-runtime   workload drivers (k8s pod, KubeVirt, Proxmox)
crates/halcyon-server    /api/v1 (REST + console WebSocket)
crates/halcyon-cli       the `halcyon` binary
migrations/              PostgreSQL schema
web/                     SvelteKit SPA
deploy/charts/halcyon    Helm chart        deploy/compose   local Postgres
examples/                halcyon*.yaml, game templates, Kubernetes manifests
```

## Quick start

```bash
docker compose -f deploy/compose/postgres.yaml up -d
cargo run --bin halcyon -- serve --config examples/halcyon.dev.yaml
(cd web && npm install && npm run dev)   # http://localhost:5173
```

See [docs/development.md](docs/development.md).

## Configuration

One file, `halcyon.yaml` (snake_case, schema in [docs/halcyon.schema.json](docs/halcyon.schema.json)),
secrets via `HALCYON_<SECTION>__<KEY>` environment variables. See [docs/configuration.md](docs/configuration.md).

## Deployment

Helm chart `oci://ghcr.io/aelytud/charts/halcyon`; images `ghcr.io/aelytud/halcyon` and
`ghcr.io/aelytud/halcyon-web`. See [docs/deployment.md](docs/deployment.md).

## Documentation

- [Architecture](docs/architecture.md) – components, database, RBAC, drivers, HTTP API, roadmap
- [Configuration](docs/configuration.md) – `halcyon.yaml`, secrets, migration from the env format
- [Deployment](docs/deployment.md) – Helm, CloudNativePG, Authentik
- [Development](docs/development.md) – local setup, checks
- [Game template schema](docs/game-template.schema.json)

## License

[PolyForm Noncommercial 1.0.0](LICENSE): free to use, not for commercial purposes
