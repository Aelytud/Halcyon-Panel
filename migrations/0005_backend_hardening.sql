-- Halcyon backend hardening: runtime state columns, backup/schedule fields, and indexes.

ALTER TABLE servers ALTER COLUMN storage_class SET DEFAULT '';
ALTER TABLE servers ADD COLUMN IF NOT EXISTS active_node TEXT;
ALTER TABLE servers ADD COLUMN IF NOT EXISTS status_message TEXT;
ALTER TABLE servers ADD COLUMN IF NOT EXISTS image TEXT;

ALTER TABLE backups ADD COLUMN IF NOT EXISTS name TEXT NOT NULL DEFAULT '';
ALTER TABLE backups ADD COLUMN IF NOT EXISTS snapshot_name TEXT;

ALTER TABLE schedules ADD COLUMN IF NOT EXISTS name TEXT NOT NULL DEFAULT '';
ALTER TABLE schedules ADD COLUMN IF NOT EXISTS last_run_at TIMESTAMPTZ;

DELETE FROM server_ports a
USING server_ports b
WHERE a.id > b.id
  AND a.server_id = b.server_id
  AND a.port = b.port
  AND a.protocol = b.protocol;

CREATE UNIQUE INDEX IF NOT EXISTS idx_server_ports_unique
    ON server_ports (server_id, port, protocol);

CREATE INDEX IF NOT EXISTS idx_servers_owner_user_id ON servers (owner_user_id);
CREATE INDEX IF NOT EXISTS idx_servers_owner_group_id ON servers (owner_group_id);
CREATE INDEX IF NOT EXISTS idx_servers_template_id ON servers (template_id);
CREATE INDEX IF NOT EXISTS idx_server_ports_server_id ON server_ports (server_id);
CREATE INDEX IF NOT EXISTS idx_server_permissions_server_id ON server_permissions (server_id);
CREATE INDEX IF NOT EXISTS idx_backups_server_id ON backups (server_id);
CREATE INDEX IF NOT EXISTS idx_schedules_server_id ON schedules (server_id);
CREATE INDEX IF NOT EXISTS idx_audit_logs_created_at ON audit_logs (created_at DESC);
