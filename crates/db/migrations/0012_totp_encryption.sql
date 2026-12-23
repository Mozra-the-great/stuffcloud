-- Encrypted TOTP secrets (#350, ADR 0020 addendum). Applied once by the migration runner; never edit
-- an applied migration, add a new file instead.
--
-- The `data` of a `totp` credential is either the secret in base32 (an instance without a secrets
-- key) or `sealed1:<key id>:<nonce>:<ciphertext>`. The rows that exist are encrypted by the app when
-- it has a key, not here: a migration has none.
--
-- What was deleted or replaced can stay in free pages and in the write-ahead log. This one row counts
-- the secrets that were written as plain text, and up to which of them the file was cleaned
-- afterwards. It starts as "not clean": a database from before may hold some.
CREATE TABLE plain_text_traces (
    id       INTEGER PRIMARY KEY CHECK (id = 1),
    written  INTEGER NOT NULL,
    removed  INTEGER NOT NULL
) STRICT;
INSERT INTO plain_text_traces (id, written, removed) VALUES (1, 1, 0);
