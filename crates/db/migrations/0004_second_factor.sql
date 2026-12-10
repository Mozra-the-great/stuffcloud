-- Second factor (A-05, ADR 0020). Applied once by the migration runner; never edit an applied
-- migration, add a new file instead.
--
-- The TOTP secret is the `data` of the account's `totp` credential (base32), never returned by
-- the API after the enrolment, never logged, never part of the audit log. Recovery codes live in
-- `recovery_codes` (SHA-256 of 80 random bits, A-02). No table stores an IP address.

-- A TOTP credential is pending until a code of the app confirms it (`confirmed_at` is NULL), and
-- active after. `last_step` is the time step of the last code accepted for it: a code is accepted
-- only for a later step, so one code never works twice (RFC 6238, section 5.2). At most one
-- TOTP credential per account.
ALTER TABLE credentials ADD COLUMN confirmed_at INTEGER;
ALTER TABLE credentials ADD COLUMN last_step INTEGER;
CREATE UNIQUE INDEX credentials_one_totp ON credentials (user_id) WHERE kind = 'totp';

-- The moment the person entered the password (and the second factor) again on this session
-- (step-up). It counts for a few minutes (`stuffcloud_core::second_factor::STEP_UP_MS`).
ALTER TABLE sessions ADD COLUMN stepped_up_at INTEGER;

-- Sign-in challenges: what the password step of a login hands out when the account has a second
-- factor. Only the SHA-256 of the token is stored. A challenge is good for a few wrong codes
-- (`failures`) and one success, expires after a few minutes, and an account has only a few open.
CREATE TABLE second_factor_challenges (
    id          INTEGER PRIMARY KEY AUTOINCREMENT,
    token_hash  BLOB    NOT NULL UNIQUE CHECK (length(token_hash) = 32),
    user_id     INTEGER NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    created_at  INTEGER NOT NULL,
    expires_at  INTEGER NOT NULL,
    failures    INTEGER NOT NULL DEFAULT 0
) STRICT;
CREATE INDEX second_factor_challenges_by_user ON second_factor_challenges (user_id);
