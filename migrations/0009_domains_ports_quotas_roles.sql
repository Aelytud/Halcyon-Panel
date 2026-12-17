-- Multi-Load-Balancer endpoints, multi-domain DNS (Cloudflare + UniFi),
-- fixed per-LB port allocations, resource quotas, quota-exempt event servers,
-- and per-server role presets.

CREATE TABLE IF NOT EXISTS panel_settings (
    key TEXT PRIMARY KEY,
    value JSONB NOT NULL,
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE TABLE IF NOT EXISTS load_balancers (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    name TEXT NOT NULL,
    slug TEXT NOT NULL UNIQUE,
    internal_ip TEXT NOT NULL UNIQUE,
    public_target TEXT,
    port_range_start INTEGER NOT NULL DEFAULT 25500,
    port_range_end INTEGER NOT NULL DEFAULT 25999,
    is_default BOOLEAN NOT NULL DEFAULT FALSE,
    allow_all_users BOOLEAN NOT NULL DEFAULT TRUE,
    enabled BOOLEAN NOT NULL DEFAULT TRUE,
    notes TEXT,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    CHECK (port_range_start >= 1024 AND port_range_start <= port_range_end AND port_range_end <= 65535)
);

CREATE TABLE IF NOT EXISTS load_balancer_permissions (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    load_balancer_id UUID NOT NULL REFERENCES load_balancers(id) ON DELETE CASCADE,
    principal_type TEXT NOT NULL CHECK (principal_type IN ('user', 'group')),
    principal_id UUID NOT NULL,
    UNIQUE (load_balancer_id, principal_type, principal_id)
);

CREATE TABLE IF NOT EXISTS dns_domains (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    zone TEXT NOT NULL UNIQUE,
    cloudflare_zone_id TEXT,
    is_default BOOLEAN NOT NULL DEFAULT FALSE,
    allow_apex BOOLEAN NOT NULL DEFAULT FALSE,
    allow_all_users BOOLEAN NOT NULL DEFAULT FALSE,
    public_enabled BOOLEAN NOT NULL DEFAULT TRUE,
    internal_enabled BOOLEAN NOT NULL DEFAULT TRUE,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE TABLE IF NOT EXISTS dns_domain_permissions (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    domain_id UUID NOT NULL REFERENCES dns_domains(id) ON DELETE CASCADE,
    principal_type TEXT NOT NULL CHECK (principal_type IN ('user', 'group')),
    principal_id UUID NOT NULL,
    allow_apex BOOLEAN NOT NULL DEFAULT FALSE,
    UNIQUE (domain_id, principal_type, principal_id)
);

ALTER TABLE servers ADD COLUMN IF NOT EXISTS load_balancer_id UUID REFERENCES load_balancers(id) ON DELETE RESTRICT;
ALTER TABLE servers ADD COLUMN IF NOT EXISTS dns_domain_id UUID REFERENCES dns_domains(id) ON DELETE SET NULL;
ALTER TABLE servers ADD COLUMN IF NOT EXISTS dns_fqdn TEXT;
DROP INDEX IF EXISTS idx_servers_dns_name;
CREATE UNIQUE INDEX IF NOT EXISTS idx_servers_dns_fqdn ON servers (dns_fqdn) WHERE dns_fqdn IS NOT NULL;
ALTER TABLE servers ADD COLUMN IF NOT EXISTS quota_exempt BOOLEAN NOT NULL DEFAULT FALSE;

ALTER TABLE server_ports ADD COLUMN IF NOT EXISTS load_balancer_id UUID REFERENCES load_balancers(id) ON DELETE SET NULL;
ALTER TABLE server_ports ADD COLUMN IF NOT EXISTS allocated_port INTEGER;
CREATE UNIQUE INDEX IF NOT EXISTS idx_server_ports_lb_port
    ON server_ports (load_balancer_id, protocol, allocated_port)
    WHERE load_balancer_id IS NOT NULL AND allocated_port IS NOT NULL;
CREATE UNIQUE INDEX IF NOT EXISTS idx_server_ports_global_port
    ON server_ports (protocol, allocated_port)
    WHERE load_balancer_id IS NULL AND allocated_port IS NOT NULL;

CREATE TABLE IF NOT EXISTS resource_quotas (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    principal_type TEXT NOT NULL CHECK (principal_type IN ('user', 'group')),
    principal_id UUID NOT NULL,
    cpu_millicores INTEGER,
    memory_mib INTEGER,
    storage_gi INTEGER,
    max_servers INTEGER,
    quota_disabled BOOLEAN NOT NULL DEFAULT FALSE,
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    UNIQUE (principal_type, principal_id)
);

ALTER TABLE server_permissions ADD COLUMN IF NOT EXISTS role TEXT NOT NULL DEFAULT 'custom' CHECK (role IN ('viewer', 'operator', 'co_owner', 'custom'));
