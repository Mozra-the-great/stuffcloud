-- The seven days that a site stays online after its owner lost the right to host it (#525, ADR 0078). Applied once by the
-- migration runner; never edit an applied migration, add a new file instead.

-- One row for a site whose owner may not host it where it is, and for some days after the right came back
-- (`core::hosting_period`). No row: nothing is wrong. Every pass of the app compares the rows with the rights, so sites from
-- before this get theirs a moment after the update, with the whole time.
CREATE TABLE hosting_periods (
    site_id       INTEGER PRIMARY KEY REFERENCES sites (id) ON DELETE CASCADE,
    -- What took the right away.
    cause         TEXT    NOT NULL CHECK (cause IN ('zone', 'role', 'unknown')),
    -- How much of the time was used up before `lost_at`, or until `back_at` (milliseconds).
    used_ms       INTEGER NOT NULL CHECK (used_ms BETWEEN 0 AND 604800000),
    -- Since when the right is lost (Unix milliseconds), and what the clock showed then that counts only while the app runs
    -- (`hosting_clock_*` in `instance_state`).
    lost_at       INTEGER,
    lost_from     INTEGER,
    -- From when on the site is offline.
    ends_at       INTEGER GENERATED ALWAYS AS (lost_at + 604800000 - used_ms) STORED,
    -- Set: the site is offline for this. The time is that of the last look before.
    over_after    INTEGER,
    -- Since when the right is back.
    back_at       INTEGER,
    -- What `used_ms` is if the clock was ahead at `back_at`.
    seen_ms       INTEGER,
    -- The mail to the owner: 0 none, 1 due, 2 done with; how many attempts failed, and not before when the next one is.
    mail          INTEGER NOT NULL DEFAULT 0 CHECK (mail BETWEEN 0 AND 2),
    mail_failures INTEGER NOT NULL DEFAULT 0 CHECK (mail_failures >= 0),
    mail_next_at  INTEGER NOT NULL DEFAULT 0,
    CHECK ((lost_at IS NULL) = (lost_from IS NULL)),
    CHECK ((lost_at IS NULL) <> (back_at IS NULL)),
    CHECK ((back_at IS NULL) = (seen_ms IS NULL)),
    CHECK (seen_ms BETWEEN 0 AND used_ms),
    CHECK (over_after IS NULL OR lost_at IS NOT NULL)
) STRICT;
CREATE INDEX hosting_periods_by_mail ON hosting_periods (mail_next_at) WHERE mail = 1;
