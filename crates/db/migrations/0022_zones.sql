-- Zones and the names of sites (H-02, ADR 0047). Applied once by the migration runner; never edit an
-- applied migration, add a new file instead.

-- One row per zone, keyed by its domain (`dns_name`), one column for each setting of SPEC 5.2. `site_base` is what the
-- names of its sites are directly below; no two zones have the same. `hosting_roles` are role names,
-- separated by spaces. `accounts_only`: the accounts in `zone_hosters` decide instead of the roles; it is a
-- column of its own because a list that has become empty means nobody and not everybody.
CREATE TABLE zones (
    id                 INTEGER PRIMARY KEY,
    dns_name           TEXT    NOT NULL UNIQUE,
    sub_level          TEXT,
    site_base          TEXT    NOT NULL UNIQUE
                       GENERATED ALWAYS AS (coalesce(sub_level || '.', '') || dns_name) STORED,
    enabled            INTEGER NOT NULL CHECK (enabled IN (0, 1)),
    hosting_roles      TEXT    NOT NULL,
    accounts_only      INTEGER NOT NULL CHECK (accounts_only IN (0, 1)),
    anonymous_hosting  INTEGER NOT NULL CHECK (anonymous_hosting IN (0, 1)),
    public_sites       INTEGER NOT NULL CHECK (public_sites IN (0, 1)),
    interstitial       INTEGER NOT NULL CHECK (interstitial IN (0, 1)),
    dns_provider       TEXT,
    managed            INTEGER NOT NULL CHECK (managed IN (0, 1)),
    created_at         INTEGER NOT NULL,
    updated_at         INTEGER NOT NULL
) STRICT;

-- The allow-list of a zone. It names accounts and not login names: whoever gets the login name of a
-- deleted account later must not find the door open.
CREATE TABLE zone_hosters (
    zone_id  INTEGER NOT NULL REFERENCES zones (id) ON DELETE CASCADE,
    user_id  INTEGER NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    PRIMARY KEY (zone_id, user_id)
) STRICT, WITHOUT ROWID;
CREATE INDEX zone_hosters_by_user ON zone_hosters (user_id);

CREATE TABLE zone_reserved_names (
    zone_id  INTEGER NOT NULL REFERENCES zones (id) ON DELETE CASCADE,
    name     TEXT    NOT NULL,
    PRIMARY KEY (zone_id, name)
) STRICT, WITHOUT ROWID;

-- Sites, as far as names and visibility go; the site lifecycle (H-05) adds the rest. A name is unique in its
-- zone and so per site base, which cannot change while the zone has sites. An id is never used again
-- (AUTOINCREMENT): the audit log and the cookie of a site password name a site by it. A site without an owner
-- is anonymous: always internal and with a random name. A zone or an account with sites cannot be deleted
-- under them: the app deletes the sites first, because names and files hang on them.
CREATE TABLE sites (
    id          INTEGER PRIMARY KEY AUTOINCREMENT,
    zone_id     INTEGER NOT NULL REFERENCES zones (id) ON DELETE RESTRICT,
    name        TEXT    NOT NULL,
    chosen      INTEGER NOT NULL CHECK (chosen IN (0, 1)),
    owner_id    INTEGER REFERENCES users (id) ON DELETE RESTRICT,
    visibility  TEXT    NOT NULL CHECK (visibility IN ('internal', 'public')),
    created_at  INTEGER NOT NULL,
    updated_at  INTEGER NOT NULL,
    UNIQUE (zone_id, name),
    CHECK (owner_id IS NOT NULL OR (visibility = 'internal' AND chosen = 0))
) STRICT;
CREATE INDEX sites_by_owner ON sites (owner_id);

-- Chosen names of deleted sites, which only their last owner can take until `held_until` (Unix
-- milliseconds). Keyed by the address and not by the zone, so deleting a zone and making it again frees
-- nothing. Without an owner (the account is gone) nobody can take the name until then.
CREATE TABLE site_name_holds (
    site_base   TEXT    NOT NULL,
    name        TEXT    NOT NULL,
    owner_id    INTEGER REFERENCES users (id) ON DELETE SET NULL,
    held_until  INTEGER NOT NULL,
    PRIMARY KEY (site_base, name)
) STRICT, WITHOUT ROWID;
CREATE INDEX site_name_holds_by_owner ON site_name_holds (owner_id);
CREATE INDEX site_name_holds_by_end ON site_name_holds (held_until);
