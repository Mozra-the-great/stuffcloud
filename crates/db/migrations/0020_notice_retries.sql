-- Retries of the mails about changes (ADR 0042). Applied once by the migration runner; never edit an
-- applied migration, add a new file instead.
--
-- A mail that is due stays due (`mail` 1 or 2) until it was delivered or given up (3), so its retries wait
-- here and not in the process. `failures`: how many attempts failed. `next_at`: not before this time (Unix
-- milliseconds); whoever makes an attempt first moves it on, so nobody else makes the same one.
ALTER TABLE sign_in_changes ADD COLUMN failures INTEGER NOT NULL DEFAULT 0 CHECK (failures >= 0);
ALTER TABLE sign_in_changes ADD COLUMN next_at INTEGER NOT NULL DEFAULT 0;
