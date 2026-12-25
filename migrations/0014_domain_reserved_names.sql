-- Names under a domain that no server may use, relative to the domain: 'www' reserves
-- www.example.com and everything below it.

ALTER TABLE dns_domains ADD COLUMN IF NOT EXISTS reserved_names TEXT[] NOT NULL DEFAULT '{}';
