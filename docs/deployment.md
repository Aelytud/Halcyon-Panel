# Deployment

The Helm chart in [`deploy/charts/halcyon`](../deploy/charts/halcyon) follows the shared Kronos
layout ([KronosUI/docs/platform/delivery.md](https://github.com/Aelytud/KronosUI/blob/main/docs/platform/delivery.md)).
On top of that, Halcyon brings `templates/rbac.yaml`: a read-only ClusterRole for `nodes` and a
Role in `config.kubernetes.namespace` for pods, services, PVCs, StatefulSets, Jobs and KubeVirt
VMs. The ServiceAccount token is mounted (`serviceAccount.automountToken: true`).

```bash
kubectl create namespace halcyon
kubectl create namespace halcyon-games
kubectl apply -n halcyon -f examples/kubernetes/cnpg-postgres.yaml   # CloudNativePG cluster halcyon-db
kubectl -n halcyon create secret generic halcyon-env \
  --from-literal=HALCYON_AUTH__SESSION__SECRET="$(openssl rand -base64 48)" \
  --from-literal=HALCYON_AUTH__OIDC__CLIENT_SECRET=…
helm install halcyon oci://ghcr.io/aelytud/charts/halcyon -n halcyon \
  --set secrets.existingSecret=halcyon-env -f values.yaml
```

- `HALCYON_DATABASE__URL` comes from the CNPG secret `halcyon-db-app` (key `uri`) through
  `extraEnv`. Point it elsewhere for an external database.
- Migrations run on startup (`database.run_migrations`).
- Built-in game templates ship in the image (`/usr/share/halcyon/templates`). For your own, mount a
  ConfigMap via `server.extraVolumes`/`server.extraVolumeMounts` and set `config.templates.dir`,
  or create them in the UI.
- The console is a WebSocket on `/api/v1/servers/{id}/console`: the ingress needs long read timeouts.
- Keep `server.replicas: 1` unless the rate limiter and actor cache staying per replica is acceptable.

## Authentik

Generic setup (OIDC provider, proxy outpost): 
[KronosUI/docs/platform/authentication.md](https://github.com/Aelytud/KronosUI/blob/main/docs/platform/authentication.md).

- OIDC redirect URI: `https://halcyon.example.com/api/v1/auth/oidc/callback`, scopes `openid profile email groups`.
- Proxy outpost: forward `X-authentik-uid,X-authentik-username,X-authentik-name,X-authentik-email,X-authentik-groups`;
  the ingress pod CIDR goes into `auth.forward_auth.trusted_proxies`.
- Authorization: map Authentik groups to Halcyon roles under *Access* (seeded: `halcyon-admins → admin`).
  Typical additions: `halcyon-mods → moderator`, `halcyon-members → member`.

## Sessions

Sessions are stateless (encrypted cookie); all replicas need the same
`HALCYON_AUTH__SESSION__SECRET`. Rotating it signs everyone out.
