-- Server names published through external-dns (see halcyon-core/src/dns.rs).

ALTER TABLE servers ADD COLUMN IF NOT EXISTS dns_name TEXT;
ALTER TABLE servers ADD COLUMN IF NOT EXISTS dns_public BOOLEAN NOT NULL DEFAULT FALSE;
ALTER TABLE servers ADD COLUMN IF NOT EXISTS dns_srv_service TEXT;
ALTER TABLE servers ADD COLUMN IF NOT EXISTS dns_srv_port TEXT;

-- One server per name.
CREATE UNIQUE INDEX IF NOT EXISTS idx_servers_dns_name ON servers (dns_name) WHERE dns_name IS NOT NULL;
