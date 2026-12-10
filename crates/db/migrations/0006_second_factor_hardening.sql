-- Hardening of the second factor (ADR 0020 addendum, #284). Applied once by the migration
-- runner; never edit an applied migration, add a new file instead.
--
-- A pending TOTP enrolment is bound to the session that started it: `enrolment_session_id` is
-- that session's id (ids are never reused, `sessions` is AUTOINCREMENT, so an id names one
-- session for good; there is no foreign key because the id of a session that ended must stay
-- unequal to every later one, not become NULL). A confirmation from any other session is
-- refused. Pending rows that exist when this migration runs have no session recorded (NULL);
-- no session can confirm them and they expire after 15 minutes like any other (the person
-- starts the enrolment again). `credentials.created_at` is when it was started: the expiry
-- counts from it (`stuffcloud_core::second_factor::PENDING_TOTP_TTL_MS`).
ALTER TABLE credentials ADD COLUMN enrolment_session_id INTEGER;

-- Recovery codes get a salt of their own (16 random bytes) hashed with the code. The rows that
-- exist when this migration runs keep NULL: they are the unsalted domain-separated SHA-256 they
-- always were, they keep working until used up or replaced (a new set replaces all of them),
-- and the application checks a row without a salt that way. Nothing is rehashed: a code is
-- known only to its owner, never to the server. The `UNIQUE (user_id, code_hash)` of `0002`
-- stays, and the salt does not weaken it: two codes never have the same salted hash.
ALTER TABLE recovery_codes ADD COLUMN salt BLOB CHECK (salt IS NULL OR length(salt) = 16);
