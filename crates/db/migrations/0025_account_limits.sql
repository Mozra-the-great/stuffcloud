-- The limits of single accounts (SF53, ADR 0047 addendum). Applied once by the migration runner; never edit an
-- applied migration, add a new file instead.

-- One row per account that has a limit of its own. A column without a value follows the settings group `quotas`,
-- so the next limit is one more column. An account without a row has no limit of its own.
CREATE TABLE account_limits (
    user_id     INTEGER PRIMARY KEY REFERENCES users (id) ON DELETE CASCADE,
    sites       INTEGER CHECK (sites >= 0),
    updated_at  INTEGER NOT NULL
) STRICT;
