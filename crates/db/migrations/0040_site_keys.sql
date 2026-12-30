-- The keys of sites without an account (H-10, #54, ADR 0083). Applied once by the migration runner; never edit an applied
-- migration, add a new file instead.

-- One row for a site that somebody made without an account: whoever has the key may change that site. It is written with the site and goes
-- with it. A site of an account has none.
CREATE TABLE site_keys (
    site_id    INTEGER PRIMARY KEY REFERENCES sites (id) ON DELETE CASCADE,
    -- SHA-256 of the key. Nobody can read it from here again.
    token_hash BLOB    NOT NULL UNIQUE CHECK (length(token_hash) = 32),
    created_at INTEGER NOT NULL
) STRICT;
CREATE INDEX sites_without_owner ON sites (created_at) WHERE owner_id IS NULL;
