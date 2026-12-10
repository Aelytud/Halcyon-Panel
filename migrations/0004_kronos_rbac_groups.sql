-- Unified Kronos RBAC permission groups matched 1:1 with Authentik group names (grp-halcyon-*).

CREATE TABLE IF NOT EXISTS permission_groups (
    name            TEXT PRIMARY KEY,
    description     TEXT NOT NULL DEFAULT '',
    permissions     TEXT[] NOT NULL DEFAULT '{}',
    builtin         BOOLEAN NOT NULL DEFAULT FALSE,
    auto_discovered BOOLEAN NOT NULL DEFAULT FALSE,
    updated_at      TIMESTAMPTZ NOT NULL DEFAULT NOW()
);
