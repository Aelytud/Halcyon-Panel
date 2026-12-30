-- Whitelist and blacklist of Minecraft servers, and groups of players used on several servers.
-- These tables hold what should be; the server applies it whenever the game runs.

CREATE TABLE IF NOT EXISTS player_groups (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    name TEXT NOT NULL,
    owner_user_id UUID REFERENCES users(id) ON DELETE SET NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);
CREATE UNIQUE INDEX IF NOT EXISTS idx_player_groups_owner_name ON player_groups (owner_user_id, LOWER(name));

CREATE TABLE IF NOT EXISTS player_group_members (
    group_id UUID NOT NULL REFERENCES player_groups(id) ON DELETE CASCADE,
    name TEXT NOT NULL
);
CREATE UNIQUE INDEX IF NOT EXISTS idx_player_group_members_name ON player_group_members (group_id, LOWER(name));

CREATE TABLE IF NOT EXISTS server_players (
    server_id UUID NOT NULL REFERENCES servers(id) ON DELETE CASCADE,
    list TEXT NOT NULL CHECK (list IN ('whitelist', 'blacklist')),
    name TEXT NOT NULL
);
CREATE UNIQUE INDEX IF NOT EXISTS idx_server_players_name ON server_players (server_id, list, LOWER(name));

CREATE TABLE IF NOT EXISTS server_player_groups (
    server_id UUID NOT NULL REFERENCES servers(id) ON DELETE CASCADE,
    group_id UUID NOT NULL REFERENCES player_groups(id) ON DELETE CASCADE,
    list TEXT NOT NULL CHECK (list IN ('whitelist', 'blacklist')),
    PRIMARY KEY (server_id, list, group_id)
);
CREATE INDEX IF NOT EXISTS idx_server_player_groups_group ON server_player_groups (group_id);

-- revision counts the changes made here, synced_revision the last one the game has.
-- known: names the game had at the last look, so a name removed in the game is told apart from a
-- new one. rejected: names the game did not take, not tried again until something changes.
CREATE TABLE IF NOT EXISTS server_player_state (
    server_id UUID PRIMARY KEY REFERENCES servers(id) ON DELETE CASCADE,
    revision BIGINT NOT NULL DEFAULT 0,
    synced_revision BIGINT NOT NULL DEFAULT 0,
    whitelist_on BOOLEAN,
    whitelist_wanted BOOLEAN,
    known JSONB NOT NULL DEFAULT '{}',
    rejected JSONB NOT NULL DEFAULT '{}',
    checked_at TIMESTAMPTZ
);
