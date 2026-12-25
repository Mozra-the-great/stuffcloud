-- The password of a site (H-04, ADR 0063). Applied once by the migration runner; never edit an applied migration, add a
-- new file instead.

-- Argon2id with its parameters, over the password in its NFKC form. NULL: the site has none.
ALTER TABLE sites ADD COLUMN password_hash TEXT;

-- Which password it is: random and new with every one, so the pass of a visitor counts for one of them (ADR 0060).
ALTER TABLE sites ADD COLUMN password_version BLOB
    CHECK ((password_version IS NULL) = (password_hash IS NULL)
           AND (password_version IS NULL OR length(password_version) = 16));

-- Which file `edge` reads (ADR 0060, decision 5), one row: the mark of the last file that was written, and of the one that is on its
-- way. A file with another mark was made from another database, and its keys count no more. Both NULL: the next file gets new keys.
CREATE TABLE edge_file (
    id    INTEGER PRIMARY KEY CHECK (id = 1),
    last  BLOB CHECK (last IS NULL OR length(last) = 16),
    next  BLOB CHECK (next IS NULL OR length(next) = 16)
) STRICT;
INSERT INTO edge_file (id) VALUES (1);
