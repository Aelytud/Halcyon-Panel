CREATE TABLE IF NOT EXISTS api_tokens (
    id UUID PRIMARY KEY,
    subject TEXT NOT NULL,
    username TEXT NOT NULL,
    display_name TEXT,
    groups TEXT[] NOT NULL DEFAULT '{}',
    name TEXT NOT NULL,
    token_prefix TEXT NOT NULL,
    token_hash TEXT NOT NULL UNIQUE,
    scopes TEXT[],
    expires_at TIMESTAMPTZ,
    last_used_at TIMESTAMPTZ,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE INDEX IF NOT EXISTS idx_api_tokens_subject ON api_tokens (subject);
