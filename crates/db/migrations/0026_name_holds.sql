-- When a name was in use, and when the app was last seen at an address (#477, ADR 0055). Applied once by the
-- migration runner; never edit an applied migration, add a new file instead.

-- The first time the site was published (Unix milliseconds); it is set once and never moved. NULL: it never was. Its
-- chosen name is held after the deletion only when that is at least 24 hours ago.
ALTER TABLE sites ADD COLUMN first_published_at INTEGER;

-- The end of the hold that the name had when its owner took it back. A site that is deleted before it earned a
-- hold of its own leaves this one behind, so taking a name back and deleting it again frees nothing.
ALTER TABLE sites ADD COLUMN name_held_until INTEGER;

-- When the app last ran at the address, by the clock it had then. The end of a hold is cut only while the clock is not
-- behind this. So far every end was exactly 90 days after that moment.
ALTER TABLE app_addresses ADD COLUMN last_seen INTEGER NOT NULL DEFAULT 0;
UPDATE app_addresses SET last_seen = held_until - 7776000000;
