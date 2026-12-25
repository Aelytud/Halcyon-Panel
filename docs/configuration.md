# Configuration

Halcyon reads one YAML file, `halcyon.yaml`. The location comes from `--config` or
`HALCYON_CONFIG` (the Helm chart sets `/etc/halcyon/halcyon.yaml`). The JSON Schema is
[`halcyon.schema.json`](halcyon.schema.json); game templates have their own schema,
[`game-template.schema.json`](game-template.schema.json).

The platform sections `server`, `auth`, `telemetry` and `database`, the environment overrides
(`HALCYON_<SECTION>__<KEY>`) and the validation rules are shared by every Kronos app:
[KronosUI/docs/platform/configuration.md](https://github.com/Aelytud/KronosUI/blob/main/docs/platform/configuration.md),
[authentication.md](https://github.com/Aelytud/KronosUI/blob/main/docs/platform/authentication.md).

```bash
halcyon validate-config --config examples/halcyon.yaml        # config + game templates in templates.dir
halcyon schema --output docs/halcyon.schema.json
halcyon template-schema --output docs/game-template.schema.json
```

## Examples

| File | Use |
| --- | --- |
| [`examples/halcyon.yaml`](../examples/halcyon.yaml) | Production: Authentik OIDC |
| [`examples/halcyon.forward-auth.yaml`](../examples/halcyon.forward-auth.yaml) | Behind the Authentik proxy outpost |
| [`examples/halcyon.dev.yaml`](../examples/halcyon.dev.yaml) | Local development (Postgres from `deploy/compose`) |
| [`examples/templates/`](../examples/templates) | Built-in game templates (shipped in the image) |
| [`examples/kubernetes/`](../examples/kubernetes) | CloudNativePG cluster, Longhorn StorageClass |

## Secrets (environment only)

| Variable | When |
| --- | --- |
| `HALCYON_DATABASE__URL` | always (`postgres://…`; the chart reads the CNPG secret `halcyon-db-app`) |
| `HALCYON_AUTH__SESSION__SECRET` | OIDC or local accounts (≥ 32 chars, `openssl rand -base64 48`) |
| `HALCYON_AUTH__OIDC__CLIENT_SECRET` | OIDC with a confidential client |
| `HALCYON_AUTH__FORWARD_AUTH__SHARED_SECRET` | optional, forward auth defence in depth |

## Halcyon sections

| Section | Content |
| --- | --- |
| `kubernetes` | `namespace` (game workloads, default `halcyon-games`), `default_storage_class` |
| `templates` | `dir`: built-in templates upserted on startup (image: `/usr/share/halcyon/templates`) |
| `limits` | `server_creates_per_min` per user (default 20) |
| `dns` | Server names, see below |
| `rbac.directory` | `enabled`, `scope`, `claim`: reads people and groups from the OIDC provider with the client credentials grant, so servers can be shared with and contingents given to people who have not signed in yet. Setup: [KronosUI authentication](https://github.com/Aelytud/KronosUI/blob/main/docs/platform/authentication.md) |

### Server names (`dns`)

A server can get its own name, e.g. `survival.play.example.com`. Halcyon writes the records
as Kubernetes objects; [external-dns](https://github.com/kubernetes-sigs/external-dns) publishes
them. Games with an SRV lookup (Minecraft, template `spec.dns.srv`) also get an SRV record, so
players never type a port.

```yaml
dns:
  enabled: true
  zone: play.example.com
  ttl: 300
  internal: true            # LoadBalancer IP for the home network
  public:
    enabled: true           # optional, per server in the UI
    target: home.example.net  # your public IP or a DynDNS name pointing at it
```

#### Managed domains

Under **Settings → Domains & load balancers**, choose **Add domain**. With Cloudflare connected it lists
every active zone the token can read. Pick one and optionally enter a subdomain, for example `play` for
`play.example.com`. Saving grants
no general access by default. Use **Access** to add people or groups. Enable apex access separately
to let a server use the domain itself. A nested managed domain has its own access rules.

For direct publication enable `dns.cloudflare.enabled`, set `dns.public.target` and supply
`HALCYON_DNS__CLOUDFLARE__API_TOKEN` through a Secret with zone read and DNS edit permissions
for the selected zones. Halcyon marks records it creates with the comment `Managed by Halcyon`.
Names for the home network still go through external-dns unless `dns.unifi.enabled` is set.
Check the Network tab for sync errors. Games without SRV support still require a port.

To provision groups, set `authentik.enabled` and `authentik.url` and supply
`HALCYON_AUTHENTIK__TOKEN` through a Secret with permission to read and create groups.
The default group name is `grp-halcyon-domain-<zone>`. Manage membership in authentik.
Existing groups are reused and remain in authentik after a domain is removed.

#### External DNS

When using external-dns, run two instances in the game namespace, one per scope:

| Scope | Records | external-dns flags |
| --- | --- | --- |
| internal | A on the LoadBalancer Service (follows the assigned IP), SRV in `DNSEndpoint <server>-dns-in` | `--source=service --source=crd --annotation-filter=halcyon.io/dns-scope in (internal)` plus your internal provider (`rfc2136`, `pihole`, `coredns`, …) |
| public | A/CNAME to `public.target` and SRV in `DNSEndpoint <server>-dns-pub`, never proxied | `--source=crd --annotation-filter=halcyon.io/dns-scope in (public) --provider=cloudflare` |

Both need the `DNSEndpoint` CRD (`externaldns.k8s.io/v1alpha1`) and `--domain-filter=<zone>`.
For public names forward the game ports on the router to the LoadBalancer IPs. If the CRD is
missing, servers still start; Halcyon logs a warning.

Roles and permissions are **not** configured here: they live in the database (`roles`,
`authentik_role_mappings`, managed under *Access* in the UI). The migration seeds
`halcyon-admins → admin`. `auth.roles` is not used by Halcyon.

## Migrating from the pre-Kronos format

| Old (environment) | New |
| --- | --- |
| `HALCYON_DATABASE_URL` | `HALCYON_DATABASE__URL` (`database.url`) |
| `HALCYON_BIND_ADDR` | `server.bind` |
| `HALCYON_AUTH_MODE=outpost\|oidc\|both\|dev` | `auth.forward_auth.enabled` / `auth.oidc.enabled` / `auth.dev.enabled` |
| `HALCYON_TRUSTED_PROXY_CIDRS` | `auth.forward_auth.trusted_proxies` (+ `server.trusted_proxies`) |
| `HALCYON_TRUSTED_PROXY_SECRET` (`x-halcyon-proxy-secret`) | `HALCYON_AUTH__FORWARD_AUTH__SHARED_SECRET` (`auth.forward_auth.shared_secret_header`) |
| `HALCYON_SESSION_SECRET` | `HALCYON_AUTH__SESSION__SECRET` |
| `HALCYON_COOKIE_SECURE` | `auth.session.secure` |
| `HALCYON_OIDC_ISSUER`, `_CLIENT_ID`, `_CLIENT_SECRET` | `auth.oidc.issuer_url`, `auth.oidc.client_id`, `HALCYON_AUTH__OIDC__CLIENT_SECRET` |
| `HALCYON_OIDC_REDIRECT_URL` | derived: `<server.public_url>/api/v1/auth/oidc/callback` |
| `HALCYON_CORS_ORIGINS` | removed (UI and API share one origin) |
| `HALCYON_LOG_LEVEL`, `HALCYON_LOG_FORMAT` | `telemetry.log_level`, `telemetry.log_format` |
| `HALCYON_K8S_NAMESPACE`, `HALCYON_DEFAULT_STORAGE_CLASS` | `kubernetes.namespace`, `kubernetes.default_storage_class` |
| `HALCYON_TEMPLATES_DIR` | `templates.dir` |
| `/healthz`, `/readyz`, `/metrics` on :8080 | admin port :9090 |
| `GET /api/v1/auth/me` (with permissions) | `GET /api/v1/auth/me` (identity) + `GET /api/v1/access` (permissions) |
| snake_case JSON | camelCase JSON (stored `resource_limits` migrated by `0003`) |
