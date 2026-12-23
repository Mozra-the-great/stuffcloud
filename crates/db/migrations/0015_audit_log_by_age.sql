-- Rows of the audit log are removed by age (A-09, #39, ADR 0035). Applied once by the migration
-- runner; never edit an applied migration, add a new file instead.
--
-- The periodic look for old rows must not read the whole table: the app has one connection. Reading
-- the log needs no index, a request looks at a bounded stretch of ids.
CREATE INDEX audit_log_by_at ON audit_log (at);
