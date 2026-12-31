-- What moderators do about sites, and the content that nobody may publish (H-11, #55, ADR 0084). Applied once by the migration runner; never
-- edit an applied migration, add a new file instead. The entries of the blocklist are resources (kind `blocklist-entry`).

-- What a moderator says about a block: why (for the other moderators), what the owner of the site reads, what is noted about an appeal, and
-- whether the content of the site is on the blocklist.
ALTER TABLE site_blocks ADD COLUMN note          TEXT    NOT NULL DEFAULT '';
ALTER TABLE site_blocks ADD COLUMN message       TEXT    NOT NULL DEFAULT '';
ALTER TABLE site_blocks ADD COLUMN appeal_note   TEXT    NOT NULL DEFAULT '';
ALTER TABLE site_blocks ADD COLUMN block_content INTEGER NOT NULL DEFAULT 0 CHECK (block_content IN (0, 1));
-- What the owner of the site says against the block, once, and when.
ALTER TABLE site_blocks ADD COLUMN appealed_at   INTEGER;
ALTER TABLE site_blocks ADD COLUMN appeal        TEXT CHECK ((appealed_at IS NULL) = (appeal IS NULL));

-- When a moderator disabled the account of the owner because of these reports, and why.
ALTER TABLE report_cases ADD COLUMN banned_at  INTEGER;
ALTER TABLE report_cases ADD COLUMN ban_reason TEXT CHECK ((banned_at IS NULL) = (ban_reason IS NULL));

-- A name that is held for nobody only because reports about its site waited when the site was deleted: which ones, and until when it would be
-- held for the owner without them (NULL: not at all). Both are empty once a moderator has decided.
ALTER TABLE site_name_holds ADD COLUMN case_id    INTEGER REFERENCES report_cases (id) ON DELETE SET NULL;
ALTER TABLE site_name_holds ADD COLUMN else_until INTEGER;
CREATE INDEX site_name_holds_by_case ON site_name_holds (case_id) WHERE case_id IS NOT NULL;

-- Sites whose files have to be read, because their content goes on the blocklist or may do so. Normally for seconds; the row of a site that was
-- deleted while reports waited stays until a moderator has decided.
CREATE TABLE judged_sites (
    -- No reference: the row outlasts the site, and an id of a site is never used again.
    site_id   INTEGER PRIMARY KEY,
    -- The case that decides; NULL: it is decided, the content goes on the list.
    case_id   INTEGER REFERENCES report_cases (id) ON DELETE CASCADE,
    site_base TEXT    NOT NULL,
    name      TEXT    NOT NULL,
    -- A text: its page is written by the app.
    is_text   INTEGER NOT NULL CHECK (is_text IN (0, 1)),
    -- The reason that the entries of the blocklist get.
    reason    TEXT    NOT NULL,
    -- The hashes of its files, as the keys of the blocklist, with a space between; NULL: nobody has read them yet.
    digests   TEXT
) STRICT;
CREATE INDEX judged_sites_by_case ON judged_sites (case_id) WHERE case_id IS NOT NULL;
