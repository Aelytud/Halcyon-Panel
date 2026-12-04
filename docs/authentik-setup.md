# Authentik SSO & RBAC Setup

Alekto supports Authentik **Proxy Outpost** forward-auth headers, **OIDC PKCE (`S256`)**, or both (`ALEKTO_AUTH_MODE=both`).

## Outpost Forward-Auth (Fail-Closed)

1. Configure `ALEKTO_TRUSTED_PROXY_CIDRS` to match only your ingress/outpost pod CIDRs (`10.42.0.0/16` etc.).
2. Optionally set `ALEKTO_TRUSTED_PROXY_SECRET` and have the proxy inject header `x-alekto-proxy-secret`.
3. Forward `X-authentik-uid`, `X-authentik-username`, `X-authentik-email`, `X-authentik-name`, and `X-authentik-groups`.

## OIDC PKCE (`S256`)

1. Set `ALEKTO_SESSION_SECRET` to a random >= 32-character secret (`alekto_oidc_tx` state cookies are AEAD-encrypted with SHA-256 derived key and verified statelessly across replicas).
2. Configure `ALEKTO_OIDC_ISSUER`, `ALEKTO_OIDC_CLIENT_ID`, `ALEKTO_OIDC_CLIENT_SECRET`, and `ALEKTO_OIDC_REDIRECT_URL=https://alekto.example.com/api/v1/auth/oidc/callback`.

## Default Group Mappings

- `alekto-admins` -> `admin`
- `alekto-mods` -> `moderator`
- `alekto-members` -> `member`
