-- A rolling cap on wrong codes of the authenticator app (ADR 0020 addendum, #289). Applied once
-- by the migration runner; never edit an applied migration, add a new file instead.
--
-- `failed_attempts` of `0005` counts the wrong codes *in a row* and a right second factor resets
-- it, so an owner who logs in often gave a guesser who holds the password a new budget with every
-- login. This table is the memory that a right code does not clear: one row per wrong code of the
-- authenticator app (not of a recovery code: those have 80 random bits and are never held back),
-- with the moment it was given (Unix milliseconds). At most `CAP_WRONG_CODES` of them lie in any
-- 24 hours (`stuffcloud_core::second_factor::in_window`); once they do, no code is checked until
-- the oldest of them is a day old.
--
-- The rows belong to the credential: switching the second factor off, the operator's `2fa-reset`
-- and deleting the account remove them with it (`ON DELETE CASCADE`, `PRAGMA foreign_keys = ON`).
-- A row is written only for a code that was checked, and a code is checked only while fewer than
-- ten rows are younger than a day; every write deletes the rows older than a day first, so a
-- credential never holds more than ten, and the periodic purge removes the old rows of credentials
-- that nobody guesses at any more. A row holds no code, no secret, no address.
CREATE TABLE second_factor_failures (
    id             INTEGER PRIMARY KEY,
    credential_id  INTEGER NOT NULL REFERENCES credentials (id) ON DELETE CASCADE,
    at             INTEGER NOT NULL
) STRICT;
CREATE INDEX second_factor_failures_by_credential ON second_factor_failures (credential_id, at);
