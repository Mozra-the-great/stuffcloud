-- Pictures in texts (#51, ADR 0068). Applied once by the migration runner; never edit an applied migration, add a new file
-- instead.

-- Whether the published page of a text loads its pictures. What the owner wants is in `record`, and what the admin allows in the settings
-- group `texts`; the app writes a page again that is not what both say.
ALTER TABLE site_texts ADD COLUMN pictures INTEGER NOT NULL DEFAULT 0 CHECK (pictures IN (0, 1));
