-- The life of a site (H-05, ADR 0056). Applied once by the migration runner; never edit an applied migration, add a
-- new file instead.

-- The state of a site (`core::site_state`). A site from before this has none of the others: no publish was ever
-- recorded, so nothing of it is served until somebody publishes it.
ALTER TABLE sites ADD COLUMN state TEXT NOT NULL DEFAULT 'draft'
    CHECK (state IN ('draft', 'published', 'expired', 'unpublished'));

-- From when on the site is over (Unix milliseconds). NULL: never, which only the site of an account may have, or not
-- known yet in a draft.
ALTER TABLE sites ADD COLUMN expires_at INTEGER
    CHECK (expires_at IS NOT NULL OR state = 'draft' OR owner_id IS NOT NULL);

-- What the grace clock (`grace_clock_*` in `instance_state`, no time of day) showed when the site was over. It is
-- deleted when that is long enough ago. NULL: it is not over.
ALTER TABLE sites ADD COLUMN grace_from INTEGER
    CHECK ((grace_from IS NOT NULL OR state <> 'expired') AND (grace_from IS NULL OR expires_at IS NOT NULL));

-- What the published version uses, as the store counted it.
ALTER TABLE sites ADD COLUMN bytes INTEGER NOT NULL DEFAULT 0 CHECK (bytes >= 0);
ALTER TABLE sites ADD COLUMN files INTEGER NOT NULL DEFAULT 0 CHECK (files >= 0);
ALTER TABLE sites ADD COLUMN folders INTEGER NOT NULL DEFAULT 0 CHECK (folders >= 0);

CREATE INDEX sites_by_end ON sites (expires_at) WHERE expires_at IS NOT NULL AND grace_from IS NULL;
CREATE INDEX sites_by_grace ON sites (grace_from) WHERE grace_from IS NOT NULL;

-- The version of a site that is on its way in, one at most. `draft` is its id in the store, written before the store
-- makes it. 'publishing' is written right before the publish in the store; `goes_online` is cleared by whoever takes
-- the site offline meanwhile. With `sets_end` the site gets the end `ends_at` when the publish is finished (NULL: never);
-- until then it has its own. RESTRICT: a site cannot go before its draft is written down in `site_removals`.
CREATE TABLE site_drafts (
    site_id      INTEGER PRIMARY KEY REFERENCES sites (id) ON DELETE RESTRICT,
    draft        TEXT    NOT NULL UNIQUE CHECK (length(draft) = 32 AND draft NOT GLOB '*[^0-9a-f]*'),
    state        TEXT    NOT NULL CHECK (state IN ('draft', 'publishing')),
    goes_online  INTEGER NOT NULL DEFAULT 1 CHECK (goes_online IN (0, 1)),
    sets_end     INTEGER NOT NULL DEFAULT 0 CHECK (sets_end IN (0, 1)),
    ends_at      INTEGER,
    bytes        INTEGER NOT NULL DEFAULT 0 CHECK (bytes >= 0),
    files        INTEGER NOT NULL DEFAULT 0 CHECK (files >= 0),
    folders      INTEGER NOT NULL DEFAULT 0 CHECK (folders >= 0),
    created_at   INTEGER NOT NULL,
    updated_at   INTEGER NOT NULL,
    CHECK (sets_end = 0 OR state = 'publishing'),
    CHECK (sets_end = 1 OR ends_at IS NULL)
) STRICT;

-- Files that have to go: those of a deleted site (`site_base` and `name`), of a draft, or both. A row stays until the
-- store has deleted them, and nobody gets the name before. It outlives the zone and the account.
CREATE TABLE site_removals (
    id            INTEGER PRIMARY KEY AUTOINCREMENT,
    site_base     TEXT,
    name          TEXT,
    draft         TEXT,
    owner_id      INTEGER REFERENCES users (id) ON DELETE SET NULL,
    requested_at  INTEGER NOT NULL,
    UNIQUE (site_base, name),
    CHECK ((site_base IS NULL) = (name IS NULL)),
    CHECK (name IS NOT NULL OR draft IS NOT NULL)
) STRICT;
CREATE INDEX site_removals_by_owner ON site_removals (owner_id);
