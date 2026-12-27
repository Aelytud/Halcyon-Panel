-- Backups a schedule made. Only the newest of them are kept; the ones people made stay.

ALTER TABLE backups ADD COLUMN IF NOT EXISTS scheduled BOOLEAN NOT NULL DEFAULT FALSE;
