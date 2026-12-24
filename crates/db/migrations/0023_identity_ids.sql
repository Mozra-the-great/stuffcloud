-- The number of a link to an account of a provider is never given again (#448). Applied once by the migration
-- runner; never edit an applied migration, add a new file instead.
--
-- The audit log names a link by its id. Without AUTOINCREMENT the id of a removed link could come back for
-- somebody else's, so the table is built again with it. The rows keep their ids; nothing refers to them.
CREATE TABLE oidc_identities_rebuilt (
    id             INTEGER PRIMARY KEY AUTOINCREMENT,
    user_id        INTEGER NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    issuer         TEXT    NOT NULL,
    subject        TEXT    NOT NULL,
    created_at     INTEGER NOT NULL,
    last_login_at  INTEGER,
    UNIQUE (issuer, subject)
) STRICT;
INSERT INTO oidc_identities_rebuilt (id, user_id, issuer, subject, created_at, last_login_at)
    SELECT id, user_id, issuer, subject, created_at, last_login_at FROM oidc_identities;
DROP TABLE oidc_identities;
ALTER TABLE oidc_identities_rebuilt RENAME TO oidc_identities;
CREATE UNIQUE INDEX oidc_identities_by_user_and_issuer ON oidc_identities (user_id, issuer);

-- Links that are gone already: their numbers are in the audit log, and the next one comes after them too. (A
-- refused link has a key with letters in it.)
DELETE FROM sqlite_sequence WHERE name = 'oidc_identities';
INSERT INTO sqlite_sequence (name, seq)
    SELECT 'oidc_identities', max(
        ifnull((SELECT max(id) FROM oidc_identities), 0),
        ifnull((SELECT max(CAST(key AS INTEGER)) FROM audit_log
                WHERE kind = 'identity' AND key <> '' AND key NOT GLOB '*[^0-9]*'), 0)
    );
