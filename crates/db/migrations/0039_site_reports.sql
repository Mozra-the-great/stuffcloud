-- Reports about sites, and blocked sites (H-11, #55, ADR 0082). Applied once by the migration runner; never edit an applied
-- migration, add a new file instead.

-- What was reported about one site until a moderator dealt with it. A report after that begins a new row.
CREATE TABLE report_cases (
    id          INTEGER PRIMARY KEY AUTOINCREMENT,
    -- No reference: the case stays when the site is deleted, and an id of a site is never used again.
    site_id     INTEGER NOT NULL,
    -- The owner at the time of the first report. The case goes with the account.
    owner_id    INTEGER REFERENCES users (id) ON DELETE CASCADE,
    -- The address at that time.
    address     TEXT    NOT NULL,
    -- The first report and the last one, by the clock of `edge` (Unix milliseconds).
    opened_at   INTEGER NOT NULL,
    last_at     INTEGER NOT NULL,
    -- What came of it: when, whether the site was blocked, and what the moderator noted. Who that was says the audit log.
    handled_at  INTEGER,
    taken_down  INTEGER CHECK (taken_down IN (0, 1)),
    note        TEXT,
    CHECK ((handled_at IS NULL) = (taken_down IS NULL)),
    CHECK ((handled_at IS NULL) = (note IS NULL))
) STRICT;
CREATE UNIQUE INDEX report_cases_open ON report_cases (site_id) WHERE handled_at IS NULL;
CREATE INDEX report_cases_by_handling ON report_cases (handled_at) WHERE handled_at IS NOT NULL;
CREATE INDEX report_cases_by_owner ON report_cases (owner_id);

-- The reports themselves. There is nothing about the sender in them.
CREATE TABLE site_reports (
    id          INTEGER PRIMARY KEY AUTOINCREMENT,
    case_id     INTEGER NOT NULL REFERENCES report_cases (id) ON DELETE CASCADE,
    -- The random name of its file, so that one that could not be deleted is not taken over twice.
    file_id     BLOB    NOT NULL UNIQUE CHECK (length(file_id) = 16),
    reason      TEXT    NOT NULL CHECK (reason IN ('phishing', 'malware', 'illegal', 'rights', 'other')),
    note        TEXT    NOT NULL,
    reported_at INTEGER NOT NULL,
    -- In the first report of each reason, which is always kept: how many others with this reason were only counted.
    not_kept    INTEGER NOT NULL DEFAULT 0 CHECK (not_kept >= 0)
) STRICT;
CREATE INDEX site_reports_by_case ON site_reports (case_id);

-- A site that a moderator took offline. It is a condition next to the state of the site, not a state: its owner can put a site
-- online again that is offline, and publish another version, and neither ends a block.
CREATE TABLE site_blocks (
    site_id    INTEGER PRIMARY KEY REFERENCES sites (id) ON DELETE CASCADE,
    blocked_at INTEGER NOT NULL
) STRICT;
