-- Sites that are a text (H-07, #51, ADR 0067). Applied once by the migration runner; never edit an applied migration, add a
-- new file instead.

-- One row for each site whose published version is a text. The content is in the raw files of the site; `record` has the title and the
-- names and languages of the files in their order, and `etag` in it says which content belongs to it (`core::site_text`).
CREATE TABLE site_texts (
    site_id            INTEGER PRIMARY KEY REFERENCES sites (id) ON DELETE CASCADE,
    record             TEXT    NOT NULL CHECK (json_valid(record)),
    -- The version of the renderer that wrote the page. The app writes a page again that another one wrote.
    renderer           INTEGER NOT NULL CHECK (renderer >= 0),
    -- When it tried that in vain (Unix milliseconds). NULL: it did not try, or it worked.
    rewrite_failed_at  INTEGER
) STRICT;
CREATE INDEX site_texts_by_renderer ON site_texts (renderer);

-- The text of a version that is on its way in, as JSON; it becomes the row above when the version is published. NULL: the version has files
-- that somebody sends.
ALTER TABLE site_drafts ADD COLUMN text TEXT CHECK (text IS NULL OR json_valid(text));
