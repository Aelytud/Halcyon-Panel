-- Settings of the game itself (server.properties of Minecraft) changed in Halcyon.
-- wanted: values the game takes over at its next start, under the name of `revision`.
-- seen: the values at the last look into the file, shown while the server is off.
CREATE TABLE IF NOT EXISTS server_game_settings (
    server_id UUID PRIMARY KEY REFERENCES servers(id) ON DELETE CASCADE,
    revision UUID,
    wanted JSONB NOT NULL DEFAULT '{}',
    seen JSONB NOT NULL DEFAULT '{}',
    seen_at TIMESTAMPTZ
);
