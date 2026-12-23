-- An account that was an admin (#388, ADR 0036). Applied once by the migration runner; never edit an
-- applied migration, add a new file instead.
--
-- When the account last stopped being an admin; NULL: it never was one, is one now, or the operator
-- took the mark away on the host. While it is set, only the operator's reset link works for the
-- account, as for an admin. It is a column and not a look at the audit log, whose rows go with age.
ALTER TABLE users ADD COLUMN admin_until INTEGER;

-- Persons demoted before this column existed: their audit rows still tell.
UPDATE users SET admin_until = (
    SELECT MAX(a.at) FROM audit_log a
    WHERE a.action = 'user.role_changed' AND a.kind = 'user' AND a.key = CAST(users.id AS TEXT)
      AND a.before = 'admin'
)
WHERE kind = 'person' AND role <> 'admin';
