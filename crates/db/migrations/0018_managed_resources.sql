-- Resources that a configuration in code owns (#39, ADR 0010 addendum "managed as code"). Applied once
-- by the migration runner; never edit an applied migration, add a new file instead.
--
-- 1: whoever writes the resource by hand should know that the next run of the configuration writes it
-- again. It is only a mark: nothing refuses a write because of it.
ALTER TABLE resources ADD COLUMN managed INTEGER NOT NULL DEFAULT 0 CHECK (managed IN (0, 1));
