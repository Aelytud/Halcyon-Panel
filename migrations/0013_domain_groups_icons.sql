-- A group at the identity provider for every domain, an own icon per server, and the address
-- Halcyon wrote for a server in the home DNS (records with another address are not its own).

ALTER TABLE dns_domains ADD COLUMN IF NOT EXISTS directory_group TEXT;
ALTER TABLE servers ADD COLUMN IF NOT EXISTS dns_home_ip TEXT;

CREATE TABLE server_icons (
    server_id UUID PRIMARY KEY REFERENCES servers(id) ON DELETE CASCADE,
    revision UUID NOT NULL,
    image BYTEA NOT NULL CHECK (octet_length(image) BETWEEN 12 AND 262144)
);
