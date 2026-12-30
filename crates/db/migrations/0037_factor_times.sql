-- How long accounts have lacked the second factor that the instance asks of them (#566, ADR 0080). Applied once by the migration
-- runner; never edit an applied migration, add a new file instead.

-- One row for a person who lacks the factor, and for some time after that (`core::factor_deadline`). No row: nothing was counted.
-- Every pass of the app compares the rows with the accounts, so those from before this begin with the whole time.
CREATE TABLE factor_times (
    user_id       INTEGER PRIMARY KEY REFERENCES users (id) ON DELETE CASCADE,
    -- How much time the account has, and how much of it was used up when the count last began or stopped (milliseconds).
    length_ms     INTEGER NOT NULL CHECK (length_ms > 0),
    used_ms       INTEGER NOT NULL CHECK (used_ms BETWEEN 0 AND length_ms),
    -- What the clock showed that counts only while the app runs (`factor_clock_*` in `instance_state`) when the count began to run,
    -- or when it stopped. Neither: the account is disabled, and lacks the factor.
    running_from  INTEGER,
    stopped_from  INTEGER,
    -- When the app noticed that the time was over (Unix milliseconds). It decides nothing.
    over_at       INTEGER,
    -- The reminder: 1 not sent yet, 2 done with; how many attempts failed, and not before when the next one is.
    mail          INTEGER NOT NULL DEFAULT 1 CHECK (mail BETWEEN 1 AND 2),
    mail_failures INTEGER NOT NULL DEFAULT 0 CHECK (mail_failures >= 0),
    mail_next_at  INTEGER NOT NULL DEFAULT 0,
    CHECK (running_from IS NULL OR stopped_from IS NULL)
) STRICT;

-- Whether another admin is still in time is asked with every request of an admin whose time is over.
CREATE INDEX users_by_role ON users (role);
