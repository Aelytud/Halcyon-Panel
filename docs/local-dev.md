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

`vite.config.ts` proxies `/api` (including WebSocket console streams) to `http://127.0.0.1:8080` (`HALCYON_API_TARGET`).

> **Local KronosUI development:** `web/package.json` references the packed `@aelytud/kronos-ui` tarball in `../../KronosUI/.local-pkgs/` so installs work without symlinks across drives. Run `npm run pack:local` in `KronosUI` after updating Kronos components, or switch to `"^0.1.0"` with `web/.npmrc` once published to your GitLab npm registry.
