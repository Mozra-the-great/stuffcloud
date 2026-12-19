-- Login and accounts review (#307, ADR 0005 addendum 2026-12-19). Applied once by the migration
-- runner; never edit an applied migration, add a new file instead.
--
-- Where a password reset link came from: `operator` (the command line on the host), `admin` (an
-- admin through the API) or `self` (the account's owner asked for it by e-mail). `created_by`
-- cannot tell the operator from the owner (both are NULL), and it turns NULL when the admin who
-- issued a link is deleted. Only an operator's link works for an admin account, and only a link
-- the owner asked for may be replaced by the owner's next request.
--
-- Links that exist at the upgrade: one with an admin is `admin`; one without is `self`, since
-- the command line and the owner cannot be told apart, and `self` is the narrower of the two (it
-- works for no admin account and is replaced by a new request, as before). A link lives at most
-- an hour; the operator issues a new one if needed.
ALTER TABLE password_resets
    ADD COLUMN origin TEXT NOT NULL DEFAULT 'self' CHECK (origin IN ('operator', 'admin', 'self'));
UPDATE password_resets SET origin = 'admin' WHERE created_by IS NOT NULL;

