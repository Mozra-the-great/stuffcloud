-- Passkeys (A-04, ADR 0031, SPEC 6). Applied once by the migration runner; never edit an applied
-- migration, add a new file instead.
--
-- One row per passkey of a person. `public_id` (32 hex digits, random) is the key of the resource
-- in the API; `credential_id` is what the authenticator calls it and `public_key` (COSE) what its
-- signatures are checked with: neither is a secret. `user_handle` is 64 random bytes the
-- authenticator keeps beside the key and shows at a login without a name; every passkey of an
-- account is made with the same one, and it says nothing about the account. `rp_id` is the host of
-- the app address the passkey was made for: it works only while the address has this host.
-- `sign_count` is the counter of the last signature (0 for good with synced passkeys).
-- `transports` is a space-separated list of known names. Deleting the account deletes its passkeys.
-- The kind 'passkey' of the table `credentials` (0002) stays unused.
CREATE TABLE passkeys (
    id               INTEGER PRIMARY KEY AUTOINCREMENT,
    user_id          INTEGER NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    public_id        TEXT    NOT NULL UNIQUE CHECK (length(public_id) = 32),
    credential_id    BLOB    NOT NULL UNIQUE CHECK (length(credential_id) BETWEEN 1 AND 1023),
    public_key       BLOB    NOT NULL,
    user_handle      BLOB    NOT NULL CHECK (length(user_handle) = 64),
    rp_id            TEXT    NOT NULL,
    name             TEXT    NOT NULL,
    sign_count       INTEGER NOT NULL CHECK (sign_count BETWEEN 0 AND 4294967295),
    backup_eligible  INTEGER NOT NULL CHECK (backup_eligible IN (0, 1)),
    backed_up        INTEGER NOT NULL CHECK (backed_up IN (0, 1)),
    transports       TEXT    NOT NULL,
    created_at       INTEGER NOT NULL,
    updated_at       INTEGER NOT NULL,
    last_used_at     INTEGER
) STRICT;
CREATE INDEX passkeys_by_user ON passkeys (user_id);
