-- The audit log can be read with filters and is purged by age (A-09, #39, ADR 0035). Applied once by
-- the migration runner; never edit an applied migration, add a new file instead.
--
-- A year of rows is long, and the app has one connection: without an index, a filter that matches
-- little and the look for old rows would read the whole table. Within one value of an index the rows
-- are in the order of their ids, which is the order of the pages.
CREATE INDEX audit_log_by_at ON audit_log (at);
CREATE INDEX audit_log_by_actor ON audit_log (actor);
CREATE INDEX audit_log_by_action ON audit_log (action);
CREATE INDEX audit_log_by_object ON audit_log (kind, key);
