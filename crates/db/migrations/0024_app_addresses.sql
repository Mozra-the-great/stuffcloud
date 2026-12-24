-- The addresses the app had (#457, ADR 0047 addendum). Applied once by the migration runner; never edit an
-- applied migration, add a new file instead.

-- One row per host the app was started with. While it runs, the app moves `held_until` (Unix milliseconds) of its
-- own host on, so the row of a former host says until when nobody may have that name as a site.
-- `last_used` marks the one row the app was seen at last: when it turns up elsewhere, that hold starts anew.
CREATE TABLE app_addresses (
    host        TEXT    PRIMARY KEY,
    held_until  INTEGER NOT NULL,
    last_used   INTEGER NOT NULL CHECK (last_used IN (0, 1))
) STRICT, WITHOUT ROWID;
