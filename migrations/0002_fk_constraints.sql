-- Enforce ON DELETE RESTRICT on server ownership foreign keys so NOT NULL
-- owner CHECK constraints cannot be violated by deleting owning users/groups.

ALTER TABLE servers DROP CONSTRAINT IF EXISTS servers_owner_user_id_fkey;
ALTER TABLE servers
    ADD CONSTRAINT servers_owner_user_id_fkey
    FOREIGN KEY (owner_user_id) REFERENCES users(id) ON DELETE RESTRICT;

ALTER TABLE servers DROP CONSTRAINT IF EXISTS servers_owner_group_id_fkey;
ALTER TABLE servers
    ADD CONSTRAINT servers_owner_group_id_fkey
    FOREIGN KEY (owner_group_id) REFERENCES groups(id) ON DELETE RESTRICT;
