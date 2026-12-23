-- The last changes to the ways an account is logged in to (ADR 0040). Applied once by the migration
-- runner; never edit an applied migration, add a new file instead.
--
-- A row is written in the transaction of the change and holds what changed and when, nothing else.
-- `mail`: 0 no mail (enough for now), 1 a mail is due, 2 a mail is due and says that it is the last
-- for now, 3 the mailer took it. An account keeps the newest rows of each kind, so the table needs no
-- purge. Deleting the account deletes them. This is not the audit log: that one is for admins.
CREATE TABLE sign_in_changes (
    id      INTEGER PRIMARY KEY AUTOINCREMENT,
    user_id INTEGER NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    kind    TEXT    NOT NULL,
    at      INTEGER NOT NULL,
    mail    INTEGER NOT NULL CHECK (mail BETWEEN 0 AND 3)
) STRICT;
CREATE INDEX sign_in_changes_by_user ON sign_in_changes (user_id, kind);
CREATE INDEX sign_in_changes_due ON sign_in_changes (id) WHERE mail IN (1, 2);
