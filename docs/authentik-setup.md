# Authentik SSO & RBAC Setup

Halcyon supports Authentik **Proxy Outpost** forward-auth headers, **OIDC PKCE (`S256`)**, or both (`HALCYON_AUTH_MODE=both`).

## Outpost Forward-Auth (Fail-Closed)

1. Configure `HALCYON_TRUSTED_PROXY_CIDRS` to match only your ingress/outpost pod CIDRs (`10.42.0.0/16` etc.).
2. Optionally set `HALCYON_TRUSTED_PROXY_SECRET` and have the proxy inject header `x-halcyon-proxy-secret`.
3. Forward `X-authentik-uid`, `X-authentik-username`, `X-authentik-email`, `X-authentik-name`, and `X-authentik-groups`.

## OIDC PKCE (`S256`)

1. Set `HALCYON_SESSION_SECRET` to a random >= 32-character secret (`halcyon_oidc_tx` state cookies are AEAD-encrypted with SHA-256 derived key and verified statelessly across replicas).
2. Configure `HALCYON_OIDC_ISSUER`, `HALCYON_OIDC_CLIENT_ID`, `HALCYON_OIDC_CLIENT_SECRET`, and `HALCYON_OIDC_REDIRECT_URL=https://halcyon.example.com/api/v1/auth/oidc/callback`.

## Default Group Mappings

- `halcyon-admins` -> `admin`
- `halcyon-mods` -> `moderator`
- `halcyon-members` -> `member`
