-- Accounts as an admin manages them (A-09, #39, ADR 0032). Applied once by the migration runner;
-- never edit an applied migration, add a new file instead.
--
-- When an admin disabled the account; NULL: it is active. Only a person can be disabled: a service
-- account is deleted instead, and its tokens end with it.
ALTER TABLE users
    ADD COLUMN disabled_at INTEGER CHECK (disabled_at IS NULL OR kind = 'person');

-- What a change of one value went from and to (the role or the state of an account): names from a
-- fixed set, never a login name, an address or a secret. NULL for every other event.
ALTER TABLE audit_log ADD COLUMN before TEXT;
ALTER TABLE audit_log ADD COLUMN after TEXT;
