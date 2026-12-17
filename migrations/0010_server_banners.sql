CREATE TABLE server_banners (
    server_id UUID PRIMARY KEY REFERENCES servers(id) ON DELETE CASCADE,
    revision UUID NOT NULL,
    image BYTEA NOT NULL CHECK (octet_length(image) BETWEEN 12 AND 655360)
);
