-- Wrong second factors in a row (ADR 0020 addendum, #283). Applied once by the migration runner;
-- never edit an applied migration, add a new file instead.
--
-- `failed_attempts` counts the wrong codes and wrong recovery codes given for the account's TOTP
-- credential since the last right second factor (a TOTP code or a recovery code). Nothing else
-- resets it: not a right password, not time, not a restart. `last_failed_at` is the moment of the
-- latest one (Unix milliseconds, NULL while the count is 0); the waits of the rule
-- (`stuffcloud_core::second_factor::standing`) count from it. The count lives on the credential,
-- so switching the second factor off (or the operator's `2fa-reset`) removes it with the secret.
-- It never holds a code, a secret or an address.
ALTER TABLE credentials ADD COLUMN failed_attempts INTEGER NOT NULL DEFAULT 0 CHECK (failed_attempts >= 0);
ALTER TABLE credentials ADD COLUMN last_failed_at INTEGER;
