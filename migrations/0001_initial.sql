-- Halcyon initial PostgreSQL schema

CREATE EXTENSION IF NOT EXISTS "pgcrypto";

CREATE TABLE IF NOT EXISTS users (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    authentik_uid TEXT NOT NULL UNIQUE,
    username TEXT NOT NULL UNIQUE,
    email TEXT,
    display_name TEXT,
    last_login_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE TABLE IF NOT EXISTS groups (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    authentik_group_name TEXT NOT NULL UNIQUE,
    display_name TEXT NOT NULL,
    synced_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE TABLE IF NOT EXISTS user_groups (
    user_id UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    group_id UUID NOT NULL REFERENCES groups(id) ON DELETE CASCADE,
    PRIMARY KEY (user_id, group_id)
);

CREATE TABLE IF NOT EXISTS roles (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    name TEXT NOT NULL UNIQUE,
    description TEXT,
    permissions JSONB NOT NULL DEFAULT '[]'::jsonb,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE TABLE IF NOT EXISTS authentik_role_mappings (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    authentik_group_name TEXT NOT NULL,
    role_id UUID NOT NULL REFERENCES roles(id) ON DELETE CASCADE,
    UNIQUE (authentik_group_name, role_id)
);

CREATE TABLE IF NOT EXISTS templates (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    slug TEXT NOT NULL UNIQUE,
    name TEXT NOT NULL,
    category TEXT NOT NULL,
    source TEXT NOT NULL,
    yaml_spec TEXT NOT NULL,
    parsed_spec JSONB NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE TABLE IF NOT EXISTS servers (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    name TEXT NOT NULL,
    slug TEXT NOT NULL UNIQUE,
    template_id UUID NOT NULL REFERENCES templates(id) ON DELETE RESTRICT,
    runtime TEXT NOT NULL,
    owner_type TEXT NOT NULL CHECK (owner_type IN ('user', 'group')),
    owner_user_id UUID REFERENCES users(id) ON DELETE SET NULL,
    owner_group_id UUID REFERENCES groups(id) ON DELETE SET NULL,
    preferred_node TEXT,
    scheduling_mode TEXT NOT NULL DEFAULT 'preferred' CHECK (scheduling_mode IN ('preferred', 'pinned')),
    k8s_namespace TEXT NOT NULL DEFAULT 'halcyon-games',
    storage_class TEXT NOT NULL DEFAULT 'longhorn-game-fast',
    storage_size_gi INTEGER NOT NULL DEFAULT 20,
    env_vars JSONB NOT NULL DEFAULT '{}'::jsonb,
    resource_limits JSONB NOT NULL DEFAULT '{}'::jsonb,
    status TEXT NOT NULL DEFAULT 'stopped',
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    CHECK (
        (owner_type = 'user' AND owner_user_id IS NOT NULL AND owner_group_id IS NULL) OR
        (owner_type = 'group' AND owner_group_id IS NOT NULL AND owner_user_id IS NULL)
    )
);

CREATE TABLE IF NOT EXISTS server_permissions (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    server_id UUID NOT NULL REFERENCES servers(id) ON DELETE CASCADE,
    principal_type TEXT NOT NULL CHECK (principal_type IN ('user', 'group')),
    principal_id UUID NOT NULL,
    permissions JSONB NOT NULL DEFAULT '[]'::jsonb,
    UNIQUE (server_id, principal_type, principal_id)
);

CREATE TABLE IF NOT EXISTS server_ports (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    server_id UUID NOT NULL REFERENCES servers(id) ON DELETE CASCADE,
    name TEXT NOT NULL,
    port INTEGER NOT NULL,
    protocol TEXT NOT NULL CHECK (protocol IN ('TCP', 'UDP')),
    exposure TEXT NOT NULL CHECK (exposure IN ('loadbalancer', 'nodeport', 'hostport', 'internal')),
    external_ip TEXT,
    external_port INTEGER
);

CREATE TABLE IF NOT EXISTS backups (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    server_id UUID NOT NULL REFERENCES servers(id) ON DELETE CASCADE,
    backend TEXT NOT NULL CHECK (backend IN ('longhorn-snapshot', 's3')),
    size_bytes BIGINT,
    status TEXT NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE TABLE IF NOT EXISTS schedules (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    server_id UUID NOT NULL REFERENCES servers(id) ON DELETE CASCADE,
    cron_expr TEXT NOT NULL,
    action TEXT NOT NULL,
    payload JSONB NOT NULL DEFAULT '{}'::jsonb,
    enabled BOOLEAN NOT NULL DEFAULT TRUE,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE TABLE IF NOT EXISTS audit_logs (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    actor_user_id UUID REFERENCES users(id) ON DELETE SET NULL,
    action TEXT NOT NULL,
    target_type TEXT NOT NULL,
    target_id TEXT,
    metadata JSONB NOT NULL DEFAULT '{}'::jsonb,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

-- Default roles & Authentik group mappings
INSERT INTO roles (name, description, permissions)
VALUES
    ('admin', 'Full cluster and panel administration', '[
        "server.view","server.create","server.delete","server.power",
        "server.console.read","server.console.write","server.files.read","server.files.write",
        "server.backups.manage","server.schedules.manage","server.config.edit","server.mods.manage",
        "vm.vnc","vm.snapshot","node.select","template.manage","egg.import","admin.rbac","admin.cluster"
    ]'::jsonb),
    ('moderator', 'Manage assigned user/group game servers, files, and templates', '[
        "server.view","server.create","server.power",
        "server.console.read","server.console.write","server.files.read","server.files.write",
        "server.backups.manage","server.schedules.manage","server.config.edit","server.mods.manage",
        "vm.vnc","node.select","egg.import"
    ]'::jsonb),
    ('member', 'Standard user/group member for assigned servers', '[
        "server.view","server.power","server.console.read","server.console.write",
        "server.files.read","server.files.write","server.config.edit"
    ]'::jsonb)
ON CONFLICT (name) DO NOTHING;

INSERT INTO authentik_role_mappings (authentik_group_name, role_id)
SELECT 'halcyon-admins', id FROM roles WHERE name = 'admin'
ON CONFLICT DO NOTHING;

INSERT INTO authentik_role_mappings (authentik_group_name, role_id)
SELECT 'halcyon-mods', id FROM roles WHERE name = 'moderator'
ON CONFLICT DO NOTHING;

INSERT INTO authentik_role_mappings (authentik_group_name, role_id)
SELECT 'halcyon-members', id FROM roles WHERE name = 'member'
ON CONFLICT DO NOTHING;
