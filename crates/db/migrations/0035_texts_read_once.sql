-- Texts that can be read once (H-09, #53, ADR 0074). Applied once by the migration runner; never edit an applied migration,
-- add a new file instead.

-- Which version of the text it is when it can be read once: the same as `once` in `record`, 32 hexadecimal digits. Its files lie in a directory with
-- this name. NULL: everybody who gets the site can read it as often as they want.
ALTER TABLE site_texts ADD COLUMN read_id TEXT CHECK (length(read_id) = 32);

-- When somebody read it (Unix milliseconds). From then on `record` has nothing of the text any more. NULL: nobody has.
ALTER TABLE site_texts ADD COLUMN read_at INTEGER CHECK (read_at IS NULL OR read_id IS NOT NULL);

-- 1: nobody knows whether somebody read it, because the database was not the one that `edge` knew last, and the operator let it count as read.
ALTER TABLE site_texts ADD COLUMN read_presumed INTEGER NOT NULL DEFAULT 0
    CHECK (read_presumed = 0 OR (read_presumed = 1 AND read_at IS NOT NULL));

-- 1: nobody knows whether somebody read it, for the same reason, and the operator has not said yet what it is. Nobody gets it until then.
ALTER TABLE site_texts ADD COLUMN read_unknown INTEGER NOT NULL DEFAULT 0
    CHECK (read_unknown = 0 OR (read_unknown = 1 AND read_id IS NOT NULL AND read_at IS NULL));

-- From when on the files of a text that was read have to go. NULL: nothing has to go, or it is gone.
ALTER TABLE site_texts ADD COLUMN wipe_at INTEGER CHECK (wipe_at IS NULL OR read_at IS NOT NULL);

CREATE INDEX site_texts_by_read_id ON site_texts (read_id) WHERE read_id IS NOT NULL;

-- Which files were made from this database, as `last` and `next` say it, but new keys do not make it forget that. A file with another
-- mark was made from another database: maybe this one is an older copy, and does not know which texts were read since.
ALTER TABLE edge_file ADD COLUMN written BLOB CHECK (written IS NULL OR length(written) = 16);
ALTER TABLE edge_file ADD COLUMN writing BLOB CHECK (writing IS NULL OR length(writing) = 16);
-- 1: the app itself has deleted the file, or was about to.
ALTER TABLE edge_file ADD COLUMN deleted INTEGER NOT NULL DEFAULT 0 CHECK (deleted IN (0, 1));
UPDATE edge_file SET written = last, writing = next;
