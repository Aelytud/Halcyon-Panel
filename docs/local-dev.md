# Local Development

## Prerequisites

- Rust 1.95+ (edition 2024)
- Node.js 24+ and npm
- PostgreSQL 17

## Backend

```bash
export HALCYON_DATABASE_URL="postgres://halcyon:halcyon@127.0.0.1:5432/halcyon"
export HALCYON_AUTH_MODE="dev"
export HALCYON_TEMPLATES_DIR="./templates"

cargo run --bin halcyon -- validate-config --templates-dir ./templates
cargo run --bin halcyon -- serve
```

CLI subcommands:
- `halcyon serve` (default): Start HTTP/WebSocket control plane (`/healthz`, `/readyz`, `/metrics`, `/api/v1/*`)
- `halcyon validate-config [--templates-dir ./templates]`: Validate YAML templates & environment config
- `halcyon schema [--output docs/halcyon.schema.json]`: Export JSON Schema for `GameTemplate`

## Frontend

```bash
cd web
npm install
npm run dev
```

`nuxt.config.ts` proxies `/api` (including WebSocket console streams) to `http://127.0.0.1:8080`. Set `NUXT_API_PROXY_TARGET` at runtime in production.
