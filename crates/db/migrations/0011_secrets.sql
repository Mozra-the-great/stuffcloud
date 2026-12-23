-- Write-only secrets of resources (#152, ADR 0010 addendum "write-only secrets"). Applied once by
-- the migration runner; never edit an applied migration, add a new file instead.
--
-- One row per secret that was entered through the API: the ciphertext (XChaCha20-Poly1305) of a
-- field of a resource, never the value. The body of the resource says only {"stored":true}.
-- `version` is new for every value that is written and is never used again (AUTOINCREMENT): it is
-- part of the resource's entity tag, so the tag changes with the secret and says nothing about it.
-- Encrypting a value again under a new key changes `key_id`, `nonce` and `ciphertext` only.
CREATE TABLE secrets (
    version     INTEGER PRIMARY KEY AUTOINCREMENT,
    kind        TEXT    NOT NULL,
    key         TEXT    NOT NULL,
    field       TEXT    NOT NULL,
    key_id      TEXT    NOT NULL,
    nonce       BLOB    NOT NULL CHECK (length(nonce) = 24),
    ciphertext  BLOB    NOT NULL CHECK (length(ciphertext) > 16),
    set_at      INTEGER NOT NULL,
    UNIQUE (kind, key, field),
    -- A secret never outlives its resource.
    FOREIGN KEY (kind, key) REFERENCES resources (kind, key)
        ON DELETE CASCADE DEFERRABLE INITIALLY DEFERRED
) STRICT;
