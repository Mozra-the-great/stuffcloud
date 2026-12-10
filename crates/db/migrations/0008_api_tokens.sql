-- API tokens (A-08, ADR 0022, SPEC 10.4). Applied once by the migration runner; never edit an
-- applied migration, add a new file instead.
--
-- A token is a resource keyed by its owner and its name (SPEC 10.2). The secret the client
-- holds is `sct_` and 64 hex digits of 32 random bytes; the database stores only the SHA-256
-- of the 32 bytes (`token_hash`, like the session and reset tokens), and `prefix`, the first
-- twelve characters of the secret (`sct_` and eight hex digits, 32 of the 256 bits), so a person
-- can tell which token a secret is. `scopes` is the space-separated list of `<area>:<level>`
-- scopes in their fixed order; `expires_at` is NULL for a token that never expires (a token with
-- an admin scope always has one). `last_used_at` is written at most once a minute per token.
-- Revoking a token deletes its row, so the next request with its secret is refused; deleting the
-- account deletes its tokens. Service accounts are `users` rows of kind `service` (0002): they
-- have tokens only. No row holds a secret, an IP address or anything a request sent.
CREATE TABLE api_tokens (
    id            INTEGER PRIMARY KEY AUTOINCREMENT,
    user_id       INTEGER NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    name          TEXT    NOT NULL,
    token_hash    BLOB    NOT NULL UNIQUE CHECK (length(token_hash) = 32),
    prefix        TEXT    NOT NULL CHECK (length(prefix) = 12),
    scopes        TEXT    NOT NULL,
    expires_at    INTEGER,
    created_at    INTEGER NOT NULL,
    updated_at    INTEGER NOT NULL,
    last_used_at  INTEGER,
    UNIQUE (user_id, name)
) STRICT;
CREATE INDEX api_tokens_by_expiry ON api_tokens (expires_at) WHERE expires_at IS NOT NULL;
