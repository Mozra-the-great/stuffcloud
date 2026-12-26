-- What the list of the own sessions shows (#512, ADR 0075). Applied once by the migration runner; never edit an applied migration, add
-- a new file instead.

-- The name of a session outside the server: random, nothing else is derived from it or it from anything. The number in `id` would say
-- how many logins the instance has had. It stays the same when the session gets new tokens, because the row does.
ALTER TABLE sessions ADD COLUMN public_id TEXT
    CHECK (length(public_id) = 32 AND public_id NOT GLOB '*[^0-9a-f]*');
UPDATE sessions SET public_id = lower(hex(randomblob(16)));
CREATE UNIQUE INDEX sessions_by_public_id ON sessions (public_id);

-- What proved the person at the login; NULL for a session that began before this was stored. Nothing about the browser or the address.
ALTER TABLE sessions ADD COLUMN signed_in_with TEXT
    CHECK (signed_in_with IN ('password', 'passkey', 'provider'));
