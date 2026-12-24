-- One account of a provider per account here (ADR 0043). Applied once by the migration runner; never edit an
-- applied migration, add a new file instead.
--
-- `oidc_identities` is there since 0002 and had no writer until now. A person is issuer and subject; the
-- unique index below also serves every search by account, so the old index goes.
DROP INDEX oidc_identities_by_user;
CREATE UNIQUE INDEX oidc_identities_by_user_and_issuer ON oidc_identities (user_id, issuer);
