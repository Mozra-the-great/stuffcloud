-- Edit links of texts (#51, ADR 0069). Applied once by the migration runner; never edit an applied migration, add a new file
-- instead.

-- Whoever has the link may change the text of the site. A text without a row is changed by its owner only. The row belongs to the site and
-- names no account, so a site of nobody can have one too.
CREATE TABLE site_edit_links (
    site_id     INTEGER PRIMARY KEY REFERENCES sites (id) ON DELETE CASCADE,
    -- SHA-256 of the secret in the link, which is stored nowhere.
    token_hash  BLOB    NOT NULL UNIQUE CHECK (length(token_hash) = 32),
    created_at  INTEGER NOT NULL
) STRICT;
