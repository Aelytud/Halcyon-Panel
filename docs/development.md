# Development

Requirements: the Rust toolchain from `rust-toolchain.toml` (rustup installs it), Node 24,
Docker (for Postgres) and optionally a local cluster (kind or k3d) for running game servers.
The Kronos crates and `@aelytud/kronos-ui` come from the KronosUI release (git tag / release
tarball). Changes to the Kronos platform itself: see KronosUI `docs/platform/delivery.md` (local path
dependencies, never committed).

```bash
docker compose -f deploy/compose/postgres.yaml up -d
cargo run --bin halcyon -- serve --config examples/halcyon.dev.yaml   # API :8080, admin :9090
(cd web && npm install && npm run dev)                                # http://localhost:5173
```

`halcyon.dev.yaml` enables `auth.dev`: every request is the user `alex` (groups
`halcyon-admins`, `friends`) and the templates come from `examples/templates`. The Vite dev
server proxies `/api` (including the console WebSocket) to `127.0.0.1:8080`.

## Checks (same as CI)

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo run --bin halcyon -- schema --output docs/halcyon.schema.json                 # commit when changed
cargo run --bin halcyon -- template-schema --output docs/game-template.schema.json  # commit when changed
(cd web && npm run check && npm run lint:kronos && npm run build)
helm lint --strict deploy/charts/halcyon
```

## Layout

| Path | Content |
| --- | --- |
| `crates/halcyon-core` | `Config`, game templates (`GameTemplate`), Pterodactyl import, RBAC evaluation, models |
| `crates/halcyon-runtime` | Workload drivers: `K8sPodDriver`, `KubeVirtDriver`, `ProxmoxDriver` |
| `crates/halcyon-server` | `/api/v1` routes, `CurrentUser` (principal → DB permissions), `AppError` |
| `crates/halcyon-cli` | `halcyon` binary: `serve`, `validate-config`, `schema`, `template-schema`, `hash-password` |
| `migrations/` | sqlx migrations (embedded) |
| `web/` | SvelteKit SPA (`lib/api`, `lib/state`, `lib/types`, `routes/login`) |
| `deploy/compose/` | Postgres for local development |
