-- Accounts that log in through the sign-in provider only (#526, ADR 0081). Applied once by the migration runner; never edit an
-- applied migration, add a new file instead.

-- Since when the account does (Unix milliseconds). NULL: it logs in with whatever it has.
ALTER TABLE users ADD COLUMN provider_only_since INTEGER CHECK (provider_only_since IS NULL OR kind = 'person');
-- When the provider last said who the person is: a login, a confirmation or a link (Unix milliseconds). The days that such an account can
-- be used count from here.
ALTER TABLE users ADD COLUMN provider_seen_at INTEGER;
UPDATE users SET provider_seen_at = (SELECT max(i.last_login_at) FROM oidc_identities i WHERE i.user_id = users.id);

-- Such an account has no other way in, and gets none, whoever writes it and wherever in the program. `DbError::ProviderOnly` stands for
-- this message.
CREATE TRIGGER credentials_not_for_provider_only BEFORE INSERT ON credentials
WHEN (SELECT provider_only_since FROM users WHERE id = NEW.user_id) IS NOT NULL
BEGIN SELECT RAISE(ABORT, 'provider-only'); END;

CREATE TRIGGER passkeys_not_for_provider_only BEFORE INSERT ON passkeys
WHEN (SELECT provider_only_since FROM users WHERE id = NEW.user_id) IS NOT NULL
BEGIN SELECT RAISE(ABORT, 'provider-only'); END;

CREATE TRIGGER password_resets_not_for_provider_only BEFORE INSERT ON password_resets
WHEN (SELECT provider_only_since FROM users WHERE id = NEW.user_id) IS NOT NULL
BEGIN SELECT RAISE(ABORT, 'provider-only'); END;

CREATE TRIGGER sessions_of_provider_only BEFORE INSERT ON sessions
WHEN NEW.signed_in_with IS NOT 'provider'
 AND (SELECT provider_only_since FROM users WHERE id = NEW.user_id) IS NOT NULL
BEGIN SELECT RAISE(ABORT, 'provider-only'); END;
